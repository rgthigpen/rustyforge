//! Characteristics of permanents, and everything that asks about them: filters and amounts.

use std::sync::Arc;

use forge_cards::editions::Border;
use forge_cards::mana::Colors;
use forge_cards::script::Layout;
use forge_cards::{CoreType, Supertype};

use crate::filters::Fact;
use crate::poison::poison;
use crate::quirks::Quirk;
use crate::replace::{Attempt, What};
use crate::rules::Alt;
use crate::rules::{
    ANY_COLOR, Activated, Alternative, Amount, Base, Condition, Count, CounterKind, Defined, Effect, Event, Face,
    Filter, Fold, Group, Kw, MathOp, Measure, Milestone, OfCards, OfGiver, Op, Permit, PlayerFold, PlayerTrait, Prop,
    Shared, Spent, Static, Trait, Trigger, Whose, Zone,
};
use crate::state::{AbilityKind, CardId, Chosen, Ctx, Game, Mana, Moved, Obj, PlayerId, Root, Snap, Step, Target};
use crate::watched::{Key, SpellKind, Thing};

impl Game {
    /// A context for rules text printed on a card, outside any spell or ability.
    pub(crate) fn ctx(&self, id: CardId) -> Ctx {
        self.ctx_of(self.snap(id))
    }

    pub(crate) fn ctx_of(&self, source: Arc<Snap>) -> Ctx {
        Ctx {
            kind: AbilityKind::None,
            you: source.controller,
            x: source.x_paid,
            x_is_own: false,
            extras: source.extras,
            source,
            cause: None,
            life_lost: 0,
            targets: Vec::new(),
            parent: Vec::new(),
            this: Vec::new(),
            vars: Vec::new(),
            paid: Vec::new(),
            spent: Arc::default(),
            mode_chooser: None,
            choose: Vec::new(),
            spliced: Vec::new(),
            tapped_for_mana: false,
            mana_made: 0,
            attached: Vec::new(),
            gathered: None,
            recalled: Vec::new(),
            recalled_amount: 0,
            recalled_then: Vec::new(),
            votes: Vec::new(),
            attempt: None,
            counters_paid: 0,
            life_paid: 0,
            if_chosen: None,
            before_event: false,
            root: None,
            item: 0,
            paying: None,
        }
    }

    // --- filters ---

    pub(crate) fn matches(&self, f: &Filter, card: &Snap, ctx: &Ctx) -> bool {
        f.0.iter().any(|a| self.alternative_matches(a, card, ctx))
    }

    fn alternative_matches(&self, a: &Alternative, card: &Snap, ctx: &Ctx) -> bool {
        let types = card.types();
        let base = match &a.base {
            Base::Card => !card.effect,
            Base::Effect => card.effect,
            Base::Boon => card.effect && card.rules.name.ends_with("'s Boon"),
            Base::Emblem => card.effect && card.rules.name.starts_with("Emblem"),
            Base::Permanent => card.rules.is_permanent(),
            // Java: `Card.isSpell`, and any spell for the same word in a filter for abilities
            Base::Spell => {
                card.zone == Zone::Stack
                    || types.is(CoreType::Instant)
                    || types.is(CoreType::Sorcery)
                    || types.has_subtype("Aura") && card.zone != Zone::Battlefield
            }
            Base::Any => {
                let t = CoreType::Creature;
                card.zone == Zone::Battlefield
                    && (types.is(t) || types.is(CoreType::Planeswalker) || types.is(CoreType::Battle))
            }
            Base::Core(t) => types.is(*t),
            Base::Super(t) => types.supertypes.contains(t),
            Base::Sub(t) => types.has_subtype(t),
            // one card has this as its subtype, and Java only looks at the word
            Base::You => types.has_subtype("You"),
            Base::Player | Base::Opponent => return false,
        };
        let holds = base && a.props.iter().all(|(negated, p)| self.prop_holds(p, card, ctx) != *negated);
        // "Any" describes what can be damaged; its opposite is not a thing
        holds != a.negated
    }

    pub(crate) fn prop_holds(&self, p: &Prop, card: &Snap, ctx: &Ctx) -> bool {
        let holds = self.card_is(p, card, ctx);
        if holds {
            crate::seen::held(p);
        }
        holds
    }

    fn card_is(&self, p: &Prop, card: &Snap, ctx: &Ctx) -> bool {
        let types = card.types();
        // a copy of a spell was not cast
        let cast = || card.cast.filter(|c| !c.copied);
        let compare = |cmp: &crate::rules::Cmp, value: i32, to: &Amount| cmp.test(value, self.amount(to, ctx, &[]));
        match p {
            // Java: `CardStateProperty`, where "Nonland" can be chosen too
            Prop::ChosenType => self.chosen(ctx).types.as_ref().is_some_and(|t| match t.strip_prefix("Non") {
                Some(other) => !types.has(&(other[..1].to_uppercase() + &other[1..])),
                None => types.has(t),
            }),
            Prop::ChosenColor(any) => self.chosen(ctx).colors.is_some_and(|c| {
                let first = Colors(c.0 & c.0.wrapping_neg());
                card.rules.colors.intersects(if *any { c } else { first })
            }),
            Prop::Given(what) => {
                let any = |colors: Colors| {
                    card.rules.colors.intersects(colors) || colors == Colors::NONE && card.rules.colors == Colors::NONE
                };
                let own = || self.battlefield.iter().map(|id| self.card(*id)).filter(|c| c.controller == ctx.you);
                match what {
                    OfGiver::ColorsYouCtrl => any(own().map(|c| c.rules.colors).fold(Colors::NONE, Colors::union)),
                    OfGiver::NotIdentity => {
                        let others = |c: Colors| Colors(!c.0 & Colors::ALL.0);
                        self.commander_identity(ctx.you).is_some_and(|c| any(others(c)))
                    }
                    OfGiver::YourBasic(land) => {
                        own().any(|c| c.rules.is(CoreType::Land) && c.rules.types.has_subtype(land))
                    }
                    OfGiver::NotChosenNumber => {
                        self.chosen(ctx).number.is_some_and(|n| mana_value(card) != n)
                    }
                    OfGiver::CardColors => {
                        let colors = self.card(ctx.source.obj.id).rules.colors;
                        colors != Colors::NONE && card.rules.colors.intersects(colors)
                    }
                }
            }
            Prop::ChosenLand => self.chosen(ctx).colors.is_some_and(|c| {
                let lands = ["Plains", "Island", "Swamp", "Mountain", "Forest"];
                lands.get(c.0.trailing_zeros() as usize).is_some_and(|land| types.has_subtype(land))
            }),
            Prop::Fact(f) => self.fact_holds(f, card, ctx),
            // Java only compares ids here, so a card that went somewhere and came back is the same
            Prop::SelfCard => card.obj.id == ctx.source.obj.id,
            Prop::Other => card.obj.id != ctx.source.obj.id,
            Prop::Encoded => self.card(ctx.source.obj.id).encoded_on == Some(card.obj),
            Prop::Cycles => card.rules.activated.iter().any(|a| a.tag == crate::rules::Tag::Cycling),
            Prop::ProtectedBy(who) => card.marks.protector.is_some_and(|p| match who {
                None => self.opponents(ctx.you).contains(&p),
                Some(d) => self.defined_players(d, ctx, &[]).contains(&p),
            }),
            Prop::EntersNow => self.entering.contains(&card.obj.id),
            Prop::Haunted => self.card(ctx.source.obj.id).haunting == Some(card.obj),
            Prop::Suspended => {
                let time = CounterKind::Named("TIME".into());
                card.zone == Zone::Exile && card.rules.has_suspend && card.counters(&time) > 0
            }
            Prop::SharesOwner => card.owner == ctx.source.owner,
            Prop::Strictly => card.obj == ctx.source.obj,
            Prop::YouControl => card.controller == ctx.you,
            Prop::YouDontControl => card.controller != ctx.you,
            Prop::YouOwn => card.owner == ctx.you,
            Prop::YouDontOwn => card.owner != ctx.you,
            Prop::IsYou
            | Prop::IsOpponent
            | Prop::OwnsSource
            | Prop::ControlsSource
            | Prop::Controls(..)
            | Prop::LifeTotal(..)
            | Prop::Is(_)
            | Prop::ActivePlayer
            | Prop::HasCardsIn(_)
            | Prop::Player(_)
            | Prop::Descended
            | Prop::HasPoison(_) => false,
            Prop::SharesMostCommonColor => card.rules.colors.intersects(self.most_common_colors()),
            Prop::FitsSpell(d) => self.fits_targets_of(d, card, ctx),
            Prop::SharesMadeColor => {
                let made = ctx.cause.as_ref().map_or(0, |c| c.made) & crate::rules::ANY_COLOR;
                card.rules.colors.intersects(Colors(made))
            }
            Prop::MostCommonColor(c) => c.intersects(self.most_common_colors()),
            Prop::Monarch | Prop::Initiative | Prop::Ventured | Prop::Blessed | Prop::Noted(_) | Prop::Attacked => {
                false
            }
            Prop::Tributed => card.marks.tributed,
            Prop::Paired => self.pair_of(card.obj.id).is_some(),
            Prop::PairedWithSource => self.pair_of(card.obj.id) == Some(ctx.source.obj.id),
            Prop::Toxic => card.rules.toxic() > 0,
            Prop::SingleTarget => {
                let targets = |s: &crate::state::StackItem| s.steps.iter().map(|s| s.targets.len()).sum::<usize>();
                self.stack.iter().any(|s| s.spell == Some(card.obj.id) && targets(s) == 1)
            }
            Prop::Gifted => card.marks.gift.is_some(),
            Prop::RingBearer => card.marks.ring_bearer,
            Prop::Makes(kinds) => kinds & self.mana_made_by(card.obj.id) != 0,
            Prop::ActivatedForMana(mana) => {
                // an ability that triggers on mana and makes more is one of mana too
                let more = |t: &Arc<Trigger>| {
                    matches!(t.event, Event::TappedForMana { .. } | Event::ManaAdded { .. })
                        && t.effect.chain().any(|e| matches!(e.op, Op::Mana(_)))
                };
                card.rules.activated.iter().any(|a| a.is_mana == *mana) || *mana && card.rules.triggers.iter().any(more)
            }
            Prop::Saddled => card.marks.saddled.times > 0,
            Prop::Suspected => card.marks.suspected,
            Prop::Solved => card.marks.solved,
            Prop::Harnessed => card.marks.harnessed,
            p @ (Prop::CrewedThisTurn | Prop::SaddledThisTurn | Prop::CrewedBySource) => self.rode(p, card, ctx),
            Prop::Remembered => self.remembers(ctx, Target::Card(card.obj)),
            Prop::ChosenPlayer | Prop::Seat(_) => false,
            Prop::ChosenCard(strict) => {
                self.chosen(ctx).cards.iter().any(|o| o.id == card.obj.id && (!strict || o.stay == card.obj.stay))
            }
            Prop::Recalled => ctx.recalled.iter().any(|t| matches!(t, Target::Card(o) if *o == card.obj)),
            Prop::EffectSource => {
                self.card(ctx.source.obj.id).effect_of.as_ref().is_some_and(|s| s.obj.id == card.obj.id)
            }
            Prop::Core(t) => types.is(*t),
            Prop::Super(t) => types.supertypes.contains(t),
            Prop::Sub(t) => types.has_subtype(t),
            Prop::Color(c) => card.rules.colors.intersects(*c),
            Prop::SourceColor(c) => {
                card.rules.colors.intersects(*c) && !self.is_odd(crate::quirks::Quirk::ColorlessSource, Some(card), None)
            }
            Prop::Colorless => card.rules.colors == Colors::NONE,
            Prop::Multicolor => card.rules.colors.count() > 1,
            Prop::Monocolor => card.rules.colors.count() == 1,
            Prop::Kw(k) => card.now.kws.has(*k),
            Prop::DefenderControls => self.defender_of(&ctx.source) == Some(card.controller),
            Prop::Tapped => card.tapped,
            Prop::Token => card.token || self.card(card.obj.id).token_card,
            Prop::CopiedSpell => card.cast.is_some_and(|c| c.copied),
            Prop::Attacking => card.attacking,
            Prop::Blocking => card.blocking,
            Prop::Kicked => card.extras.times_kicked() > 0,
            Prop::Paid(extra) => card.extras.get(*extra) > 0,
            Prop::NewSinceUpkeep => card.new_since_upkeep,
            Prop::Unblocked => card.unblocked,
            Prop::ChosenMode(mode) => {
                self.is_current(card.obj) && self.card(card.obj.id).chosen.mode.as_ref() == Some(mode)
            }
            Prop::Historic => is_historic(types),
            Prop::HasSourceAttached => ctx.source.attached_to == Some(card.obj.id),
            Prop::Enchanted => {
                card.attachments.map_or_else(|| self.has_attached(card.obj.id, "Aura"), |(enchanted, _)| enchanted)
            }
            Prop::Equipped => {
                card.attachments.map_or_else(|| self.has_attached(card.obj.id, "Equipment"), |(_, equipped)| equipped)
            }
            Prop::EnteredThisTurn => card.entered_this_turn,
            Prop::Commander => card.commander,
            Prop::InZone(zone) => card.zone == *zone,
            Prop::Power(cmp, to) => compare(cmp, card.now.power, to),
            Prop::Toughness(cmp, to) => compare(cmp, card.now.toughness, to),
            Prop::ManaValue(cmp, to) => compare(cmp, mana_value(card), to),
            Prop::Counters(kind, cmp, n) => cmp.test(card.counters(kind), *n),
            Prop::HasCounters => !card.counters.is_empty(),
            Prop::BackSide => card.rules.face == Face::Backside,
            // Java asks the card itself here, not what it is a copy of
            Prop::Transformed => {
                let layout = self.card(card.obj.id).whole.layout;
                card.rules.face == Face::Backside && matches!(layout, Layout::Transform | Layout::Modal)
            }
            Prop::DoubleFaced => {
                let layout = self.card(card.obj.id).whole.layout;
                matches!(layout, Layout::Transform | Layout::Modal | Layout::Meld)
            }
            Prop::CanTransform => {
                matches!(self.card(card.obj.id).whole.layout, Layout::Transform | Layout::Modal)
            }
            // Java looks for the name that it has now, which only matters if something gives it another one
            Prop::FirstIn(code) => {
                !card.rules.name.is_empty() && card.rules.printed.first.as_deref().is_none_or(|first| first == code)
            }
            Prop::CouldAttack => self.could_attack_too(card.obj.id),
            Prop::CanBeBeamedUp => {
                // only Scotty gives this to other cards, and only he knows who gave it
                let own = self.card(ctx.source.obj.id).printed.ways.iter().any(|w| w.alt == Alt::BeamMeUp);
                !self.is_odd(Quirk::StaysWhenBeamed, Some(card), None)
                    && (own || !self.is_odd(Quirk::StaysWhenItBeams, Some(card), None))
            }
            Prop::Border(border) => {
                let black = card.rules.is(CoreType::Land) && card.types().supertypes.contains(&Supertype::Basic);
                *border == if black { Border::Black } else { card.rules.printed.border }
            }
            Prop::AdventureCard => card.rules.layout == Layout::Adventure,
            Prop::Prepared => card.prepared,
            Prop::WasCast => cast().is_some(),
            Prop::CastFrom { zone, yours, by_you } => cast().is_some_and(|c| {
                let whose = yours.is_none_or(|y| card.owner == if y { ctx.you } else { card.controller });
                c.from == *zone && whose && (!by_you || c.by == ctx.you)
            }),
            Prop::Foretold => card.foretold,
            Prop::CastByYou => cast().is_some_and(|c| c.by == ctx.you),
            Prop::Keyword(k) => card.rules.named.iter().any(|have| have.name.starts_with(k)),
            Prop::FaceDown => card.rules.face.is_down(),
            Prop::CastThanksToSource => cast().is_some_and(|c| match c.way.permit {
                Some(Permit::Static(id, _)) => id == ctx.source.obj.id,
                _ => false,
            }),
            Prop::CastFor(alt) => card.cast.and_then(|c| c.alt) == Some(*alt),
            Prop::ControlledBy(w) => self.is_one_of(w, card.controller, ctx),
            Prop::OwnedBy(w) => self.is_one_of(w, card.owner, ctx),
            Prop::AttachedTo(w) if card.marks.enchants.is_some() => {
                card.marks.enchants.is_some_and(|p| self.is_one_of(w, p, ctx))
            }
            // Java takes it off the card that arrives elsewhere, and the one that has left still knows it
            Prop::AttachedTo(w)
                if **w == Whose::Defined(Defined::Source)
                    && self.known(ctx.source.obj).is_some_and(|s| {
                        !self.is_current(s.obj) && s.attached.contains(&card.obj.id)
                    }) =>
            {
                true
            }
            Prop::AttachedTo(w) => card.attached_to.is_some_and(|to| match &**w {
                Whose::Matching(f) => self.matches(f, &self.snap(to), ctx),
                Whose::Defined(d) => {
                    self.defined(d, ctx, &[]).iter().any(|t| matches!(t, Target::Card(o) if o.id == to))
                }
            }),
            Prop::In(d) => {
                self.defined(d, ctx, &[]).iter().any(|t| matches!(t, Target::Card(o) if o.id == card.obj.id))
            }
            Prop::About(d, f) => {
                // Java keeps the card that triggered as it was
                let then = ctx.cause.as_ref().and_then(|c| c.card.clone()).filter(|_| *d == Defined::TriggerCard);
                let source = then.or_else(|| {
                    self.defined(d, ctx, &[]).into_iter().find_map(|t| match t {
                        Target::Card(o) => self.known(o).or_else(|| Some(self.snap(o.id))),
                        Target::Player(_) | Target::Ability(_) => None,
                    })
                });
                source.is_some_and(|source| self.matches(f, card, &Ctx { source, ..ctx.clone() }))
            }
            Prop::ExiledWithSource => card.exiled_with.is_some_and(|with| with == ctx.source.obj && !self.is_lent(ctx)),
            // the permanent that a spell becomes has moved once more
            Prop::SameCast => {
                let (a, b) = (card, &ctx.source);
                a.cast.is_some() && b.cast.is_some() && a.obj.id == b.obj.id && a.obj.stay.abs_diff(b.obj.stay) <= 1
            }
            Prop::CastThisTurn => self.cast_this_turn.iter().any(|s| s.obj.id == card.obj.id),
            Prop::Enchants(f) => card.rules.enchant.as_ref() == Some(f),
            Prop::Landwalk(walk) => card.rules.statics.iter().any(
                |s| matches!(&**s, crate::rules::Static::Guard(crate::protection::Guard::Landwalk { name, .. }) if name == walk),
            ),
            Prop::ExiledWithEffectSource => {
                let from = self.card(ctx.source.obj.id).effect_of.as_ref();
                from.is_some_and(|s| card.exiled_with == Some(s.obj))
            }
            Prop::Named(n) => card.rules.is_called(n),
            Prop::Shares(what, None) => shares(*what, card, &ctx.source),
            Prop::Shares(what, Some(d)) => {
                let cards = self.defined(d, ctx, &[]).into_iter().filter_map(|t| match t {
                    Target::Card(o) => self.known(o),
                    Target::Player(_) | Target::Ability(_) => None,
                });
                cards.into_iter().any(|c| shares(*what, card, &c))
            }
            Prop::SharesWithAny(what, zone, f) => {
                self.find(*zone, f, ctx).into_iter().any(|id| shares(*what, card, &self.snap(id)))
            }
            Prop::TopLibrary => self.player(card.owner).library.first() == Some(&card.obj.id),
            Prop::TopGraveyard => self.player(card.owner).graveyard.last() == Some(&card.obj.id),
            Prop::EnteredFrom(z) => card.entered_this_turn && card.came_from == Some(*z),
            Prop::Milled => card.entered_this_turn && card.how == Some(Moved::Milled),
            Prop::Discarded => card.entered_this_turn && card.how == Some(Moved::Discarded),
            Prop::Surveilled => card.entered_this_turn && card.how == Some(Moved::Surveilled),
            Prop::HasBasicLandType => BASIC_LANDS.iter().any(|t| types.has_subtype(t)),
            Prop::HasXCost => {
                let x = forge_cards::mana::ManaSymbol::X;
                card.rules.mana_cost.as_ref().is_some_and(|m| m.symbols.contains(&x))
            }
            Prop::PermanentCard => card.rules.is_permanent(),
            Prop::Look(look) => self.looks(look, card, ctx),
        }
    }

    fn is_one_of(&self, whose: &Whose, p: PlayerId, ctx: &Ctx) -> bool {
        match whose {
            Whose::Matching(f) => self.player_matches(f, p, ctx),
            Whose::Defined(d) => self.defined(d, ctx, &[]).contains(&Target::Player(p)),
        }
    }

    pub(crate) fn player_matches(&self, f: &Filter, p: PlayerId, ctx: &Ctx) -> bool {
        f.0.iter().any(|a| {
            let base = match a.base {
                // damage can go to any player
                Base::Player | Base::Any => true,
                Base::You => p == ctx.you,
                Base::Opponent => p != ctx.you,
                _ => return false,
            };
            let props = a.props.iter().all(|(negated, prop)| {
                let holds = match prop {
                    Prop::IsYou => p == ctx.you,
                    Prop::Fact(Fact::DealtDamageThisTurn) => self.player(p).damage_taken > 0,
                    Prop::Fact(Fact::LostLife) => self.player(p).life_lost > 0,
                    Prop::Fact(Fact::Criminal) => self.player(p).crimes > 0,
                    Prop::IsOpponent => p != ctx.you,
                    Prop::Remembered => self.remembers(ctx, Target::Player(p)),
                    Prop::ChosenPlayer => self.chosen(ctx).player == Some(p),
                    Prop::Seat(n) => p.0 == *n,
                    Prop::OwnsSource => ctx.source.owner == p,
                    Prop::ControlsSource => ctx.source.controller == p,
                    Prop::Controls(f, cmp, n) => {
                        let mut own = self.find(Zone::Battlefield, f, ctx);
                        own.retain(|id| self.card(*id).controller == p);
                        cmp.test(len(&own), self.amount(n, ctx, &[]))
                    }
                    Prop::LifeTotal(cmp, n) => cmp.test(self.player(p).life, self.amount(n, ctx, &[])),
                    Prop::Is(d) => self.defined(d, ctx, &[]).contains(&Target::Player(p)),
                    Prop::ActivePlayer => p == self.active,
                    Prop::Monarch => self.monarch == Some(p),
                    Prop::Initiative => self.initiative == Some(p),
                    Prop::Ventured => self.player(p).ventured > 0,
                    Prop::Noted(name) => self.has_noted(p, name, ctx.source.obj.id),
                    Prop::Fact(Fact::Compared { what, than, cmp, by }) => {
                        let than = self.defined_players(than, ctx, &[]).first().copied();
                        let mine = self.owned(what, p, ctx);
                        than.is_some_and(|q| cmp.test(mine, self.owned(what, q, ctx).saturating_add(*by)))
                    }
                    Prop::Fact(Fact::AttackedBySource) => {
                        let hit = |(s, t): &(Arc<Snap>, Target)| s.obj == ctx.source.obj && *t == Target::Player(p);
                        self.attacked_this_turn.iter().any(hit)
                    }
                    Prop::Fact(Fact::PlayerIs { what, cmp, to }) => {
                        cmp.test(self.player_trait(what, p, ctx), self.amount(to, ctx, &[]))
                    }
                    Prop::Fact(Fact::HitThisCombatBy(by)) => {
                        let from = self.defined_cards(by, ctx, &[]);
                        let hits =
                            &self.combat_damage_this_turn[self.combat_mark.min(self.combat_damage_this_turn.len())..];
                        hits.iter().any(|(s, t, _)| *t == Target::Player(p) && from.iter().any(|o| o.id == s.obj.id))
                    }
                    Prop::Fact(Fact::HitBy { by, cmp, n }) => {
                        // Java counts how often, not how many
                        let hits = self.combat_damage_this_turn.iter().filter(|(_, t, _)| *t == Target::Player(p));
                        let hits = hits.filter(|(s, ..)| self.matches(by, s, ctx)).count() as i32;
                        cmp.test(hits, self.amount(n, ctx, &[]))
                    }
                    Prop::Fact(Fact::Holds { zone, what, cmp, n }) => {
                        let found = self.find(*zone, what, ctx).into_iter().filter(|id| self.is_in_zone_of(*id, p));
                        cmp.test(found.count() as i32, self.amount(n, ctx, &[]))
                    }
                    Prop::Fact(Fact::MostCardsInHand) => {
                        // Java: `withMostCardsInHand` is the first of those, and nobody if no hand has any
                        let hand = |q: PlayerId| self.player(q).hand.len();
                        let most = self.alive().into_iter().map(hand).max().filter(|n| *n > 0);
                        self.alive().into_iter().find(|q| Some(hand(*q)) == most) == Some(p)
                    }
                    Prop::Fact(Fact::MostLife) => {
                        self.alive().into_iter().all(|q| self.player(q).life <= self.player(p).life)
                    }
                    Prop::Fact(Fact::OpponentOf(d)) => self.defined_players(d, ctx, &[]).into_iter().all(|q| q != p),
                    Prop::Attacked => self.combat.as_ref().is_some_and(|c| c.attacked.contains(&p)),
                    Prop::Blessed => self.player(p).standing.blessed,
                    Prop::HasPoison(n) => self.count_on(Target::Player(p), &poison()) >= *n,
                    Prop::Descended => self.player_trait(&PlayerTrait::Descended, p, ctx) > 0,
                    Prop::HasCardsIn(z) => self.cards_of(p, *z) > 0,
                    Prop::Player(what) => self.player_is(p, what, ctx),
                    _ => false,
                };
                if holds {
                    crate::seen::held(prop);
                }
                holds != *negated
            });
            (base && props) != a.negated
        })
    }

    /// Whether a player, or a card as it last was, matches.
    pub(crate) fn target_matches(&self, f: &Filter, t: Target, ctx: &Ctx) -> bool {
        match t {
            Target::Player(p) => self.player_matches(f, p, ctx),
            Target::Card(o) => self.known(o).is_some_and(|s| self.matches(f, &s, ctx)),
            Target::Ability(_) => false,
        }
    }

    /// Matching cards, only those of certain players if `whose` is given.
    pub(crate) fn find_of(
        &self,
        zone: Zone,
        whose: &Option<Defined>,
        f: &Filter,
        ctx: &Ctx,
        steps: &[Step],
    ) -> Vec<CardId> {
        let mut found = self.find(zone, f, ctx);
        if let Some(whose) = whose {
            let players = self.defined_players(whose, ctx, steps);
            found.retain(|id| players.contains(&self.card(*id).controller));
        }
        found
    }

    /// Like [`Game::find_of`], but everyone's cards if `whose` turns out to be no player at all.
    /// Destroying and damaging work like that; a spell can target a creature to compare with.
    pub(crate) fn find_of_any(
        &self,
        zone: Zone,
        whose: &Option<Defined>,
        f: &Filter,
        ctx: &Ctx,
        steps: &[Step],
    ) -> Vec<CardId> {
        let nobody = whose.as_ref().is_some_and(|w| self.defined_players(w, ctx, steps).is_empty());
        self.find_of(zone, if nobody { &None } else { whose }, f, ctx, steps)
    }

    /// Matching cards to be counted. What replaces an event does not see what the event has moved so
    /// far. Java: `AbilityUtils.xCount` with `getLastStateBattlefield` and `getLastStateGraveyard`.
    pub(crate) fn present(&self, zone: Zone, f: &Filter, ctx: &Ctx) -> Vec<Arc<Snap>> {
        self.at_rest(|g| g.present_now(zone, f, ctx))
    }

    fn present_now(&self, zone: Zone, f: &Filter, ctx: &Ctx) -> Vec<Arc<Snap>> {
        // what a replacement counts in a graveyard while something resolves is what was there as it began, also if
        // that same replacement has taken cards out since (Forbidden Crypt: recordings `rec-unused5`, game 182)
        if let Some(then) = self.graves_then.as_ref().filter(|_| zone == Zone::Graveyard && ctx.before_event) {
            let then = then.iter().map(|o| if self.is_current(*o) { Some(self.snap(o.id)) } else { self.known(*o) });
            return then.flatten().filter(|c| self.matches(f, c, ctx)).collect();
        }
        let moved = match &self.open_batch {
            Some(batch) if ctx.before_event && matches!(zone, Zone::Battlefield | Zone::Graveyard) => &batch.moved[..],
            _ => &[],
        };
        let here = self.cards_in(zone).into_iter().filter(|id| !self.is_ruled_out(*id, f, ctx)).map(|id| self.snap(id));
        let here = here.filter(|c| !moved.iter().any(|(_, new, _)| *new == c.obj));
        let gone = moved.iter().filter(|(old, ..)| old.zone == zone).map(|(old, ..)| Arc::clone(old));
        here.chain(gone).filter(|c| self.matches(f, c, ctx)).collect()
    }

    pub(crate) fn find(&self, zone: Zone, f: &Filter, ctx: &Ctx) -> Vec<CardId> {
        let fits = |id: &CardId| !self.is_ruled_out(*id, f, ctx) && self.matches(f, &self.look(*id), ctx);
        self.cards_in(zone).into_iter().filter(fits).collect()
    }

    /// Whether a card surely does not match, as far as that can be seen without a copy of it. Only what
    /// `alternative_matches` would look at first.
    pub(crate) fn is_ruled_out(&self, id: CardId, f: &Filter, ctx: &Ctx) -> bool {
        let types = &self.card(id).rules.types;
        f.0.iter().all(|a| {
            let other = match &a.base {
                Base::Core(t) => !types.is(*t),
                Base::Super(t) => !types.supertypes.contains(t),
                Base::Sub(t) => !types.has_subtype(t),
                _ => false,
            };
            let itself = matches!(a.props.first(), Some((false, Prop::SelfCard)));
            !a.negated && (other || itself && id != ctx.source.obj.id)
        })
    }

    // --- amounts ---

    pub(crate) fn all_hold(&self, conditions: &[Condition], ctx: &Ctx) -> bool {
        self.all_hold_in(conditions, ctx, &[])
    }

    pub(crate) fn all_hold_in(&self, conditions: &[Condition], ctx: &Ctx, steps: &[Step]) -> bool {
        conditions.iter().all(|c| c.cmp.test(self.amount(&c.value, ctx, steps), self.amount(&c.to, ctx, steps)))
    }

    /// Evaluates an amount. `steps` are the effects up to and including the current one, whose
    /// targets the amount may refer to.
    pub(crate) fn amount(&self, a: &Amount, ctx: &Ctx, steps: &[Step]) -> i32 {
        match a {
            Amount::Fixed(n) => *n,
            Amount::Count(c) => self.count(c, ctx, steps),
            // Java: `AbilityUtils.calculateAmount`. Without anything that was paid it stops looking
            Amount::Math(value, _)
                if matches!(&**value, Amount::Count(c) if matches!(**c, Count::PaidWith(how, _)
                    if ctx.paid.iter().all(|(paid, _)| *paid != how))) =>
            {
                0
            }
            Amount::Math(value, ops) => ops.iter().fold(self.amount(value, ctx, steps), |n, op| {
                let eval = |a: &Amount| self.amount(a, ctx, steps);
                match op {
                    MathOp::Plus(b) => n.saturating_add(eval(b)),
                    MathOp::Minus(b) => n.saturating_sub(eval(b)),
                    MathOp::From(b) => eval(b).saturating_sub(n),
                    MathOp::Times(b) => n.saturating_mul(eval(b)),
                    MathOp::HalfUp => n.div_euclid(2) + n.rem_euclid(2),
                    MathOp::HalfDown => n.div_euclid(2),
                    MathOp::Max(b) => n.min(eval(b)),
                    MathOp::Min(b) => n.max(eval(b)),
                    MathOp::DivideUp(b) => match eval(b) {
                        0 => 0,
                        b => n / b + i32::from(n % b != 0),
                    },
                    MathOp::DivideDown(b) => n.checked_div(eval(b)).unwrap_or(0),
                    MathOp::Remainder(b) => n.checked_rem(eval(b)).unwrap_or(0),
                    MathOp::ThirdUp => n.div_euclid(3) + i32::from(n.rem_euclid(3) != 0),
                    MathOp::ThirdDown => n.div_euclid(3),
                    MathOp::Absolute => n.saturating_abs(),
                    MathOp::Power(m) => {
                        let m = u32::try_from(self.amount(m, ctx, steps)).unwrap_or(0);
                        n.saturating_pow(m)
                    }
                    MathOp::NotNegative => n.max(0),
                    MathOp::Negate => n.saturating_neg(),
                }
            }),
        }
    }

    fn count(&self, c: &Count, ctx: &Ctx, steps: &[Step]) -> i32 {
        let n = self.count_of(c, ctx, steps);
        if n != 0 {
            crate::seen::counted(c);
        }
        n
    }

    fn count_of(&self, c: &Count, ctx: &Ctx, steps: &[Step]) -> i32 {
        /// Mount Keralia deals damage equal to the number of pressure counters that it had as it was walked away from (CR
        /// 603.10a: leaves-the-zone abilities look back in time). Java counts what is on the plane in the planar deck,
        /// which is a new card without counters, when a plane's ability that says "when you planeswalk away from"
        /// resolves, and so it deals no damage (recordings `seed-97000`, games 157, 165 and 183)
        fn planar_now(g: &Game, source: Arc<Snap>) -> Arc<Snap> {
            // a plane that walked to itself again keeps what its ability saw (Pompeii, seed 97400, game 136)
            let back = g.card(source.obj.id).zone == Zone::PlanarDeck;
            let left = source.zone == Zone::Command && source.rules.is_planar() && !g.is_current(source.obj);
            if left && back && g.snap(source.obj.id).counters != source.counters {
                g.java_mistake("a plane that is walked away from has no counters left to count");
            }
            source
        }
        let source = || self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let players = |d: &Defined| self.defined_players(d, ctx, steps);
        let recalled = || -> Vec<Arc<Snap>> {
            let cards = ctx.recalled.iter().filter_map(|t| if let Target::Card(o) = t { self.known(*o) } else { None });
            cards.collect()
        };
        match c {
            Count::XPaid => ctx.x,
            Count::Cards(zone, f) => len(&self.present(*zone, f, ctx)),
            Count::GreatestPower(f) => {
                self.present(Zone::Battlefield, f, ctx).iter().map(|c| c.now.power).max().unwrap_or(0)
            }
            Count::Life(d) => players(d).iter().map(|p| self.player(*p).life).max().unwrap_or(0),
            Count::CardsInHand(d) => players(d).iter().map(|p| len(&self.player(*p).hand)).sum(),
            Count::SourcePower => source().now.power,
            Count::SourceToughness => source().now.toughness,
            Count::SourceCounters(kind) => planar_now(self, source()).counters(kind),
            Count::Stickers(what) => what.count(&source().stickers, source().chosen.types.as_deref()),
            Count::AllSourceCounters => planar_now(self, source()).counters.iter().map(|(_, n)| n).sum(),
            Count::TriggerCardPower => ctx
                .cause
                .as_ref()
                .and_then(|c| c.card.as_ref())
                .map_or(0, |c| self.known(c.obj).map_or(c.now.power, |k| k.now.power)),
            Count::HighestRoll => ctx.cause.as_ref().and_then(|c| c.die).map_or(0, |d| d.highest),
            Count::ScriedAway => ctx.cause.as_ref().map_or(0, |c| c.away),
            Count::TriggerAmount => ctx.cause.as_ref().map_or(0, |c| c.amount),
            Count::Remembered => {
                len(&self.memory(ctx).iter().filter(|t| matches!(t, Target::Card(_))).collect::<Vec<_>>())
            }
            Count::LifeLostThisWay => ctx.life_lost,
            Count::Recalled => len(&recalled()),
            Count::RecalledAmount => ctx.recalled_amount,
            Count::RecalledPower => recalled().iter().map(|c| c.now.power).sum(),
            Count::RecalledToughness => recalled().iter().map(|c| c.now.toughness).sum(),
            Count::RecalledManaValue => recalled().iter().map(|c| mana_value(c)).sum(),
            Count::DamageTaken(d) => players(d).iter().map(|p| self.player(*p).damage_taken).sum(),
            Count::Prevented => self.card(ctx.source.obj.id).prevented,
            Count::Shield(start) => {
                self.card(ctx.source.obj.id).shield.unwrap_or_else(|| self.amount(start, ctx, steps))
            }
            Count::Replaced => ctx.attempt.as_ref().map_or(0, |e| e.counting.unwrap_or_else(|| e.amount())),
            Count::ForAffected(a) => self.amount(a, ctx, steps),
            Count::TimesMutated => self.card(ctx.source.obj.id).times_mutated,
            Count::Var(name, otherwise) => {
                // What a token stores on itself is what it finds there. The abilities of a token that is a copy keep the
                // `CardState` of what was copied in Java, and look there for what was stored (a copy of Bell Borca,
                // Spectral Sergeant gets the number of the card that was copied) while the copy stores it on itself
                let find =
                    |stored: &[(String, i32)]| ctx.vars.iter().chain(stored).find(|(k, _)| k == name).map(|(_, n)| *n);
                let right = find(&self.chosen(ctx).vars[..]);
                if let Some(copied) = self.card(ctx.source.obj.id).copy_of {
                    let stored = match copied {
                        Some(o) if self.is_current(o) => &self.card(o.id).chosen.vars[..],
                        _ => &[],
                    };
                    if find(stored) != right {
                        self.java_mistake("a token that is a copy never finds what it has stored on itself");
                    }
                }
                match right {
                    Some(n) => n,
                    None => otherwise.as_ref().map_or(0, |a| self.amount(a, ctx, steps)),
                }
            }
            Count::Marked(what, amount) => {
                self.java_mistake(what);
                self.amount(amount, ctx, steps)
            }
            Count::Compare { a, cmp, b, yes, no } => {
                let holds = cmp.test(self.amount(a, ctx, steps), self.amount(b, ctx, steps));
                self.amount(if holds { yes } else { no }, ctx, steps)
            }
            Count::Measured(m) => self.measured_value(m, ctx, steps),
            Count::Resolved => {
                let now = steps.first().map_or(0, |s| ability_id(&s.effect));
                len(&self
                    .abilities_resolved
                    .iter()
                    .filter(|(o, id, _)| *o == ctx.source.obj && *id == now)
                    .collect::<Vec<_>>())
            }
            Count::RememberedSize => len(&self.memory(ctx)) + len(&self.chosen(ctx).numbers),
            Count::DamageDealt => {
                let by_it = self.damage_this_turn.iter().filter(|(by, ..)| *by == ctx.source.obj);
                by_it.map(|(.., n)| n).sum()
            }
            Count::RememberedNumber => self.chosen(ctx).numbers.iter().sum(),
            Count::Crimes => self.player(ctx.you).crimes,
            Count::ChosenSize => len(&self.chosen(ctx).cards),
            Count::ImprintedSize => len(&self.imprinted(ctx)),
            Count::Surveilled => self.player(ctx.you).surveilled,
            Count::Scried => self.player(ctx.you).scried,
            Count::DamageReceived => {
                let to_it = Target::Card(ctx.source.obj);
                self.damage_this_turn.iter().filter(|(_, t, _)| *t == to_it).map(|(.., n)| n).sum()
            }
            Count::ChosenToCompare => self.chosen(ctx).number.unwrap_or(i32::MIN),
            Count::ChosenNumber => self.chosen(ctx).number.unwrap_or(0),
            Count::Matching(d, f) => {
                let mut seen: Vec<Target> = Vec::new();
                let things = self.defined(d, ctx, steps).into_iter().filter(|t| {
                    let new = !seen.contains(t);
                    seen.push(*t);
                    new
                });
                len(&things.filter(|t| self.target_matches(f, *t, ctx)).collect::<Vec<_>>())
            }
            Count::Outgrown => {
                let creature = |s: &Arc<Snap>| s.types().is(CoreType::Creature);
                let moved = ctx.cause.as_ref().and_then(|c| c.moved).and_then(|o| self.known(o)).filter(creature);
                let source = Some(source()).filter(creature);
                let bigger = moved
                    .zip(source)
                    .is_some_and(|(m, s)| m.now.power > s.now.power || m.now.toughness > s.now.toughness);
                i32::from(bigger)
            }
            Count::AnyHolds(list) => {
                i32::from(list.iter().any(|c| self.all_hold_in(std::slice::from_ref(c), ctx, steps)))
            }
            // Java: `Trigger.meetsRequirementsOnTriggeredObjects`, which looks again as the ability resolves
            Count::Outspent => {
                let cast = |t: &Thing| if let Thing::Spell(s) = t { Some(s.source.spent.len() as i32) } else { None };
                let key = crate::watched::Key::SpellAbility;
                let spent = ctx.cause.as_ref().and_then(|c| c.under(key).find_map(cast));
                let host = Some(source()).filter(|s| s.types().is(CoreType::Creature));
                let more = |(n, s): (i32, Arc<Snap>)| n > s.now.power || n > s.now.toughness;
                i32::from(spent.zip(host).is_some_and(more))
            }
            Count::CombatsOver => self.combats_over,
            Count::SpellsLastTurn { by_one: false } => self.last_casts.len() as i32,
            Count::SpellsLastTurn { by_one: true } => {
                let by = |p: PlayerId| self.last_casts.iter().filter(|q| **q == p).count() as i32;
                self.alive().into_iter().map(by).max().unwrap_or(0)
            }
            Count::Leaders { hand } => {
                let has = |p: PlayerId| if *hand { self.player(p).hand.len() as i32 } else { self.player(p).life };
                let all: Vec<_> = self.alive().into_iter().map(has).collect();
                all.iter().filter(|n| Some(*n) == all.iter().max()).count() as i32
            }
            Count::IgnoredRolls => match ctx.attempt.as_ref().map(|e| &e.what) {
                Some(What::Roll(r)) => r.ignored,
                Some(What::PlanarRoll { ignore, .. }) => *ignore,
                _ => 0,
            },
            Count::Combats => i32::try_from(self.combats).unwrap_or(i32::MAX),
            Count::Unspent(kinds) => {
                let pool = &self.player(ctx.you).pool;
                pool.iter().filter(|m| kinds & (1 << m.kind) != 0).count() as i32
            }
            Count::CountersPaid => ctx.counters_paid,
            Count::YourTurn => i32::from(self.active == ctx.you),
            Count::OwnMain => i32::from(
                self.active == ctx.you && matches!(self.phase, crate::rules::Phase::Main1 | crate::rules::Phase::Main2),
            ),
            Count::Kicked(yes, no) => self.amount(if ctx.extras.times_kicked() > 0 { yes } else { no }, ctx, steps),
            Count::TimesKicked => ctx.extras.times_kicked(),
            Count::SpentToCast(what) => self.count_mana(what, &source().spent, ctx),
            Count::SpentOnThis(what) => self.count_mana(what, &ctx.spent, ctx),
            Count::AtLeast(value, n, yes, no) => {
                let enough = self.amount(value, ctx, steps) >= *n;
                self.amount(if enough { yes } else { no }, ctx, steps)
            }
            Count::Energy(d) => {
                let energy = crate::poison::energy();
                players(d).iter().map(|p| self.count_on(Target::Player(*p), &energy)).sum()
            }
            Count::Extra(extra) => ctx.extras.get(*extra),
            Count::SourceManaValue => mana_value(&source()),
            Count::SecondColor(f) => {
                let mut sizes = self.color_sizes(&self.present(Zone::Battlefield, f, ctx));
                sizes.sort_unstable();
                sizes[3]
            }
            Count::Dungeons(what) => {
                let cards: Vec<_> = self.completed_dungeons(ctx.you).iter().map(|c| &**c).collect();
                self.count_cards(what, &cards, ctx)
            }
            Count::SpellManaValue => mana_value(&ctx.source),
            // Java: `Spell.getAlternateHost` is the card with the face that is cast, if it is another one
            Count::PlayedManaValue => match ctx.source.rules.face {
                Face::LeftSplit | Face::RightSplit | Face::Backside | Face::Secondary => mana_value(&ctx.source),
                _ => mana_value(&self.as_face(ctx.source.obj.id, Face::Original)),
            },
            Count::PaidWith(how, what) => {
                let cards: Vec<_> = ctx.paid.iter().filter(|(h, _)| h == how).map(|(_, c)| &**c).collect();
                self.count_cards(what, &cards, ctx)
            }
            Count::Gifted(yes, no) => self.amount(if ctx.source.marks.gift.is_some() { yes } else { no }, ctx, steps),
            Count::LevelsGained => ctx.source.marks.levels_gained,
            Count::SourceIs(f, yes, no) => {
                self.amount(if self.matches(f, &source(), ctx) { yes } else { no }, ctx, steps)
            }
            Count::Morbid(yes, no) => self.amount(if self.creature_died { yes } else { no }, ctx, steps),
            Count::Of(group, measure) => self.measure(group, measure, ctx, steps),
            Count::MostCardName(zones, f) => {
                let cards: Vec<_> = zones.iter().flat_map(|z| self.find(*z, f, ctx)).collect();
                let same = |id: &CardId| cards.iter().filter(|o| self.name(**o) == self.name(*id)).count();
                i32::try_from(cards.iter().map(same).max().unwrap_or(0)).unwrap_or(i32::MAX)
            }
            Count::OfPlayers(fold, d, t) => {
                let values = players(d).into_iter().map(|p| self.player_trait(t, p, ctx));
                match fold {
                    PlayerFold::Sum => values.sum(),
                    // Forge starts from zero
                    PlayerFold::Highest => values.max().unwrap_or(0).max(0),
                    PlayerFold::Lowest => values.min().unwrap_or(0),
                    PlayerFold::Like(cmp, to) => {
                        let to = self.amount(to, ctx, steps);
                        i32::try_from(values.filter(|n| cmp.test(*n, to)).count()).unwrap_or(i32::MAX)
                    }
                }
            }
            Count::Reached(m) => i32::from(self.has_reached(ctx.you, *m)),
            Count::Players(d) => len(&players(d)),
            Count::During(phases) => i32::from(phases.contains(&self.phase)),
        }
    }

    fn player_trait(&self, t: &PlayerTrait, p: PlayerId, ctx: &Ctx) -> i32 {
        let player = self.player(p);
        let seen = || Ctx { you: p, ..ctx.clone() };
        match t {
            PlayerTrait::Life => player.life,
            PlayerTrait::CardsIn(z) => i32::try_from(self.cards_of(p, *z)).unwrap_or(i32::MAX),
            PlayerTrait::Valid(zones, f) => {
                let seen = seen();
                zones.iter().map(|z| len(&self.find(*z, f, &seen))).sum()
            }
            PlayerTrait::Entered { to, from, card } => {
                let group = Group::Entered { to: *to, from: *from, card: card.clone() };
                self.measure(&group, &Measure::Count, &seen(), &[])
            }
            PlayerTrait::Planeswalked(name) => {
                i32::from(player.planeswalked_to.iter().any(|id| self.card(*id).rules.name == *name))
            }
            PlayerTrait::Drawn => player.drawn,
            PlayerTrait::Discarded => player.discarded,
            PlayerTrait::LandsPlayed => i32::try_from(player.lands_played).unwrap_or(i32::MAX),
            PlayerTrait::AttractionsVisited => player.attractions_visited,
            PlayerTrait::Rolls => player.rolls,
            PlayerTrait::Speed => self.player(p).standing.speed,
            PlayerTrait::Stored => {
                let name = crate::effects::stored_for(p);
                ctx.vars.iter().chain(&self.chosen(ctx).vars).find(|(k, _)| *k == name).map_or(0, |(_, n)| *n)
            }
            PlayerTrait::Tempted => self.player(p).standing.tempted,
            PlayerTrait::Counters(kind) => self.count_on(Target::Player(p), kind),
            PlayerTrait::Descended => {
                let permanent = |c: &Snap| c.owner == p && !c.token && c.rules.is_permanent();
                let count = self.moves.iter().filter(|m| m.to == Zone::Graveyard && permanent(&m.after)).count();
                i32::try_from(count).unwrap_or(i32::MAX)
            }
            PlayerTrait::CommanderCasts => player.commanders.iter().map(|id| self.commander_casts(*id)).sum(),
            PlayerTrait::StartingLife => player.starting_life,
            PlayerTrait::TopManaValue => player.library.first().map_or(0, |id| mana_value(&self.snap(*id))),
        }
    }

    /// How many cards a player has in a zone; on the battlefield, those they control.
    pub(crate) fn cards_of(&self, p: PlayerId, zone: Zone) -> usize {
        self.cards_in(zone).into_iter().filter(|id| self.is_in_zone_of(*id, p)).count()
    }

    /// Whether a card is in this player's part of the zone it is in.
    pub(crate) fn is_in_zone_of(&self, id: CardId, p: PlayerId) -> bool {
        let c = self.card(id);
        p == if matches!(c.zone, Zone::Battlefield | Zone::Stack) { c.controller } else { c.owner }
    }

    fn has_reached(&self, p: PlayerId, m: Milestone) -> bool {
        match m {
            Milestone::Threshold => self.player(p).graveyard.len() >= 7,
            Milestone::Metalcraft => {
                let artifact =
                    |id: &&CardId| self.is_in_zone_of(**id, p) && self.card(**id).rules.is(CoreType::Artifact);
                self.battlefield.iter().filter(artifact).count() >= 3
            }
            Milestone::Delirium => {
                let cards: Vec<_> = self.player(p).graveyard.iter().map(|id| self.snap(*id)).collect();
                card_types(&cards, false) >= 4
            }
            Milestone::Monarch => self.monarch == Some(p),
            Milestone::Initiative => self.initiative == Some(p),
            Milestone::Night => self.night == Some(true),
            Milestone::MaxSpeed => self.player(p).standing.speed == crate::designations::MAX,
            Milestone::Blessing => self.player(p).standing.blessed,
            Milestone::AllBent => self.past_of(p).bends.len() >= 4,
            Milestone::EnduringStory => self.player(p).standing.storied,
            Milestone::Hellbent => self.player(p).hand.is_empty(),
            Milestone::Landfall => {
                let land = |c: &Snap| c.controller == p && c.rules.is(CoreType::Land);
                self.moves.iter().any(|m| m.to == Zone::Battlefield && land(&m.after))
            }
            Milestone::SomeRevolt => self.moves.iter().any(|m| m.from == Zone::Battlefield),
            Milestone::Revolt => self.moves.iter().any(|m| m.from == Zone::Battlefield && m.before.controller == p),
        }
    }

    /// The cards of a group, as they are or were, and how many players are in it.
    fn group(&self, group: &Group, ctx: &Ctx, steps: &[Step]) -> (Vec<Arc<Snap>>, Vec<PlayerId>) {
        match group {
            Group::Defined(d) => {
                let (mut cards, mut players) = (Vec::new(), Vec::new());
                let source = ctx.source.obj;
                let arrived = self.card(source.id).zone == Zone::Battlefield;
                if *d == Defined::Source && !self.is_current(source) && !arrived {
                    // Java looks at the card as it was last, not at what it is in the zone it went to
                    let last = self.known(source).unwrap_or_else(|| Arc::clone(&ctx.source));
                    return (vec![last], players);
                }
                // what dealt damage is a copy in Java, which a later change does not touch
                if *d == Defined::TriggerCard && ctx.cause.as_ref().is_some_and(|c| c.copies) {
                    return (self.as_they_were(d, ctx, steps), players);
                }
                for t in unique(self.defined(d, ctx, steps)) {
                    match t {
                        Target::Card(o) if *d == Defined::TargetedCards => cards.extend(self.targeted(o)),
                        Target::Card(o) => cards.extend(self.known(o)),
                        Target::Player(p) => players.push(p),
                        Target::Ability(a) => cards.extend(self.known(a.source)),
                    }
                }
                (cards, players)
            }
            Group::TriggerCard => {
                let card = ctx.cause.as_ref().and_then(|c| c.card.clone());
                (card.map(|c| self.known(c.obj).unwrap_or(c)).into_iter().collect(), Vec::new())
            }
            Group::Cards(zones, f) if zones.len() == 1 => (self.present(zones[0], f, ctx), Vec::new()),
            Group::Cards(zones, f) => {
                (zones.iter().flat_map(|z| self.find(*z, f, ctx)).map(|id| self.snap(id)).collect(), Vec::new())
            }
            Group::Entered { to, from, card } => {
                let moves = self.moves.iter().filter(|m| m.to == *to && from.is_none_or(|z| z == m.from));
                // on the battlefield it counts as what it is there, elsewhere as what it was before
                let then = moves.map(|m| if *to == Zone::Battlefield { &m.after } else { &m.before });
                (then.filter(|s| self.matches(card, s, ctx)).map(Arc::clone).collect(), Vec::new())
            }
            Group::Left(from, f) => {
                let left = self.moves.iter().filter(|m| m.from == *from && self.matches(f, &m.before, ctx));
                (left.map(|m| Arc::clone(&m.before)).collect(), Vec::new())
            }
            Group::Where(g, f) => {
                let (mut cards, mut players) = self.group(g, ctx, steps);
                cards.retain(|c| self.matches(f, c, ctx));
                players.retain(|p| self.player_matches(f, *p, ctx));
                (cards, players)
            }
        }
    }

    fn measure(&self, group: &Group, measure: &Measure, ctx: &Ctx, steps: &[Step]) -> i32 {
        let (cards, players) = self.group(group, ctx, steps);
        let value = |t: &Trait, c: &Snap| match t {
            Trait::Power => c.now.power,
            Trait::Toughness => c.now.toughness,
            Trait::ManaValue => mana_value(c),
            Trait::ManaSpent => len(&c.spent),
            Trait::Colors => c.rules.colors.count() as i32,
            Trait::Counters(kind) => c.counters(kind),
            Trait::CommanderCasts => self.commander_casts(c.obj.id),
            Trait::AllCounters => c.counters.iter().map(|(_, n)| n).sum(),
            Trait::AllTypes => {
                let types = c.types();
                let own = types.subtypes.iter().map(String::as_str).chain(creature_types(c));
                len(&own.collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>())
                    + len(&types.core)
                    + len(&types.supertypes)
            }
            Trait::StickerPower => c.stickers.iter().map(|s| s.sticker.size.0).sum(),
            Trait::StickerToughness => c.stickers.iter().map(|s| s.sticker.size.1).sum(),
            Trait::X => c.x_paid,
            Trait::Intensity => c.rules.intensity + c.intensity,
            Trait::Symbols(colors) => symbols(c, *colors),
            Trait::ChosenSymbols => symbols(c, self.chosen_colors(ctx)),
        };
        match measure {
            Measure::Count => len(&cards) + len(&players),
            Measure::Cards => len(&cards),
            Measure::Each(fold, t) => {
                let values: Vec<_> = cards.iter().map(|c| value(t, c)).collect();
                match fold {
                    Fold::Sum => values.iter().sum(),
                    Fold::Greatest => values.into_iter().max().unwrap_or(0),
                    Fold::Least => values.into_iter().min().unwrap_or(0),
                    Fold::Different => len(&unique(values)),
                }
            }
            Measure::Colors => {
                let colors = [Colors::WHITE, Colors::BLUE, Colors::BLACK, Colors::RED, Colors::GREEN];
                let there = |c: &&Colors| cards.iter().any(|s| s.rules.colors.intersects(**c));
                colors.iter().filter(there).count() as i32
            }
            Measure::Names => len(&unique(cards.iter().map(|c| &c.rules.name).collect())),
            Measure::CardTypes { permanent } => card_types(&cards, *permanent),
            Measure::BasicLandTypes => {
                let there = |t: &&&str| cards.iter().any(|c| c.types().has_subtype(t));
                BASIC_LANDS.iter().filter(there).count() as i32
            }
            Measure::CreatureTypes => len(&unique(cards.iter().flat_map(|c| creature_types(c)).collect())),
        }
    }

    fn count_mana(&self, what: &Spent, mana: &[Mana], ctx: &Ctx) -> i32 {
        let kinds = mana.iter().fold(0u8, |set, m| set | 1 << m.kind);
        match what {
            Spent::All => len(mana),
            Spent::From(f) => len(&mana.iter().filter(|m| self.matches(f, &m.source, ctx)).collect::<Vec<_>>()),
            Spent::Colors => (kinds & ANY_COLOR).count_ones() as i32,
            Spent::OfKind(kind) => len(&mana.iter().filter(|m| m.kind == usize::from(*kind)).collect::<Vec<_>>()),
            Spent::Among(set) => (kinds & set).count_ones() as i32,
        }
    }

    /// How many of these cards have each color.
    fn color_sizes(&self, cards: &[Arc<Snap>]) -> [i32; 5] {
        let mut sizes = [0; 5];
        for (i, size) in sizes.iter_mut().enumerate() {
            *size = cards.iter().filter(|c| c.rules.colors.0 & 1 << i != 0).count() as i32;
        }
        sizes
    }

    /// Java: `CardFactoryUtil.getMostProminentColors` of the battlefield. All of them if there is none.
    fn most_common_colors(&self) -> Colors {
        let cards: Vec<_> = self.battlefield.iter().map(|id| self.snap(*id)).collect();
        let sizes = self.color_sizes(&cards);
        let most = sizes.iter().copied().max().unwrap_or(0);
        Colors((0..5).filter(|i| sizes[*i] == most).fold(0, |all, i| all | 1 << i))
    }

    /// Java: `AbilityUtils.handlePaid`.
    fn count_cards(&self, what: &OfCards, cards: &[&Snap], ctx: &Ctx) -> i32 {
        match what {
            OfCards::Number => len(cards),
            OfCards::Matching(f) => len(&cards.iter().filter(|c| self.matches(f, c, ctx)).collect::<Vec<_>>()),
            OfCards::Power => cards.iter().map(|c| c.now.power).sum(),
            OfCards::TapPower => cards.iter().map(|c| self.tap_power_paid(c, ctx)).sum(),
            OfCards::Toughness => cards.iter().map(|c| c.now.toughness).sum(),
            OfCards::ManaValue => cards.iter().map(|c| mana_value(c)).sum(),
            OfCards::Counters(kind) => cards.iter().map(|c| c.counters(kind)).sum(),
            OfCards::Types => {
                let has = |t: &&CoreType| cards.iter().any(|c| c.types().is(**t));
                len(&CoreType::ALL.iter().filter(has).collect::<Vec<_>>())
            }
            OfCards::DifferentNames => different_names(&cards.iter().map(|c| &c.rules).collect::<Vec<_>>()) as i32,
            OfCards::Colors => cards.iter().map(|c| c.rules.colors.count() as i32).sum(),
        }
    }

    // --- memory ---

    /// What the source remembers. It is kept on the card itself, or on its last known copy.
    /// The source as it last was, if this is about a card that has moved since. All abilities of a
    /// card that is gone share what it remembers, as they do in Java, where the old card is still there.
    fn gone<'a>(&'a self, ctx: &'a Ctx) -> &'a Snap {
        let source = ctx.source.obj;
        let before = || self.ghosts.iter().find(|s| s.obj == source);
        self.card(source.id).last.as_ref().filter(|s| s.obj == source).or_else(before).unwrap_or(&ctx.source)
    }

    fn gone_mut<'a>(&'a mut self, ctx: &'a mut Ctx) -> &'a mut Snap {
        let source = ctx.source.obj;
        let last = self.cards[source.id.0 as usize].last.as_mut().filter(|s| s.obj == source);
        match last.or_else(|| self.ghosts.iter_mut().find(|s| s.obj == source)) {
            Some(s) => Arc::make_mut(s),
            None => Arc::make_mut(&mut ctx.source),
        }
    }

    pub(crate) fn memory(&self, ctx: &Ctx) -> Vec<Target> {
        let source = ctx.source.obj;
        let now = &self.card(source.id).remembered;
        // what is gone and remembers nothing asks what became of it
        let then = &self.gone(ctx).remembered;
        if self.is_current(source) || then.is_empty() { now.clone() } else { then.clone() }
    }

    /// What was chosen for the source, kept in the same place.
    pub(crate) fn chosen<'a>(&'a self, ctx: &'a Ctx) -> &'a Chosen {
        let source = ctx.source.obj;
        // something that enters is told while it is not there yet
        if let Some(Attempt { what: What::Move { how, .. }, affected, .. }) = ctx.attempt.as_deref()
            && *affected == Target::Card(source)
        {
            return &how.chosen;
        }
        if self.is_current(source) { &self.card(source.id).chosen } else { &self.gone(ctx).chosen }
    }

    /// The colors chosen for the source, or the one that is being tried.
    pub(crate) fn chosen_colors(&self, ctx: &Ctx) -> Colors {
        ctx.if_chosen.or(self.chosen(ctx).colors).unwrap_or_default()
    }

    pub(crate) fn chosen_mut<'a>(&'a mut self, ctx: &'a mut Ctx) -> &'a mut Chosen {
        let source = ctx.source.obj;
        if entering(ctx) {
            match ctx.attempt.as_deref_mut().map(|a| &mut a.what) {
                Some(What::Move { how, .. }) => return &mut how.chosen,
                _ => unreachable!("that is what it was asked"),
            }
        }
        if self.is_current(source) { &mut self.card_mut(source.id).chosen } else { &mut self.gone_mut(ctx).chosen }
    }

    pub(crate) fn forget(&mut self, ctx: &mut Ctx, what: Target) {
        let same = |r: &Target| match (r, &what) {
            (Target::Card(a), Target::Card(b)) => a.id == b.id,
            (a, b) => a == b,
        };
        self.card_mut(ctx.source.obj.id).remembered.retain(|r| !same(r));
        self.gone_mut(ctx).remembered.retain(|r| !same(r));
    }

    /// A card stays remembered wherever it goes.
    fn remembers(&self, ctx: &Ctx, t: Target) -> bool {
        self.memory(ctx).into_iter().any(|r| same(r, t))
    }

    /// What the source has imprinted. Kept like its memory.
    pub(crate) fn imprinted(&self, ctx: &Ctx) -> Vec<Target> {
        let source = ctx.source.obj;
        if self.is_current(source) { self.card(source.id).imprinted.clone() } else { self.gone(ctx).imprinted.clone() }
    }

    /// Changes both kinds of memory of the source, wherever it is kept.
    pub(crate) fn change_memory(&mut self, ctx: &mut Ctx, change: impl Fn(&mut Vec<Target>, &mut Vec<Target>)) {
        let source = ctx.source.obj;
        if self.is_current(source) {
            let card = self.card_mut(source.id);
            change(&mut card.remembered, &mut card.imprinted);
        } else {
            let snap = self.gone_mut(ctx);
            change(&mut snap.remembered, &mut snap.imprinted);
        }
    }

    pub(crate) fn remember(&mut self, ctx: &mut Ctx, new: impl IntoIterator<Item = Target>) {
        for t in new {
            if !self.remembers(ctx, t) {
                let source = ctx.source.obj;
                if self.is_current(source) {
                    self.card_mut(source.id).remembered.push(t);
                } else {
                    self.gone_mut(ctx).remembered.push(t);
                }
            }
        }
    }

    pub(crate) fn forget_all(&mut self, ctx: &mut Ctx) {
        self.card_mut(ctx.source.obj.id).remembered.clear();
        self.gone_mut(ctx).remembered.clear();
        self.chosen_mut(ctx).numbers.clear();
    }

    // --- references ---

    /// Java keeps the same object when a card moves to the battlefield, so a target that was put
    /// there is still the target.
    pub(crate) fn follow(&self, t: Target) -> Target {
        match t {
            Target::Card(o) if !self.is_current(o) => {
                let card = self.card(o.id);
                let arrived = card.zone == Zone::Battlefield && card.last.as_ref().is_some_and(|l| l.obj == o);
                Target::Card(if arrived { self.obj(o.id) } else { o })
            }
            t => t,
        }
    }

    pub(crate) fn defined(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<Target> {
        let cause = ctx.cause.as_deref();
        let players = |list: Vec<PlayerId>| list.into_iter().map(Target::Player).collect();
        let targeted = |steps: &[Step]| -> Vec<Target> {
            steps.iter().rev().find(|s| s.effect.target.is_some()).map_or_else(Vec::new, |s| {
                let parts = self.parts_of_targets(&s.targets);
                s.targets.iter().map(|t| self.follow(*t)).chain(parts).collect()
            })
        };
        let snap = |t: &Target| match t {
            Target::Card(o) => self.known(*o),
            Target::Player(_) | Target::Ability(_) => None,
        };
        let host = || {
            let source = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
            source.attached_to
        };
        let d_kind = d;
        match d {
            Defined::OnlyCards(d) => {
                let mut all = self.defined(d, ctx, steps);
                all.retain(|t| matches!(t, Target::Card(_)));
                all
            }
            Defined::LastField(_) => {
                self.as_they_were(d, ctx, steps).into_iter().map(|s| Target::Card(s.obj)).collect()
            }
            Defined::Source => {
                let o = ctx.source.obj;
                // CR 400.7: an ability can find its source after one move to a public zone
                let moved = Obj { stay: o.stay + 1, ..o };
                let public = matches!(self.card(o.id).zone, Zone::Graveyard | Zone::Exile | Zone::Battlefield);
                vec![Target::Card(if public && self.is_current(moved) { moved } else { o })]
            }
            Defined::You => vec![Target::Player(ctx.you)],
            Defined::Opponents => players(self.opponents(ctx.you)),
            Defined::RegisteredOpponents => players(self.player_ids().filter(|p| *p != ctx.you).collect()),
            Defined::NextTo(left) => players(vec![self.next_to(ctx.you, *left)]),
            Defined::Players => players(self.alive()),
            Defined::Targets => targeted(steps),
            Defined::AllTargets => {
                let parts = self.parts_of_targets(&ctx.targets);
                ctx.targets.iter().map(|t| self.follow(*t)).chain(parts).collect()
            }
            Defined::ReplacedCards => match ctx.attempt.as_ref().map(|e| &e.what) {
                Some(crate::replace::What::Do { cards, .. }) => cards.clone(),
                _ => Vec::new(),
            },
            Defined::AllTargetedPlayers => {
                ctx.targets.iter().filter(|t| matches!(t, Target::Player(_))).copied().collect()
            }
            Defined::ThisTargets => ctx.this.clone(),
            Defined::ParentTargets if steps.is_empty() => ctx.parent.clone(),
            Defined::TargetedPlayers | Defined::TargetedCards => {
                let wanted = |t: &&Target| matches!(t, Target::Player(_)) == matches!(d, Defined::TargetedPlayers);
                let chosen = |s: &Step| s.targets.iter().filter(wanted).copied().collect::<Vec<_>>();
                let near = steps.iter().rev().map(chosen).find(|l| !l.is_empty());
                let mut list = near.unwrap_or_else(|| ctx.targets.iter().filter(wanted).copied().collect());
                list.extend(self.parts_of_targets(&list));
                list
            }
            // Java: `getParentTargetingPlayer` and `getParentTargetingCard`, which pass over what was left
            // without a target
            Defined::ParentTargets => {
                let before = steps.split_last().map_or(&[][..], |(_, before)| before);
                let nearest = |players: bool| {
                    let wanted = move |t: &&Target| matches!(t, Target::Player(_)) == players;
                    let chosen = |s: &Step| s.targets.iter().filter(wanted).copied().collect::<Vec<_>>();
                    before.iter().rev().map(chosen).find(|l| !l.is_empty()).unwrap_or_default()
                };
                let mut list = nearest(true);
                list.extend(nearest(false).into_iter().map(|t| self.follow(t)));
                list.extend(self.parts_of_targets(&list));
                list
            }
            Defined::Remembered => {
                let now = |t| if let Target::Card(o) = t { Target::Card(self.obj(o.id)) } else { t };
                self.memory(ctx).into_iter().map(now).collect()
            }
            Defined::RememberedLki => self.memory(ctx).into_iter().map(|t| self.follow(t)).collect(),
            Defined::PaidForEvent(how) => {
                let things = ctx.cause.iter().flat_map(|c| c.under(crate::watched::Key::SpellAbility));
                let spells =
                    things.filter_map(|t| if let crate::watched::Thing::Spell(s) = t { Some(s) } else { None });
                let paid = spells.flat_map(|s| s.item.ctx.paid.iter().filter(|(h, _)| h == how));
                paid.map(|(_, s)| Target::Card(s.obj)).collect()
            }
            Defined::PaidWhenCast(how) => {
                let cast = self.known(ctx.source.obj).is_some_and(|s| s.cast.is_some());
                let paid = self.card(ctx.source.obj.id).paid_when_cast.iter().filter(|(h, _)| cast && h == how);
                paid.map(|(_, s)| Target::Card(s.obj)).collect()
            }
            Defined::Convoked => self.card(ctx.source.obj.id).convoked.iter().copied().map(Target::Card).collect(),
            Defined::RememberedPlayers => {
                self.memory(ctx).into_iter().filter(|t| matches!(t, Target::Player(_))).collect()
            }
            Defined::SpellTargets => {
                let things = cause.into_iter().flat_map(|c| c.under(crate::watched::Key::SpellAbility));
                let targets = |t: &Thing| if let Thing::Spell(s) = t { s.targets.clone() } else { Vec::new() };
                things.flat_map(targets).collect()
            }
            Defined::SpellPayers => {
                let mut found = Vec::new();
                for thing in cause.into_iter().flat_map(|c| c.under(crate::watched::Key::SpellAbility)) {
                    let Thing::Spell(s) = thing else { continue };
                    found.extend(s.mana().iter().map(|m| Target::Player(m.by)));
                }
                unique(found)
            }
            Defined::ImprintedLki => self.imprinted(ctx).into_iter().map(|t| self.follow(t)).collect(),
            Defined::Imprinted => {
                let now = |t| if let Target::Card(o) = t { Target::Card(self.obj(o.id)) } else { t };
                self.imprinted(ctx).into_iter().map(now).collect()
            }
            Defined::ExiledWith => {
                let with = |id: &CardId| self.card(*id).exiled_with == Some(ctx.source.obj);
                // CR 800.4a: what a player who has lost owns has left the game, so it is not counted. Java still counts
                // it: `Game.onPlayerLost` leaves `Card.exiledCards` alone
                let gone = |id: &CardId| {
                    let c = self.card(*id);
                    let exiled = c.last.as_ref().is_some_and(|last| last.zone == Zone::Exile);
                    c.zone == Zone::Nowhere && !c.token && exiled && self.player(c.owner).gone
                };
                let all = (0..self.cards.len()).map(|i| CardId(i as u32));
                if all.filter(gone).any(|id| with(&id)) {
                    self.java_mistake("what was exiled with a card still counts after its owner has lost");
                }
                let cards = self.cards_in(Zone::Exile).into_iter().filter(with);
                cards.map(|id| Target::Card(self.obj(id))).collect()
            }
            Defined::TopOfLibrary(n) => {
                let n = usize::try_from(self.amount(n, ctx, steps)).unwrap_or(0);
                self.player(ctx.you).library.iter().take(n).map(|id| Target::Card(self.obj(*id))).collect()
            }
            Defined::EachTopLibrary => {
                let tops = self.players.iter().filter_map(|p| p.library.first());
                tops.map(|id| Target::Card(self.obj(*id))).collect()
            }
            Defined::TopThird { down } => {
                let library = &self.player(ctx.you).library;
                let n = if *down { library.len() / 3 } else { library.len().div_ceil(3) };
                library.iter().take(n).map(|id| Target::Card(self.obj(*id))).collect()
            }
            Defined::BottomOfLibrary => {
                self.player(ctx.you).library.last().map(|id| Target::Card(self.obj(*id))).into_iter().collect()
            }
            Defined::TopOfGraveyard => {
                self.player(ctx.you).graveyard.last().map(|id| Target::Card(self.obj(*id))).into_iter().collect()
            }
            Defined::Valid(zone, f) => {
                self.find(*zone, f, ctx).into_iter().map(|id| Target::Card(self.obj(id))).collect()
            }
            Defined::Where(d, f) => {
                let mut found = self.defined(d, ctx, steps);
                found.retain(|t| self.target_matches(f, *t, ctx));
                found
            }
            Defined::All(list) => unique(list.iter().flat_map(|d| self.defined(d, ctx, steps)).collect()),
            Defined::HostOf(d) => {
                // what has left is asked what it was attached to then
                let saw = cause.and_then(|c| c.card.as_ref()).filter(|_| **d == Defined::TriggerCard);
                let then = |s: Arc<Snap>| s.attached_to.or(saw.filter(|c| c.obj == s.obj).and_then(|c| c.attached_to));
                let hosts = self.as_they_were(d, ctx, steps).into_iter().filter_map(then);
                hosts.map(|id| Target::Card(self.obj(id))).collect()
            }
            Defined::AttachmentsOf(d) => {
                let hosts = self.defined(d, ctx, steps);
                let known = hosts.iter().filter_map(|t| if let Target::Card(o) = t { self.known(*o) } else { None });
                // whatever has become of them since, as Java asks for their current state
                unique(known.flat_map(|h| h.attached.clone()).collect())
                    .into_iter()
                    .map(|id| Target::Card(self.obj(id)))
                    .collect()
            }
            Defined::AttachedTo => host().map(|id| Target::Card(self.obj(id))).into_iter().collect(),
            // nobody once it is gone, not even while what it did resolves
            Defined::EnchantedPlayer => {
                let here = self.on_battlefield(ctx.source.obj).then(|| self.card(ctx.source.obj.id).marks.enchants);
                here.flatten().map(Target::Player).into_iter().collect()
            }
            Defined::Promised => ctx.source.marks.gift.map(Target::Player).into_iter().collect(),
            Defined::TriggerCard => {
                let card = cause.and_then(|c| c.moved.or_else(|| c.card.as_ref().map(|s| s.obj)));
                card.map(Target::Card).into_iter().collect()
            }
            Defined::TriggerCardBefore => {
                let moved = cause.and_then(|c| c.moved);
                let note = moved.and_then(|o| self.moves.iter().rev().find(|m| m.after.obj == o));
                note.map(|m| Target::Card(m.before.obj)).into_iter().collect()
            }
            Defined::NewTriggerCard => {
                // what has entered the battlefield since then is still the same object in Java
                let new = |t: Target| match t {
                    Target::Card(o) => {
                        let card = self.card(o.id);
                        let entered = card.zone == Zone::Battlefield && card.stay == o.stay + 1;
                        Target::Card(if entered { self.obj(o.id) } else { o })
                    }
                    Target::Player(_) | Target::Ability(_) => t,
                };
                let card: Vec<_> = self.defined(&Defined::TriggerCard, ctx, steps).into_iter().map(new).collect();
                // Java does not do that for melded permanents
                let melded = |t: &Target| {
                    let Target::Card(o) = t else { return false };
                    self.card(o.id).last.as_ref().is_some_and(|l| l.rules.face == Face::Meld)
                };
                if card.iter().any(melded) { card } else { self.with_parts(card) }
            }
            Defined::TriggerTarget => cause.map_or_else(Vec::new, |c| {
                c.target.into_iter().chain(c.more_targets.iter().map(|s| Target::Card(s.obj))).collect()
            }),
            Defined::PaidWith(how) => {
                ctx.paid.iter().filter(|(h, _)| h == how).map(|(_, c)| Target::Card(c.obj)).collect()
            }
            // Java keeps what each card became as the cost was paid, which is nothing once it has moved again
            Defined::Now(d) if matches!(**d, Defined::PaidWith(_)) => {
                let became = |t| match t {
                    Target::Card(o) => Target::Card(Obj { stay: o.stay + 1, ..o }),
                    t => t,
                };
                self.defined(d, ctx, steps).into_iter().map(became).collect()
            }
            Defined::Now(d) => {
                let now = |t| if let Target::Card(o) = t { Target::Card(self.obj(o.id)) } else { t };
                self.defined(d, ctx, steps).into_iter().map(now).collect()
            }
            Defined::Spawned(d) => {
                let cause = cause.and_then(|c| c.spawner.clone());
                self.defined(d, &Ctx { cause, ..ctx.clone() }, steps)
            }
            Defined::Voters { same } => {
                // Java: `TriggerVote.getVoters`
                let votes = cause.map(|c| &c.votes[..]).unwrap_or_default();
                let groups = votes.iter().filter(|by| by.contains(&ctx.you) == *same).flatten();
                let mut who: Vec<_> = groups.copied().filter(|p| self.opponents(ctx.you).contains(p)).collect();
                let mut seen = Vec::new();
                who.retain(|p| {
                    !seen.contains(p) && {
                        seen.push(*p);
                        true
                    }
                });
                players(who)
            }
            Defined::TriggerPlayer => cause.and_then(|c| c.player).map(Target::Player).into_iter().collect(),
            Defined::Caster => {
                let cast = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source)).cast;
                cast.or(ctx.source.cast).map(|c| Target::Player(c.by)).into_iter().collect()
            }
            Defined::LastRemembered => {
                let last = self.memory(ctx).last().copied();
                let card = |t| if let Target::Card(o) = t { Some(Target::Card(self.obj(o.id))) } else { None };
                last.and_then(card).into_iter().collect()
            }
            Defined::OriginalHostRemembered => {
                let giver = self.defined(&Defined::OriginalHost, ctx, steps);
                let of = |t: &Target| if let Target::Card(o) = t { Some(o.id) } else { None };
                giver.iter().filter_map(of).flat_map(|id| self.card(id).remembered.clone()).collect()
            }
            Defined::ModeChooser => {
                let known = steps.iter().find_map(|s| s.chooser).or(ctx.mode_chooser);
                known.map(Target::Player).into_iter().collect()
            }
            Defined::OriginalHost => {
                let giver = match &ctx.root {
                    Some(Root::Activated(a)) => a.giver,
                    Some(Root::Trigger(t)) => t.giver,
                    None => None,
                };
                // what an effect does itself is about the card that made the first of them: the ability of Discord,
                // Lord of Disharmony that one of its effects copies imprints Discord (seed 99140, game 5)
                let mut host = ctx.source.obj;
                while let Some(from) = giver.is_none().then(|| self.card(host.id).effect_of.clone()).flatten() {
                    host = from.obj;
                }
                vec![Target::Card(giver.unwrap_or(host))]
            }
            Defined::EffectSource => {
                let mut root = self.card(ctx.source.obj.id).effect_of.clone();
                // an effect can come from another effect
                while let Some(from) = root.as_ref().and_then(|s| self.card(s.obj.id).effect_of.clone()) {
                    root = Some(from);
                }
                root.map(|s| Target::Card(s.obj)).into_iter().collect()
            }
            Defined::Recalled => ctx.recalled.clone(),
            Defined::Replaced => {
                let more = |e: &crate::replace::Attempt| match &e.what {
                    What::Damage(d) => d.more_targets.clone(),
                    _ => Vec::new(),
                };
                ctx.attempt.iter().flat_map(|e| std::iter::once(e.affected).chain(more(e))).collect()
            }
            Defined::ReplacedSource => match ctx.attempt.as_ref().map(|e| &e.what) {
                Some(What::Damage(d)) => d.sources.iter().map(|s| Target::Card(s.obj)).collect(),
                Some(What::Assemble(by)) => by.iter().map(|s| Target::Card(s.obj)).collect(),
                Some(What::Draw) => self.cause_now().map(|by| Target::Card(by.source.obj)).into_iter().collect(),
                _ => Vec::new(),
            },
            Defined::AttackedBySource => {
                let source = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
                self.defender_of(&source).map(Target::Player).into_iter().collect()
            }
            Defined::AttackingPlayer => match &self.combat {
                None => Vec::new(),
                Some(combat) => {
                    let blocked: Vec<_> = combat
                        .attacks
                        .iter()
                        .filter(|a| a.blockers.iter().any(|b| b.id == ctx.source.obj.id))
                        .map(|a| Target::Player(self.card(a.attacker.id).controller))
                        .collect();
                    if blocked.is_empty() { vec![Target::Player(self.active)] } else { blocked }
                }
            },
            Defined::DefendingPlayer => cause.and_then(|c| c.defender).map(Target::Player).into_iter().collect(),
            Defined::Event(key) => {
                let things = cause.into_iter().flat_map(|c| c.under(*key));
                let target = |t: &Thing| match t {
                    Thing::Card(s) => Some(Target::Card(s.obj)),
                    Thing::Player(p) => Some(Target::Player(*p)),
                    Thing::Spell(s) => (s.kind == SpellKind::Spell).then_some(Target::Card(s.source.obj)),
                };
                things.filter_map(target).collect()
            }
            Defined::Flipped { heads } => {
                let flips = &self.chosen(ctx).flips;
                let last = |p: &PlayerId| flips.iter().rev().find(|(q, _)| q == p).is_some_and(|(_, h)| h == heads);
                players(self.in_turn_order(self.alive(), Some(self.active)).into_iter().filter(last).collect())
            }
            Defined::ActivePlayer => players(vec![self.active]),
            Defined::ChosenCards => self.chosen(ctx).cards.iter().map(|o| Target::Card(self.obj(o.id))).collect(),
            Defined::ChosenPlayer => self.chosen(ctx).player.map(Target::Player).into_iter().collect(),
            Defined::Except(all, some) => {
                let some = self.defined_players(some, ctx, steps);
                let all = self.defined_players(all, ctx, steps).into_iter();
                all.filter(|p| !some.contains(p)).map(Target::Player).collect()
            }
            Defined::TargetedSources => {
                let of = |t: &Target| match t {
                    Target::Card(o) if self.known(*o).is_some_and(|s| s.zone == Zone::Stack) => Some(*t),
                    Target::Ability(a) => Some(Target::Card(a.source)),
                    _ => None,
                };
                let own: Vec<_> = steps.iter().flat_map(|s| &s.targets).filter_map(of).collect();
                if own.is_empty() { ctx.targets.iter().filter_map(of).collect() } else { own }
            }
            Defined::Radiant(d) => {
                let mut found = self.defined(d, ctx, steps);
                let cards: Vec<_> = found.iter().filter_map(snap).collect();
                let colors = cards.iter().fold(Colors::NONE, |all, c| Colors(all.0 | c.rules.colors.0));
                let spec = steps.iter().rev().filter_map(|s| s.effect.target.as_ref()).find(|t| t.radiance);
                for id in &self.battlefield {
                    let card = self.snap(*id);
                    if spec.is_some_and(|s| self.matches(&s.filter, &card, ctx))
                        && card.rules.colors.intersects(colors)
                        && !cards.iter().any(|c| c.obj.id == *id)
                    {
                        found.push(Target::Card(card.obj));
                    }
                }
                found
            }
            Defined::First(d) => {
                let mut all = self.defined(d, ctx, steps).into_iter();
                all.find(|t| matches!(t, Target::Card(_))).into_iter().collect()
            }
            Defined::ControllerOf(d) | Defined::OwnerOf(d) if matches!(**d, Defined::Event(_)) => {
                let Defined::Event(key) = **d else { return Vec::new() };
                let controller = matches!(d_kind, Defined::ControllerOf(_));
                let player = |t: &Thing| match t {
                    Thing::Card(s) => Some(if controller { s.controller } else { s.owner }),
                    Thing::Spell(s) => Some(if controller { s.you } else { s.source.owner }),
                    Thing::Player(_) => None,
                };
                players(cause.into_iter().flat_map(|c| c.under(key)).filter_map(player).collect())
            }
            Defined::ControllerOf(d) | Defined::OwnerOf(d) => {
                let cards: Vec<_> = match &**d {
                    // these are judged as they were when it happened
                    Defined::TriggerCard => cause.and_then(|c| c.card.clone()).into_iter().collect(),
                    Defined::TriggerTarget => {
                        cause.map_or_else(Vec::new, |c| c.target_snap.iter().chain(&c.more_targets).cloned().collect())
                    }
                    d => {
                        let found = self.defined(d, ctx, steps);
                        // whoever put an ability on the stack, which need not be who controls its source
                        let abilities = found.iter().filter_map(|t| match t {
                            Target::Ability(a) if matches!(d_kind, Defined::ControllerOf(_)) => {
                                Some(Target::Player(a.you))
                            }
                            _ => None,
                        });
                        let abilities: Vec<_> = abilities.collect();
                        if !abilities.is_empty() {
                            return abilities;
                        }
                        found.iter().filter_map(snap).collect()
                    }
                };
                let controller = matches!(d_kind, Defined::ControllerOf(_));
                // Java: `AbilityUtils.addPlayer`. A remembered player is taken as that
                if matches!(**d, Defined::Remembered | Defined::RememberedLki)
                    && let remembered = self.memory(ctx)
                    && remembered.iter().any(|t| matches!(t, Target::Player(_)))
                {
                    let player = |t: &Target| match t {
                        Target::Player(p) => Some(*p),
                        t => snap(t).map(|c| if controller { c.controller } else { c.owner }),
                    };
                    return players(remembered.iter().filter_map(player).collect());
                }
                let players = cards.iter().map(|c| Target::Player(if controller { c.controller } else { c.owner }));
                players.collect()
            }
        }
    }

    /// A card that was targeted. Java only keeps copies of what leaves the battlefield. Of anything else it has the
    /// card that is in no zone any more, where nothing says how large it is (`Game.getChangeZoneLKIInfo`).
    fn targeted(&self, o: Obj) -> Option<Arc<Snap>> {
        let card = self.known(o)?;
        if self.is_current(o) || matches!(card.zone, Zone::Battlefield | Zone::Stack) {
            return Some(card);
        }
        let mut then = Snap::clone(&card);
        (then.now.power, then.now.toughness) = (card.base.power, card.base.toughness);
        Some(Arc::new(then))
    }

    /// The cards as they were when it happened, if this is about an event, or else as they are.
    pub(crate) fn as_they_were(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<Arc<Snap>> {
        let cause = ctx.cause.as_deref();
        let copies = cause.is_some_and(|c| c.copies);
        // Java holds on to the card itself, which ends up the way it was when it left, or to a copy
        let then = |s: &Arc<Snap>| if copies { Arc::clone(s) } else { self.known(s.obj).unwrap_or(Arc::clone(s)) };
        let snap = |t: Target| if let Target::Card(o) = t { self.known(o) } else { None };
        match d {
            Defined::TriggerCard => cause.and_then(|c| c.card.as_ref()).map(then).into_iter().collect(),
            Defined::TriggerTarget => cause.and_then(|c| c.target_snap.as_ref()).map(then).into_iter().collect(),
            Defined::Event(key) => {
                let things = cause.into_iter().flat_map(|c| c.under(*key));
                let card = |t: &Thing| match t {
                    Thing::Card(s) => Some(then(s)),
                    Thing::Spell(s) => Some(then(&s.source)),
                    Thing::Player(_) => None,
                };
                things.filter_map(card).collect()
            }
            Defined::Recalled => {
                let then = |o: &Obj| ctx.recalled_then.iter().find(|s| s.obj.id == o.id).cloned();
                let card = |t: &Target| if let Target::Card(o) = t { then(o).or_else(|| self.known(*o)) } else { None };
                ctx.recalled.iter().filter_map(card).collect()
            }
            Defined::LastField(f) => {
                let there = cause.into_iter().flat_map(|c| c.under(Key::LastField));
                let cards = there.filter_map(|t| if let Thing::Card(s) = t { Some(Arc::clone(s)) } else { None });
                cards.filter(|s| self.matches(f, s, ctx)).collect()
            }
            Defined::Source => vec![self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source))],
            Defined::TargetedCards => {
                let cards = self.defined(d, ctx, steps).into_iter();
                cards.filter_map(|t| if let Target::Card(o) = t { self.targeted(o) } else { None }).collect()
            }
            d => self.defined(d, ctx, steps).into_iter().filter_map(snap).collect(),
        }
    }

    /// Whether this is an ability that its source only has because another card has it. Java asks what was exiled with
    /// that one then (`CardProperty`, `getOriginalHost`), so Soul Foundry's ability does nothing on a Myr Welder.
    fn is_lent(&self, ctx: &Ctx) -> bool {
        let Some(Root::Activated(a)) = &ctx.root else { return false };
        let source = self.card(ctx.source.obj.id);
        let copies =
            |s: &Arc<Static>| matches!(&**s, Static::Continuous { modifiers, .. } if modifiers.copies.is_some());
        let has = |list: &[Arc<Activated>]| list.iter().any(|own| Arc::ptr_eq(own, a));
        source.rules.statics.iter().any(copies) && !has(&source.printed.activated)
    }

    /// Each player once, even if several things refer to them.
    pub(crate) fn defined_players(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<PlayerId> {
        unique(self.defined_players_each_time(d, ctx, steps))
    }

    /// Players as often as they are referred to. Drawing and gaining life count that.
    pub(crate) fn defined_players_each_time(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<PlayerId> {
        let registered = matches!(d, Defined::RegisteredOpponents);
        let players = self.defined(d, ctx, steps).into_iter().filter_map(|t| match t {
            Target::Player(p) if registered || !self.player(p).lost => Some(p),
            _ => None,
        });
        players.collect()
    }

    /// Permanents, spells and cards that are still where they were.
    pub(crate) fn defined_cards(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<Obj> {
        let cards = self.defined(d, ctx, steps).into_iter().filter_map(|t| match t {
            Target::Card(o) if self.is_current(o) => Some(o),
            _ => None,
        });
        unique(cards.collect())
    }

    pub fn has(&self, id: CardId, k: Kw) -> bool {
        self.card(id).now.kws.has(k)
    }
}

/// Whether this is about the source on its way to somewhere.
fn entering(ctx: &Ctx) -> bool {
    ctx.attempt
        .as_deref()
        .is_some_and(|a| matches!(a.what, What::Move { .. }) && a.affected == Target::Card(ctx.source.obj))
}

/// Whether these are the same card or player, in whatever zone.
pub(crate) fn same(a: Target, b: Target) -> bool {
    match (a, b) {
        (Target::Card(a), Target::Card(b)) => a.id == b.id,
        (a, b) => a == b,
    }
}

const BASIC_LANDS: [&str; 5] = ["Plains", "Island", "Swamp", "Mountain", "Forest"];

/// Subtypes of artifacts, enchantments, lands and spells. Every other one belongs to creatures.
#[rustfmt::skip]
const OTHER_SUBTYPES: &[&str] = &[
    "Plains", "Island", "Swamp", "Mountain", "Forest", "Cave", "Desert", "Gate", "Lair", "Locus", "Mine", "Planet",
    "Power-Plant", "Sphere", "Tower", "Town", "Urza's", "Adventure", "Arcane", "Chorus", "Lesson", "Omen", "Trap",
    "Vengeance", "Aura", "Background", "Cartouche", "Case", "Class", "Curse", "Plan", "Role", "Room", "Rune", "Saga",
    "Shrine", "Shard", "Attraction", "Contraption", "Blood", "Bobblehead", "Book", "Clue", "Communicator", "Equipment", "Food",
    "Fortification", "Gold", "Heartwood", "Incubator", "Infinity", "Junk", "Lander", "Map", "Mutagen", "Powerstone",
    "Spacecraft", "Stone", "Treasure", "Vehicle", "Vibranium",
];

/// How many symbols in its mana cost have one of these colors.
fn symbols(c: &Snap, colors: Colors) -> i32 {
    let cost = c.rules.mana_cost.as_ref();
    cost.map_or(0, |m| len(&m.symbols.iter().filter(|s| s.colors().intersects(colors)).collect::<Vec<_>>()))
}

pub(crate) fn creature_types(card: &Snap) -> Vec<&str> {
    let types = card.types();
    if !types.is(CoreType::Creature) && !types.is(CoreType::Kindred) {
        return Vec::new();
    }
    if let Some(all) = &types.every_creature {
        return all.iter().map(String::as_str).collect();
    }
    types.subtypes.iter().map(String::as_str).filter(|t| !OTHER_SUBTYPES.contains(t)).collect()
}

/// Whether they have a creature type in common.
/// Java: `CardType.sharesLandTypeWith`.
pub(crate) fn same_land_type(a: &Snap, b: &Snap) -> bool {
    let (a, b) = (a.types(), b.types());
    a.is(CoreType::Land) && b.is(CoreType::Land) && a.subtypes.iter().any(|t| b.has_subtype(t))
}

pub(crate) fn same_creature_type(a: &Snap, b: &Snap) -> bool {
    // of two lists, the one that is not "all of them" is the shorter one
    let (few, many) = if a.types().every_creature.is_some() { (b, a) } else { (a, b) };
    let many_can = many.types().is(CoreType::Creature) || many.types().is(CoreType::Kindred);
    many_can && creature_types(few).into_iter().any(|t| many.types().has_subtype(t))
}

fn card_types(cards: &[Arc<Snap>], permanent: bool) -> i32 {
    let spell = |t: &CoreType| matches!(t, CoreType::Instant | CoreType::Sorcery | CoreType::Kindred);
    let types = cards.iter().flat_map(|c| &c.types().core).filter(|t| !permanent || !spell(t));
    len(&unique(types.collect()))
}

/// Java: `CardLists.getDifferentNamesCount`.
pub(crate) fn different_names(cards: &[&Arc<crate::rules::CardRules>]) -> usize {
    let (more, plain): (Vec<_>, Vec<_>) = cards.iter().copied().partition(|c| c.also_called.is_some());
    // Java keeps those with all names apart first, and all of these are the same
    let mut found: Vec<&Arc<crate::rules::CardRules>> = Vec::new();
    for c in plain.into_iter().filter(|c| !c.is_nameless()).chain(more.into_iter().take(1)) {
        if !found.iter().any(|other| c.shares_name(other)) {
            found.push(c);
        }
    }
    found.len()
}

pub(crate) fn shares(what: Shared, a: &Snap, b: &Snap) -> bool {
    match what {
        Shared::Name => a.rules.shares_name(&b.rules),
        Shared::Color => a.rules.colors.intersects(b.rules.colors),
        Shared::CreatureType => same_creature_type(a, b),
        Shared::CardType => a.types().core.iter().any(|t| b.types().is(*t)),
        Shared::ManaValue => mana_value(a) == mana_value(b),
    }
}

pub(crate) fn mana_value(card: &Snap) -> i32 {
    if let Some(n) = card.rules.mana_value {
        return n;
    }
    let x = if card.zone == Zone::Stack { card.x_paid } else { 0 };
    card.rules.mana_cost.as_ref().map_or(0, |m| {
        let xs = m.symbols.iter().filter(|s| **s == forge_cards::mana::ManaSymbol::X).count();
        m.mana_value() + x * i32::try_from(xs).unwrap_or(0)
    })
}

/// Tells the abilities of a card apart.
pub(crate) fn ability_id(effect: &Arc<Effect>) -> usize {
    Arc::as_ptr(effect) as usize
}

fn len<T>(list: &[T]) -> i32 {
    i32::try_from(list.len()).unwrap_or(i32::MAX)
}

fn unique<T: PartialEq>(list: Vec<T>) -> Vec<T> {
    let mut out = Vec::with_capacity(list.len());
    list.into_iter().for_each(|t| {
        if !out.contains(&t) {
            out.push(t);
        }
    });
    out
}

/// An artifact, legendary or a Saga.
pub(crate) fn is_historic(types: &forge_cards::types::TypeLine) -> bool {
    types.is(CoreType::Artifact) || types.supertypes.contains(&Supertype::Legendary) || types.has_subtype("Saga")
}
