//! Playing lands, casting spells, activating abilities and choosing targets.

use std::sync::Arc;

use rf_cards::mana::{ManaCost, ManaSymbol};
use rf_cards::script::Layout;
use rf_cards::{CoreType, Supertype, TriggerType};

use crate::annals::Used;
use crate::chars::{mana_value, same_creature_type, shares};
use crate::cost::{Bill, Of};
use crate::decide::{Agent, Choice, Paying, Question};
use crate::effects::play::{Price, Terms};
use crate::events::{Arrival, By};
use crate::filters::Fact;
use crate::layers::Casting;
use crate::log::{Kind, Say};
use crate::looks::Look;
use crate::mana::ManaUse;
use crate::quirks::Quirk;
use crate::rules::{
    Activated, Affected, Alt, AltCast, Amount, Base, CardRules, Cost, Defined, Duration, Effect, Extra, Extras, Face,
    Filter, Fresh, Kw, ManaSpec, Op, Pay, Pays, PaysWith, Permit, Phase, Prop, Shared, Static, Tag, TargetLimit,
    TargetSpec, Way, What, Whose, Zone,
};
use crate::state::{
    AbilityKind, AbilityRef, CardId, Cast, Cause, Ctx, Game, Mana, OnStack, Paid, PlayerId, Root, Snap, StackItem,
    Step, Target,
};
use crate::statics::{FlashIf, Rule};
use crate::triggers::{Delayed, Starts};
use crate::turn::Stop;
use crate::watched::{Key, Spell, Thing};

type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

/// Chosen targets and, for a divided effect, the share of each.
type Aimed = (Vec<Target>, Vec<i32>);

/// As many as random players in recordings name at most.
const MOST_ANNOUNCED: i32 = 12;
/// Nobody needs a larger X, and some could go on forever.
const MOST_X: i32 = 100;

impl Game {
    pub(crate) fn sorcery_time(&self, p: PlayerId) -> bool {
        self.active == p && matches!(self.phase, Phase::Main1 | Phase::Main2) && self.stack.is_empty()
    }

    /// What `p` could do now with as much mana as anyone needs. Only to compare the rules apart from paying.
    pub fn allowed(&self, p: PlayerId) -> Vec<Choice> {
        let mut rich = self.clone();
        let source = self.snap(CardId(0));
        let spec = Arc::new(ManaSpec { from_anything: true, ..ManaSpec::default() });
        let mana = |kind| Mana { kind, snow: true, source: Arc::clone(&source), spec: Some(Arc::clone(&spec)), by: p };
        rich.player_mut(p).pool.extend((0..6).flat_map(|kind| std::iter::repeat_n(mana(kind), 20)));
        rich.actions(p, false)
    }

    /// Everything `p` can do with priority, passing first. Mana abilities only if `offer_mana`.
    pub(crate) fn actions(&self, p: PlayerId, offer_mana: bool) -> Vec<Choice> {
        self.at_rest(|g| g.actions_now(p, offer_mana))
    }

    fn actions_now(&self, p: PlayerId, offer_mana: bool) -> Vec<Choice> {
        let mut out = vec![Choice::Pass];
        let player = self.player(p);
        let split_second = self.split_second();
        // something can allow to play the cards of others
        let others = self.players.iter().filter(|o| !std::ptr::eq(*o, player));
        let others = others.flat_map(|o| o.hand.iter().chain(&o.graveyard).chain(&o.exile).chain(o.library.first()));
        let own = player.hand.iter().chain(&player.graveyard).chain(&player.exile).chain(player.library.first());
        let own = own.chain(&player.sideboard);
        let commanders = player.command.iter().filter(|id| self.card(**id).commander);
        // what only a permission lets somebody else play
        let permits = |id| self.card(id).rules.statics.iter().any(|s| matches!(&**s, Static::MayPlay(_)));
        let permitted = self.static_sources().any(permits);
        let theirs = self.players.iter().filter(|o| permitted && !std::ptr::eq(*o, player));
        let theirs = theirs.flat_map(|o| o.library.first().into_iter().chain(&o.graveyard).chain(&o.hand));
        for id in own.chain(others).chain(commanders).chain(theirs).copied() {
            for way in self.ways(p, id) {
                let usual = way == Way::default();
                // the only other way to play a land
                let listed = way.alt.and_then(|i| self.card(id).rules.ways.get(i));
                let mayhem = || listed.is_some_and(|w| w.alt == Alt::Mayhem);
                if (way.alt.is_none() || mayhem()) && self.as_face(id, way.face).rules.is(CoreType::Land) {
                    if self.sorcery_time(p) && self.has_land_play(p) && !self.cant_play_land(p, id) {
                        out.push(if usual { Choice::PlayLand(id) } else { Choice::PlayLandAs(id, way) });
                    }
                } else if !split_second && self.can_cast(p, id, way) {
                    out.push(if usual { Choice::Cast(id) } else { Choice::CastAs(id, way) });
                }
            }
        }
        let own = |zone: Zone| -> &[CardId] {
            match zone {
                Zone::Battlefield => &self.battlefield,
                Zone::Hand => &player.hand,
                Zone::Command => &player.command,
                Zone::Exile => &player.exile,
                _ => &player.graveyard,
            }
        };
        out.extend(self.specials(p).into_iter().map(|(id, kind)| Choice::Special(id, kind)));
        // effects that somebody else can end
        let others = self.players.iter().filter(|o| !std::ptr::eq(*o, player));
        let others: Vec<_> = others.flat_map(|o| &o.command).copied().collect();
        let spells: Vec<_> = self.stack.iter().filter_map(|s| s.spell).collect();
        for zone in [Zone::Battlefield, Zone::Hand, Zone::Graveyard, Zone::Exile, Zone::Command, Zone::Stack] {
            let others = if zone == Zone::Command { &others[..] } else { &[] };
            let own = if zone == Zone::Stack { &spells[..] } else { own(zone) };
            for &id in own.iter().chain(others) {
                // some abilities are for anyone to use
                let own = self.card(id).controller == p;
                // a land of somebody else that can be tapped for mana
                let borrowed = zone == Zone::Battlefield && self.tappable_with_piracy(p, id);
                let usable = |a: &&Arc<Activated>| {
                    own || a.activator.is_some() || borrowed && a.is_mana && a.cost.has(&crate::rules::Pay::Tap)
                };
                for (i, a) in self.card(id).rules.activated.iter().enumerate().filter(|(_, a)| usable(a)) {
                    let mana = a.is_mana;
                    // these are normally used while paying. Split second leaves out neither those nor what does not use
                    // the stack either: Java's `AbilityStatic.canPlay` does not ask (Discord, Lord of Disharmony with
                    // Sudden Death on the stack, seed 99300, game 11)
                    if (a.zone == zone || a.also == Some(zone))
                        && (!mana || offer_mana)
                        && (mana || a.immediate || !split_second)
                        && self.can_activate(p, id, i, a)
                    {
                        out.push(if mana { Choice::MakeMana(id, i) } else { Choice::Activate(id, i) });
                    }
                }
            }
        }
        out
    }

    /// Whether a spell on the stack keeps everybody from casting spells and using abilities.
    pub(crate) fn split_second(&self) -> bool {
        self.stack.iter().any(|s| s.spell.is_some_and(|id| self.card(id).rules.kws.has(Kw::SplitSecond)))
    }

    /// Every way to play a card that its zone allows `p`, whether or not it could be paid for now.
    /// Java: `Card.getAllPossibleAbilities`.
    fn ways(&self, p: PlayerId, id: CardId) -> Vec<Way> {
        let c = self.card(id);
        let mut faces = vec![Face::Original];
        match c.whole.layout {
            Layout::Split => faces.extend([Face::LeftSplit, Face::RightSplit]),
            Layout::Modal => faces.push(Face::Backside),
            Layout::Adventure | Layout::Omen | Layout::Vengeance => faces.push(Face::Secondary),
            _ => {}
        }
        let mut out = Vec::new();
        if let Some(permanent) = c.prepared_by {
            if c.zone == Zone::Exile && self.card(permanent).controller == p {
                let permit = Some(Permit::Prepared);
                if c.whole.face(Face::PreparedSpell).is_some() {
                    out.push(Way { face: Face::PreparedSpell, alt: None, permit });
                } else {
                    // see `Game::prepare`: Java only makes the usual spell for the front (`CardState`)
                    let rules = self.as_face(id, Face::Original).rules.clone();
                    let spells = rules.ways.iter().enumerate().filter(|(_, alt)| alt.is_spell());
                    out.extend(spells.map(|(i, _)| Way { face: Face::Original, alt: Some(i), permit }));
                }
            }
            return out;
        }
        let warped = c.zone == Zone::Exile && c.warped && c.owner == p && c.entered_turn < self.turn;
        let waits = c.commander && c.zone == Zone::Command && c.owner == p && !self.locked_in_command_zone(id);
        let allowed = waits || warped || c.zone == Zone::Exile && c.adventurer == Some(p);
        for face in faces {
            if c.whole.face(face).is_none() {
                continue;
            }
            // something can have taken its abilities away
            let now = self.as_face(id, face);
            let rules = &now.rules;
            let halves = face == Face::Original && c.whole.layout == Layout::Split;
            let way = Way { face, alt: None, permit: None };
            let home = if rules.aftermath { Zone::Graveyard } else { Zone::Hand };
            // every way to cast a spell is open to a commander. Java: `Player.createCommanderEffect`
            let yours = c.owner == p || home == Zone::Graveyard && self.trance(p);
            if (c.zone == home && yours || waits) && !halves {
                out.push(way);
            }
            let usual = (!halves && (!rules.aftermath || c.zone == Zone::Graveyard)).then_some(None);
            // only the card itself can let it be warped
            let castable = |alt: &AltCast| alt.is_spell() || alt.alt == Alt::Warp;
            let listed = rules.ways.iter().enumerate().filter(|(_, alt)| castable(alt)).map(|(i, _)| Some(i));
            for alt in usual.into_iter().chain(listed) {
                let way = Way { alt, ..way };
                for permit in self.permits(p, &self.as_face(id, self.face_cast(id, way)), allowed) {
                    let fits = match self.permit_terms(p, Some(permit)).map(|t| t.price) {
                        Some(Price::Free) => alt.is_none_or(|i| rules.ways[i].can_be_free()),
                        // Java: `StaticAbilityAlternativeCost` is only asked about basic spells, and a land is none
                        Some(Price::Instead(_)) if self.may_play(Some(permit)).is_some_and(|m| m.instead_of_mana) => {
                            !rules.is(CoreType::Land) && alt.is_none_or(|i| rules.ways[i].can_be_free())
                        }
                        Some(Price::Instead(_) | Price::Suspend) => {
                            alt.is_none_or(|i| rules.ways[i].takes_other_cost())
                        }
                        Some(Price::Usual) | None => true,
                    };
                    let alternative = alt.map(|i| rules.ways[i].alt);
                    let only = self.may_play(Some(permit)).and_then(|m| m.only);
                    // Java: `GameActionUtil.getAlternativeCosts`
                    let other = alternative == Some(Alt::Warp)
                        && (Way { permit: Some(permit), ..way }).allowed_by() != Some(id);
                    if fits
                        && !other
                        && only.is_none_or(|a| alternative == Some(a))
                        && alternative.is_none_or(|a| self.is_time_for(p, id, a))
                    {
                        out.push(Way { permit: Some(permit), ..way });
                    }
                }
            }
            let adventurer = c.zone == Zone::Exile && c.adventurer == Some(p) && face == Face::Original;
            for (i, alt) in rules.ways.iter().enumerate() {
                // only the card itself can let it be warped
                let elsewhere = alt.is_spell() && alt.alt != Alt::Warp;
                if waits && elsewhere {
                    out.push(Way { alt: Some(i), ..way });
                }
                if self.offers(p, id, alt) {
                    out.push(Way { alt: Some(i), ..way });
                    // what only adds to the cost goes with something that replaces the rest of it
                    if alt.pays == Pays::Adds && alt.from != Zone::Hand {
                        for permit in self.permits(p, &now, true) {
                            if self.permit_terms(p, Some(permit)).is_some_and(|t| t.price != Price::Usual) {
                                out.push(Way { alt: Some(i), permit: Some(permit), ..way });
                            }
                        }
                    }
                }
                if adventurer && elsewhere && self.is_time_for(p, id, alt.alt) {
                    out.push(Way { alt: Some(i), permit: Some(Permit::Adventure), ..way });
                }
            }
            if warped && !rules.is(CoreType::Land) {
                out.push(Way { permit: Some(Permit::Warped), ..way });
                let spells = rules.ways.iter().enumerate().filter(|(_, alt)| alt.is_spell() && alt.alt != Alt::Warp);
                out.extend(spells.map(|(i, _)| Way { alt: Some(i), permit: Some(Permit::Warped), ..way }));
            }
            if adventurer {
                out.push(Way { permit: Some(Permit::Adventure), ..way });
            }
        }
        out
    }

    /// A card as it would be if it showed another face.
    pub fn as_face(&self, id: CardId, face: Face) -> Arc<Snap> {
        let snap = self.snap(id);
        let c = self.card(id);
        let mut snap = if c.face == face || c.original().face(face).is_none() {
            snap
        } else {
            let c = c.with_face(face);
            Arc::new(Snap { base: Arc::clone(c.base()), rules: c.rules, now: c.now, ..Snap::clone(&snap) })
        };
        // CR 601.2b: a card that is cast is on the stack, face up, when it is asked for its additional costs. Java's
        // `GameActionUtil.getAdditionalCostSpell` asks it while it is still face down in exile, which has no keywords, so
        // that Disruption Protocol is cast without the tapped artifact or the {1}
        if c.face == Face::FaceDown && snap.zone == Zone::Exile && !snap.rules.one_of.is_empty() {
            self.java_mistake("a face-down card in exile is cast without the additional costs it asks for");
        }
        // what can be paid to cast it, which is nothing to a token that is being made
        if !matches!(snap.zone, Zone::Battlefield | Zone::Stack | Zone::Nowhere) {
            let offered = self.offered_extras(&snap);
            if !offered.is_empty() {
                Arc::make_mut(&mut Arc::make_mut(&mut snap).rules).optional.splice(0..0, offered);
            }
            let more = self.more_ways(&snap);
            if more != Casting::default() {
                more.add_to(Arc::make_mut(&mut Arc::make_mut(&mut snap).rules));
            }
        }
        snap
    }

    /// What can be paid in addition because of other cards. Java: `GameActionUtil.getOptionalCostValues`.
    fn offered_extras(&self, card: &Snap) -> Vec<(Extra, Cost)> {
        let mut out = Vec::new();
        let test = |rule: &Rule| matches!(rule, Rule::OffersExtra { .. });
        if !self.knows(test) {
            return out;
        }
        self.each_law(test, |rule, ctx| {
            if let Rule::OffersExtra { card: f, player, extra, cost } = rule
                && f.as_ref().is_none_or(|f| self.matches(f, card, ctx))
                && player.as_ref().is_none_or(|f| self.player_matches(f, card.owner, ctx))
            {
                out.push((*extra, Cost::clone(cost)));
            }
        });
        out
    }

    /// Ways to cast a card that it only has in combination, or only would have as a spell.
    fn more_ways(&self, card: &Snap) -> Casting {
        let mut out = Casting::default();
        // CR 601.3e: it can be cast as what it will be. Java: the end of `GameActionUtil.getAlternativeCosts`.
        let cast = Cast { way: Way::default(), alt: None, from: card.zone, by: card.owner, copied: false };
        let mut spell = None;
        let gives = |s: &Arc<Static>| {
            matches!(&**s, Static::Continuous { affected: Affected::Filter(_), modifiers, affected_zones, .. }
                if modifiers.abilities.is_some() && affected_zones.contains(&Zone::Stack))
        };
        let sources = self.kept_sources(1, || {
            let all = self.battlefield.iter().copied().chain(self.cards_in(Zone::Command));
            all.filter(|id| self.card(*id).rules.statics.iter().any(gives)).collect()
        });
        for source in sources.iter().copied() {
            for s in &self.card(source).rules.statics {
                let Static::Continuous {
                    affected: Affected::Filter(f),
                    modifiers,
                    conditions,
                    affected_zones,
                    zones,
                    ..
                } = &**s
                else {
                    continue;
                };
                let Some(change) = modifiers.abilities.as_ref().filter(|_| affected_zones.contains(&Zone::Stack))
                else {
                    continue;
                };
                let gains = || std::iter::once(&change.gain).chain(change.gain.named.iter().map(|n| &n.gain));
                let ways: Vec<_> = gains().flat_map(|g| &g.casting.ways).filter(|w| w.is_spell()).cloned().collect();
                let pays_with = gains().fold(PaysWith::default(), |all, g| all.and(g.casting.pays_with));
                let optional = gains().flat_map(|g| &g.casting.optional).cloned().collect();
                let gain = Casting { ways, pays_with, optional, ..Casting::default() };
                if gain == Casting::default() || !zones.contains(&self.card(source).zone) {
                    continue;
                }
                let spell =
                    spell.get_or_insert_with(|| Snap { zone: Zone::Stack, cast: Some(cast), ..Snap::clone(card) });
                let ctx = self.ctx(source);
                if self.all_hold(conditions, &ctx) && self.matches(f, spell, &ctx) {
                    out.add(gain);
                }
            }
        }
        // what is paid in addition to cast it from a graveyard goes with every other cost
        if card.zone == Zone::Graveyard {
            let adds = card.rules.ways.iter().filter(|w| w.pays == Pays::Adds && w.from == Zone::Graveyard);
            for more in adds {
                // also what Java gives for the graveyard: flashback that an effect gives, with retrace on top of it
                // (Flame Jab with Otaria, seed 97400, game 297)
                let others = card.rules.ways.iter().chain(&out.ways);
                let others = others.filter(|w| (w.is_spell() || w.from == Zone::Graveyard) && w.pays != Pays::Adds);
                let both: Vec<_> = others
                    .map(|w| {
                        Arc::new(AltCast { cost: w.cost.and(&more.cost), from: Zone::Graveyard, ..AltCast::clone(w) })
                    })
                    .collect();
                out.ways.extend(both);
            }
        }
        out
    }

    /// Whether the player can play one more land this turn.
    pub(crate) fn has_land_play(&self, p: PlayerId) -> bool {
        let player = self.player(p);
        player.land_plays.is_none_or(|n| i64::from(player.lands_played) < i64::from(n))
    }

    /// Whether a spell can be cast this way whenever an instant could be, without anything else.
    fn has_flash(&self, p: PlayerId, listed: &CardRules, source: &Arc<Snap>, way: Way) -> bool {
        source.rules.is(CoreType::Instant)
            || source.now.kws.has(Kw::Flash)
            || self.may_play(way.permit).is_some_and(|m| m.flash)
            || way.alt.is_some_and(|i| matches!(listed.ways[i].alt, Alt::MayFlash | Alt::Offering | Alt::Sneak))
            || self.with_flash(p, source)
    }

    fn can_cast(&self, p: PlayerId, id: CardId, way: Way) -> bool {
        let listed = self.as_face(id, way.face);
        let source = self.as_face(id, self.face_cast(id, way));
        let rules = &source.rules;
        let permit = self.may_play(way.permit);
        let instant = self.has_flash(p, &listed.rules, &source, way);
        if !self.can_be_cast_now(p, &source, true) {
            return false;
        }
        let terms = self.permit_terms(p, way.permit);
        let priced = way.alt.is_some_and(|i| !listed.rules.ways[i].pays.is_more())
            || terms.as_ref().is_some_and(|t| t.price != Price::Usual);
        if let Some(f) = permit.and_then(|m| m.spell) {
            let spell = Snap { zone: Zone::Stack, controller: p, ..Snap::clone(&source) };
            if !self.matches(&f, &spell, &self.ctx(id)) {
                return false;
            }
        }
        // only if it is cast in a certain way
        let hurry = if instant || self.sorcery_time(p) {
            vec![None]
        } else {
            self.flash_if(p, &source).into_iter().map(Some).collect()
        };
        if !priced && rules.mana_cost.is_none() || hurry.is_empty() {
            return false;
        }
        let spell = spell_of(&listed.rules, rules, way);
        let mut ctx = Ctx { you: p, kind: AbilityKind::Spell, ..self.ctx_of(source) };
        // what changes costs can ask how it is cast
        let alt = terms.as_ref().and_then(|t| t.alt).or(way.alt.map(|i| listed.rules.ways[i].alt));
        Arc::make_mut(&mut ctx.source).cast = Some(Cast { way, alt, from: self.card(id).zone, by: p, copied: false });
        if let Some(i) = way.alt {
            let alt = &listed.rules.ways[i];
            if alt.alt == Alt::Plotted && !self.sorcery_time(p) || !self.all_hold(&alt.conditions, &ctx) {
                return false;
            }
        }
        let rules = Arc::clone(&ctx.source.rules);
        // an extra payment or a promise can change how many targets are needed, and X which
        let mut promised = ctx.clone();
        Arc::make_mut(&mut promised.source).marks.gift = rules.gift.as_ref().and(self.opponents(p).first().copied());
        let promises = if rules.gift.is_some() { vec![ctx, promised] } else { vec![ctx] };
        let none = Extras::default();
        let one = rules.optional.iter().map(|(e, _)| none.with(*e, 1));
        let named = rules.announced.iter().enumerate().flat_map(|(i, most)| {
            let most = most.as_ref().map_or(MOST_ANNOUNCED, |n| self.amount(n, &promises[0], &[]).min(MOST_ANNOUNCED));
            (1..=most).map(move |n| none.with(Extra::Announced(i as u8), n))
        });
        let ways = [none, all_discounts(none, &rules.optional)].into_iter().chain(one).chain(named);
        let ways: Vec<_> = ways.collect();
        let mut ways = hurry.iter().flat_map(|h| ways.iter().map(move |extras| (h.as_ref(), *extras)));
        ways.any(|(hurry, extras)| {
            let mut costs = spell_costs(&listed.rules, &rules, way, extras, terms.as_ref());
            let spell = match hurry {
                Some(FlashIf::Paid(extra)) if extras.get(*extra) == 0 => return false,
                Some(FlashIf::UpToX(n)) => {
                    costs.iter_mut().for_each(|c| c.x_max = Some(Amount::Fixed(*n)));
                    spell.clone()
                }
                Some(FlashIf::Targets(f)) => spell.as_ref().map(|s| aimed_at(s, f)),
                _ => spell.clone(),
            };
            promises.iter().any(|ctx| {
                let ctx = Ctx { extras, ..ctx.clone() };
                let with_help = way.alt.and_then(|i| listed.rules.ways[i].with_help.as_ref());
                costs.iter().any(|cost| match with_help {
                    Some(f) => self
                        .helped(p, f, alt, cost, &ctx)
                        .iter()
                        .any(|(_, cost)| self.can_start(p, cost, Of::Spell, spell.as_deref(), &ctx)),
                    None => self.can_start(p, cost, Of::Spell, spell.as_deref(), &ctx),
                })
            })
        })
    }

    /// Whether nobody has to pay mana for a spell that an effect casts. If there is some, for example because of
    /// Damping Sphere, nobody is forced to make it: a person can cancel paying, which takes the spell back.
    pub(crate) fn takes_no_mana(&self, p: PlayerId, id: CardId, way: Way, terms: &Terms) -> bool {
        let source = self.as_face(id, self.face_cast(id, way));
        let cost = plain_cost(&self.as_face(id, way.face).rules, way, Some(terms));
        let mut ctx = Ctx { you: p, kind: AbilityKind::Spell, ..self.ctx_of(source) };
        let cast = Cast { way, alt: terms.alt, from: self.card(id).zone, by: p, copied: false };
        Arc::make_mut(&mut ctx.source).cast = Some(cast);
        let bill = Bill { ctx: &ctx, payer: p, of: Of::Spell, steps: None };
        self.owed(&self.raised(&cost, &bill), 0, &bill).is_nothing()
    }

    /// Whether what is left to pay for a spell that an effect casts can be paid, and it has targets. If not, nobody
    /// is forced to cast it: Forge's AI declines (`PlayerControllerAi.playSaFromPlayEffect`), and a person cancels
    /// paying (New Blood without an untapped Vampire, from Jeleva, Nephalia's Scourge: recordings `rec-unused6`,
    /// game 293).
    pub(crate) fn could_pay_for(&self, p: PlayerId, id: CardId, way: Way, terms: &Terms) -> bool {
        let listed = self.as_face(id, way.face);
        let source = self.as_face(id, self.face_cast(id, way));
        let cost = plain_cost(&listed.rules, way, Some(terms));
        let spell = spell_of(&listed.rules, &source.rules, way);
        let mut ctx = Ctx { you: p, kind: AbilityKind::Spell, ..self.ctx_of(source) };
        let cast = Cast { way, alt: terms.alt, from: self.card(id).zone, by: p, copied: false };
        Arc::make_mut(&mut ctx.source).cast = Some(cast);
        self.can_start(p, &cost, Of::Spell, spell.as_deref(), &ctx)
    }

    fn is_legend(&self, p: PlayerId, id: CardId) -> bool {
        let c = self.card(id);
        c.controller == p
            && (c.rules.is(CoreType::Creature) || c.rules.is(CoreType::Planeswalker))
            && c.rules.types.supertypes.contains(&Supertype::Legendary)
    }

    /// Whether some X allows both paying the cost and choosing targets.
    /// "Cast this spell only if ..."
    ///
    /// With `asks_x` what depends on X is left to [`Game::payable_x`]. Java: `PlaySpellAbility` asks
    /// `checkRestrictions` once X is chosen.
    pub(crate) fn can_be_cast_now(&self, p: PlayerId, spell: &Arc<Snap>, asks_x: bool) -> bool {
        let forbidden = !(asks_x && costs_x(spell)) && self.cant_cast(p, spell, self.sorcery_time(p));
        !forbidden && self.could_be_cast(p, spell)
    }

    /// The same, apart from what forbids casting spells. An effect offers such a spell, and only casting it fails.
    /// Java: `Spell.canPlayFromHost` does not ask `checkRestrictions`.
    pub(crate) fn could_be_cast(&self, p: PlayerId, spell: &Arc<Snap>) -> bool {
        // CR 205.4e
        let legendary = !spell.rules.is_permanent() && spell.rules.types.supertypes.contains(&Supertype::Legendary);
        if legendary && !self.battlefield.iter().any(|id| self.is_legend(p, *id)) {
            return false;
        }
        spell.rules.cast_only.is_empty()
            || self.all_hold(&spell.rules.cast_only, &Ctx { you: p, ..self.ctx_of(Arc::clone(spell)) })
    }

    fn can_start(&self, p: PlayerId, cost: &Cost, of: Of<'_>, effect: Option<&Effect>, ctx: &Ctx) -> bool {
        // discarding a card with mana value X, for example, need not work for every smaller X
        self.payable_x(p, cost, of, ctx, &mut |x| {
            let ctx = Ctx { x, ..ctx.clone() };
            effect.is_none_or(|e| self.has_targets(e, &ctx))
        })
    }

    /// Goes through every X that could be paid for until `found` says to stop, and whether it did.
    /// Costs without one are tried once.
    fn payable_x(&self, p: PlayerId, cost: &Cost, of: Of<'_>, ctx: &Ctx, found: &mut dyn FnMut(i32) -> bool) -> bool {
        let bill = Bill { ctx, payer: p, of, steps: None };
        // a spell can be forbidden because of its mana value
        let allowed = |x: i32| {
            let asks = matches!(of, Of::Spell) && costs_x(&ctx.source);
            let with_x = || Arc::new(Snap { x_paid: x, ..Snap::clone(&ctx.source) });
            !asks || !self.cant_cast(p, &with_x(), self.sorcery_time(p))
        };
        if !cost.asks_x() {
            return self.can_pay(cost, &bill) && allowed(ctx.x) && found(ctx.x);
        }
        let in_mana = cost.x.is_none() && cost.mana.symbols.contains(&ManaSymbol::X);
        let most = cost.x_max.as_ref().map_or(MOST_X, |n| self.amount(n, ctx, &[]).min(MOST_X));
        for x in cost.x_min..=most {
            let ctx = Ctx { x, ..ctx.clone() };
            let bill = bill.with(&ctx);
            if self.can_pay(cost, &bill) {
                if allowed(x) && found(x) {
                    return true;
                }
            } else if cost.announces {
                // another X can ask for something else
                continue;
            } else if !in_mana || !self.can_pay_mana(cost, &bill) {
                // what is sacrificed for it, for example, can make it cheaper
                let next = Ctx { x: x + 1, ..ctx.clone() };
                let owed = |ctx: &Ctx| self.owed(cost, ctx.x, &bill.with(ctx)).mana_value();
                if owed(&next) < owed(&ctx) {
                    continue;
                }
                break;
            }
        }
        false
    }

    /// Whether the ability can be activated now and paid for.
    pub fn can_activate(&self, p: PlayerId, id: CardId, index: usize, a: &Activated) -> bool {
        self.usable_now(p, id, index, a)
            && (self.full_cost(id, &a.cost).is_some_and(|cost| self.can_start_for(p, id, a, &cost))
                || self.other_costs(p, id, a).iter().any(|cost| self.can_start_for(p, id, a, cost)))
    }

    fn can_start_for(&self, p: PlayerId, id: CardId, a: &Activated, cost: &Cost) -> bool {
        let ctx = Ctx { you: p, kind: AbilityKind::Activated, ..self.ctx(id) };
        self.can_start(p, cost, Of::Ability(a), Some(&a.effect), &ctx)
    }

    /// What can be paid for an ability instead of its own cost. Java: `StaticAbilityAlternativeCost`.
    fn other_costs(&self, p: PlayerId, id: CardId, a: &Activated) -> Vec<Cost> {
        let mut out = Vec::new();
        let is = |r: &Rule| matches!(r, Rule::AbilityCost { .. });
        self.each_law(is, |rule, ctx| {
            let Rule::AbilityCost { ability, card, player, cost } = rule else { return };
            let own = Ctx { you: p, kind: AbilityKind::Activated, ..self.ctx(id) };
            let bill = Bill { ctx: &own, payer: p, of: Of::Ability(a), steps: None };
            if self.fits(card, &self.snap(id), ctx)
                && player.as_ref().is_none_or(|f| self.player_matches(f, p, ctx))
                && self.sa_matches(ability, &bill, ctx)
            {
                out.push(Cost::clone(cost));
            }
        });
        out
    }

    /// What somebody pays for an ability, which they choose if there is more than one way.
    fn choose_cost(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, a: &Activated) -> Result<Option<Cost>, Stop> {
        let own = self.full_cost(id, &a.cost).map(|c| c.into_owned());
        let others = self.other_costs(p, id, a);
        if others.is_empty() {
            return Ok(own);
        }
        let mut costs: Vec<_> = own.into_iter().chain(others).filter(|c| self.can_start_for(p, id, a, c)).collect();
        if costs.len() > 1 {
            let its_own = self.full_cost(id, &a.cost);
            let text = |c: &Cost| if its_own.as_deref() == Some(c) { &a.cost_text } else { "another cost" };
            let choices = costs.iter().map(|c| Choice::Text(text(c).to_owned())).collect();
            let words = lines(costs.iter());
            let picked = self.ask_about(io, p, Question::AbilityCost, Some(id), choices, 1, 1, words)?;
            return Ok(picked.first().map(|i| costs.swap_remove(*i)));
        }
        Ok(costs.pop())
    }

    /// A cost with the card's own mana cost, if it asks for that. `None` if the card has none.
    pub(crate) fn full_cost<'a>(&self, id: CardId, cost: &'a Cost) -> Option<std::borrow::Cow<'a, Cost>> {
        use std::borrow::Cow;
        if !cost.own_mana {
            return Some(Cow::Borrowed(cost));
        }
        let mana = self.card(id).rules.mana_cost.clone()?;
        Some(Cow::Owned(Cost { own_mana: false, ..cost.clone() }.and(&Cost { mana, ..Cost::default() })))
    }

    pub(crate) fn uses(&self, id: CardId, ability: AbilityRef) -> u32 {
        self.card(id).uses.iter().find(|(a, _)| *a == ability).map_or(0, |(_, n)| *n)
    }

    pub(crate) fn count_use(&mut self, id: CardId, ability: AbilityRef) {
        let card = self.card_mut(id);
        for uses in [&mut card.uses, &mut card.uses_ever] {
            match uses.iter_mut().find(|(a, _)| *a == ability) {
                Some((_, n)) => *n += 1,
                None => uses.push((ability, 1)),
            }
        }
    }

    pub(crate) fn play_land(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, way: Way) -> Result<(), Stop> {
        self.player_mut(p).lands_played += 1;
        let land = self.snap(id);
        self.past_mut(p).lands.push(land);
        self.use_permit(way.permit);
        self.note(Kind::Zone, |s| {
            let name = s.g.as_face(id, way.face).rules.name.clone();
            s.player(p).verb("plays").t(" ").named(id, &name)
        });
        let by = Some((By::Land, p));
        let how = Arrival {
            face: Some(way.face),
            controller: Some(p),
            by,
            thanks_to: way.allowed_by(),
            ..Arrival::default()
        };
        self.arrive(io, &[id], Zone::Battlefield, how)?;
        let cause = Cause { player: Some(p), ..Cause::default() }
            .with(Key::Card, [Thing::Card(self.snap(id))])
            .with(Key::Player, [Thing::Player(p)])
            .with(Key::Allowing, way.allowed_by().map(|id| Thing::Card(self.snap(id))));
        // Java: `Player.playLand`. This triggers at once, and that the land has moved only afterwards
        let held = std::mem::take(&mut self.waiting);
        self.happen_watched(TriggerType::LandPlayed, cause);
        self.run_waiting(io)?;
        self.waiting.splice(0..0, held);
        self.table.land_play = true;
        self.moves_event();
        Ok(())
    }

    /// What a spell costs with each card that can make it cost less, or without one. Java:
    /// `CostAdjustment.adjustCostByEmerge`, `adjustCostByOffering` and the end of `GameActionUtil.addExtraKeywordCost`.
    fn helped(
        &self,
        p: PlayerId,
        with: &Filter,
        alt: Option<Alt>,
        cost: &Cost,
        ctx: &Ctx,
    ) -> Vec<(Option<CardId>, Cost)> {
        let offers = alt == Some(Alt::Offering);
        let emerges = offers || alt == Some(Alt::Emerge);
        let mut cards = self.battlefield.clone();
        cards.retain(|id| {
            let c = self.card(*id);
            let able = if emerges { !self.cant_sacrifice(*id, None) } else { !c.tapped && c.now.power >= 0 };
            c.controller == p && able && self.matches(with, &self.snap(*id), ctx)
        });
        let with = cards.into_iter().map(|id| {
            let (n, pay) = if emerges {
                (mana_value(&self.snap(id)), Pay::SacrificeThis(id))
            } else {
                (self.card(id).now.power, Pay::TapThis(id))
            };
            let mut cost = cost.clone().with(pay, 1);
            if offers {
                // a card without a mana cost takes nothing off
                let mana = self.card(id).rules.mana_cost.clone().unwrap_or_default();
                cost.less.push((Amount::Fixed(1), Some(mana)));
            } else {
                cost.less.push((Amount::Fixed(n), None));
            }
            (Some(id), cost)
        });
        let without = (!emerges).then(|| (None, cost.clone()));
        with.chain(without).collect()
    }

    /// Whether this could be a target of every part of a spell or ability that has targets. Java: `CardProperty` with
    /// `CanBeTargetedBy`.
    pub(crate) fn fits_targets_of(&self, d: &Defined, card: &Snap, ctx: &Ctx) -> bool {
        let Some(item) = self.items_of(d, ctx).into_iter().next() else { return false };
        (0..item.steps.len()).all(|i| {
            let spec = item.steps[i].effect.target.as_ref();
            spec.is_none_or(|spec| self.is_legal(Target::Card(card.obj), spec, &item.ctx, &item.steps[..i], &[]))
        })
    }

    /// Cards in hand whose text this spell gains, with what that costs. Java: `AbilityUtils.addSpliceEffects`.
    fn choose_splices(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        id: CardId,
        spell: &Arc<Snap>,
    ) -> Result<Vec<(CardId, Arc<Effect>, Cost)>, Stop> {
        let fits = |c: &CardId| {
            let splice = self.card(*c).rules.splice.as_ref();
            *c != id && splice.is_some_and(|(onto, _)| self.matches(onto, spell, &self.ctx(*c)))
        };
        let choices: Vec<_> = self.player(p).hand.iter().copied().filter(fits).map(Choice::Card).collect();
        let n = choices.len();
        let chosen = self.ask_cards(io, p, Question::Splice, Some(id), choices, 0, n)?;
        let of = |c: CardId| {
            let rules = &self.card(c).rules;
            Some((c, rules.spell.clone()?, rules.splice.as_ref()?.1.clone()))
        };
        Ok(chosen.into_iter().filter_map(of).collect())
    }

    /// Asks which extra costs to pay and, if one of several has to be paid, which.
    fn choose_costs(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        (listed, rules): (&CardRules, &CardRules),
        way: Way,
        terms: Option<&Terms>,
        (must, ctx): (Option<Extra>, &mut Ctx),
    ) -> Result<Option<Cost>, Stop> {
        let id = Some(ctx.source.obj.id);
        let costs = |extras| spell_costs(listed, rules, way, extras, terms);
        for (i, (extra, _)) in rules.optional.iter().enumerate() {
            let before = if rules.optional[..i].iter().any(|(e, _)| e == extra) { ctx.extras.get(*extra) } else { 0 };
            let can = |n: i32| {
                // it can take what else makes it cost less as well
                let with = ctx.extras.with(*extra, n);
                [with, all_discounts(with, &rules.optional[i + 1..])].into_iter().any(|extras| {
                    let ctx = Ctx { extras, ..ctx.clone() };
                    costs(extras).iter().any(|c| self.can_start(p, c, Of::Spell, None, &ctx))
                })
            };
            let n = if *extra == Extra::CasualtyX {
                // a number is as good as another if the same creatures can be sacrificed
                let choices: Vec<_> = (0..=MOST_X).filter(|n| *n == 0 || can(*n)).map(Choice::Number).collect();
                let words = said_cost(&rules.optional[i].1);
                let picked = self.ask_about(io, p, Question::Times(*extra), id, choices.clone(), 1, 1, words)?;
                match picked.first().map(|i| &choices[*i]) {
                    Some(Choice::Number(n)) => *n,
                    _ => 0,
                }
            } else if extra.repeats() {
                let choices: Vec<_> =
                    std::iter::once(0).chain((1..=MOST_X).take_while(|n| can(*n))).map(Choice::Number).collect();
                let words = said_cost(&rules.optional[i].1);
                let picked = self.ask_about(io, p, Question::Times(*extra), id, choices, 1, 1, words)?;
                picked.first().map_or(0, |i| *i as i32)
            } else {
                let words = said_cost(&rules.optional[i].1);
                before
                    + i32::from(
                        must == Some(*extra)
                            || can(before + 1) && self.ask_yes_about(io, p, Question::Extra(*extra), id, words)?,
                    )
            };
            ctx.extras = ctx.extras.with(*extra, n);
        }
        let costs = costs(ctx.extras);
        if rules.one_of.is_empty() {
            return Ok(costs.into_iter().next());
        }
        let open = |c: &&(Cost, &(String, Cost))| self.can_start(p, &c.0, Of::Spell, None, ctx);
        let all: Vec<_> = costs.into_iter().zip(&rules.one_of).collect();
        let open: Vec<_> = all.iter().filter(open).collect();
        let choices = open.iter().map(|(_, (text, _))| Choice::Text(text.clone())).collect();
        let words = lines(open.iter().map(|(_, (_, more))| more));
        let picked = self.ask_about(io, p, Question::OneCost, id, choices, 1, 1, words)?;
        Ok(picked.first().map(|i| open[*i].0.clone()))
    }

    /// CR 601.2. False if it could not be completed; the caller then undoes everything.
    pub(crate) fn cast(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        id: CardId,
        way: Way,
        terms: Option<&Terms>,
    ) -> Result<bool, Stop> {
        let by_effect = terms.is_some();
        let permitted = self.permit_terms(p, way.permit);
        let terms = terms.or(permitted.as_ref());
        let listed = Arc::clone(&self.as_face(id, way.face).rules);
        let face = self.face_cast(id, way);
        let source = self.as_face(id, face);
        let rules = Arc::clone(&source.rules);
        let from = self.card(id).zone;
        let alt = terms.and_then(|t| t.alt).or(way.alt.map(|i| listed.ways[i].alt));
        let cast = Cast { way, alt, from, by: p, copied: false };
        let mut ctx = Ctx { you: p, kind: AbilityKind::Spell, ..self.ctx_of(Arc::clone(&source)) };
        Arc::make_mut(&mut ctx.source).cast = Some(cast);
        if rules.remembers_battlefield {
            let now = self.battlefield.iter().map(|id| self.snap(*id)).collect();
            self.card_mut(id).battlefield_when_cast = Arc::new(now);
            let now = self.cards_in(Zone::Graveyard).into_iter().map(|id| self.snap(id)).collect();
            self.card_mut(id).graveyards_when_cast = Arc::new(now);
        }
        // what has to be so to cast it now. An effect can cast anything at any time
        let flash = by_effect || self.has_flash(p, &listed, &source, way);
        let hurry = if flash || self.sorcery_time(p) { None } else { self.flash_if(p, &source) };
        let must = if let Some(FlashIf::Paid(extra)) = &hurry { Some(*extra) } else { None };
        // CR 708.2: a face-down spell has no characteristics but those that the rules give it, so it has no additional costs
        // to ask for. Java's `GameActionUtil.getAdditionalCostSpell` asks the card as it is in the hand, also when an
        // effect casts it face down without a way of its own to do so (Illusionary Mask, seed 99200, game 53)
        if way.alt.is_none() && way.face.is_down() && !self.card(id).face.is_down() {
            let up = self.as_face(id, Face::Original);
            if up.rules.one_of.len() != listed.one_of.len() || up.rules.optional.len() != listed.optional.len() {
                self.java_mistake("a creature that is cast face down still asks for its additional costs");
            }
        }
        let asked: (&CardRules, &CardRules) = (&listed, &rules);
        let Some(mut cost) = self.choose_costs(io, p, asked, way, terms, (must, &mut ctx))? else {
            return Ok(false);
        };
        if let Some(FlashIf::UpToX(n)) = &hurry {
            cost.x_max = Some(Amount::Fixed(*n));
        }
        if let Some(f) = way.alt.and_then(|i| listed.ways[i].with_help.as_ref()) {
            let able = self.helped(p, f, alt, &cost, &ctx).into_iter();
            let able: Vec<_> = able.filter(|(_, cost)| self.can_start(p, cost, Of::Spell, None, &ctx)).collect();
            let needed = able.iter().all(|(id, _)| id.is_some());
            let choices: Vec<_> = able.iter().filter_map(|(id, _)| *id).map(Choice::Card).collect();
            let question = if matches!(alt, Some(Alt::Emerge | Alt::Offering)) {
                Question::Sacrifice
            } else {
                Question::Pay(Paying::Tap)
            };
            let picked = self.ask_cards(io, p, question, Some(id), choices, usize::from(needed), 1)?.first().copied();
            let Some((_, less)) = able.into_iter().find(|(id, _)| *id == picked) else { return Ok(false) };
            cost = less;
        }
        for (i, most) in rules.announced.iter().enumerate() {
            let this = Extra::Announced(i as u8);
            let most = most.as_ref().map_or(MOST_ANNOUNCED, |n| self.amount(n, &ctx, &[]).min(MOST_ANNOUNCED));
            let spell = spell_of(&listed, &rules, way);
            let able = |n: &i32| {
                let ctx = Ctx { extras: ctx.extras.with(this, *n), ..ctx.clone() };
                self.can_start(p, &cost, Of::Spell, spell.as_deref(), &ctx)
            };
            let open: Vec<_> = (0..=most).filter(able).collect();
            let choices = open.iter().copied().map(Choice::Number).collect();
            let words = rules.announced_words.get(i).cloned().flatten();
            let asked = self.ask_about(io, p, Question::Times(this), Some(id), choices, 1, 1, words)?;
            let Some(i) = asked.first().copied() else {
                return Ok(false);
            };
            ctx.extras = ctx.extras.with(this, open[i]);
        }
        let mut gift = None;
        if rules.gift.is_some() {
            let others = self.opponents(p);
            let choices = others.iter().copied().map(Choice::Player).collect();
            gift = self.ask(io, p, Question::Gift, Some(id), choices, 0, 1)?.first().map(|i| others[*i]);
        }
        let spliced = self.choose_splices(io, p, id, &source)?;
        ctx.spliced = spliced.iter().map(|(c, ..)| *c).collect();
        for (.., more) in &spliced {
            cost.add(more, true);
        }
        // Java: the end of `GameActionUtil.addExtraKeywordCost`
        let mut bought = 0;
        let sellers = |id: &&CardId| self.card(**id).controller == p && self.has(**id, Kw::BuysCounters);
        let sellers = self.battlefield.iter().filter(sellers).count();
        for _ in 0..if rules.is(CoreType::Creature) { sellers } else { 0 } {
            let with = |n: i32| {
                let mut more = cost.clone();
                more.mana.generic += n;
                more
            };
            let can = |n: &i32| self.can_start(p, &with(*n), Of::Spell, None, &ctx);
            let choices: Vec<_> = std::iter::once(0).chain((1..=MOST_X).take_while(can)).map(Choice::Number).collect();
            let question = Question::MoreMana { usual: cost.mana.mana_value() };
            let n = self.ask(io, p, question, Some(id), choices, 1, 1)?.first().map_or(0, |i| *i as i32);
            cost = with(n);
            bought += n;
        }
        ctx.x = self.choose_x(io, p, &cost, Of::Spell, &ctx)?;
        self.frozen = true;
        let how = Arrival { face: Some(face), ..Arrival::default() };
        let before = std::mem::take(&mut self.table);
        self.move_cards_with(io, &[id], Zone::Stack, &how)?;
        let moved = std::mem::replace(&mut self.table, before);
        let card = self.card_mut(id);
        (card.extras, card.x_paid, card.controller) = (ctx.extras, ctx.x, p);
        card.cast = Some(cast);
        card.marks.gift = gift;
        if bought > 0 {
            card.enters_with.push((crate::rules::CounterKind::P1P1, bought));
        }
        // CR 400.7g: the keyword that something gave it to be cast with stays. Java: `GameAction.changeZone`
        if let Some(alt) = way.alt.map(|i| &listed.ways[i]) {
            let has = |n: &&crate::layers::Named| n.gain.casting.ways.iter().any(|w| Arc::ptr_eq(w, alt));
            let given = listed.named.iter().find(has);
            // what it got for good is still there
            let now = &self.card(id).rules.named;
            // and so is its own, if it is face down now
            let own = now.iter().chain(&self.card(id).printed.named).chain(&self.card(id).whole.named);
            let given = given.filter(|n| !own.clone().any(|own| own.name == n.name));
            if let Some(n) = given.cloned() {
                let gain = crate::rules::Gained { named: vec![n], ..Default::default() };
                let change = crate::rules::AbilityChange { gain, ..Default::default() };
                let spell = self.obj(id);
                self.alter(vec![spell], vec![crate::layers::What::Abilities(Arc::new(change))], Vec::new());
            }
        }
        if let Some((by, you)) = terms.filter(|t| t.exile).and_then(|t| t.by) {
            self.exiled_when_done(id, by, you);
        }
        // what something gives to spells can change the cost
        self.refresh();
        ctx.source = self.snap(id);
        if let Some(agreed) = self.agree_to_spend_as(io, p, id, &ctx)? {
            cost.spend_as = Some(cost.spend_as.unwrap_or_default().and(agreed));
        }

        if let Some(choose) = &rules.chooses {
            self.run_now(io, choose, ctx.clone())?;
            ctx.source = self.snap(id);
        }
        // its words can be other ones from here on
        let now = Arc::clone(&self.card(id).rules);
        let spell = match way.alt {
            _ if self.card(id).reworded.is_none() => spell_of(&listed, &rules, way),
            Some(i) if listed.ways[i].instead.is_some() => now.ways.get(i).and_then(|w| w.instead.clone()),
            _ => now.spell.clone(),
        };
        let aimed = match (&spell, &hurry) {
            (Some(spell), Some(FlashIf::Targets(f))) => Some(aimed_at(spell, f)),
            _ => None,
        };
        let mut steps = match &spell {
            Some(effect) => match self.choose_steps(io, p, aimed.as_ref().unwrap_or(effect), &ctx)? {
                Some(mut steps) => {
                    // it can become anything else after that
                    if let (Some(aimed), Some(first)) = (&aimed, steps.first_mut())
                        && Arc::ptr_eq(&first.effect, aimed)
                    {
                        first.effect = Arc::clone(effect);
                    }
                    steps
                }
                None => return Ok(false),
            },
            None => Vec::new(),
        };
        ctx.mode_chooser = steps.iter().find_map(|s| s.chooser);
        // what is spliced onto a spell with modes is paid for and lost: `CharmEffect.makeChoices` starts by
        // taking away every effect that follows
        let modal = spell.as_ref().is_some_and(|e| matches!(e.op, Op::Charm { .. }));
        for (_, effect, _) in spliced.iter().filter(|_| !modal) {
            if !self.add_steps(io, p, effect, &ctx, &mut steps, &[])? {
                return Ok(false);
            }
        }
        if let Some(x) = &cost.x {
            ctx.x = self.amount(x, &ctx, &steps).max(0);
            self.card_mut(id).x_paid = ctx.x;
            ctx.source = self.snap(id);
        }
        let bill = Bill { ctx: &ctx, payer: p, of: Of::Spell, steps: Some(&steps) };
        let outer = self.paying_for(Some(id), &ctx, &steps, &rules.name);
        let Some(receipt) = self.pay(io, &cost, &bill, None)? else {
            self.paying_item = outer;
            return Ok(false);
        };
        self.spent_on(&receipt.mana, &bill);
        let spent = i32::try_from(receipt.mana.len()).unwrap_or(0);
        ctx.spent = Arc::new(receipt.mana);
        ctx.source = self.snap(id);
        ctx.paid = receipt.cards;
        self.card_mut(id).paid_when_cast.clone_from(&ctx.paid);
        ctx.counters_paid = receipt.counters;
        ctx.life_paid = receipt.life;
        let aimed: Vec<Target> = steps.iter().flat_map(|s| &s.targets).copied().collect();
        let (x, free) = (cost.x.is_some().then_some(ctx.x), terms.is_some_and(|t| t.price == Price::Free));
        let key = self.card(id).timestamp;
        let modes = if self.log.is_some() { crate::log::with_modes("", &steps) } else { String::new() };
        self.note(Kind::Cast, |s| {
            let said = s.player(p).verb("casts");
            // the card is face down on the stack, which its controller knows
            if face.is_down() {
                let said = cast_how(said.t(" a face-down card"), alt, x, free, &aimed);
                let own = cast_how(
                    said.own(vec![p]).player(p).verb("casts").t(" ").real(id).t(" face down"),
                    alt,
                    x,
                    free,
                    &aimed,
                );
                return own.item(key);
            }
            cast_how(said.t(" ").card(id), alt, x, free, &aimed).ability(id, &modes).item(key)
        });
        let item = StackItem {
            spell: Some(id),
            lost_card: false,
            ctx,
            steps,
            trigger: None,
            loyalty: false,
            tag: Tag::Plain,
            exhaust: false,
            power_up: false,
            bare: false,
            text: self.name(id).to_owned(),
        };
        if self.ends_in_a_draw(&item) {
            return Ok(true);
        }
        self.stack.push(item);
        self.show_stacked(io, p);
        let brief = self.may_play(way.permit).is_some_and(|m| m.untimely);
        self.use_permit(way.permit);
        if from == Zone::Command {
            self.card_mut(id).commander_casts += 1;
        }
        self.refresh();
        self.reset_triggers();
        self.dilemma_event();
        self.expend(p, spent);
        self.cast_event(id, p);
        if cost.waterbend.is_some() {
            self.bent(p, crate::annals::Bend::Water);
        }
        if brief {
            self.sacrifice_after_flash(id, p);
        }
        self.targets_event();
        self.moves_event();
        self.table = moved;
        self.moves_event();
        self.paying_item = outer;
        self.unfreeze(io)?;
        Ok(true)
    }

    /// Tells the controller of what went on the stack last.
    pub(crate) fn show_stacked(&mut self, io: Io<'_, '_>, p: PlayerId) {
        self.note_stack();
        let x = io[self.who_decides(p)].stacked(self, p);
        if let (Some(x), Some(top)) = (x, self.stack.last_mut()) {
            top.ctx.x = x;
        }
    }

    /// From now on this is being paid for. Returns what was before.
    fn paying_for(&mut self, spell: Option<CardId>, ctx: &Ctx, steps: &[Step], text: &str) -> Option<Arc<StackItem>> {
        self.paying_item.replace(Arc::new(StackItem {
            spell,
            lost_card: false,
            ctx: ctx.clone(),
            steps: steps.to_vec(),
            trigger: None,
            loyalty: false,
            tag: Tag::Plain,
            exhaust: false,
            power_up: false,
            bare: false,
            text: text.to_owned(),
        }))
    }

    pub(crate) fn activate(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, index: usize) -> Result<bool, Stop> {
        let ability = Arc::clone(&self.card(id).rules.activated[index]);
        let used = AbilityRef::activated(&self.card(id).rules, index);
        let mut ctx = Ctx { kind: AbilityKind::Activated, ..self.ctx(id) };
        ctx.root = Some(Root::Activated(Arc::clone(&ability)));
        ctx.you = p;
        let Some(cost) = self.choose_cost(io, p, id, &ability)? else { return Ok(false) };
        ctx.x = self.choose_x(io, p, &cost, Of::Ability(&ability), &ctx)?;
        self.frozen = true;
        if let Some(choose) = &ability.chooses {
            self.run_now(io, choose, ctx.clone())?;
            ctx.source = self.snap(id);
        }
        let Some(steps) = self.choose_steps(io, p, &ability.effect, &ctx)? else { return Ok(false) };
        if let Some(x) = &cost.x {
            ctx.x = self.amount(x, &ctx, &steps).max(0);
        }
        let bill = Bill { ctx: &ctx, payer: p, of: Of::Ability(&ability), steps: Some(&steps) };
        let outer = self.paying_for(None, &ctx, &steps, &ability.text);
        let Some(receipt) = self.pay(io, &cost, &bill, None)? else {
            self.paying_item = outer;
            return Ok(false);
        };
        // mana abilities do not go on the stack, which is where Java looks at that
        if !ability.immediate {
            self.spent_on_ability(io, &receipt.mana, &bill)?;
        }
        ctx.spent = Arc::new(receipt.mana);
        ctx.paid = receipt.cards;
        ctx.counters_paid = receipt.counters;
        receipt.rolled.iter().for_each(|(name, n)| ctx.set(name, *n));
        ctx.life_paid = receipt.life;
        let riders = ctx.paid.iter().filter(|(how, _)| *how == Paid::Tapped).map(|(_, c)| Arc::clone(c));
        let riders: Vec<_> = riders.collect();
        self.count_use(id, used);
        // Java: `Card.addPlaneswalkerAbilityActivated`
        if ability.loyalty && self.used_loyalty(id) == 2 && self.twice_loyal(id) {
            self.card_mut(id).loyal_twice = true;
        }
        if ability.immediate {
            self.run_steps(io, &mut ctx, &steps, 0, &ability.text)?;
            self.refresh();
            self.unfreeze(io)?;
            self.paying_item = outer;
            return Ok(true);
        }
        // Java keeps a copy of the card as it is once the cost is paid, so one that was sacrificed is
        // in a graveyard
        let source = self.snap(id);
        let targets = steps.iter().flat_map(|s| &s.targets).copied().collect();
        self.annals.used.push(Used { ability: Arc::clone(&ability), source, by: p, targets });
        let aimed: Vec<Target> = steps.iter().flat_map(|s| &s.targets).copied().collect();
        let x = ctx.x;
        let item = StackItem {
            spell: None,
            lost_card: false,
            ctx,
            steps,
            trigger: None,
            loyalty: ability.loyalty,
            tag: ability.tag,
            exhaust: ability.exhaust,
            power_up: ability.power_up,
            bare: false,
            text: ability.text.clone(),
        };
        if self.ends_in_a_draw(&item) {
            return Ok(true);
        }
        self.stack.push(item);
        self.number_top();
        let key = self.stack.last().map_or(0, |top| top.ctx.item);
        let text = self.stack.last().filter(|_| self.log.is_some());
        let text = text.map_or_else(String::new, |top| crate::log::with_modes(&ability.text, &top.steps));
        self.note(Kind::Activate, |s| {
            s.player(p).verb("activates").t(" ").card(id).aimed(&aimed).ability(id, &text).item(key)
        });
        self.rode_event(id, &ability, &riders);
        self.show_stacked(io, p);
        self.activated_event();
        if cost.waterbend.is_some() {
            self.bent(p, crate::annals::Bend::Water);
        }
        if ability.tag == Tag::Cycling {
            let cause = Cause { player: Some(p), x: Some(x), ..Cause::default() }
                .with(Key::Card, [Thing::Card(self.snap(id))])
                .with(Key::Player, [Thing::Player(p)]);
            self.happen_watched(TriggerType::Cycled, cause);
        }
        self.dilemma_event();
        self.targets_event();
        self.moves_event();
        self.paying_item = outer;
        self.refresh();
        self.unfreeze(io)?;
        Ok(true)
    }

    /// Mana abilities do not use the stack.
    pub(crate) fn make_mana(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, index: usize) -> Result<bool, Stop> {
        let ability = Arc::clone(&self.card(id).rules.activated[index]);
        let ctx = Ctx { you: p, ..self.ctx(id) };
        let x = self.choose_x(io, p, &ability.cost, Of::Ability(&ability), &ctx)?;
        let mut u = ManaUse { card: id, ability: index, made: Vec::new(), x };
        io[self.who_decides(p)].mana_use(self, p, &mut u);
        self.use_mana(io, p, &u, None)
    }

    /// What special mana does to the spell it was spent on (Java: `applyPayingManaEffects`).
    fn spent_on(&mut self, mana: &[Mana], bill: &Bill<'_>) {
        let id = bill.source();
        self.card_mut(id).spent = Arc::new(mana.to_vec());
        for m in mana {
            let Some(spec) = &m.spec else { continue };
            let ctx = self.ctx_of(Arc::clone(&m.source));
            let card = self.snap(id);
            if let Some((f, kind, n)) = &spec.counters
                && self.matches(f, &card, &ctx)
            {
                let n = self.amount(n, &ctx, &[]);
                self.card_mut(id).enters_with.push((kind.clone(), n));
            }
            if let Some(trigger) = &spec.trigger {
                let from = Ctx { recalled: vec![Target::Card(self.obj(id))], ..ctx.clone() };
                let number = self.tick();
                let trigger = Arc::clone(trigger);
                self.delayed.push(Delayed { trigger, from, this_turn: true, starts: Starts::Now, number });
            }
            if spec.no_counter.as_ref().is_some_and(|f| self.matches(f, &card, &ctx)) {
                self.card_mut(id).cant_be_countered = true;
            }
            if let Some((f, gain, duration)) = &spec.keywords
                && self.sa_matches(f, bill, &ctx)
            {
                let for_now = *duration == Duration::EndOfTurn;
                let kws = gain.gain.kws;
                if **gain == crate::rules::AbilityChange::keywords(kws) {
                    self.card_mut(id).gains.push((kws, for_now));
                } else {
                    let until = if for_now { vec![crate::lasting::Until::EndOfTurn] } else { Vec::new() };
                    let spell = self.obj(id);
                    self.alter(vec![spell], vec![crate::layers::What::Abilities(Arc::clone(gain))], until);
                }
            }
        }
    }

    /// The same for an ability. Java does not ask whether it is a spell, so a creature whose ability was paid for
    /// with mana that gives creatures counters has one the next time it enters.
    fn spent_on_ability(&mut self, io: Io<'_, '_>, mana: &[Mana], bill: &Bill<'_>) -> Result<(), Stop> {
        let about = bill.ctx.source.obj;
        for m in mana {
            let Some(spec) = &m.spec else { continue };
            let ctx = self.ctx_of(Arc::clone(&m.source));
            let mut from = Ctx { recalled: vec![Target::Card(about)], ..ctx.clone() };
            if let Some(trigger) = &spec.trigger {
                let (number, trigger, from) = (self.tick(), Arc::clone(trigger), from.clone());
                self.delayed.push(Delayed { trigger, from, this_turn: true, starts: Starts::Now, number });
            }
            if let (Some((f, ..)), Some(effect)) = (&spec.counters, &spec.counters_later)
                && self.matches(f, &self.snap(about.id), &ctx)
            {
                from.you = bill.payer;
                self.run_nested(io, effect, &mut from, &[])?;
            }
        }
        Ok(())
    }

    pub(crate) fn choose_x(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        cost: &Cost,
        of: Of<'_>,
        ctx: &Ctx,
    ) -> Result<i32, Stop> {
        if !cost.asks_x() {
            return Ok(ctx.x);
        }
        let mut amounts = Vec::new();
        self.payable_x(p, cost, of, ctx, &mut |x| {
            amounts.push(x);
            false
        });
        let choices = amounts.iter().copied().map(Choice::Number).collect();
        self.naming.borrow_mut().life = cost.x_is_life();
        let picked = self.ask(io, p, Question::X, Some(ctx.source.obj.id), choices, 1, 1);
        self.naming.borrow_mut().life = false;
        let picked = picked?;
        Ok(picked.first().map_or(0, |i| amounts[*i]))
    }

    // --- targets ---

    /// Whether every required target could be chosen.
    pub(crate) fn has_targets(&self, effect: &Effect, ctx: &Ctx) -> bool {
        effect.chain().all(|e| {
            let modes = match &e.op {
                Op::Charm { min, repeat, .. } => {
                    let open = self.open_modes(e, ctx).len();
                    let least = usize::try_from(self.amount(min, ctx, &[])).unwrap_or(0);
                    match &e.op {
                        // entwined, each of them needs its targets (CR 601.2c)
                        Op::Charm { modes, .. } if e.is_all_modes() => open == modes.len(),
                        _ => open >= if *repeat { least.min(1) } else { least },
                    }
                }
                _ => true,
            };
            let targets = e.target.as_ref().is_none_or(|t| {
                let min = usize::try_from(self.amount(&t.min, ctx, &[])).unwrap_or(0);
                // what depends on targets chosen before this one is only known while choosing
                min == 0 || depends_on_targets(t) || self.enough_targets(t, ctx, min)
            });
            modes && targets
        }) && self.enough_for_each(effect, ctx)
    }

    /// Whether targets can be chosen for one part after the other where those of one decide what is left for the
    /// next. Java: `SpellAbility.setupTargets`, after which a person has to take it back.
    fn enough_for_each(&self, effect: &Effect, ctx: &Ctx) -> bool {
        let linked = |t: &TargetSpec| t.unique || depends_on_targets(t);
        if !effect.chain().any(|e| e.target.as_ref().is_some_and(&linked)) {
            return true;
        }
        let parts: Vec<_> = effect.chain().filter(|e| e.target.is_some()).map(|e| Arc::new(e.clone())).collect();
        self.fill_targets(&parts, ctx, &mut Vec::new(), &mut 1000)
    }

    /// Looks for targets for these parts after those that have some. Gives up after trying `left` of them, and then
    /// says yes.
    fn fill_targets(&self, parts: &[Arc<Effect>], ctx: &Ctx, steps: &mut Vec<Step>, left: &mut u32) -> bool {
        let Some((effect, rest)) = parts.split_first() else { return true };
        let Some(spec) = &effect.target else { return true };
        let min = usize::try_from(self.amount(&spec.min, ctx, steps)).unwrap_or(0);
        let legal = self.legal_targets(spec, ctx, steps);
        self.fill_part((effect, spec, min, &legal), Vec::new(), rest, ctx, steps, left)
    }

    fn fill_part(
        &self,
        part: (&Arc<Effect>, &TargetSpec, usize, &[Target]),
        have: Vec<Target>,
        rest: &[Arc<Effect>],
        ctx: &Ctx,
        steps: &mut Vec<Step>,
        left: &mut u32,
    ) -> bool {
        let (effect, spec, min, legal) = part;
        if have.len() >= min {
            let controllers = self.controllers(&have);
            steps.push(Step {
                effect: Arc::clone(effect),
                targets: have,
                controllers,
                shares: Vec::new(),
                chooser: None,
            });
            let done = self.fill_targets(rest, ctx, steps, left);
            steps.pop();
            return done;
        }
        legal.iter().enumerate().any(|(i, t)| {
            if *left == 0 {
                return true;
            }
            *left -= 1;
            self.within_limits(*t, spec, ctx, steps, &have)
                && self.fill_part(
                    (effect, spec, min, &legal[i + 1..]),
                    [&have[..], &[*t]].concat(),
                    rest,
                    ctx,
                    steps,
                    left,
                )
        })
    }

    /// Modes that can be chosen now.
    fn open_modes<'a>(&self, charm: &'a Effect, ctx: &Ctx) -> Vec<&'a (Arc<Effect>, String)> {
        let Op::Charm { modes, fresh, .. } = &charm.op else { return Vec::new() };
        let card = self.card(ctx.source.obj.id);
        let this = std::ptr::from_ref(charm) as usize;
        let used = |text: &String| match fresh {
            None => false,
            Some(Fresh::LastCombat) => card.combat_modes[0].iter().any(|(of, t)| *of == this && t == text),
            Some(fresh) => card
                .modes_chosen
                .iter()
                .any(|(of, t, turn)| *of == this && t == text && (*fresh == Fresh::EverSince || *turn == self.turn)),
        };
        modes.iter().filter(|(m, text)| !used(text) && self.has_targets(m, ctx)).collect()
    }

    pub(crate) fn legal_targets(&self, spec: &TargetSpec, ctx: &Ctx, steps: &[Step]) -> Vec<Target> {
        let mut out: Vec<_> = self.alive().into_iter().map(Target::Player).collect();
        for zone in &spec.zones {
            out.extend(self.cards_in(*zone).into_iter().map(|id| Target::Card(self.obj(id))));
        }
        if spec.spells.is_some() || spec.any_ability {
            out.extend(self.stack.iter().filter(|i| i.spell.is_none()).map(|i| i.as_target(self)));
        }
        out.retain(|t| self.is_legal(*t, spec, ctx, steps, &[]));
        if let Some(f) = &spec.at_first {
            out.retain(|t| self.target_matches(f, *t, ctx));
        }
        out
    }

    /// Whether `min` legal targets that go together exist.
    fn enough_targets(&self, spec: &TargetSpec, ctx: &Ctx, min: usize) -> bool {
        fn more(g: &Game, spec: &TargetSpec, ctx: &Ctx, legal: &[Target], have: &mut Vec<Target>, min: usize) -> bool {
            have.len() >= min
                || legal.iter().enumerate().any(|(i, t)| {
                    g.within_limits(*t, spec, ctx, &[], have) && {
                        have.push(*t);
                        let found = more(g, spec, ctx, &legal[i + 1..], have, min);
                        have.pop();
                        found
                    }
                })
        }
        let legal = self.legal_targets(spec, ctx, &[]);
        legal.len() >= min && (spec.limits.is_empty() || more(self, spec, ctx, &legal, &mut Vec::new(), min))
    }

    /// Whether a target still has the controller it was chosen for, if that matters.
    pub(crate) fn kept_controller(&self, t: Target, spec: &TargetSpec, step: &Step) -> bool {
        let Target::Card(o) = t else { return true };
        let now = (o.id, self.card(o.id).controller);
        let bound = |l: &TargetLimit| matches!(l, TargetLimit::EachPlayer | TargetLimit::Choosers);
        !spec.limits.iter().any(bound) || step.controllers.contains(&now)
    }

    /// Whether a target goes together with the others of the same effect.
    fn within_limits(&self, t: Target, spec: &TargetSpec, ctx: &Ctx, steps: &[Step], others: &[Target]) -> bool {
        let Target::Card(o) = t else { return true };
        let Some(card) = self.known(o) else { return false };
        let others: Vec<_> = others
            .iter()
            .filter_map(|t| match t {
                Target::Card(c) if *c != o => self.known(*c),
                _ => None,
            })
            .collect();
        let size = |s: &Arc<Snap>| s.now.power;
        // nothing is allowed if nothing is targeted before
        let first = || {
            let before = steps.iter().flat_map(|s| &s.targets);
            before.copied().find_map(|t| if let Target::Card(o) = t { self.known(o) } else { None })
        };
        spec.limits.iter().all(|l| match l {
            TargetLimit::ControllerIn(d) => self.defined_players(d, ctx, steps).contains(&card.controller),
            TargetLimit::Choosers => {
                // any of them while it is not known which one it will be
                let who = spec.chooser.as_ref().map_or_else(Vec::new, |d| self.defined_players(d, ctx, steps));
                who.contains(&card.controller)
            }
            TargetLimit::ManaValueUpToGraveyard => {
                mana_value(&card) <= self.player(card.controller).graveyard.len() as i32
            }
            TargetLimit::PowerUpToGraveyard => size(&card) <= self.player(card.controller).graveyard.len() as i32,
            TargetLimit::PowerUpTo => first().is_some_and(|f| size(&card) <= size(&f)),
            TargetLimit::ManaValueUpTo => first().is_some_and(|f| mana_value(&card) <= mana_value(&f)),
            TargetLimit::SameController => others.iter().all(|c| c.controller == card.controller),
            TargetLimit::DifferentControllers => others.iter().all(|c| c.controller != card.controller),
            TargetLimit::EachPlayer => others.iter().all(|c| c.controller != card.controller),
            TargetLimit::DifferentManaValue => others.iter().all(|c| mana_value(c) != mana_value(&card)),
            TargetLimit::DifferentNames => others.iter().all(|c| !c.rules.shares_name(&card.rules)),
            TargetLimit::SameCardType => others.iter().all(|c| shares(Shared::CardType, c, &card)),
            TargetLimit::TypeOf(d, kinds) => self.defined_cards(d, ctx, steps).iter().all(|o| {
                let other = self.snap(o.id);
                if kinds.is_empty() {
                    shares(Shared::CardType, &other, &card)
                } else {
                    kinds.iter().any(|t| card.types().is(*t) && other.types().is(*t))
                }
            }),
            TargetLimit::SameCreatureType => others.iter().all(|c| same_creature_type(c, &card)),
            TargetLimit::NoSharedCreatureType => !others.iter().any(|c| same_creature_type(c, &card)),
            TargetLimit::SameToughness => others.iter().all(|c| c.now.toughness == card.now.toughness),
            TargetLimit::TotalManaValue(n) => {
                others.iter().map(|c| mana_value(c)).sum::<i32>() + mana_value(&card) <= self.amount(n, ctx, steps)
            }
            TargetLimit::TotalPower(n) => {
                others.iter().map(size).sum::<i32>() + size(&card) <= self.amount(n, ctx, steps)
            }
            TargetLimit::Kind(f) => self.matches(f, &card, ctx),
            TargetLimit::NoneOf(d) => !self.defined_cards(d, ctx, steps).contains(&o),
            TargetLimit::Written(_) => true,
        })
    }

    /// Whether the spell on this card could have this as its first target, if it has targets.
    pub fn could_target(&self, p: PlayerId, card: CardId, t: Target) -> bool {
        let ctx = Ctx { you: p, kind: AbilityKind::Spell, ..self.ctx(card) };
        let spec = self.card(card).rules.spell.as_ref().and_then(|e| e.target.clone());
        spec.is_none_or(|spec| self.is_legal(t, &spec, &ctx, &[], &[]))
    }

    /// The same once the card is on the stack. What is legal can depend on the zone that it leaves.
    pub fn could_target_on_stack(&self, p: PlayerId, card: CardId, t: Target) -> bool {
        let mut then = self.clone();
        let (owner, zone) = (self.card(card).owner, self.card(card).zone);
        if let Some(list) = then.zone_list(owner, zone) {
            list.retain(|id| *id != card);
        }
        then.card_mut(card).zone = Zone::Stack;
        then.refresh();
        then.could_target(p, card, t)
    }

    /// `others` are targets of the same effect, which can rule this one out.
    pub(crate) fn is_legal(&self, t: Target, spec: &TargetSpec, ctx: &Ctx, steps: &[Step], others: &[Target]) -> bool {
        if spec.unique && steps.iter().any(|s| s.targets.contains(&t)) {
            return false;
        }
        // once they are chosen, it only matters that nobody else controls them
        let each_player = spec.limits.contains(&TargetLimit::EachPlayer);
        // filters can refer to what was targeted before
        let before: Vec<_> = steps.iter().flat_map(|s| &s.targets).copied().collect();
        let parent =
            steps.iter().rev().find(|s| s.effect.target.is_some()).map_or_else(Vec::new, |s| s.targets.clone());
        let ctx = &if before.is_empty() { ctx.clone() } else { Ctx { targets: before, parent, ..ctx.clone() } };
        match t {
            Target::Player(p) => {
                let kws = self.player(p).kws;
                let protected =
                    kws.has(Kw::Shroud) || kws.has(Kw::Hexproof) && p != ctx.you && !self.ignores_hexproof(ctx.you, t);
                !self.player(p).lost
                    && !protected
                    && !self.player_guarded_from(p, &ctx.source, ctx.source.controller)
                    && self.player_matches(&spec.filter, p, ctx)
                    && !self.cant_target(t, None, ctx, spec, steps)
            }
            Target::Card(o) => {
                if !self.is_current(o)
                    || !spec.zones.contains(&self.card(o.id).zone)
                    || !self.within_limits(t, spec, ctx, steps, if each_player { &[] } else { others })
                {
                    return false;
                }
                let card = self.snap(o.id);
                // nothing on the stack is its own target, and neither is a card for the spell that it is cast as
                if o == ctx.source.obj && (card.zone == Zone::Stack || ctx.kind == AbilityKind::Spell) {
                    return false;
                }
                let protected = card.zone == Zone::Battlefield
                    && (card.now.kws.has(Kw::Shroud) && !self.is_odd(Quirk::IgnoresShroud, Some(&card), Some(ctx.you))
                        || card.now.kws.has(Kw::Hexproof)
                            && card.controller != ctx.you
                            && !self.ignores_hexproof(ctx.you, t));
                let fits = spec.targeting.is_none() && spec.spells.is_none()
                    || self.stack.iter().find(|i| i.spell == Some(o.id)).is_some_and(|i| self.is_wanted(i, spec, ctx));
                !protected
                    && !(card.zone == Zone::Battlefield && self.guarded_from_targets(o.id, ctx))
                    && fits
                    && self.matches(&spec.filter, &card, ctx)
                    && !self.cant_target(t, Some(&card), ctx, spec, steps)
            }
            // Java: `SpellAbility.canTargetSpellAbility`
            Target::Ability(a) => {
                let item = self.stack.iter().find(|i| i.spell.is_none() && i.ctx.item == a.item);
                // CR 115.5: a spell or ability on the stack is an illegal target for itself. Java's
                // `canTargetSpellAbility` compares what is in the wrapper of a triggered ability on the stack with the
                // wrapper, which is never the same, so Grip of Chaos can make a triggered ability its own target
                let itself = a.item == ctx.item;
                if itself
                    && ctx.kind == AbilityKind::Triggered
                    && (spec.spells.is_some() || spec.any_ability)
                    && item.is_some_and(|item| self.is_wanted(item, spec, ctx))
                {
                    self.java_mistake("a triggered ability can be its own target");
                }
                let open = !itself && (spec.spells.is_some() || spec.any_ability);
                let Some(item) = item.filter(|_| open) else { return false };
                if !self.is_wanted(item, spec, ctx) {
                    return false;
                }
                let mut host = self.known(a.source).unwrap_or_else(|| Arc::clone(&item.ctx.source));
                if (host.effect || self.is_designation(a.source.id)) && !host.rules.name.starts_with("Emblem") {
                    match &self.card(a.source.id).effect_of {
                        Some(from) => host = self.known(from.obj).unwrap_or_else(|| Arc::clone(from)),
                        // it could be the monarch, which anything can target that does not ask for a source
                        None => return spec.filter.0.iter().any(|a| a.base == Base::Card && a.props.is_empty()),
                    }
                }
                self.matches(&spec.filter, &host, ctx)
            }
        }
    }

    /// Whether what is on the stack is the kind of thing to target.
    fn is_wanted(&self, item: &StackItem, spec: &TargetSpec, ctx: &Ctx) -> bool {
        // CR 115.9b: what it is now counts, so something that is gone does not
        let there = |t: &Target| if let Target::Card(o) = t { self.is_current(*o) } else { true };
        let aims = spec.targeting.as_ref().is_none_or(|f| {
            item.steps.iter().flat_map(|s| &s.targets).any(|t| there(t) && self.target_matches(f, *t, ctx))
        });
        aims && spec.spells.as_ref().is_none_or(|f| {
            let source = item.spell.map_or_else(|| Arc::clone(&item.ctx.source), |id| self.snap(id));
            self.spell_matches(f, &Spell::of(item, source), ctx)
        })
    }

    pub(crate) fn ability_choice(&self, a: OnStack) -> Choice {
        let below = self.place_on_stack(a).unwrap_or(0);
        let text = self.stack.get(below).map_or_else(String::new, |i| i.text.clone());
        Choice::Ability { source: a.source.id, below, text }
    }

    /// How many spells and abilities are below this one, if it is still there.
    pub fn place_on_stack(&self, a: OnStack) -> Option<usize> {
        self.stack.iter().position(|i| i.spell.is_none() && i.ctx.item == a.item)
    }

    /// Chooses modes and targets. `None` if a required target does not exist.
    pub(crate) fn choose_steps(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        effect: &Arc<Effect>,
        ctx: &Ctx,
    ) -> Result<Option<Vec<Step>>, Stop> {
        // nobody chooses a target for one part if another one has none
        if !self.has_targets(effect, ctx) {
            return Ok(None);
        }
        let mut steps = Vec::new();
        let chosen = self.add_steps(io, p, effect, ctx, &mut steps, &[])?;
        Ok((chosen && self.targets_what_it_must(&steps, ctx)).then_some(steps))
    }

    /// Java: `StaticAbilityMustTarget.meetsMustTargetRestriction`. The requirement is on the spell as a whole: one of
    /// its parts that targets such a card is enough, or none of them being able to. A part that needs no target and got
    /// none does not count (CR 601.2c).
    fn targets_what_it_must(&self, steps: &[Step], ctx: &Ctx) -> bool {
        let wanted = self.must_target(ctx);
        wanted.iter().all(|f| {
            let is = |t: &Target| {
                let Target::Card(o) = t else { return false };
                self.on_battlefield(*o) && self.matches(f, &self.snap(o.id), ctx)
            };
            let mut able = false;
            for (i, s) in steps.iter().enumerate() {
                let Some(spec) = &s.effect.target else { continue };
                // another player chooses those
                let optional = s.targets.is_empty() && self.amount(&spec.min, ctx, &steps[..i]) <= 0;
                if spec.chooser.is_some() || optional {
                    continue;
                }
                if s.targets.iter().any(is) {
                    return true;
                }
                able = able || self.legal_targets(spec, ctx, &steps[..i]).iter().any(is);
            }
            !able
        })
    }

    fn add_steps(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        effect: &Arc<Effect>,
        ctx: &Ctx,
        steps: &mut Vec<Step>,
        // what comes after all of this
        later: &[&Arc<Effect>],
    ) -> Result<bool, Stop> {
        let mut next = Some(effect);
        while let Some(e) = next {
            let (targets, shares) = match &e.target {
                Some(spec) => match self.choose_targets(io, p, e, spec, ctx, (steps, later))? {
                    Some(chosen) => chosen,
                    None => return Ok(false),
                },
                None => Default::default(),
            };
            let controllers = self.controllers(&targets);
            steps.push(Step { effect: Arc::clone(e), targets, controllers, shares, chooser: None });
            if let Op::Charm { modes, min, max, repeat, prints, by_opponent, .. } = &e.op {
                let size = |a| usize::try_from(self.amount(a, ctx, &[])).unwrap_or(0);
                let (min, max) = (size(min), size(max));
                let mut open = self.open_modes(e, ctx);
                let worth = |m: &(Arc<Effect>, String)| {
                    let at = modes.iter().position(|(e, _)| Arc::ptr_eq(e, &m.0));
                    at.and_then(|i| prints.get(i)).copied().unwrap_or(1)
                };
                if *repeat {
                    // each mode as often as it could be chosen, the same ones next to each other
                    let times = |m: &(Arc<Effect>, String)| max / worth(m);
                    open = open.into_iter().flat_map(|m| std::iter::repeat_n(m, times(m))).collect();
                }
                let (min, max) = if e.is_all_modes() { (modes.len(), modes.len()) } else { (min, max) };
                if open.len() < min {
                    return Ok(false);
                }
                let choices = open.iter().map(|(_, text)| Choice::Mode(text.clone())).collect();
                let source = Some(ctx.source.obj.id);
                let optional = matches!(&e.op, Op::Charm { optional: true, .. });
                if optional && !self.ask_yes(io, p, Question::May("choose modes".to_owned()), source)? {
                    return Ok(false);
                }
                let mut chooser = None;
                if *by_opponent {
                    let open: Vec<_> = self.opponents(p).into_iter().map(Target::Player).collect();
                    let picked = self.choose_objects(io, p, ctx.source.obj.id, &open, (1, 1))?;
                    chooser = picked.first().and_then(|t| if let Target::Player(p) = t { Some(*p) } else { None });
                    steps.iter_mut().last().into_iter().for_each(|s| s.chooser = chooser);
                }
                // entwined spells have every mode without asking
                let by_chance =
                    matches!(&e.op, Op::Charm { random: Some(conditions), .. } if self.all_hold(conditions, ctx));
                let mut picked = if e.is_all_modes() {
                    (0..min).collect()
                } else if by_chance {
                    let all: Vec<_> = (0..open.len()).collect();
                    self.random_some("CharmEffect", &all, max.min(open.len()))
                } else {
                    self.ask(io, chooser.unwrap_or(p), Question::Mode, source, choices, min, max.min(open.len()))?
                };
                if !prints.is_empty() {
                    // what is worth too much is not chosen anymore
                    let mut left = max;
                    picked.retain(|i| {
                        let fits = worth(open[*i]) <= left;
                        left -= if fits { worth(open[*i]) } else { 0 };
                        fits
                    });
                }
                // modes happen in printed order
                picked.sort_unstable();
                let ctx = &Ctx { mode_chooser: chooser.or(ctx.mode_chooser), ..ctx.clone() };
                for (n, i) in picked.iter().enumerate() {
                    let modes = picked[n + 1..].iter().map(|i| &open[*i].0);
                    let later: Vec<_> = modes.chain(&e.next).chain(later.iter().copied()).collect();
                    if !self.add_steps(io, p, &open[*i].0, ctx, steps, &later)? {
                        return Ok(false);
                    }
                }
            }
            next = e.next.as_ref();
        }
        Ok(true)
    }

    /// Who controls the cards among these.
    pub(crate) fn controllers(&self, targets: &[Target]) -> Vec<(CardId, PlayerId)> {
        let cards = targets.iter().filter_map(|t| match t {
            Target::Card(o) => Some((o.id, self.card(o.id).controller)),
            Target::Player(_) | Target::Ability(_) => None,
        });
        cards.collect()
    }

    pub(crate) fn choose_targets(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        effect: &Effect,
        spec: &TargetSpec,
        ctx: &Ctx,
        // the parts of the spell before this one, and what comes after it and what follows it
        (steps, later): (&[Step], &[&Arc<Effect>]),
    ) -> Result<Option<Aimed>, Stop> {
        let p = match &spec.chooser {
            None => p,
            Some(d) => {
                let open: Vec<_> = self.defined_players(d, ctx, steps).into_iter().map(Target::Player).collect();
                match self.choose_objects(io, p, ctx.source.obj.id, &open, (1, 1))?.first() {
                    Some(Target::Player(p)) => *p,
                    _ => return Ok(None),
                }
            }
        };
        let mut legal = self.legal_targets(spec, ctx, steps);
        if spec.limits.contains(&TargetLimit::Choosers) {
            legal.retain(|t| matches!(t, Target::Card(o) if self.card(o.id).controller == p));
        }
        // how many there can be may depend on what was targeted before
        let ctx = &Ctx { targets: steps.iter().flat_map(|s| &s.targets).copied().collect(), ..ctx.clone() };
        let size = |a| usize::try_from(self.amount(a, ctx, steps)).unwrap_or(0);
        let (min, mut max) = (size(&spec.min), size(&spec.max).min(legal.len()));
        let total = effect.op.divided().or(spec.divide.as_ref()).map(|n| self.amount(n, ctx, steps).max(0));
        if let Some(total) = total {
            // everything chosen gets at least one
            max = max.min(total as usize);
        }
        if legal.len() < min || max < min {
            return Ok(None);
        }
        // Java: `StaticAbilityMustTarget.filterMustTargetCards`. If neither an earlier part of the spell has such a target
        // nor a later one can have it, there is no other way to target what has to be
        for f in self.must_target(ctx).into_iter().filter(|_| max == 1 && spec.chooser.is_none()) {
            let is = |t: &Target| matches!(t, Target::Card(o) if self.on_battlefield(*o) && self.matches(&f, &self.snap(o.id), ctx));
            let rest = effect.next.iter().chain(later.iter().copied()).flat_map(|e| e.chain());
            let needed = |spec: &&TargetSpec| spec.chooser.is_none() && self.amount(&spec.min, ctx, steps) > 0;
            let mut rest = rest.filter_map(|e| e.target.as_ref()).filter(needed);
            let elsewhere = steps.iter().flat_map(|s| &s.targets).any(is)
                || rest.any(|spec| self.legal_targets(spec, ctx, steps).iter().any(is));
            if !elsewhere && legal.iter().any(is) {
                legal.retain(is);
            }
        }
        let choices = |legal: &[Target]| {
            let choice = |t: &Target| match t {
                Target::Card(o) => Choice::Card(o.id),
                Target::Player(p) => Choice::Player(*p),
                Target::Ability(a) => self.ability_choice(*a),
            };
            legal.iter().map(choice).collect::<Vec<_>>()
        };
        if spec.at_random && total.is_none() && !io[self.who_decides(p)].chooses_random_targets() {
            let least = min.max(1);
            let n = if spec.random_number && max.min(legal.len()) > least {
                least + self.roll("TargetSelection", max.min(legal.len()) - least + 1)
            } else {
                min
            };
            let mut chosen = Vec::new();
            for _ in 0..n {
                let Some(t) = self.random_one("TargetSelection", &legal) else { break };
                legal.retain(|l| *l != t);
                chosen.push(t);
            }
            return Ok(Some((chosen, Vec::new())));
        }
        let source = Some(ctx.source.obj.id);
        let part = steps.iter().filter(|s| s.effect.target.is_some()).count();
        let harmful = effect.is_harmful();
        let question = |chosen| Question::Target { what: describe(&spec.filter), part, chosen, harmful };
        let mut targets: Vec<Target> = Vec::new();
        if spec.limits.is_empty() || max <= 1 {
            let picked = self.ask(io, p, question(0), source, choices(&legal), min, max)?;
            targets.extend(picked.into_iter().map(|i| legal[i]));
        } else {
            // each one decides what can go with it
            while targets.len() < max {
                let fits = |t: &&Target| !targets.contains(t) && self.within_limits(**t, spec, ctx, steps, &targets);
                let open: Vec<_> = legal.iter().filter(fits).copied().collect();
                let needed = usize::from(targets.len() < min);
                if open.len() < needed {
                    return Ok(None);
                }
                let picked = self.ask(io, p, question(targets.len()), source, choices(&open), needed, 1)?;
                let Some(i) = picked.first() else { break };
                targets.push(open[*i]);
            }
        }

        let mut shares = Vec::new();
        if let Some(mut left) = total {
            for (i, t) in targets.iter().enumerate() {
                let others = (targets.len() - i - 1) as i32;
                let share = if others == 0 {
                    left
                } else {
                    let choices = (1..=left - others).map(Choice::Number).collect();
                    let question = Question::Share { name: self.target_name(*t), of: *t };
                    1 + self.ask(io, p, question, source, choices, 1, 1)?.first().map_or(0, |i| *i as i32)
                };
                shares.push(share);
                left -= share;
            }
        }
        Ok(Some((targets, shares)))
    }
}

/// What a card does when it is cast this way. `rules` are those of the face it is cast as.
fn spell_of(listed: &CardRules, rules: &CardRules, way: Way) -> Option<Arc<Effect>> {
    let fused = || listed.ways.iter().find(|w| w.alt == Alt::Fuse).and_then(|w| w.instead.clone());
    // Java: the first spell of a split card that has Fuse is the one that does both, which is what flashback casts
    way.alt
        .and_then(|i| listed.ways[i].instead.clone())
        .or_else(|| rules.spell.clone())
        .or_else(|| (way.face == Face::Original).then(fused).flatten())
}

/// CR 118.8c: nobody has to cast a spell if that costs a card of a certain kind from a hidden zone. Java:
/// `PlayEffect`.
pub(crate) fn may_be_declined(rules: &CardRules, way: Way, terms: &Terms) -> bool {
    let certain = |what: &What| match what {
        What::Cards(f) | What::OnTop(f) | What::Named(f, _) | What::OneType(f) | What::InZones(_, f) => {
            *f != Filter::any_card()
        }
        What::LikeColored => true,
        What::Set(..) => true,
        What::Random => false,
        What::Source | What::This(_) | What::Hand | What::LastDrawn | What::All => true,
    };
    let parts = plain_cost(rules, way, Some(terms)).parts;
    parts.iter().any(|p| matches!(&p.pay, Pay::Discard(what) | Pay::Reveal(_, what) if certain(what)))
}

/// Whether its mana value depends on an X.
fn costs_x(spell: &Snap) -> bool {
    spell.rules.mana_cost.as_ref().is_some_and(|m| m.symbols.contains(&ManaSymbol::X))
}

/// The same spell with only such targets.
fn aimed_at(spell: &Arc<Effect>, f: &Filter) -> Arc<Effect> {
    let mut out = Effect::clone(spell);
    if let Some(target) = &mut out.target {
        for a in &mut target.filter.0 {
            a.props.push((false, Prop::Look(Box::new(Look::Fits(f.clone())))));
        }
    }
    Arc::new(out)
}

/// What casting a spell costs without anything optional. `rules` are those of the face the card shows.
fn plain_cost(rules: &CardRules, way: Way, terms: Option<&Terms>) -> Cost {
    if let Some(added) = way.alt.map(|i| &rules.ways[i]).filter(|w| w.pays.is_more()) {
        return plain_cost(rules, Way { alt: None, ..way }, terms).and(&added.cost);
    }
    let (mut cost, printed) = match way.alt {
        // an effect replaces the mana, and everything else still has to be paid
        _ if terms.is_some_and(|t| t.price != Price::Usual) => {
            let mut cost = way.alt.map_or_else(|| rules.extra_cost.clone(), |i| rules.ways[i].cost.clone());
            (cost.mana, cost.x) = (ManaCost::default(), None);
            if let Some(Terms { price: Price::Instead(other), .. }) = terms {
                cost = other.and(&cost);
            }
            (cost, None)
        }
        Some(i) if rules.ways[i].pays == Pays::WithExtras => (rules.ways[i].cost.and(&rules.extra_cost), None),
        Some(i) => {
            // what the spell itself takes off or adds goes with the spell
            let mut cost = rules.ways[i].cost.clone();
            cost.less.extend(rules.extra_cost.less.iter().cloned());
            cost.more.extend(rules.extra_cost.more.iter().cloned());
            (cost, None)
        }
        None => (rules.extra_cost.clone(), rules.cast_for.as_ref().or(rules.mana_cost.as_ref())),
    };
    if let Some(mana) = printed {
        cost.add(&Cost { mana: mana.clone(), ..Cost::default() }, true);
    }
    if let Some(raise) = terms.and_then(|t| t.raise.as_ref()) {
        cost.add(raise, true);
    }
    cost.spend_as = terms.and_then(|t| t.spend_as);
    cost.less.extend(terms.and_then(|t| t.less.clone()).map(|n| (n, None)));
    cost
}

/// The same with these extras, for each thing that can be paid in addition. `rules` are those of the
/// face it is cast as.
fn spell_costs(listed: &CardRules, rules: &CardRules, way: Way, extras: Extras, terms: Option<&Terms>) -> Vec<Cost> {
    // `GameActionUtil.getAdditionalCostSpell` makes a copy of the spell for each of several costs, and
    // `SpellAbility.copy` only keeps the parameters from the script. So the `RaiseCost` that the permission to
    // cast it has put there is lost, for people too: Into the Pit asks for no sacrifice then
    let kept = terms.cloned().map(|t| Terms { raise: t.raise.filter(|_| rules.one_of.is_empty()), ..t });
    let mut cost = plain_cost(listed, way, kept.as_ref());
    for (i, (extra, more)) in rules.optional.iter().enumerate() {
        // it is on the list as often as it is offered
        if rules.optional[..i].iter().any(|(e, _)| e == extra) {
            continue;
        }
        let times = extras.get(*extra);
        // what is named there is not how often it is paid
        for _ in 0..if *extra == Extra::CasualtyX { times.min(1) } else { times } {
            let own_mana = cost.own_mana;
            cost.add(more, true);
            // replicate for the mana cost of the card
            if more.own_mana {
                cost.own_mana = own_mana;
                cost.add(&Cost { mana: rules.mana_cost.clone().unwrap_or_default(), ..Cost::default() }, true);
            }
        }
    }
    if rules.one_of.is_empty() {
        return vec![cost];
    }
    rules.one_of.iter().map(|(_, more)| cost.and(more)).collect()
}

/// What a cost is, in words for people. `None` if there are none for it.
fn said_cost(cost: &Cost) -> Option<String> {
    crate::describe::cost_words(cost, &|_| None)
}

/// The words of several costs, a line each, empty for one that has none.
fn lines<'a>(costs: impl Iterator<Item = &'a Cost>) -> Option<String> {
    Some(costs.map(|c| said_cost(c).unwrap_or_default()).collect::<Vec<_>>().join("\n"))
}

/// With everything on the list that makes a spell cost less.
fn all_discounts(extras: Extras, list: &[(Extra, Cost)]) -> Extras {
    let less = list.iter().filter(|(e, _)| matches!(e, Extra::Reduce(_)));
    less.fold(extras, |all, (e, _)| all.with(*e, all.get(*e) + 1))
}

/// Whether what is legal depends on what earlier parts of the spell or ability target.
fn depends_on_targets(spec: &TargetSpec) -> bool {
    use crate::rules::Defined as D;
    fn refers(d: &D) -> bool {
        match d {
            D::Targets | D::AllTargets | D::ParentTargets => true,
            D::Now(d) | D::ControllerOf(d) | D::OwnerOf(d) | D::HostOf(d) | D::AttachmentsOf(d) | D::Where(d, _) => {
                refers(d)
            }
            D::All(list) => list.iter().any(refers),
            _ => false,
        }
    }
    fn whose(w: &Whose) -> bool {
        match w {
            Whose::Defined(d) => refers(d),
            // a player who has to be one that something targeted before has dealt combat damage to, for one
            Whose::Matching(f) => filter(f),
        }
    }
    fn filter(f: &Filter) -> bool {
        f.0.iter().flat_map(|a| &a.props).any(|(_, p)| match p {
            Prop::ControlledBy(w) | Prop::OwnedBy(w) => whose(w),
            Prop::In(d) => refers(d),
            Prop::Shares(_, Some(d)) => refers(d),
            Prop::AttachedTo(w) => whose(w),
            Prop::Look(look) => look.about().is_some_and(refers),
            Prop::Fact(Fact::Blocking(d) | Fact::SameController(d) | Fact::AttachedBy(d) | Fact::Attacking(d)) => {
                refers(d)
            }
            Prop::Fact(Fact::HitThisCombatBy(d)) => refers(d),
            _ => false,
        })
    }
    let related = |l: &TargetLimit| matches!(l, TargetLimit::PowerUpTo | TargetLimit::ManaValueUpTo);
    spec.limits.iter().any(|l| related(l) || matches!(l, TargetLimit::ControllerIn(d) if refers(d)))
        || filter(&spec.filter)
}

/// A rough name for what a filter wants.
fn describe(f: &Filter) -> String {
    let names = f.0.iter().map(|a| match &a.base {
        Base::Any => "any target".to_owned(),
        Base::Core(t) => t.name().to_lowercase(),
        Base::Super(t) => t.name().to_lowercase(),
        Base::Sub(t) => t.clone(),
        base => format!("{base:?}").to_lowercase(),
    });
    names.collect::<Vec<_>>().join(" or ")
}

/// How a spell is cast when it is not the usual way: " with flashback", " for X=3", " without paying its mana cost".
fn cast_how<'a>(s: Say<'a>, alt: Option<Alt>, x: Option<i32>, free: bool, aimed: &[Target]) -> Say<'a> {
    let how = alt.and_then(|alt| {
        Some(match alt {
            Alt::Flashback => " with flashback",
            Alt::Foretold => " from foretell",
            Alt::Escape => " with escape",
            Alt::Overload => " with overload",
            Alt::Evoke => " with evoke",
            Alt::Dash => " with dash",
            Alt::Blitz => " with blitz",
            Alt::Madness => " with madness",
            Alt::Disturb => " with disturb",
            Alt::Bestow => " with bestow",
            Alt::Retrace => " with retrace",
            Alt::Harmonize => " with harmonize",
            Alt::Prototype => " as a prototype",
            Alt::Cleave => " with cleave",
            Alt::Surge => " with surge",
            Alt::Spectacle => " with spectacle",
            Alt::Prowl => " with prowl",
            Alt::Emerge => " with emerge",
            Alt::Awaken => " with awaken",
            Alt::Entwine => " with entwine",
            Alt::Buyback => " with buyback",
            Alt::Plotted => " from plot",
            Alt::Freerunning => " with freerunning",
            Alt::Impending => " with impending",
            Alt::Warp => " with warp",
            _ => return None,
        })
    });
    let s = if let Some(how) = how { s.t(how) } else { s };
    let s = if let Some(x) = x { s.text(format!(" for X={x}")) } else { s };
    let s = if free { s.t(" without paying its mana cost") } else { s };
    s.aimed(aimed)
}
