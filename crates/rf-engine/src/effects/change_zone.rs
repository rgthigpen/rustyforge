//! Moving cards from one zone to another.
//!
//! Forge does this in two ways. Cards that are targeted or referred to in a public zone are moved as
//! they are ([`Known`]). Anything that involves a library or hand, or is marked `Hidden`, is looked for
//! first ([`Search`]), even if the script says exactly which cards it is about.

use std::sync::Arc;

use rf_cards::{ApiType, TriggerType};

use super::{Act, Io};
use crate::at_end::{self, AtEnd};
use crate::chars::{mana_value, same_land_type};
use crate::decide::{Choice, Question};
use crate::events::{Arrival, Joins};
use crate::faces::Looks;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader, counter_kind, zone, zones};
use crate::replace::What as Attempted;
use crate::rules::{Amount, CardRules, Condition, CounterKind, Defined, Effect, Face, Filter, Op, Static, Zone};
use crate::state::{CardId, Cause, Ctx, Game, Obj, PlayerId, Reign, Step, Target, UntilLeft};
use crate::turn::Stop;
use crate::watched::{Flag, Key, Thing};

/// Whom what is put onto the battlefield attacks: one of these, or anyone who can be attacked.
pub(super) fn attacking(l: Lower<'_>, r: &Reader<'_>) -> Lowered<Option<Option<Defined>>> {
    Ok(match r.get("Attacking") {
        None => None,
        Some("True") => Some(None),
        Some(whom) => Some(Some(l.defined_list(whom)?)),
    })
}

/// What happens to the cards that are moved, whichever way they were found.
#[derive(Debug)]
struct Landing {
    to: Zone,
    /// Where in a library: 0 for the top, -1 for the bottom.
    position: Amount,
    tapped: bool,
    control: Option<Defined>,
    counters: Vec<CounterKind>,
    counter_amount: Amount,
    /// Who puts them on, if not the controller of the card.
    counters_by: Option<Defined>,
    /// With the counters that its source has noted.
    noted_counters: bool,
    /// Whether the cards come from a zone that nobody can simply point at.
    hidden: bool,
    /// What a search finds is shown to everyone.
    reveals: bool,
    attach_to: Option<Host>,
    /// The attacker they enter blocking.
    blocking: Option<Defined>,
    /// They attack one of these, or anyone who can be attacked.
    attacking: Option<Option<Defined>>,
    /// What an attachment is attached to once it is there.
    attach_after: Option<Filter>,
    /// They are exiled if they would leave the battlefield.
    leaves: Option<Arc<Effect>>,
    /// They are foretold in exile, and with `true` can be cast from there for their mana cost less two.
    foretold: Option<bool>,
    /// Only cards that can enter with the other face up, and that way.
    transformed: bool,
    /// They come back when the source leaves the battlefield.
    /// A rule about what enters, as long as it stays.
    effect: Option<Arc<CardRules>>,
    /// Only then.
    effect_if: Option<Condition>,
    until_left: bool,
    /// A trigger for what comes back because of that. Java: `ReturnAbility`.
    returned: Option<Arc<Effect>>,
    /// Whether a spell that is moved is taken off the stack. Java: `ChangeZoneEffect` only does that
    /// for cards in known zones. One that is moved by a search still resolves.
    ends_spell: bool,
    /// Whether the libraries they go to are shuffled afterwards, so that an order in them does not last.
    shuffles: bool,
    /// The card that made the effect is what it is exiled with.
    with_effect_source: bool,
    /// The player that an Aura is attached to.
    attach_to_player: Option<Defined>,
    other: Option<OtherPlace>,
    memory: Memory,
    at_end: Option<AtEnd>,
    /// Onto the battlefield face down.
    face_down: bool,
    looks: Looks,
    hides: Hides,
}

/// Cards that are exiled face down.
#[derive(Debug)]
pub(super) struct Hides {
    face_down: bool,
    /// Whether the player who exiles them may look at them.
    look: bool,
}

impl Hides {
    pub fn read(r: &Reader<'_>) -> Lowered<Self> {
        let look = r.flag("WithMayLook")? || r.peek("Foretold").is_some();
        Ok(Self { face_down: r.flag("ExileFaceDown")?, look })
    }

    /// Turns a card face down that has moved, unless it went somewhere else.
    pub fn hide(&self, g: &mut Game, o: Obj, by: PlayerId) {
        if self.face_down && g.is_current(o) && g.card(o.id).zone == Zone::Exile {
            g.show_face(o.id, Face::FaceDown);
        }
        if self.look {
            g.card_mut(o.id).seen_by.push(by);
        }
    }
}

/// What cards are attached to as they enter: what the text refers to, or else anything that matches.
#[derive(Debug)]
pub(super) enum Host {
    Defined(Defined),
    Matching(Filter),
}

impl Host {
    pub(super) fn lower(l: Lower<'_>, r: &Reader<'_>) -> Lowered<Option<Self>> {
        let Some(text) = r.get("AttachedTo") else { return Ok(None) };
        Ok(Some(match l.defined(text) {
            Ok(d) => Self::Defined(d),
            Err(_) => Self::Matching(l.filter(text)?),
        }))
    }

    /// Permanents that it means, whether or not something could be attached to them.
    pub(super) fn find(&self, g: &Game, ctx: &Ctx, steps: &[Step]) -> Vec<CardId> {
        let mut hosts: Vec<_> = match self {
            Self::Defined(d) => g.defined_cards(d, ctx, steps).into_iter().map(|o| o.id).collect(),
            Self::Matching(f) => g.find(Zone::Battlefield, f, ctx),
        };
        hosts.retain(|h| g.card(*h).zone == Zone::Battlefield);
        hosts
    }
}

/// A second place the cards can go to.
#[derive(Debug)]
struct OtherPlace {
    to: Zone,
    position: i32,
    /// Only possible if this holds.
    condition: Option<Condition>,
    /// Nobody chooses; they go there whenever they can.
    forced: bool,
    decider: Option<Defined>,
}

/// How an effect changes what its source remembers and has imprinted.
#[derive(Debug, Default)]
pub(super) struct Memory {
    pub remember: bool,
    /// Remember the cards as they were before they moved.
    pub remember_before: bool,
    pub forget: bool,
    pub imprint: bool,
    /// Of what was one permanent only the last card. Java: for Duplicant.
    pub imprint_last: bool,
    pub forget_others: bool,
    pub unimprint: bool,
    /// They are championed with the source.
    pub champion: bool,
    /// Only cards like this are remembered.
    pub only: Option<Filter>,
}

impl Memory {
    pub fn read(l: Lower<'_>, r: &Reader<'_>) -> Lowered<Self> {
        let only = r.peek("RememberChanged").filter(|f| f.starts_with("Card."));
        Ok(Self {
            remember: r.get("RememberChanged").is_some() && only.is_some() || r.flag("RememberChanged")?,
            only: only.map(|f| l.filter(f)).transpose()?,
            remember_before: r.flag("RememberLKI")?,
            forget: r.flag("ForgetChanged")?,
            imprint: r.flag("Imprint")?,
            imprint_last: r.flag("ImprintLast")?,
            forget_others: r.flag("ForgetOtherRemembered")?,
            unimprint: r.flag("Unimprint")?,
            champion: r.get("Champion").is_some(),
        })
    }

    pub fn clear(&self, g: &mut Game, ctx: &mut Ctx) {
        g.change_memory(ctx, |remembered, imprinted| {
            if self.forget_others {
                remembered.clear();
            }
            if self.unimprint {
                imprinted.clear();
            }
        });
    }

    /// Notes one card that moved.
    pub fn note(&self, g: &mut Game, ctx: &mut Ctx, before: Obj, after: Obj) {
        if self.champion
            && let Some(card) = g.known(before)
        {
            let source = g.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
            let cause = Cause::default().with(Key::Championed, [Thing::Card(card)]);
            g.happen_watched(TriggerType::Championed, cause.with(Key::Card, [Thing::Card(source)]));
        }
        if self.remember_before {
            g.remember(ctx, [Target::Card(before)]);
        }
        let others = g.other_parts(after);
        let like = |f: &Filter| g.known(before).is_some_and(|s| g.matches(f, &s, ctx));
        if self.remember && self.only.as_ref().is_none_or(like) {
            g.remember(ctx, [Target::Card(after)]);
            g.remember(ctx, others.iter().copied().map(Target::Card));
        }
        if self.forget {
            g.change_memory(ctx, |remembered, _| remembered.retain(|t| !is_card(*t, after.id)));
        }
        if self.imprint && self.imprint_last && !others.is_empty() {
            let all: Vec<_> = [after].into_iter().chain(others).collect();
            let there = g.cards_in(g.card(after.id).zone);
            let last = there.iter().rev().find_map(|id| all.iter().find(|o| o.id == *id));
            g.imprint(ctx, last.copied());
        } else if self.imprint {
            g.imprint(ctx, [after]);
            g.imprint(ctx, others);
        }
    }
}

pub(super) fn is_card(t: Target, id: CardId) -> bool {
    matches!(t, Target::Card(o) if o.id == id)
}

impl Game {
    pub(super) fn imprint(&mut self, ctx: &mut Ctx, cards: impl IntoIterator<Item = Obj>) {
        for o in cards {
            self.change_memory(ctx, |_, imprinted| {
                if !imprinted.iter().any(|t| is_card(*t, o.id)) {
                    imprinted.push(Target::Card(o));
                }
            });
        }
    }
}

impl Landing {
    fn read(l: Lower<'_>, r: &Reader<'_>) -> Lowered<Self> {
        let other = match r.get("DestinationAlternative") {
            None => None,
            Some(to) => {
                let (forced, condition) = match r.get("DestAltSVar") {
                    None => (false, None),
                    Some(text) => {
                        let value = text.strip_prefix("MANDATORY ");
                        let (cmp, to) = l.compare(r.get("DestAltSVarCompare").unwrap_or("GE1"))?;
                        let condition = Condition { value: l.amount(value.unwrap_or(text))?, cmp, to };
                        (value.is_some(), Some(condition))
                    }
                };
                Some(OtherPlace {
                    to: zone(to)?,
                    position: match r.get("LibraryPositionAlternative") {
                        None => 0,
                        Some(p) => p.parse().map_err(|_| r.bad("LibraryPositionAlternative", p))?,
                    },
                    condition,
                    forced,
                    decider: {
                        let targets = r.peek("ValidTgts").is_some();
                        r.get("AlternativeDecider").map(|d| l.defined_with(d, targets)).transpose()?
                    },
                })
            }
        };
        Ok(Self {
            at_end: at_end::lower(l, r)?,
            // a search without one leaves what it finds where it is: `Search::nowhere`
            to: if r.peek("Destination").is_none() && r.peek("Reveal").is_some() {
                Zone::Hand
            } else {
                zone(r.need("Destination")?)?
            },
            position: l.amount(r.get("LibraryPosition").unwrap_or("0"))?,
            tapped: r.flag("Tapped")?,
            control: match r.get("GainControl") {
                None => None,
                Some("True") => Some(Defined::You),
                Some(who) => Some(l.defined(who)?),
            },
            counters: match r.get("WithCountersType") {
                None => Vec::new(),
                Some(kinds) => kinds.split(',').map(counter_kind).collect::<Lowered<_>>()?,
            },
            counter_amount: l.amount(r.get("WithCountersAmount").unwrap_or("1"))?,
            counters_by: {
                let targets = r.peek("ValidTgts").is_some();
                r.get("WithCountersPlacer").map(|d| l.defined_with(d, targets)).transpose()?
            },
            noted_counters: r.get("WithNotedCounters").is_some(),
            hidden: false,
            reveals: false,
            attach_to: Host::lower(l, r)?,
            attacking: attacking(l, r)?,
            attach_after: r.get("AttachAfter").map(|f| l.filter(f)).transpose()?,
            leaves: match r.get("LeaveBattlefield") {
                None => None,
                // Java: `SpellAbilityEffect.addLeaveBattlefieldReplacement`
                Some(to) => Some(l.recalling().effect_of_lines(&format!(
                    "SVar:KwEffect:DB$ Effect | ReplacementEffects$ KwLeave | ExileOnMoved$ Battlefield \
                     | RememberObjects$ DelayTriggerRememberedLKI | Duration$ Permanent\n\
                     SVar:KwLeave:Event$ Moved | ValidCard$ Card.IsRemembered | Origin$ Battlefield \
                     | ExcludeDestination$ {to} | ReplaceWith$ KwInstead | Description$ It is moved there instead.\n\
                     SVar:KwInstead:DB$ ChangeZone | Defined$ ReplacedCard | Origin$ Battlefield | Destination$ {to}"
                ))?),
            },
            blocking: r.get("Blocking").map(|d| l.defined(d)).transpose()?,
            foretold: r.flag("Foretold")?.then(|| r.get("ForetoldCost").is_some()),
            transformed: match r.flag("Transformed")? {
                // any other zone only shows the front
                true if r.get("Destination") != Some("Battlefield") => {
                    return Err("value ChangeZone Transformed".to_owned());
                }
                transformed => transformed,
            },
            effect: r.get("StaticEffect").map(|name| super::effect::for_what_enters(l, name)).transpose()?,
            effect_if: match r.get("StaticEffectCheckSVar") {
                None => None,
                Some(value) => {
                    let (cmp, to) = l.compare(r.get("StaticEffectSVarCompare").unwrap_or("GE1"))?;
                    Some(Condition { value: l.amount(value)?, cmp, to })
                }
            },
            until_left: match r.get("Duration") {
                None => false,
                Some("UntilHostLeavesPlay") => true,
                Some(d) => return Err(r.bad("Duration", d)),
            },
            returned: match r.get("ReturnAbility") {
                None => None,
                Some(name) => {
                    let valid = r.get("ReturnValid").unwrap_or("Card.IsTriggerRemembered");
                    Some(l.recalling().effect_of_lines(&format!(
                        "SVar:KwEffect:DB$ DelayedTrigger | Mode$ ChangesZone | Origin$ Exile | Destination$ Battlefield \
                         | ValidCard$ {valid} | ThisTurn$ True | Execute$ {name} \
                         | RememberObjects$ DelayTriggerRememberedLKI | TriggerDescription$ It is back."
                    ))?)
                }
            },
            ends_spell: true,
            shuffles: false,
            with_effect_source: r.flag("ExiledWithEffectSource")?,
            attach_to_player: r.get("AttachedToPlayer").map(|d| l.defined(d)).transpose()?,
            other,
            memory: Memory::read(l, r)?,
            face_down: match r.flag("FaceDown")? {
                true if r.get("Destination") != Some("Battlefield") => {
                    return Err("value ChangeZone FaceDown".to_owned());
                }
                face_down => face_down,
            },
            looks: l.looks(r)?,
            hides: Hides::read(r)?,
        })
    }

    /// Whether the effect does nothing because its source is gone and cannot leave again.
    fn is_too_late(&self, g: &Game, ctx: &Ctx) -> bool {
        let here = |z| g.is_current(ctx.source.obj) && g.card(ctx.source.obj.id).zone == z;
        // phased out it has not left
        self.until_left && ![Zone::Battlefield, Zone::PhasedOut, Zone::Stack].into_iter().any(here)
    }

    /// The zone and the place in a library, once the player who decides that has chosen.
    fn place(
        &self,
        g: &Game,
        io: Io<'_, '_>,
        ctx: &Ctx,
        steps: &[Step],
        decider: PlayerId,
    ) -> Result<(Zone, i32), Stop> {
        let usual = (self.to, g.amount(&self.position, ctx, steps));
        let Some(other) = &self.other else { return Ok(usual) };
        if !other.condition.iter().all(|c| g.all_hold_in(std::slice::from_ref(c), ctx, steps)) {
            return Ok(usual);
        }
        if other.forced {
            return Ok((other.to, other.position));
        }
        let decider = match &other.decider {
            None => Some(decider),
            Some(d) => g.defined_players(d, ctx, steps).first().copied(),
        };
        let Some(decider) = decider else { return Ok(usual) };
        let what = |to: Zone, position: i32| match (to, position) {
            (Zone::Library, -1) => "bottom of the library".to_owned(),
            (Zone::Library, _) => "top of the library".to_owned(),
            _ => format!("{to:?}").to_lowercase(),
        };
        let text = format!("{} instead of {}", what(usual.0, usual.1), what(other.to, other.position));
        let first = g.ask_yes(io, decider, Question::May(text), Some(ctx.source.obj.id))?;
        Ok(if first { usual } else { (other.to, other.position) })
    }

    /// Whether the counters are only put on the cards once they are remembered, so that how many there are can
    /// depend on that. Java: `ChangeZoneEffect.changeHiddenOriginResolve`, where it goes to exile.
    fn counts_later(&self, to: Zone) -> bool {
        self.hidden && to == Zone::Exile && !self.counters.is_empty()
    }

    /// Moves the cards, and returns what each was and is now.
    #[expect(clippy::too_many_arguments, reason = "where it goes, and how it was found")]
    fn land(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &mut Ctx,
        steps: &[Step],
        (to, position): (Zone, i32),
        ids: &[CardId],
        searched: &[CardId],
    ) -> Result<Vec<(Obj, Zone, Obj)>, Stop> {
        let control = self.control.as_ref().and_then(|d| g.defined_players(d, ctx, steps).first().copied());
        let amount = g.amount(&self.counter_amount, ctx, steps);
        // Java taps a card that "enters tapped" before it moves, and it stays tapped if another replacement
        // effect moves it then. Java: `TapEffect` with `ETB`.
        let tapped = ctx.attempt.as_ref().is_some_and(|event| match &event.what {
            Attempted::Move { to: Zone::Battlefield, how, .. } => {
                how.tapped && ids.iter().any(|id| Target::Card(g.obj(*id)) == event.affected)
            }
            _ => false,
        });
        let how = Arrival {
            controller: control,
            tapped: self.tapped || tapped && to == Zone::Battlefield,
            position,
            counters: if self.counts_later(to) {
                Vec::new()
            } else if self.noted_counters && to == Zone::Battlefield {
                g.chosen(ctx).noted_counters.clone()
            } else {
                self.counters.iter().map(|k| (k.clone(), amount)).collect()
            },
            counters_by: self.counters_by.as_ref().and_then(|d| g.defined_players(d, ctx, steps).first().copied()),
            exiled_with: if self.with_effect_source {
                g.card(ctx.source.obj.id).effect_of.as_ref().and_then(|s| g.exiling_with(s.obj, to))
            } else {
                g.exiling(ctx, to)
            },
            exiled_by: Some(ctx.you),
            spell_goes_on: !self.ends_spell,
            found: searched.to_vec(),
            face: match (self.transformed, self.face_down) {
                (true, _) => Some(Face::Backside),
                (_, true) => Some(Face::FaceDown),
                _ => None,
            },
            ..Arrival::default()
        };
        if self.face_down {
            ids.iter().for_each(|id| g.set_looks(*id, &self.looks));
        }
        let able = ids.iter().copied().filter(|id| !self.transformed || g.can_transform(*id, false));
        let able: Vec<_> = able.filter(|id| to != Zone::Exile || !g.cant_exile(*id)).collect();
        // a copy of a spell is only taken off the stack. Java: `GameAction.changeZone` with `isCopiedSpell`
        let copy = |g: &Game, id: CardId| g.card(id).zone == Zone::Stack && g.card(id).token && to != Zone::Battlefield;
        let (copies, able): (Vec<_>, Vec<_>) = able.into_iter().partition(|id| self.ends_spell && copy(g, *id));
        for id in copies {
            let gone = g.stack.iter().filter(|s| s.spell == Some(id)).cloned().map(Arc::new);
            let gone: Vec<_> = gone.collect();
            g.taken_off_stack.extend(gone);
            // Java: `ChangeZoneEffect.removeFromStack` remembers the card that was on the stack, copy or not (Neera,
            // Wild Mage with a copy of a card from Signature Spells, seed 91078)
            let was = g.obj(id);
            self.memory.note(g, ctx, was, was);
            g.end_spell_copy(id);
        }
        let ids = &able[..];
        let before: Vec<_> = ids.iter().map(|id| (g.obj(*id), g.card(*id).zone)).collect();
        for id in ids {
            if g.card(*id).zone == Zone::Stack && self.ends_spell {
                let gone = g.stack.iter().filter(|s| s.spell == Some(*id)).cloned().map(Arc::new);
                let gone: Vec<_> = gone.collect();
                g.taken_off_stack.extend(gone);
                g.stack.retain(|s| s.spell != Some(*id));
                // Java: `ChangeZoneEffect.removeFromStack`
                g.offer_exits(*id, true);
            } else {
                let permanent = g.card(*id).rules.is_permanent();
                for s in g.stack.iter_mut().filter(|s| s.spell == Some(*id)) {
                    if permanent {
                        // Forge would bring it back from there; no card that can be played gets here
                        return Err(Stop::Broken("a permanent spell lost its card".to_owned()));
                    }
                    (s.spell, s.lost_card) = (None, true);
                }
            }
        }
        let (mut how, mut entering) = (Arrival { with_spell: self.ends_spell, ..how }, Vec::new());
        for id in ids {
            let there = how.face.map_or_else(|| g.snap(*id), |face| g.as_face(*id, face));
            let types = &there.rules.types;
            if self.attach_to.is_some()
                && to == Zone::Battlefield
                && (types.has_subtype("Aura") || types.has_subtype("Equipment"))
            {
                // what it can be attached to depends on the face that it will show
                let usual = g.card(*id).face;
                let turned = how.face.is_some_and(|face| g.show_face(*id, face));
                let hosts = self.hosts(g, ctx, steps, *id, control);
                if turned {
                    g.show_face(*id, usual);
                }
                if hosts.is_empty() && there.rules.enchant.is_some() {
                    continue;
                }
                let choices = hosts.into_iter().map(Choice::Card).collect();
                let host = g.ask_cards(io, ctx.you, Question::AttachTo, Some(*id), choices, 1, 1)?;
                how.hosts.extend(host.first().map(|h| (*id, *h)));
            } else if let Some(d) = self.attach_to_player.as_ref().filter(|_| to == Zone::Battlefield) {
                let open = g.defined_players(d, ctx, steps).into_iter().map(Target::Player).collect::<Vec<_>>();
                // without a player it fails
                let Some(&Target::Player(p)) = g.choose_objects(io, ctx.you, *id, &open, (1, 1))?.first() else {
                    continue;
                };
                if g.can_enchant(control.unwrap_or(there.owner), *id, how.face, p) {
                    how.enchants.push((*id, p));
                }
            } else if to == Zone::Battlefield
                && let Some(enchant) = self.effect.as_ref().and_then(|rules| made_to_enchant(rules))
            {
                // it becomes an Aura as it enters. Java: `GameAction.attachAuraOnIndirectETB`
                let you = Ctx { you: control.unwrap_or(there.owner), ..g.ctx(*id) };
                let hosts = g.find(Zone::Battlefield, enchant, &you);
                // with nothing to be attached to, it stays where it is: `GameAction.changeZone`, "Aura entering
                // indirectly" (Bronzehide Lion with no creature: recordings `rec-unused1`, game 51)
                if hosts.is_empty() {
                    continue;
                }
                let choices = hosts.into_iter().map(Choice::Card).collect();
                let host = g.ask_cards(io, you.you, Question::AttachTo, Some(*id), choices, 1, 1)?;
                how.hosts.extend(host.first().map(|h| (*id, *h)));
            }
            entering.push(*id);
        }
        if let Some(whom) = self.attacking.as_ref().filter(|_| to == Zone::Battlefield) {
            let whom = whom.as_ref().map(|d| g.defined(d, ctx, steps));
            how.attacks.extend(entering.iter().map(|id| (*id, Joins::chosen(ctx, whom.clone()))));
        }
        if let Some(rules) = self.effect.as_ref().filter(|_| to == Zone::Battlefield && !entering.is_empty())
            && self.effect_if.iter().all(|c| g.all_hold_in(std::slice::from_ref(c), ctx, steps))
        {
            let source = g.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
            how.effect = Some(g.add_effect(Arc::clone(rules), ctx.you, &source, Vec::new()));
        }
        let effect = how.effect;
        let after = g.arrive(io, &entering, to, how)?;
        g.exits.clear();
        for o in &after {
            if let Some(d) = self.blocking.as_ref().filter(|_| g.on_battlefield(*o))
                && let Some(attacker) = g.defined_cards(d, ctx, steps).first().copied()
            {
                g.enter_blocking(o.id, attacker);
            }
            self.hides.hide(g, *o, ctx.you);
            g.arrange_parts(io, o.id, position, self.shuffles)?;
            let parts = g.other_parts(*o);
            for part in &parts {
                for kind in &self.counters {
                    g.add_counters(io, ctx.you, part.id, kind, amount)?;
                }
            }
            // what was remembered as one permanent
            if !parts.is_empty() && !self.memory.remember_before && g.memory(ctx).iter().any(|t| is_card(*t, o.id)) {
                g.remember(ctx, parts.into_iter().map(Target::Card));
            }
        }
        if let Some(effect) = effect {
            g.card_mut(effect).about_entered = true;
            if g.card(effect).remembered.is_empty() {
                g.end_effect(effect);
            }
        }
        for o in after.iter().copied().filter(|o| g.is_current(*o)).collect::<Vec<_>>() {
            let zone = g.card(o.id).zone;
            if zone == Zone::Battlefield {
                self.attach_later(g, io, ctx, o)?;
                if let Some(effect) = &self.leaves {
                    g.run_nested(io, effect, &mut Ctx { recalled: vec![Target::Card(o)], ..ctx.clone() }, &[])?;
                }
            }
            if let Some(by_effect) = self.foretold.filter(|_| zone == Zone::Exile) {
                g.foretell_it(o, by_effect);
            }
        }
        let before = before.into_iter().filter(|(o, _)| entering.contains(&o.id));
        let moved: Vec<_> = before.zip(after).map(|((old, zone), new)| (old, zone, new)).collect();
        Ok(moved)
    }

    /// Java: `AttachAfter` in both ways to resolve a `ChangeZoneEffect`.
    fn attach_later(&self, g: &mut Game, io: Io<'_, '_>, ctx: &Ctx, o: Obj) -> Result<(), Stop> {
        let types = g.card(o.id).rules.types.clone();
        let Some(f) = &self.attach_after else { return Ok(()) };
        if !["Aura", "Equipment", "Fortification"].iter().any(|t| types.has_subtype(t)) {
            return Ok(());
        }
        let hosts = g.find(Zone::Battlefield, f, &if self.hidden { g.ctx(o.id) } else { ctx.clone() });
        let hosts: Vec<_> = hosts.into_iter().map(|id| Target::Card(g.obj(id))).collect();
        if let Some(Target::Card(host)) = g.choose_objects(io, ctx.you, ctx.source.obj.id, &hosts, (1, 1))?.first() {
            g.attach(o.id, host.id, ctx.you);
        }
        Ok(())
    }

    fn hosts(&self, g: &Game, ctx: &Ctx, steps: &[Step], id: CardId, control: Option<PlayerId>) -> Vec<CardId> {
        let mut hosts = self.attach_to.as_ref().map_or_else(Vec::new, |h| h.find(g, ctx, steps));
        let you = control.unwrap_or(g.card(id).owner);
        let face = self.transformed.then_some(Face::Backside);
        hosts.retain(|h| g.can_attach_for(you, id, face, *h, false));
        hosts
    }

    /// Remembers to bring the cards back.
    fn expect_return(&self, g: &mut Game, ctx: &Ctx, moved: &[(Obj, Zone, Obj)]) {
        let now: Vec<_> = moved.iter().map(|(_, _, new)| *new).collect();
        if !now.is_empty() {
            g.at_end(&self.at_end, &now, ctx);
        }
        if !self.until_left {
            return;
        }
        let gone = moved.iter().filter(|(_, from, o)| g.card(o.id).zone != *from && !g.card(o.id).token);
        let gone = gone.flat_map(|(_, from, o)| {
            let others = g.other_parts(*o).into_iter().filter(|o| !g.card(o.id).token);
            std::iter::once(*o).chain(others).map(|o| (o, *from))
        });
        let cards: Vec<_> = gone.collect();
        if g.on_battlefield(ctx.source.obj)
            || g.is_current(ctx.source.obj) && g.card(ctx.source.obj.id).zone == Zone::PhasedOut
        {
            let then = self.returned.clone().map(|effect| (effect, ctx.clone()));
            g.until_left.push(UntilLeft { host: ctx.source.obj, cards, then });
        } else {
            g.returning.extend(
                cards.into_iter().map(|(o, zone)| (o, zone, self.returned.clone().map(|effect| (effect, ctx.clone())))),
            );
        }
    }
}

/// Cards that are targeted or referred to, moved from a public zone.
#[derive(Debug)]
struct Known {
    what: Defined,
    parent: bool,
    from: Vec<Zone>,
    landing: Landing,
    optional: bool,
    chooser: Option<Defined>,
    /// Whether the libraries they go to are shuffled; only if this player agrees if `may_shuffle`.
    shuffle: bool,
    may_shuffle: bool,
    shuffled: Option<Defined>,
    random_order: bool,
    targeted: bool,
}

/// Cards looked for in zones nobody can simply point at.
#[derive(Debug)]
struct Search {
    /// What is found is only shown, and stays where it is.
    nowhere: bool,
    /// The cards themselves, if the script names them.
    what: Option<Defined>,
    /// The player only chooses among them.
    choose: bool,
    from: Vec<Zone>,
    from_instead: Vec<Zone>,
    kinds: Vec<Filter>,
    /// Whether one card of each kind is found, instead of any that is of one of them.
    each: bool,
    amount: Option<Amount>,
    landing: Landing,
    /// Whose zones, if the script says so.
    who: Option<Defined>,
    targeted: bool,
    /// Only what the targeted player owns, of all that is found.
    owned_by_target: bool,
    chooser: Option<Defined>,
    optional: bool,
    mandatory: bool,
    shuffle: Option<bool>,
    random: bool,
    exactly: bool,
    reorder: bool,
    different: Vec<Different>,
    /// All of them are lands with a type in common.
    same_land_type: bool,
    total: Option<(Total, Amount)>,
    /// Nothing is found at all unless the cards have so many card types together.
    total_types: Option<Amount>,
    /// One card for each of these, with the same name.
    named_like: Option<Defined>,
    /// They go there in a random order.
    shuffled: bool,
    /// The same, as the script asks for it with `RandomOrder$`, which Java leaves out of this kind of effect.
    random_order: bool,
    /// Remembers the player whose library was searched.
    remember_searcher: bool,
    /// Whether going through a library is called searching it.
    looks: bool,
    /// Whether a library that could not be searched is shuffled anyway.
    shuffles_anyway: bool,
}

/// What has to be different between the cards found.
#[derive(Clone, Copy, Debug)]
enum Different {
    Names,
    ManaValues,
    Powers,
}

/// What together may not be more than some amount.
#[derive(Clone, Copy, Debug)]
enum Total {
    ManaValue,
    Power,
}

#[derive(Debug)]
struct MoveAll {
    whose: Option<Defined>,
    every_zone: bool,
    from: Vec<Zone>,
    kind: Filter,
    landing: Landing,
    optional: bool,
    shuffle: bool,
    random_order: bool,
    orderer: Defined,
    /// Only this many of them, the first ones. Java: `TypeLimit$`.
    limit: Option<Amount>,
}

/// Java: `ChangeZoneEffect` and `ChangeZoneAllEffect`.
pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    Ok(Some(match api {
        ApiType::ChangeZone => {
            aim.mark();
            let from = r.get("Origin");
            // Java: `SpellAbility.isHidden`, with the decks of Planechase, Attractions and Contraptions, which hold hidden
            // information too (`ZoneType.isHidden`)
            let hidden = r.flag("Hidden")?
                || from.is_some_and(|z| {
                    z == "All"
                        || [
                            "Library",
                            "Hand",
                            "Sideboard",
                            "PlanarDeck",
                            "SchemeDeck",
                            "AttractionDeck",
                            "ContraptionDeck",
                        ]
                        .iter()
                        .any(|h| z.contains(h))
                });
            // only matters to what people are asked or shown
            // Java only looks at `ETB$` in effects about how something enters
            for key in ["ETB", "SelectPrompt", "AlreadyRevealed", "NoLooking", "SkipCancelPrompt", "LockInText"] {
                r.get(key);
            }
            // Java only reads it at triggers and a few other effects, not at this one
            r.get("OptionalDecider");
            if hidden { search(l, r, aim.targets)? } else { known(l, r, aim.targets)? }
        }
        ApiType::ChangeZoneAll => move_all(l, r, aim)?,
        _ => return Ok(None),
    }))
}

fn known(l: Lower<'_>, r: &Reader<'_>, targets: bool) -> Lowered<Op> {
    r.need("Destination")?;
    // the spell this is a part of, which Forge takes off the stack as a spell, not as a card
    let parent = !targets && r.get("Defined") == Some("Parent");
    let what = match (targets, r.get("ThisDefinedAndTgts"), r.get("Defined")) {
        _ if parent => Defined::Source,
        (true, Some(d), None) => Defined::All(vec![l.defined(d)?, Defined::Targets]),
        // whatever else is referred to, Forge moves the targets
        (true, None, _) => Defined::Targets,
        (false, None, d) => l.defined_list(d.unwrap_or("Self"))?,
        _ => return Err("param ChangeZone ThisDefinedAndTgts".to_owned()),
    };
    let shuffle = match r.get("Shuffle") {
        None | Some("False") => false,
        Some("True") => true,
        Some(s) => return Err(r.bad("Shuffle", s)),
    };
    // Forge only looks at these when it searches
    for key in ["ChangeNum", "ChangeType", "Mandatory", "NoShuffle", "DefinedPlayer", "AnyNumber"] {
        r.get(key);
    }
    Ok(Op::Act(Arc::new(Known {
        parent,
        what,
        from: match r.get("Origin") {
            // wherever they are
            None => Vec::new(),
            // an effect takes itself out of the game this way
            Some("Command") if l.in_effect && r.get("Defined") == Some("Self") => vec![Zone::Command],
            Some(origin) => zones(origin)?,
        },
        landing: Landing { shuffles: shuffle, ..Landing::read(l, r)? },
        optional: r.get("Optional").is_some(),
        chooser: r.get("Chooser").map(|d| l.defined(d)).transpose()?,
        shuffle,
        may_shuffle: r.get("ShuffleNonMandatory").is_some(),
        shuffled: match r.get("TargetsWithDefinedController") {
            Some("ParentTarget") => Some(Defined::ParentTargets),
            Some(d) => Some(l.defined(d)?),
            None => None,
        },
        random_order: r.flag("RandomOrder")?,
        targeted: targets,
    })))
}

fn search(l: Lower<'_>, r: &Reader<'_>, targets: bool) -> Lowered<Op> {
    let choose = r.get("ChooseFromDefined");
    let what = choose.or_else(|| r.get("Defined")).map(|d| l.defined(d)).transpose()?;
    let who = r.get("DefinedPlayer").map(|d| l.defined(d)).transpose()?;
    if targets && who.is_none() && r.get("ValidTgts").is_some_and(|t| !is_player(t)) {
        return Err("param ChangeZone search with targets that are cards".to_owned());
    }
    let kinds = r.get("ChangeType").unwrap_or_default();
    // only that player's zones are looked at
    let own = if targets && who.is_none() { kinds.strip_suffix(".OwnedBy ThisTargetedPlayer") } else { None };
    let kinds = own.unwrap_or(kinds);
    // nothing is filtered if the script names the cards
    let (each, kinds) = match (kinds.strip_prefix("EACH "), &what) {
        (_, Some(_)) | (None, None) if kinds.is_empty() || what.is_some() => (false, Vec::new()),
        (Some(list), _) => (true, list.split(" & ").map(|k| l.filter_by_type(k)).collect::<Lowered<_>>()?),
        (None, _) => (false, vec![l.filter_by_type(kinds)?]),
    };
    let mut total = None;
    for (key, what) in [("WithTotalCMC", Total::ManaValue), ("WithTotalPower", Total::Power)] {
        if let Some(n) = r.get(key) {
            total = Some((what, l.amount(n)?));
        }
    }
    let mut different = Vec::new();
    for (key, what) in [
        ("DifferentNames", Different::Names),
        ("DifferentCMC", Different::ManaValues),
        ("DifferentPower", Different::Powers),
    ] {
        if r.flag(key)? {
            different.push(what);
        }
    }
    let landing = Landing::read(l, r)?;
    // a card that had to be of some kind is shown. Java: the end of `ChangeZoneEffect.changeHiddenOriginResolve`
    let of_a_kind =
        what.is_none() && landing.to != Zone::Battlefield && !matches!(r.get("ChangeType"), None | Some("" | "Card"));
    let reveals = (of_a_kind || r.peek("Reveal").is_some()) && r.peek("NoReveal").is_none();
    let shuffles = r.peek("Shuffle") == Some("True");
    let landing = Landing { ends_spell: false, hidden: true, reveals, shuffles, ..landing };
    let nowhere = r.get("Destination").is_none();
    if !landing.counters.is_empty() && !matches!(landing.to, Zone::Battlefield | Zone::Exile) {
        return Err("param ChangeZone WithCountersType".to_owned());
    }
    // only asked about if a search is not possible, and nothing stops searching
    let shuffles_anyway = r.get("ShuffleNonMandatory").is_none();
    Ok(Op::Act(Arc::new(Search {
        nowhere,
        what,
        choose: choose.is_some(),
        from: r.get("Origin").map_or(Ok(Vec::new()), zones)?,
        from_instead: r.get("OriginAlternative").map_or(Ok(Vec::new()), zones)?,
        kinds,
        each,
        amount: r.get("ChangeNum").map(|n| l.amount(n)).transpose()?,
        landing,
        who,
        targeted: targets,
        owned_by_target: own.is_some(),
        chooser: r.get("Chooser").map(|d| l.defined_with(d, targets)).transpose()?,
        optional: r.get("Optional").is_some(),
        mandatory: r.flag("Mandatory")?,
        shuffle: match (r.get("Shuffle"), r.get("NoShuffle")) {
            (None, None) => None,
            (Some("True"), _) => Some(true),
            (Some("False"), _) | (None, Some(_)) => Some(false),
            (Some(s), _) => return Err(r.bad("Shuffle", s)),
        },
        random: r.flag("AtRandom")?,
        exactly: r.flag("Exactly")?,
        reorder: r.flag("Reorder")?,
        different,
        same_land_type: r.flag("ShareLandType")?,
        total,
        total_types: r.get("WithTotalCardTypes").map(|n| l.amount(n)).transpose()?,
        named_like: r.get("SameNameAsEach").map(|d| l.defined(d)).transpose()?,
        shuffled: r.flag("ShuffleChangedPile")?,
        random_order: r.flag("RandomOrder")?,
        remember_searcher: r.flag("RememberSearcher")?,
        looks: r.get("NoLooking").is_none(),
        shuffles_anyway,
    })))
}

fn is_player(filter: &str) -> bool {
    filter.split(',').all(|f| ["Player", "Opponent", "You"].contains(&f.split('.').next().unwrap_or_default()))
}

fn move_all(l: Lower<'_>, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Op> {
    // the question is the same whatever its words are
    r.get("OptionQuestion");
    r.get("Hidden");
    // what stands for a number in the filter, which is read as one anyway
    r.get("AbilityCount");
    let landing = Landing { shuffles: r.flag("Shuffle")?, ..Landing::read(l, r)? };
    if landing.other.is_some() || landing.attach_to.is_some() || landing.attacking.is_some() {
        return Err("param ChangeZoneAll with more than a destination".to_owned());
    }
    if !landing.counters.is_empty() && landing.to != Zone::Battlefield {
        return Err("param ChangeZoneAll WithCountersType".to_owned());
    }
    Ok(Op::Act(Arc::new(MoveAll {
        whose: aim.whose()?,
        every_zone: r.flag("UseAllOriginZones")?,
        from: zones(r.need("Origin")?)?,
        kind: l.filter_by_type(r.get("ChangeType").unwrap_or("Card"))?,
        landing,
        optional: r.get("Optional").is_some(),
        shuffle: r.flag("Shuffle")?,
        random_order: r.flag("RandomOrder")?,
        orderer: l.defined(r.get("DefinedPlayer").unwrap_or("You"))?,
        limit: r.get("TypeLimit").map(|n| l.amount(n)).transpose()?,
    })))
}

/// What the cards that an effect with these rules is about enchant because of it.
fn made_to_enchant(rules: &CardRules) -> Option<&Filter> {
    rules.statics.iter().find_map(|s| match &**s {
        Static::Continuous { modifiers, .. } => {
            let gain = &modifiers.abilities.as_ref()?.gain;
            let gains = std::iter::once(gain).chain(gain.named.iter().map(|n| &n.gain));
            gains.filter_map(|g| g.casting.enchant.as_ref()).next()
        }
        _ => None,
    })
}

/// Whether a card that moved to pay for its own ability would be moved. It is another card then, so
/// nothing is.
///
/// Java: `equalsWithGameTimestamp` in both ways to resolve a `ChangeZoneEffect`. A triggered ability
/// refers to the card as it was when that triggered, which is after it moved. What enters the battlefield
/// stays the same card for Java (`GameAction.changeZone`), so an ability that put its card there still has it.
pub(super) fn lost_itself(g: &Game, ctx: &Ctx, what: &Defined) -> bool {
    let o = ctx.source.obj;
    let entered = g.card(o.id).zone == Zone::Battlefield && g.is_current(Obj { stay: o.stay + 1, ..o });
    *what == Defined::Source && !g.is_current(o) && !entered
}

impl Act for Known {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if self.landing.is_too_late(g, ctx) {
            return Ok(());
        }
        let source = Some(ctx.source.obj.id);
        let place = self.landing.place(g, io, ctx, steps, ctx.you)?;
        let mut cards = g.defined_cards(&self.what, ctx, steps);
        if lost_itself(g, ctx, &self.what) {
            cards.clear();
        }
        let owners = g.defined(&self.what, ctx, steps).into_iter().filter_map(|t| match t {
            Target::Card(o) => Some(g.card(o.id).owner),
            Target::Player(_) | Target::Ability(_) => None,
        });
        let mut owners: Vec<_> = owners.collect();
        self.landing.memory.clear(g, ctx);
        if self.may_shuffle && !g.ask_yes(io, ctx.you, Question::May("shuffle the library".to_owned()), source)? {
            return Ok(());
        }
        let chooser = match &self.chooser {
            None => ctx.you,
            Some(d) => g.defined_players(d, ctx, steps).first().copied().unwrap_or(ctx.you),
        };
        if place.0 == Zone::Library && cards.len() > 1 && !self.shuffle {
            let ids: Vec<_> = cards.iter().map(|o| o.id).collect();
            let order = if self.random_order {
                g.in_random_order(io, ctx.you, ids)
            } else if self.chooser.is_some() {
                let words = g.order_words(chooser, &ids, Zone::Library, place.1);
                g.in_order_of(io, chooser, ids, source, words)?
            } else {
                g.in_owners_order(io, &ids, source, Some(place.1))?
            };
            cards = order.into_iter().map(|id| g.obj(id)).collect();
        }
        let mut ids = Vec::new();
        for o in cards {
            // a token that is gone is nothing that anybody is asked about
            if matches!(g.card(o.id).zone, Zone::Nowhere | Zone::PhasedOut) {
                continue;
            }
            // "May" is asked of a spell on the stack too (Brazen Bluff). Java's `ChangeZoneEffect.removeFromStack`
            // asks nobody and always moves it
            let question = Question::May(format!("move {}", g.name(o.id)));
            let asked = if self.optional && g.card(o.id).zone == Zone::Stack {
                let what = "a spell that its controller may exile is exiled without asking";
                g.ask_yes_java_skips(io, chooser, question, Some(o.id), what)?
            } else {
                !self.optional || g.ask_yes(io, chooser, question, Some(o.id))?
            };
            if !asked {
                continue;
            }
            if self.from.is_empty() || self.from.contains(&g.card(o.id).zone) {
                ids.push(o.id);
            }
        }
        let moved = self.landing.land(g, io, ctx, steps, place, &ids, &[])?;
        for (old, zone, new) in &moved {
            if g.card(new.id).zone != *zone {
                self.landing.memory.note(g, ctx, *old, *new);
            }
        }
        self.landing.expect_return(g, ctx, &moved);
        if place.0 == Zone::Library && self.shuffle {
            if let Some(d) = &self.shuffled {
                owners = g.defined_players(d, ctx, steps);
            } else if self.parent {
                // Forge shuffles for the spell it took off the stack, and again for no card at all
                for p in owners.drain(..) {
                    g.shuffle(io, p);
                }
                owners.push(ctx.you);
            } else if owners.is_empty() && !self.targeted {
                owners.push(ctx.you);
            }
            let mut done = Vec::new();
            for p in owners {
                if !done.contains(&p) {
                    g.shuffle(io, p);
                    done.push(p);
                }
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        self.from.contains(&Zone::Battlefield) && self.landing.control.is_none()
    }
}

/// What one player found.
struct Found {
    whose: PlayerId,
    ids: Vec<CardId>,
    place: (Zone, i32),
    shuffle: bool,
    /// It took a search of their library.
    searched: bool,
}

impl Act for Search {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if self.landing.is_too_late(g, ctx) {
            return Ok(());
        }
        let mut whose = g.defined_players(self.who.as_ref().unwrap_or(&Defined::You), ctx, steps);
        let order = g.alive();
        whose.sort_by_key(|p| order.iter().position(|q| p == q));
        let chooser = match &self.chooser {
            None => None,
            Some(d) => g.one_player(io, ctx, g.defined_players(d, ctx, steps))?,
        };
        let mut found = Vec::new();
        for p in whose {
            let decider = chooser.unwrap_or(p);
            let target = steps.last().and_then(|s| s.targets.iter().find_map(|t| player_of(*t)));
            let p = if self.targeted && self.who.is_none() { target } else { Some(p) };
            if let Some(p) = p.filter(|p| !g.player(*p).lost) {
                let reigns = g.player(p).reigns.len();
                let here = self.find(g, io, ctx, steps, p, decider);
                g.player_mut(p).reigns.truncate(reigns);
                found.extend(here?);
            }
        }
        if self.nowhere {
            for id in found.iter().flat_map(|f| &f.ids) {
                g.note(Kind::Other, |s| s.real(*id).verb("is").t(" revealed"));
                g.reveal_cards(&[*id]);
                let o = g.obj(*id);
                self.landing.memory.note(g, ctx, o, o);
            }
            found.iter_mut().for_each(|f| f.ids.clear());
        }
        // everything that goes to the same place goes there at once
        let searched: Vec<_> = found.iter().filter(|f| f.searched).flat_map(|f| f.ids.iter().copied()).collect();
        let same = found.windows(2).all(|f| f[0].place == f[1].place);
        let mut batches: Vec<((Zone, i32), Vec<CardId>)> = Vec::new();
        for f in &found {
            match batches.last_mut().filter(|_| same) {
                Some((_, ids)) => ids.extend(&f.ids),
                None => batches.push((f.place, f.ids.clone())),
            }
        }
        for (place, ids) in batches {
            let moved = self.landing.land(g, io, ctx, steps, place, &ids, &searched)?;
            for (old, zone, new) in &moved {
                // a token that has left the battlefield stays where it is, and what it was remembered for too
                if g.card(new.id).token && g.card(new.id).zone == *zone {
                    continue;
                }
                self.landing.memory.note(g, ctx, *old, *new);
                if self.landing.counts_later(place.0) && g.card(new.id).zone == Zone::Exile {
                    let amount = g.amount(&self.landing.counter_amount, ctx, steps);
                    for kind in &self.landing.counters {
                        g.add_counters(io, ctx.you, new.id, kind, amount)?;
                    }
                }
            }
            self.landing.expect_return(g, ctx, &moved);
        }
        for f in found.into_iter().filter(|f| f.shuffle) {
            g.shuffle(io, f.whose);
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        self.targeted
    }
}

pub(super) fn player_of(t: Target) -> Option<PlayerId> {
    match t {
        Target::Player(p) => Some(p),
        Target::Card(_) | Target::Ability(_) => None,
    }
}

impl Search {
    fn find(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &mut Ctx,
        steps: &[Step],
        p: PlayerId,
        decider: PlayerId,
    ) -> Result<Option<Found>, Stop> {
        let source = Some(ctx.source.obj.id);
        let mut mandatory = self.mandatory;
        let mut from = self.from.clone();
        if !self.from_instead.is_empty() {
            let there: Vec<_> = self.from_instead.iter().flat_map(|z| g.cards_of_player(p, *z)).collect();
            let there = self.fitting(g, ctx, &there);
            // how many of what is searched for are in the other zones, as Java says (`lblCardMatchSearchingTypeInAlternateZones`)
            let zones: Vec<String> = self.from_instead.iter().map(|z| format!("{z:?}").to_lowercase()).collect();
            let text = format!("search the library ({} found in the {})", there.len(), zones.join(" and the "));
            if !g.ask_yes(io, decider, Question::May(text), source)? {
                from.clear();
            }
            let mut left = self.from_instead.clone();
            while !left.is_empty() && from.len() + left.len() != 1 {
                let z = left.remove(0);
                let question = Question::May(format!("search the {z:?}").to_lowercase());
                if g.ask_yes(io, decider, question, source)? {
                    from.push(z);
                }
            }
            if from.is_empty() {
                from = left;
            }
            let public = |z: &Zone| !matches!(z, Zone::Library | Zone::Hand | Zone::Sideboard);
            mandatory |= from.iter().any(|z| public(z) && there.iter().any(|id| g.card(*id).zone == *z));
        }
        if self.optional {
            let text = format!("look for cards in {from:?}").to_lowercase();
            if !g.ask_yes(io, decider, Question::May(text), source)? {
                return Ok(None);
            }
        }
        // nobody brings cards of somebody they control into the game
        if g.is_controlled(p) {
            from.retain(|z| *z != Zone::Sideboard);
        }

        let mut open: Vec<CardId> = match &self.what {
            Some(d) if lost_itself(g, ctx, d) => Vec::new(),
            Some(d) => {
                let there = g.defined_cards(d, ctx, steps).into_iter().map(|o| o.id);
                // a token that left the battlefield is gone, but a card can be replaced while it is made
                let made = |id: CardId| ctx.attempt.as_ref().is_some_and(|e| e.affected == Target::Card(g.obj(id)));
                there.filter(|id| g.card(*id).zone != Zone::Nowhere || made(*id)).collect()
            }
            None if !from.contains(&Zone::Library) && !from.contains(&Zone::Hand) && self.who.is_none() => {
                // Java looks through every graveyard, and "OwnedBy ThisTargetedPlayer" keeps only theirs (Obscura
                // Confluence: recordings `rec-unused6`, game 162)
                let all = from.iter().flat_map(|z| g.cards_in(*z));
                all.filter(|id| !self.owned_by_target || g.card(*id).owner == p).collect()
            }
            None => from.iter().flat_map(|z| g.cards_of_player(p, *z)).collect(),
        };
        let n = match &self.amount {
            Some(n) => usize::try_from(g.amount(n, ctx, steps)).unwrap_or(0),
            None if self.what.is_some() => open.len(),
            None => 1,
        };
        let looks = self.looks && self.what.is_none() && from.contains(&Zone::Library);
        let top = if looks { g.searchable(decider, p, ctx.you) } else { Some(usize::MAX) };
        if let Some(n) = top.or(Some(0)).filter(|n| *n < usize::MAX) {
            let seen: Vec<_> = g.player(p).library.iter().take(n).copied().collect();
            open.retain(|id| g.card(*id).zone != Zone::Library || seen.contains(id));
        }
        if looks && top.is_some() {
            if decider == p
                && let Some(by) = g.player(p).searches_by
            {
                g.player_mut(p).reigns.push(Reign { by, combat: false, begun: true, for_good: false });
            }
            // whoever searches a library sees what is in it before they choose
            g.look_at(decider, &open);
            // only searches of one's own library count
            g.past_mut(p).searches += i32::from(decider == p);
            // Java: `ChangeZoneEffect.handleCastWhileSearching`. What was cast cannot be found
            let castable = |id: &CardId| decider == p && g.card(*id).rules.cast_when_searching;
            for id in open.iter().copied().filter(castable).collect::<Vec<_>>() {
                if super::play::while_searching(g, io, ctx, decider, id)? {
                    open.retain(|o| *o != id);
                }
            }
            if self.remember_searcher {
                g.remember(ctx, [Target::Player(p)]);
            }
            let cause = Cause { player: Some(decider), ..Cause::default() }
                .with(Key::Player, [Thing::Player(decider)])
                .with(Key::Target, [Thing::Player(p)]);
            g.happen_watched(TriggerType::SearchedLibrary, cause.flag(Flag::Own, decider == p));
        }
        if !self.each {
            open = self.fitting(g, ctx, &open);
        }
        self.landing.memory.clear(g, ctx);

        let ids = if self.what.is_some() && !self.choose {
            // Forge sorts them by name
            open.sort_by(|a, b| g.name(*a).cmp(g.name(*b)).then(a.cmp(b)));
            if n >= open.len() {
                open = io[g.who_decides(p)].move_order(g, &open).unwrap_or(open);
            }
            open.truncate(n);
            open
        } else {
            self.choose(g, io, ctx, steps, (p, decider), open, n, mandatory)?
        };
        if looks && top.is_some() {
            g.look_at(decider, &ids);
        }
        let ids = if self.shuffled { g.in_random_order(io, decider, ids) } else { ids };
        // "in a random order" is what Interplanar Tunnel says. Java does not look at `RandomOrder$` here
        let ids = if self.random_order && ids.len() > 1 {
            g.java_mistake("the rest of what was found is put in order, not in a random one");
            g.in_random_order(io, decider, ids)
        } else {
            ids
        };
        let place = self.landing.place(g, io, ctx, steps, decider)?;
        // The card says where in the deck the rest goes: Interplanar Tunnel puts the rest on the bottom, and so does Pools of
        // Becoming. Java puts what it finds in a hidden zone anywhere but a library, the battlefield and exile on top,
        // whatever `LibraryPosition$` says (`changeHiddenOriginResolve` ends in `moveTo(destination, card, 0, ...)`)
        if matches!(place.0, Zone::PlanarDeck | Zone::AttractionDeck | Zone::ContraptionDeck) && place.1 != 0 {
            g.java_mistake("what is put on the bottom of the planar deck goes on top");
        }
        // shuffled before anything goes on top
        let search = self.what.is_none()
            && from.contains(&Zone::Library)
            && self.shuffle != Some(false)
            && (top.is_some() || self.shuffles_anyway);
        if search && place.0 == Zone::Library {
            g.shuffle(io, p);
        }
        let shuffle = search && place.0 != Zone::Library || self.shuffle == Some(true);
        let ids = if self.reorder && ids.len() > 1 {
            // in a library that is shuffled afterwards, the order is only that of moving them
            let words = (!(shuffle && place.0 == Zone::Library))
                .then(|| g.order_words(decider, &ids, place.0, place.1))
                .flatten();
            g.in_order_of(io, decider, ids, source, words)?
        } else {
            ids
        };
        if self.exactly && ids.len() < n {
            return Ok(None);
        }
        // everybody sees what was found, and keeps knowing it where it goes. After the shuffle, which hides a library
        if self.landing.reveals {
            g.reveal_cards(&ids);
        }
        Ok(Some(Found { whose: p, ids, place, shuffle, searched: looks && top.is_some() }))
    }

    fn fitting(&self, g: &Game, ctx: &Ctx, ids: &[CardId]) -> Vec<CardId> {
        match &self.kinds[..] {
            [] => ids.to_vec(),
            [kind, ..] => g.keep(kind, ctx, ids),
        }
    }

    #[expect(clippy::too_many_arguments, reason = "everything that limits the choice")]
    fn choose(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &Ctx,
        steps: &[Step],
        (whose, decider): (PlayerId, PlayerId),
        mut open: Vec<CardId>,
        n: usize,
        mandatory: bool,
    ) -> Result<Vec<CardId>, Stop> {
        let source = Some(ctx.source.obj.id);
        let question = || Question::Find(format!("cards to put into {:?}", self.landing.to));
        let choices = |open: &[CardId]| open.iter().copied().map(Choice::Card).collect::<Vec<_>>();
        if self.random {
            return Ok(g.at_random(io, whose, &open, n));
        }
        if self.each {
            let mut chosen: Vec<CardId> = Vec::new();
            for kind in &self.kinds {
                for _ in 0..n {
                    let mut fit = g.keep(kind, ctx, &open);
                    fit.retain(|id| !chosen.contains(id));
                    let min = usize::from(mandatory && !fit.is_empty());
                    chosen.extend(g.ask_cards(
                        io,
                        decider,
                        question(),
                        source,
                        choices(&fit),
                        min,
                        1.min(fit.len()),
                    )?);
                }
            }
            return Ok(chosen);
        }
        if let Some(d) = &self.named_like {
            let mut chosen: Vec<CardId> = Vec::new();
            for (i, like) in g.defined_cards(d, ctx, steps).into_iter().enumerate() {
                let name = g.known(like).map_or_else(String::new, |s| s.rules.name.clone());
                let fits = |id: &CardId| !name.is_empty() && g.name(*id) == name && !chosen.contains(id);
                let fit: Vec<_> = open.iter().copied().filter(fits).collect();
                // the player sees the library the first time even if nothing fits
                if fit.is_empty() && i > 0 {
                    continue;
                }
                let min = usize::from(mandatory && !fit.is_empty());
                let most = 1.min(fit.len());
                chosen.extend(g.ask_cards(io, decider, question(), source, choices(&fit), min, most)?);
            }
            return Ok(chosen);
        }
        let simple = self.different.is_empty() && !self.same_land_type && self.total_types.is_none();
        if simple && self.total.is_none() {
            let n = n.min(open.len());
            let min = if mandatory { n } else { 0 };
            return g.ask_cards(io, decider, question(), source, choices(&open), min, n);
        }
        // each card decides which others can still be found
        let mut left = self.total.as_ref().map(|(what, n)| (*what, g.amount(n, ctx, steps)));
        let mut types = self.total_types.as_ref().map_or(0, |n| g.amount(n, ctx, steps));
        let mut chosen: Vec<CardId> = Vec::new();
        while chosen.len() < n {
            let power = |id: CardId| g.snap(id).now.power;
            open.retain(|id| {
                chosen.iter().all(|c| {
                    self.different.iter().all(|d| match d {
                        Different::Names => g.name(*id) != g.name(*c),
                        Different::ManaValues => mana_value(&g.snap(*id)) != mana_value(&g.snap(*c)),
                        Different::Powers => power(*id) != power(*c),
                    })
                }) && (!self.same_land_type || chosen.iter().all(|c| same_land_type(&g.snap(*id), &g.snap(*c))))
                    && match left {
                        // once it is used up, Forge no longer checks
                        Some((Total::ManaValue, n)) if n >= 0 => mana_value(&g.snap(*id)) <= n,
                        Some((Total::Power, n)) if n >= 0 => power(*id) <= n,
                        _ => true,
                    }
            });
            let min = usize::from(mandatory && !open.is_empty());
            let picked = g.ask_cards(io, decider, question(), source, choices(&open), min, 1.min(open.len()))?;
            let Some(&id) = picked.first() else { break };
            open.retain(|o| *o != id);
            chosen.push(id);
            types -= g.card(id).rules.types.core.len() as i32;
            if let Some((what, n)) = &mut left {
                *n -= match what {
                    Total::ManaValue => mana_value(&g.snap(id)),
                    Total::Power => g.snap(id).now.power,
                };
            }
        }
        if self.total_types.is_some() && types > 0 {
            chosen.clear();
        }
        Ok(chosen)
    }
}

impl Act for MoveAll {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if self.landing.is_too_late(g, ctx) {
            return Ok(());
        }
        let source = Some(ctx.source.obj.id);
        let whose = match &self.whose {
            Some(d) if !self.every_zone => g.defined_players(d, ctx, steps),
            _ => g.alive(),
        };
        let mut ids: Vec<_> = self.from.iter().flat_map(|z| g.cards_in(*z)).collect();
        ids.retain(|id| whose.iter().any(|p| g.is_in_zone_of(*id, *p)));
        ids = g.keep(&self.kind, ctx, &ids);
        if let Some(n) = &self.limit {
            ids.truncate(usize::try_from(g.amount(n, ctx, steps)).unwrap_or(0));
        }
        if self.optional && !g.ask_yes(io, ctx.you, Question::May("move them".to_owned()), source)? {
            return Ok(());
        }
        if self.landing.memory.forget_others {
            g.change_memory(ctx, |remembered, _| remembered.clear());
        }
        let (to, position) = (self.landing.to, g.amount(&self.landing.position, ctx, steps));
        ids.retain(|id| to != Zone::Exile || !g.cant_exile(*id));
        if to == Zone::Library && ids.len() > 1 && !self.shuffle {
            ids = if self.random_order {
                g.in_random_order(io, ctx.you, ids)
            } else {
                let p = g.defined_players(&self.orderer, ctx, steps).first().copied().unwrap_or(ctx.you);
                let words = g.order_words(p, &ids, Zone::Library, position);
                g.in_order_of(io, p, ids, source, words)?
            };
        } else if to != Zone::Library && !self.random_order && !self.shuffle {
            ids = match &self.landing.control {
                // whoever gets them all decides
                Some(d) if ids.len() > 1 => {
                    let p = g.defined_players(d, ctx, steps).first().copied().unwrap_or(ctx.you);
                    io[g.who_decides(p)].zone_order(g, p, &ids, to).unwrap_or(ids)
                }
                _ => g.in_zone_order(io, &ids, to),
            };
        }
        let moved = self.landing.land(g, io, ctx, steps, (to, position), &ids, &[])?;
        for (old, zone, new) in &moved {
            if g.card(new.id).zone != *zone {
                self.landing.memory.note(g, ctx, *old, *new);
            }
        }
        self.landing.expect_return(g, ctx, &moved);
        if self.shuffle {
            for p in whose {
                g.shuffle(io, p);
            }
        }
        Ok(())
    }
}

impl Game {
    fn keep(&self, filter: &Filter, ctx: &Ctx, ids: &[CardId]) -> Vec<CardId> {
        ids.iter().copied().filter(|id| self.matches(filter, &self.snap(*id), ctx)).collect()
    }

    /// What cards count as exiled with, if they go to exile now. Forge does not note that for
    /// something that is not there any more.
    pub(super) fn exiling(&self, ctx: &Ctx, to: Zone) -> Option<Obj> {
        self.exiling_with(ctx.source.obj, to)
    }

    /// Java: `SpellAbilityEffect.handleExiledWith`.
    fn exiling_with(&self, o: Obj, to: Zone) -> Option<Obj> {
        let here =
            self.is_current(o) && matches!(self.card(o.id).zone, Zone::Battlefield | Zone::Stack | Zone::Command);
        (to == Zone::Exile && here).then_some(o)
    }

    /// The cards in this player's part of a zone.
    pub(crate) fn cards_of_player(&self, p: PlayerId, zone: Zone) -> Vec<CardId> {
        self.cards_in(zone).into_iter().filter(|id| self.is_in_zone_of(*id, p)).collect()
    }

    /// `n` of these cards that nobody chooses.
    pub(super) fn at_random(&mut self, io: Io<'_, '_>, p: PlayerId, from: &[CardId], n: usize) -> Vec<CardId> {
        let n = n.min(from.len());
        if n == 0 || n == from.len() && n == 1 {
            return from[..n].to_vec();
        }
        if let Some(given) = io[self.who_decides(p)].random_cards(self, p, from, n) {
            return given;
        }
        let mut all = from.to_vec();
        self.rng.shuffle(&mut all);
        all.truncate(n);
        all
    }

    pub(super) fn in_random_order(&mut self, io: Io<'_, '_>, p: PlayerId, ids: Vec<CardId>) -> Vec<CardId> {
        if ids.len() > 1 { self.at_random(io, p, &ids, ids.len()) } else { ids }
    }

    /// One player decides in which order the cards are moved. `words` say where to, see [`Game::order_words`].
    pub(super) fn in_order_of(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        ids: Vec<CardId>,
        source: Option<CardId>,
        words: Option<String>,
    ) -> Result<Vec<CardId>, Stop> {
        if ids.len() < 2 {
            return Ok(ids);
        }
        let choices = ids.iter().copied().map(Choice::Card).collect();
        let picked = self.ask_about(io, p, Question::Arrange, source, choices, ids.len(), ids.len(), words)?;
        Ok(picked.into_iter().map(|i| ids[i]).collect())
    }

    /// You choose one of these players, if there are several.
    pub(super) fn one_player(
        &self,
        io: Io<'_, '_>,
        ctx: &Ctx,
        players: Vec<PlayerId>,
    ) -> Result<Option<PlayerId>, Stop> {
        let choices = players.iter().copied().map(Choice::Player).collect();
        let source = Some(ctx.source.obj.id);
        let picked = self.ask(io, ctx.you, Question::Who, source, choices, 1.min(players.len()), 1)?;
        Ok(picked.first().map(|i| players[*i]))
    }

    /// Brings back what was gone only until something left the battlefield.
    pub(crate) fn return_cards(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        while let Some(to) = self.returning.first().map(|(_, zone, _)| *zone) {
            let (now, later): (Vec<_>, _) =
                std::mem::take(&mut self.returning).into_iter().partition(|(_, zone, _)| *zone == to);
            self.returning = later;
            let mut ids = Vec::new();
            for (o, _, then) in now.into_iter().filter(|(o, ..)| self.is_current(*o)).collect::<Vec<_>>() {
                ids.push(o.id);
                if let Some((effect, ctx)) = then {
                    // Java knows it by its number, so as what it is about to become
                    let next = Obj { stay: o.stay + 1, ..o };
                    self.run_nested(io, &effect, &mut Ctx { recalled: vec![Target::Card(next)], ..ctx }, &[])?;
                }
            }
            self.arrive(io, &ids, to, Arrival::default())?;
        }
        Ok(())
    }
}
