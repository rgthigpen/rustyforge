//! Taking cards from the top of a library: so many of them, or until something turns up.

use std::sync::Arc;

use rf_cards::ApiType;

use super::change_zone::{Hides, Host, attacking};

use super::{Act, Io};
use crate::chars::mana_value;
use crate::decide::{Choice, Question};
use crate::events::{Arrival, Joins};
use crate::lower::{Aim, Lower, Lowered, Reader, counter_kind, zone};
use crate::rules::{Amount, CounterKind, Defined, Filter, Op, Zone};
use crate::state::{CardId, Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;

/// Java: `MagicColor.COLORPAIR`, white being the first bit and green the last.
const PAIRS: [u8; 10] = [3, 6, 12, 24, 17, 5, 10, 20, 9, 18];

#[derive(Debug)]
enum Take {
    All,
    AnyNumber,
    Some(Amount),
    /// One for each pair of colors that is exactly those colors.
    Pairs,
}

/// Java: `DigEffect`.
#[derive(Debug)]
struct Dig {
    who: Defined,
    /// Whose deck: the library, or the planar deck.
    from: Zone,
    look: Amount,
    take: Take,
    filter: Option<Filter>,
    total_mana_value: Option<Amount>,
    to: (Zone, i32),
    rest_to: (Zone, i32),
    optional: bool,
    /// Asks whether to do it at all before anything is chosen.
    ask_first: bool,
    chooser: Option<Defined>,
    /// The chooser is the chosen player from then on.
    choose_chooser: bool,
    /// What enters does so face down, and looks like this.
    face_down: Option<crate::faces::Looks>,
    /// What enters is different because of this.
    effect: Option<Arc<crate::rules::CardRules>>,
    /// What enters is yours, whoever owns it.
    control: bool,
    random: bool,
    from_bottom: bool,
    reveal_optional: bool,
    tapped: bool,
    /// They attack one of these, or anyone who can be attacked.
    attacking: Option<Option<Defined>>,
    counters: Option<(CounterKind, Amount)>,
    exile_counters: Option<CounterKind>,
    rest_random: bool,
    rest_optional: bool,
    keep_order: bool,
    remember_moved: bool,
    remember_rest: bool,
    remember_revealed: bool,
    imprint_revealed: bool,
    imprint_moved: bool,
    forget_others: bool,
    hides: Hides,
    /// Everyone sees all of them.
    reveals: bool,
    /// Everyone sees those that were chosen.
    reveals_taken: bool,
    /// This player sees them as well.
    shown_to: Option<Defined>,
    /// No two of them with the same power.
    powers: bool,
    /// Who counts as having exiled them.
    exiler: Option<Defined>,
}

/// One card of each kind. Java: `DigMultipleEffect`.
#[derive(Debug)]
struct DigMultiple {
    who: Defined,
    look: Amount,
    kinds: Vec<Filter>,
    to: (Zone, i32),
    rest_to: (Zone, i32),
    optional: bool,
    tapped: bool,
    rest_random: bool,
    remember: bool,
    /// So many of those that were found go there instead.
    again: Option<(Amount, Zone)>,
    /// Nothing is moved now.
    later: bool,
    /// Everyone sees all of them, not only those that are taken.
    reveals: bool,
    imprint_rest: bool,
}

/// Java: `DigUntilEffect`.
#[derive(Debug)]
struct DigUntil {
    who: Defined,
    /// Whose deck: the library, or the planar deck.
    from: Zone,
    until: Filter,
    amount: Amount,
    /// Stops after so many cards, or so much mana value, instead.
    most: Option<Amount>,
    total_mana_value: Option<Amount>,
    found_to: Option<(Zone, i32)>,
    /// Where a found card goes if the player does not want it there.
    otherwise: Option<Zone>,
    rest_to: Option<(Zone, i32)>,
    none_found_to: Option<(Zone, i32)>,
    optional: bool,
    optional_found: bool,
    /// Found cards stay where they are.
    leave_found: bool,
    control: bool,
    tapped: bool,
    /// They attack one of these, or anyone who can be attacked.
    attacking: Option<Option<Defined>>,
    /// What is found is attached to one of these as it enters.
    hosts: Option<Host>,
    shuffle: bool,
    shuffle_if_none: bool,
    rest_random: bool,
    remember_found: bool,
    imprint_found: bool,
    remember_rest: bool,
    imprint_rest: bool,
    forget_others: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    Ok(Some(match api {
        ApiType::Dig => dig(l, r, aim)?,
        ApiType::DigUntil => dig_until(l, r, aim)?,
        ApiType::DigMultiple => {
            if r.get("SourceZone").is_some_and(|z| z != "Library") {
                return Err("param DigMultiple SourceZone".to_owned());
            }
            let kinds = r.need("ChangeValid")?.split(',').map(|f| l.filter(f));
            Op::Act(Arc::new(DigMultiple {
                who: aim.defined_first("You")?,
                look: l.amount(r.need("DigNum")?)?,
                kinds: kinds.collect::<Lowered<_>>()?,
                to: (r.get("DestinationZone").map_or(Ok(Zone::Hand), zone)?, position(r, "LibraryPosition", -1)?),
                rest_to: (
                    r.get("DestinationZone2").map_or(Ok(Zone::Library), zone)?,
                    position(r, "LibraryPosition2", -1)?,
                ),
                optional: r.flag("Optional")?,
                tapped: r.flag("Tapped")?,
                rest_random: r.flag("RestRandomOrder")?,
                remember: r.flag("RememberChanged")?,
                again: match (r.get("ChooseAmount"), r.get("ChosenZone")) {
                    (None, None) => None,
                    (n, to) => Some((l.amount(n.unwrap_or("1"))?, to.map_or(Ok(Zone::Battlefield), zone)?)),
                },
                later: r.flag("ChangeLater")?,
                reveals: r.get("Reveal").is_some(),
                imprint_rest: r.flag("ImprintRest")?,
            }))
        }
        _ => return Ok(None),
    }))
}

/// Which deck a dig looks at: the library, or the planar deck of Planechase.
fn deck_zone(r: &Reader<'_>, key: &str) -> Lowered<Zone> {
    match r.get(key) {
        None | Some("Library") => Ok(Zone::Library),
        Some("PlanarDeck") => Ok(Zone::PlanarDeck),
        Some(other) => Err(r.bad(key, other)),
    }
}

fn position(r: &Reader<'_>, key: &str, default: i32) -> Lowered<i32> {
    r.get(key).map_or(Ok(default), |p| p.parse().map_err(|_| r.bad(key, p)))
}

fn dig(l: Lower<'_>, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Op> {
    let place = |key: &str, default, position_key: &str| {
        Ok::<_, String>((r.get(key).map_or(Ok(default), zone)?, position(r, position_key, -1)?))
    };
    // these only show cards to someone, or are there without Forge reading them
    for key in ["NoLooking", "ForceRevealToController", "Mandatory", "ChangeType"] {
        r.get(key);
    }
    let remembered = r.get("RememberMovedToZone").unwrap_or_default();
    let reader = Dig {
        who: aim.defined_first("You")?,
        from: deck_zone(r, "SourceZone")?,
        look: l.amount(r.need("DigNum")?)?,
        powers: r.flag("WithDifferentPowers")?,
        take: match r.get("ChangeNum") {
            _ if r.flag("ForEachColorPair")? => Take::Pairs,
            None => Take::Some(Amount::Fixed(1)),
            Some(n) if n.eq_ignore_ascii_case("All") => Take::All,
            Some(n) if n.eq_ignore_ascii_case("Any") => Take::AnyNumber,
            Some(n) => Take::Some(l.amount(n)?),
        },
        filter: r.get("ChangeValid").map(|f| l.filter(f)).transpose()?,
        total_mana_value: r.get("WithTotalCMC").map(|n| l.amount(n)).transpose()?,
        to: place("DestinationZone", Zone::Hand, "LibraryPosition")?,
        rest_to: place("DestinationZone2", Zone::Library, "LibraryPosition2")?,
        optional: r.flag("Optional")?,
        ask_first: r.flag("PromptToSkipOptionalAbility")?,
        chooser: r.get("Choser").map(|d| l.defined(d)).transpose()?,
        choose_chooser: r.flag("SetChosenPlayer")?,
        face_down: if r.flag("FaceDown")? { Some(l.looks(r)?) } else { None },
        effect: r.get("StaticEffect").map(|name| super::effect::for_what_enters(l, name)).transpose()?,
        control: r.flag("GainControl")?,
        random: r.flag("RandomChange")?,
        from_bottom: r.flag("FromBottom")?,
        reveal_optional: r.flag("RevealOptional")?,
        tapped: r.flag("Tapped")?,
        attacking: attacking(l, r)?,
        counters: match r.get("WithCounters") {
            None => None,
            Some(kind) => Some((counter_kind(kind)?, l.amount(r.get("WithCountersAmount").unwrap_or("1"))?)),
        },
        exile_counters: r.get("ExileWithCounters").map(counter_kind).transpose()?,
        rest_random: r.flag("RestRandomOrder")?,
        rest_optional: r.flag("DestZone2Optional")?,
        keep_order: r.flag("SkipReorder")?,
        remember_moved: r.flag("RememberChanged")? || remembered.contains('1'),
        remember_rest: remembered.contains('2'),
        remember_revealed: r.flag("RememberRevealed")?,
        imprint_revealed: r.flag("ImprintRevealed")?,
        imprint_moved: r.flag("Imprint")?,
        hides: Hides::read(r)?,
        reveals: r.get("Reveal").is_some_and(|v| v.eq_ignore_ascii_case("True")),
        reveals_taken: r.get("NoReveal").is_none()
            && r.peek("ChangeValid").is_some()
            && r.peek("ExileFaceDown").is_none(),
        shown_to: r.get("ForceReveal").map(|d| l.defined_with(d, aim.targets)).transpose()?,
        exiler: r.get("DefinedExiler").map(|d| l.defined_with(d, aim.targets)).transpose()?,
        forget_others: r.flag("ForgetOtherRemembered")?,
    };
    if reader.counters.is_some() && reader.to.0 != Zone::Battlefield {
        return Err("param Dig WithCounters".to_owned());
    }
    Ok(Op::Act(Arc::new(reader)))
}

fn dig_until(l: Lower<'_>, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Op> {
    let amount = |key: &str| r.get(key).map(|n| l.amount(n)).transpose();
    let place = |key: &str, position_key: &str| {
        let at = position(r, position_key, 0)?;
        r.get(key).map(|z| Ok::<_, String>((zone(z)?, at))).transpose()
    };
    let found_to = place("FoundDestination", "FoundLibraryPosition")?;
    let rest_to = place("RevealedDestination", "RevealedLibraryPosition")?;
    let stay = r.flag("NoMoveRevealed")?;
    if rest_to.is_none() && !stay {
        return Err("param DigUntil without RevealedDestination".to_owned());
    }
    Ok(Op::Act(Arc::new(DigUntil {
        who: aim.targets_first("You")?,
        from: deck_zone(r, "DigZone")?,
        until: l.filter(r.get("Valid").unwrap_or("Card"))?,
        amount: amount("Amount")?.unwrap_or(Amount::Fixed(1)),
        most: amount("MaxRevealed")?,
        total_mana_value: amount("MinTotalCMC")?,
        found_to,
        otherwise: r.get("OptionalNoDestination").map(zone).transpose()?,
        rest_to: if stay { None } else { rest_to },
        none_found_to: place("NoneFoundDestination", "NoneFoundLibraryPosition")?,
        optional: r.flag("Optional")?,
        optional_found: r.flag("OptionalFoundMove")?,
        leave_found: r.flag("NoMoveFound")?,
        control: r.flag("GainControl")?,
        tapped: r.flag("Tapped")?,
        attacking: attacking(l, r)?,
        hosts: Host::lower(l, r)?,
        shuffle: r.flag("Shuffle")?,
        shuffle_if_none: match r.get("ShuffleCondition") {
            None => false,
            Some("NoneFound") => true,
            Some(c) => return Err(r.bad("ShuffleCondition", c)),
        },
        rest_random: r.flag("RevealRandomOrder")?,
        remember_found: r.flag("RememberFound")?,
        imprint_found: r.flag("ImprintFound")?,
        remember_rest: r.flag("RememberRevealed")?,
        imprint_rest: r.flag("ImprintRevealed")?,
        forget_others: r.flag("ForgetOtherRemembered")?,
    })))
}

fn cards(g: &Game, ids: &[CardId]) -> Vec<Target> {
    ids.iter().map(|id| Target::Card(g.obj(*id))).collect()
}

impl Act for Dig {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let look = usize::try_from(g.amount(&self.look, ctx, steps)).unwrap_or(0);
        let take = match &self.take {
            Take::Some(n) => usize::try_from(g.amount(n, ctx, steps)).unwrap_or(0),
            _ => usize::MAX,
        };
        // Forge keeps using the last chooser for the players after that
        let mut chooser = ctx.you;
        for p in g.defined_players(&self.who, ctx, steps) {
            let mut top = g.deck_of(p, self.from);
            if self.from_bottom {
                top.reverse();
            }
            top.truncate(look);
            if top.is_empty() {
                continue;
            }
            g.look_at(ctx.you, &top);
            let revealed =
                !self.reveal_optional || g.ask_yes(io, p, Question::May("reveal the cards".to_owned()), source)?;
            if self.reveals || revealed && self.reveal_optional {
                g.show_everyone(p, &top);
            }
            if let Some(q) = self.shown_to.as_ref().and_then(|d| g.defined_players(d, ctx, steps).first().copied()) {
                g.look_at(q, &top);
            }
            if revealed && self.remember_revealed {
                g.remember(ctx, cards(g, &top));
            }
            if revealed && self.imprint_revealed {
                let top: Vec<_> = top.iter().map(|id| g.obj(*id)).collect();
                g.imprint(ctx, top);
            }
            if let Some(d) = &self.chooser {
                chooser = g.one_player(io, ctx, g.defined_players(d, ctx, steps))?.unwrap_or(chooser);
                if self.choose_chooser {
                    g.chosen_mut(ctx).player = Some(chooser);
                }
                g.look_at(chooser, &top);
            }
            let mut left = self.total_mana_value.as_ref().map(|n| g.amount(n, ctx, steps));
            let mut open = top.clone();
            open.retain(|id| {
                left.is_none_or(|n| mana_value(&g.snap(*id)) <= n)
                    && self.filter.as_ref().is_none_or(|f| g.matches(f, &g.snap(*id), ctx))
            });
            if self.optional && self.ask_first && !open.is_empty() {
                let text = "proceed with the optional ability".to_owned();
                if !g.ask_yes(io, p, Question::May(text), source)? {
                    return Ok(());
                }
            }
            let question = || Question::Find(format!("looked-at cards to put into {:?}", self.to.0));
            let choices = |ids: &[CardId]| ids.iter().copied().map(Choice::Card).collect::<Vec<_>>();
            let any = matches!(self.take, Take::AnyNumber);
            // Java shows nobody what nobody chose, and what is chosen for its power
            let shows = match self.take {
                Take::All => false,
                Take::Pairs => true,
                _ if self.powers || self.random => false,
                _ => self.reveals_taken || left.is_some(),
            };
            let mut taken = if matches!(self.take, Take::All) {
                open
            } else if matches!(self.take, Take::Pairs) {
                let mut taken = Vec::new();
                for pair in PAIRS {
                    let mut such = open.clone();
                    such.retain(|id| g.card(*id).rules.colors.0 == pair);
                    if !such.is_empty() {
                        taken.extend(g.ask_cards(io, chooser, question(), source, choices(&such), 1, 1)?);
                    }
                }
                taken
            } else if self.powers {
                let mut taken: Vec<CardId> = Vec::new();
                while !open.is_empty() && taken.len() < take {
                    let picked = g.ask_cards(io, p, question(), source, choices(&open), 0, 1)?;
                    let Some(&id) = picked.first() else { break };
                    taken.push(id);
                    open.retain(|o| g.snap(*o).now.power != g.snap(id).now.power);
                }
                taken
            } else if self.random {
                g.at_random(io, p, &open, take)
            } else if let Some(left) = &mut left {
                let mut taken = Vec::new();
                while !open.is_empty() && taken.len() < take {
                    let min = usize::from(!any && !self.optional);
                    let picked = g.ask_cards(io, chooser, question(), source, choices(&open), min, 1)?;
                    let Some(&id) = picked.first() else { break };
                    taken.push(id);
                    *left -= mana_value(&g.snap(id));
                    open.retain(|o| *o != id && mana_value(&g.snap(*o)) <= *left);
                }
                taken
            } else {
                let max = take.min(open.len());
                let min = if any || self.optional { 0 } else { max };
                g.ask_cards(io, chooser, question(), source, choices(&open), min, max)?
            };
            if shows && !self.reveals {
                g.show_everyone(chooser, &taken);
            }
            if self.forget_others {
                g.change_memory(ctx, |remembered, _| remembered.clear());
            }
            taken.reverse();
            if self.to.0 == Zone::Library {
                taken = g.in_owners_order(io, &taken, source, Some(self.to.1))?;
            }
            let counters = self.counters.as_ref().map(|(kind, n)| (kind.clone(), g.amount(n, ctx, steps)));
            let with = g.exiling(ctx, Zone::Exile);
            let exiled_by = match &self.exiler {
                Some(d) => g.defined_players(d, ctx, steps).first().copied(),
                None => Some(ctx.you),
            };
            let exiled = |zone: Zone| {
                let counters = self.exile_counters.iter().filter(|_| zone == Zone::Exile).map(|k| (k.clone(), 1));
                (counters.collect::<Vec<_>>(), with.filter(|_| zone == Zone::Exile))
            };
            let (exile_counters, exiled_with) = exiled(self.to.0);
            let mut attacks = Vec::new();
            if let Some(whom) = self.attacking.as_ref().filter(|_| self.to.0 == Zone::Battlefield) {
                let whom = whom.as_ref().map(|d| g.defined(d, ctx, steps));
                attacks.extend(taken.iter().map(|id| (*id, Joins::chosen(ctx, whom.clone()))));
            }
            let effect = self.effect.as_ref().filter(|_| self.to.0 == Zone::Battlefield && !taken.is_empty());
            let effect = effect.map(|rules| {
                let source = g.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
                g.add_effect(Arc::clone(rules), ctx.you, &source, Vec::new())
            });
            if let Some(looks) = &self.face_down {
                taken.iter().for_each(|id| g.set_looks(*id, looks));
            }
            let how = Arrival {
                attacks,
                effect,
                face: self.face_down.as_ref().map(|_| crate::rules::Face::FaceDown),
                controller: self.control.then_some(ctx.you),
                tapped: self.tapped,
                position: self.to.1,
                counters: counters.into_iter().chain(exile_counters).collect(),
                exiled_with,
                exiled_by,
                ..Arrival::default()
            };
            for o in g.arrive(io, &taken, self.to.0, how)? {
                self.hides.hide(g, o, ctx.you);
                if self.imprint_moved {
                    g.imprint(ctx, [o]);
                }
                if self.remember_moved {
                    g.remember(ctx, [Target::Card(o)]);
                }
            }

            let mut rest: Vec<_> = top.into_iter().filter(|id| !taken.contains(id)).collect();
            if rest.is_empty()
                || self.rest_optional && !g.ask_yes(io, p, Question::May("put the rest there".to_owned()), source)?
            {
                continue;
            }
            match self.rest_to.0 {
                Zone::Library | Zone::Graveyard if self.rest_random => rest = g.in_random_order(io, p, rest),
                Zone::Library | Zone::Graveyard if self.keep_order => {}
                Zone::Library => {
                    let words = g.order_words(chooser, &rest, Zone::Library, self.rest_to.1);
                    rest = g.in_order_of(io, chooser, rest, source, words)?;
                }
                Zone::Graveyard => rest = g.in_graveyard_order(io, &rest),
                _ => {}
            }
            let (counters, exiled_with) = exiled(self.rest_to.0);
            let how = Arrival { position: self.rest_to.1, counters, exiled_with, ..Arrival::default() };
            let moved = g.arrive(io, &rest, self.rest_to.0, how)?;
            // Forge only remembers them in these zones
            if self.remember_rest && matches!(self.rest_to.0, Zone::Library | Zone::Graveyard | Zone::Exile) {
                g.remember(ctx, moved.into_iter().map(Target::Card));
            }
        }
        Ok(())
    }
}

impl Act for DigMultiple {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let look = usize::try_from(g.amount(&self.look, ctx, steps)).unwrap_or(0);
        for p in g.defined_players(&self.who, ctx, steps) {
            let top: Vec<_> = g.player(p).library.iter().take(look).copied().collect();
            if self.reveals {
                g.show_everyone(p, &top);
            } else {
                g.look_at(p, &top);
            }
            let mut taken: Vec<CardId> = Vec::new();
            let fits = |g: &Game, f: &Filter| {
                top.iter().copied().filter(|id| g.matches(f, &g.snap(*id), ctx)).collect::<Vec<_>>()
            };
            let last = self.kinds.iter().rposition(|f| !fits(g, f).is_empty());
            for (i, kind) in self.kinds.iter().enumerate() {
                let mut open = fits(g, kind);
                open.retain(|id| !taken.contains(id));
                // something has to be taken if it can be
                let needed = usize::from(!self.optional && taken.is_empty() && last == Some(i));
                let choices: Vec<_> = open.iter().copied().map(Choice::Card).collect();
                let max = choices.len().min(1);
                let question = Question::Find(format!("cards to put into {:?}", self.to.0));
                taken.extend(g.ask_cards(io, p, question, source, choices, needed, max)?);
            }
            if !self.reveals {
                g.show_everyone(p, &taken);
            }
            let mut first = Vec::new();
            if let Some((n, to)) = &self.again
                && !taken.is_empty()
            {
                let n = usize::try_from(g.amount(n, ctx, steps)).unwrap_or(0).min(taken.len());
                let choices = taken.iter().copied().map(Choice::Card).collect();
                let question = Question::Find(format!("cards to put into {to:?}"));
                first = g.ask_cards(io, p, question, source, choices, n, n)?;
                taken.retain(|id| !first.contains(id));
                g.arrive(io, &first, *to, Arrival::default())?;
            }
            if self.later {
                let rest: Vec<_> =
                    top.iter().copied().filter(|id| !taken.contains(id) && !first.contains(id)).collect();
                if self.remember {
                    g.remember(ctx, cards(g, &taken));
                }
                if self.imprint_rest {
                    let rest: Vec<_> = rest.iter().map(|id| g.obj(*id)).collect();
                    g.imprint(ctx, rest);
                }
                continue;
            }
            let exiling = g.exiling(ctx, Zone::Exile);
            let exiled = |zone| exiling.filter(|_| zone == Zone::Exile);
            let how = Arrival {
                tapped: self.tapped && self.to.0 == Zone::Battlefield,
                position: self.to.1,
                exiled_with: exiled(self.to.0),
                exiled_by: Some(ctx.you),
                ..Arrival::default()
            };
            let mut rest: Vec<_> =
                top.iter().copied().filter(|id| !taken.contains(id) && !first.contains(id)).collect();
            if self.rest_random {
                rest = g.in_random_order(io, p, rest);
            }
            if self.rest_to.1 != -1 {
                rest.reverse();
            }
            let rest_how = Arrival {
                position: self.rest_to.1,
                exiled_with: exiled(self.rest_to.0),
                exiled_by: Some(ctx.you),
                ..Arrival::default()
            };
            let moved = g.arrive(io, &taken, self.to.0, how)?;
            if self.remember {
                g.remember(ctx, moved.into_iter().map(Target::Card));
            }
            g.arrive(io, &rest, self.rest_to.0, rest_how)?;
        }
        Ok(())
    }
}

impl Act for DigUntil {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let count = |g: &Game, n: &Amount| usize::try_from(g.amount(n, ctx, steps)).unwrap_or(0);
        let wanted = count(g, &self.amount);
        if wanted == 0 {
            return Ok(());
        }
        let most = self.most.as_ref().map_or(usize::MAX, |n| count(g, n));
        let total = self.total_mana_value.as_ref().map(|n| g.amount(n, ctx, steps));
        for p in g.defined_players(&self.who, ctx, steps) {
            self.dig(g, io, (ctx, steps), p, (wanted, most, total))?;
        }
        Ok(())
    }
}

impl DigUntil {
    fn dig(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        (ctx, steps): (&mut Ctx, &[Step]),
        p: PlayerId,
        (wanted, most, total): (usize, usize, Option<i32>),
    ) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        if self.optional && !g.ask_yes(io, p, Question::May("dig through the library".to_owned()), source)? {
            return Ok(());
        }
        let (mut found, mut revealed, mut left) = (Vec::new(), Vec::new(), total);
        // Norn's Seedcore planeswalks "to it", the plane that it reveals now. Its script never forgets what an earlier
        // chaos found, so Java planeswalks to each of them again (they are new cards there, turned face up once more)
        if self.remember_found && self.from == Zone::PlanarDeck && !g.memory(ctx).is_empty() {
            g.java_mistake("a plane that was found before is walked to again");
            g.change_memory(ctx, |remembered, _| remembered.clear());
        }
        for id in g.deck_of(p, self.from).into_iter().take(most) {
            revealed.push(id);
            if let Some(left) = &mut left {
                *left -= mana_value(&g.snap(id));
                if *left <= 0 {
                    break;
                }
            } else if g.matches(&self.until, &g.snap(id), ctx) {
                found.push(id);
                if self.forget_others {
                    g.change_memory(ctx, |remembered, _| remembered.clear());
                }
                let o = g.obj(id);
                if self.remember_found {
                    g.remember(ctx, [Target::Card(o)]);
                }
                if self.imprint_found {
                    g.imprint(ctx, [o]);
                }
                if found.len() == wanted {
                    break;
                }
            }
        }
        g.reveal_cards(&revealed);
        // Interplanar Tunnel puts "the rest of the revealed cards" on the bottom, and its script remembers them as the
        // revealed cards. Java leaves out the planes that were found (`DigUntilEffect`: `revealed.removeAll(found)`), so the
        // four that are not chosen stay on top of the deck
        if self.imprint_found && self.remember_rest && self.from == Zone::PlanarDeck && !found.is_empty() {
            g.java_mistake("the planes that are revealed and not chosen are not put on the bottom");
            g.remember(ctx, cards(g, &found));
        }
        let shuffle = self.shuffle && (!self.shuffle_if_none || found.is_empty());
        let same_place = self.rest_to.map(|(z, _)| z) == self.found_to.map(|(z, _)| z);
        // Forge moves everything one by one if it all ends up in the same zone
        let together = self.found_to.is_some() && same_place && self.from == Zone::Library;
        if let Some((mut to, position)) = self.found_to {
            let mut moving = Vec::new();
            for id in if together { revealed.clone() } else { found.clone() } {
                let text = || Question::May(format!("put {} into {to:?}", g.name(id)));
                if self.optional_found && !g.ask_yes(io, p, text(), source)? {
                    match self.otherwise {
                        Some(zone) => to = zone,
                        None => {
                            found.retain(|f| *f != id);
                            continue;
                        }
                    }
                }
                moving.push((id, to));
            }
            for (id, to) in moving {
                if self.leave_found && to != Zone::Battlefield {
                    continue;
                }
                let mut attacks = Vec::new();
                if let Some(whom) = self.attacking.as_ref().filter(|_| to == Zone::Battlefield) {
                    let whom = whom.as_ref().map(|d| g.defined(d, ctx, steps));
                    attacks.push((id, Joins::chosen(ctx, whom)));
                }
                let mut attach_to = None;
                if let Some(hosts) = self.hosts.as_ref().filter(|_| to == Zone::Battlefield) {
                    let you = if self.control { ctx.you } else { g.card(id).owner };
                    let mut hosts = hosts.find(g, ctx, steps);
                    hosts.retain(|h| g.can_attach_for(you, id, None, *h, false));
                    if hosts.is_empty() && g.card(id).rules.enchant.is_some() {
                        continue;
                    }
                    let choices = hosts.iter().copied().map(Choice::Card).collect();
                    let n = hosts.len().min(1);
                    attach_to = g.ask_cards(io, p, Question::AttachTo, Some(id), choices, n, n)?.first().copied();
                }
                let how = Arrival {
                    attacks,
                    attach_to,
                    controller: self.control.then_some(ctx.you),
                    tapped: self.tapped && to == Zone::Battlefield,
                    position,
                    exiled_with: g.exiling(ctx, to),
                    exiled_by: Some(ctx.you),
                    ..Arrival::default()
                };
                g.arrive(io, &[id], to, how)?;
            }
            revealed.retain(|id| !found.contains(id));
        }
        if self.remember_rest {
            g.remember(ctx, cards(g, &revealed));
        }
        if self.imprint_rest {
            let rest: Vec<_> = revealed.iter().map(|id| g.obj(*id)).collect();
            g.imprint(ctx, rest);
        }
        if let Some(usual) = self.rest_to.filter(|_| !together) {
            let none = self.none_found_to.filter(|_| found.len() < wanted);
            let (to, position) = none.unwrap_or(usual);
            if self.rest_random {
                revealed = g.in_random_order(io, p, revealed);
            }
            match to {
                Zone::Library if !shuffle && !self.rest_random => {
                    let words = g.order_words(p, &revealed, Zone::Library, position);
                    revealed = g.in_order_of(io, p, revealed, source, words)?;
                }
                Zone::Graveyard => revealed = g.in_graveyard_order(io, &revealed),
                _ => {}
            }
            let exiled_with = g.exiling(ctx, to);
            g.arrive(
                io,
                &revealed,
                to,
                Arrival { position, exiled_with, exiled_by: Some(ctx.you), ..Arrival::default() },
            )?;
        }
        if shuffle {
            g.shuffle(io, p);
        }
        Ok(())
    }
}
