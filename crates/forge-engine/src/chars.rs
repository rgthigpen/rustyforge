//! Characteristics of permanents, and everything that asks about them: filters and amounts.

use std::sync::Arc;

use forge_cards::mana::Colors;
use forge_cards::{CoreType, Supertype};

use crate::counters::{counter_keywords, manabond};
use crate::filters::Fact;
use crate::rules::{
    Affected, Alternative, Amount, Base, Condition, Count, CounterKind, Defined, Effect, Filter, Fold, Group, Kw,
    KwSet, MathOp, Measure, Milestone, PlayerFold, PlayerTrait, Prop, Shared, Static, Trait, Whose, Zone,
};
use crate::state::{CardId, Chars, Chosen, Ctx, Game, Moved, Obj, PlayerId, Snap, Step, Target};
use crate::triggers::{SpellKind, Thing};

impl Game {
    /// A context for rules text printed on a card, outside any spell or ability.
    pub(crate) fn ctx(&self, id: CardId) -> Ctx {
        self.ctx_of(self.snap(id))
    }

    pub(crate) fn ctx_of(&self, source: Arc<Snap>) -> Ctx {
        Ctx {
            you: source.controller,
            x: source.x_paid,
            kicked: source.kicked,
            source,
            cause: None,
            life_lost: 0,
            targets: Vec::new(),
            parent: Vec::new(),
            vars: Vec::new(),
        }
    }

    // --- continuous effects ---

    /// Works out every permanent's characteristics again (CR 613).
    ///
    /// Abilities are added before power and toughness, so later layers can depend on earlier ones.
    pub(crate) fn refresh(&mut self) {
        let ids = self.battlefield.clone();
        for &id in &ids {
            let has = self.count_on(Target::Card(self.obj(id)), &manabond()) > 0;
            if has && self.card(id).bonded.is_none() {
                self.bond(id);
            }
            let c = self.card_mut(id);
            c.rules = Arc::clone(&c.printed);
            c.bonded = c.bonded.filter(|_| has);
            if c.bonded.is_some() {
                c.rules = Arc::new(crate::counters::bonded(&c.printed));
            }
            let kws = c.rules.kws.union(counter_keywords(&c.counters));
            c.now = Chars { power: c.rules.power, toughness: c.rules.toughness, kws };
        }
        for (o, name) in std::mem::take(&mut self.added_types) {
            if self.on_battlefield(o) {
                let rules = Arc::make_mut(&mut self.card_mut(o.id).rules);
                Arc::make_mut(&mut rules.types).subtypes.push(name.clone());
                self.added_types.push((o, name));
            }
        }
        let mut statics: Vec<(u64, CardId, Arc<Static>)> = Vec::new();
        for &id in &ids {
            let c = self.card(id);
            statics.extend(c.rules.statics.iter().map(|s| (c.timestamp, id, Arc::clone(s))));
        }
        statics.sort_by_key(|(time, ..)| *time);

        // layer 6: abilities
        for (time, id, s) in &statics {
            if let Static::Continuous { affected, modifiers, conditions } = &**s
                && modifiers.kws != KwSet::EMPTY
            {
                for target in self.affected(*id, affected, conditions) {
                    if self.card(target).bonded.is_some_and(|since| *time < since) {
                        continue;
                    }
                    let now = &mut self.card_mut(target).now;
                    now.kws = now.kws.union(modifiers.kws);
                }
            }
        }
        let lasting = std::mem::take(&mut self.lasting);
        for l in &lasting {
            for o in &l.affected {
                if self.on_battlefield(*o) {
                    let now = &mut self.card_mut(o.id).now;
                    now.kws = now.kws.union(l.kws);
                }
            }
        }

        // layers 7a and 7b: setting power and toughness
        for (_, id, s) in &statics {
            if let Static::Continuous { affected, modifiers: m, conditions } = &**s
                && (m.set_power.is_some() || m.set_toughness.is_some())
            {
                for target in self.affected(*id, affected, conditions) {
                    let (p, t) = self.pair(&m.set_power, &m.set_toughness, *id, target);
                    let now = &mut self.card_mut(target).now;
                    now.power = p.unwrap_or(now.power);
                    now.toughness = t.unwrap_or(now.toughness);
                }
            }
        }

        // layer 7c: counters and everything that adds
        for &id in &ids {
            let snap = self.snap(id);
            let now = &mut self.card_mut(id).now;
            for (kind, n) in &snap.counters {
                let (power, toughness) = kind.size();
                now.power += power * n;
                now.toughness += toughness * n;
            }
        }
        // Java: `Card.createCounterStatic`
        for &id in &ids {
            let hone = self.snap(id).counters(&CounterKind::Named("HONE".into()));
            let c = self.card(id);
            if hone > 0
                && c.rules.types.has_subtype("Equipment")
                && let Some(host) = c.attached_to.filter(|h| self.card(*h).rules.is(CoreType::Creature))
            {
                self.card_mut(host).now.power += hone;
            }
        }
        for l in &lasting {
            for o in &l.affected {
                if self.on_battlefield(*o) {
                    let now = &mut self.card_mut(o.id).now;
                    now.power += l.power;
                    now.toughness += l.toughness;
                }
            }
        }
        self.lasting = lasting;
        for (_, id, s) in &statics {
            if let Static::Continuous { affected, modifiers: m, conditions } = &**s
                && (m.power.is_some() || m.toughness.is_some())
            {
                for target in self.affected(*id, affected, conditions) {
                    let (p, t) = self.pair(&m.power, &m.toughness, *id, target);
                    let now = &mut self.card_mut(target).now;
                    now.power += p.unwrap_or(0);
                    now.toughness += t.unwrap_or(0);
                }
            }
        }
    }

    fn pair(
        &self,
        p: &Option<Amount>,
        t: &Option<Amount>,
        source: CardId,
        target: CardId,
    ) -> (Option<i32>, Option<i32>) {
        let eval = |a: &Amount| {
            let per_target = matches!(a, Amount::Count(c) if matches!(**c, Count::ForAffected(_)));
            self.amount(a, &self.ctx(if per_target { target } else { source }), &[])
        };
        (p.as_ref().map(eval), t.as_ref().map(eval))
    }

    fn affected(&self, source: CardId, affected: &Affected, conditions: &[Condition]) -> Vec<CardId> {
        let ctx = self.ctx(source);
        if !self.all_hold(conditions, &ctx) {
            return Vec::new();
        }
        match affected {
            Affected::Source => vec![source],
            Affected::SourceIf(f) => {
                if self.matches(f, &self.snap(source), &ctx) {
                    vec![source]
                } else {
                    Vec::new()
                }
            }
            Affected::AttachedTo(f) => {
                let to = self.card(source).attached_to.filter(|to| self.card(*to).zone == Zone::Battlefield);
                to.filter(|to| self.matches(f, &self.snap(*to), &ctx)).into_iter().collect()
            }
            Affected::Filter(f) => {
                self.battlefield.iter().copied().filter(|id| self.matches(f, &self.snap(*id), &ctx)).collect()
            }
        }
    }

    /// Statics that forbid or require something are asked each time, not applied like abilities.
    pub(crate) fn is_under(&self, id: CardId, rule: Kw) -> bool {
        let statics = || {
            self.battlefield.iter().flat_map(|s| self.card(*s).rules.statics.iter().map(move |static_| (*s, static_)))
        };
        self.has(id, rule)
            || statics().any(|(source, s)| match &**s {
                Static::Rule { rule: r, affected, conditions } if *r == rule => {
                    let ctx = self.ctx(source);
                    self.matches(affected, &self.snap(id), &ctx) && self.all_hold(conditions, &ctx)
                }
                _ => false,
            })
    }

    /// Whether a static on the battlefield stops `blocker` from blocking `attacker`.
    pub(crate) fn block_forbidden(&self, attacker: &Snap, blocker: &Snap) -> bool {
        self.battlefield.iter().any(|id| {
            self.card(*id).rules.statics.iter().any(|s| match &**s {
                Static::CantBlockBy { attacker: a, blocker: b, conditions } => {
                    let ctx = self.ctx(*id);
                    self.matches(a, attacker, &ctx) && self.matches(b, blocker, &ctx) && self.all_hold(conditions, &ctx)
                }
                _ => false,
            })
        })
    }

    // --- filters ---

    pub(crate) fn matches(&self, f: &Filter, card: &Snap, ctx: &Ctx) -> bool {
        f.0.iter().any(|a| self.alternative_matches(a, card, ctx))
    }

    fn alternative_matches(&self, a: &Alternative, card: &Snap, ctx: &Ctx) -> bool {
        let types = card.types();
        let base = match &a.base {
            Base::Card => true,
            Base::Permanent => card.rules.is_permanent(),
            Base::Spell => card.zone == Zone::Stack,
            Base::Any => {
                let t = CoreType::Creature;
                card.zone == Zone::Battlefield
                    && (types.is(t) || types.is(CoreType::Planeswalker) || types.is(CoreType::Battle))
            }
            Base::Core(t) => types.is(*t),
            Base::Super(t) => types.supertypes.contains(t),
            Base::Sub(t) => types.has_subtype(t),
            Base::Player | Base::You | Base::Opponent => return false,
        };
        let holds = base && a.props.iter().all(|(negated, p)| self.prop_holds(p, card, ctx) != *negated);
        // "Any" describes what can be damaged; its opposite is not a thing
        holds != a.negated
    }

    fn prop_holds(&self, p: &Prop, card: &Snap, ctx: &Ctx) -> bool {
        let types = card.types();
        let compare = |cmp: &crate::rules::Cmp, value: i32, to: &Amount| cmp.test(value, self.amount(to, ctx, &[]));
        match p {
            Prop::Chosen => self.chosen(ctx).cards.contains(&card.obj.id),
            Prop::ChosenType => self.chosen(ctx).types.as_ref().is_some_and(|t| types.has(t)),
            Prop::ChosenColor(any) => self.chosen(ctx).colors.is_some_and(|c| {
                let first = Colors(c.0 & c.0.wrapping_neg());
                card.rules.colors.intersects(if *any { c } else { first })
            }),
            Prop::Fact(f) => self.fact_holds(f, card, ctx),
            // Java only compares ids here, so a card that went somewhere and came back is the same
            Prop::SelfCard => card.obj.id == ctx.source.obj.id,
            Prop::Other => card.obj.id != ctx.source.obj.id,
            Prop::Strictly => card.obj == ctx.source.obj,
            Prop::YouControl => card.controller == ctx.you,
            Prop::YouDontControl => card.controller != ctx.you,
            Prop::YouOwn => card.owner == ctx.you,
            Prop::YouDontOwn => card.owner != ctx.you,
            Prop::IsYou
            | Prop::IsOpponent
            | Prop::Is(_)
            | Prop::ActivePlayer
            | Prop::HasCardsIn(_)
            | Prop::Descended => false,
            Prop::Remembered => self.remembers(ctx, Target::Card(card.obj)),
            Prop::Core(t) => types.is(*t),
            Prop::Super(t) => types.supertypes.contains(t),
            Prop::Sub(t) => types.has_subtype(t),
            Prop::Color(c) => card.rules.colors.intersects(*c),
            Prop::Colorless => card.rules.colors == Colors::NONE,
            Prop::Multicolor => card.rules.colors.count() > 1,
            Prop::Monocolor => card.rules.colors.count() == 1,
            Prop::Kw(k) => card.now.kws.has(*k),
            Prop::Tapped => card.tapped,
            Prop::Token => card.token,
            Prop::Attacking => card.attacking,
            Prop::Blocking => card.blocking,
            Prop::Kicked => card.kicked,
            Prop::Historic => {
                types.is(CoreType::Artifact)
                    || types.supertypes.contains(&Supertype::Legendary)
                    || types.has_subtype("Saga")
            }
            Prop::HasSourceAttached => ctx.source.attached_to == Some(card.obj.id),
            Prop::Enchanted => card.enchanted,
            Prop::Equipped => card.equipped,
            Prop::EnteredThisTurn => card.entered_this_turn,
            Prop::Power(cmp, to) => compare(cmp, card.now.power, to),
            Prop::Toughness(cmp, to) => compare(cmp, card.now.toughness, to),
            Prop::ManaValue(cmp, to) => compare(cmp, mana_value(card), to),
            Prop::Counters(kind, cmp, n) => cmp.test(card.counters(kind), *n),
            Prop::HasCounters => !card.counters.is_empty(),
            Prop::ControlledBy(w) => self.is_one_of(w, card.controller, ctx),
            Prop::OwnedBy(w) => self.is_one_of(w, card.owner, ctx),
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
                let source = self.defined(d, ctx, &[]).into_iter().find_map(|t| match t {
                    Target::Card(o) => self.known(o).or_else(|| Some(self.snap(o.id))),
                    Target::Player(_) => None,
                });
                source.is_some_and(|source| self.matches(f, card, &Ctx { source, ..ctx.clone() }))
            }
            Prop::ExiledWithSource => card.exiled_with == Some(ctx.source.obj),
            Prop::InZone(z) => card.zone == *z,
            Prop::Named(n) => card.rules.name == *n,
            Prop::Shares(what, None) => shares(*what, card, &ctx.source),
            Prop::Shares(what, Some(d)) => {
                let cards = self.defined(d, ctx, &[]).into_iter().filter_map(|t| match t {
                    Target::Card(o) => self.known(o),
                    Target::Player(_) => None,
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
                    Prop::Fact(Fact::DealtDamageThisTurn) => self.player(p).damaged_this_turn,
                    Prop::Fact(Fact::LostLife) => self.player(p).life_lost_this_turn > 0,
                    Prop::Fact(Fact::Criminal) => self.player(p).crimes > 0,
                    Prop::Chosen => self.chosen(ctx).player == Some(p),
                    Prop::IsOpponent => p != ctx.you,
                    Prop::Remembered => self.remembers(ctx, Target::Player(p)),
                    Prop::Is(d) => self.defined(d, ctx, &[]).contains(&Target::Player(p)),
                    Prop::ActivePlayer => p == self.active,
                    Prop::Descended => self.player_trait(&PlayerTrait::Descended, p, ctx) > 0,
                    Prop::HasCardsIn(z) => self.cards_of(p, *z) > 0,
                    _ => false,
                };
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

    pub(crate) fn find(&self, zone: Zone, f: &Filter, ctx: &Ctx) -> Vec<CardId> {
        self.cards_in(zone).into_iter().filter(|id| self.matches(f, &self.snap(*id), ctx)).collect()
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
                    MathOp::NotNegative => n.max(0),
                    MathOp::Negate => n.saturating_neg(),
                }
            }),
        }
    }

    fn count(&self, c: &Count, ctx: &Ctx, steps: &[Step]) -> i32 {
        let source = || self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let players = |d: &Defined| self.defined_players(d, ctx, steps);
        match c {
            Count::XPaid => ctx.x,
            Count::Cards(zone, f) => len(&self.find(*zone, f, ctx)),
            Count::GreatestPower(f) => {
                self.find(Zone::Battlefield, f, ctx).iter().map(|id| self.card(*id).now.power).max().unwrap_or(0)
            }
            Count::Life(d) => players(d).iter().map(|p| self.player(*p).life).max().unwrap_or(0),
            Count::CardsInHand(d) => players(d).iter().map(|p| len(&self.player(*p).hand)).sum(),
            Count::SourcePower => source().now.power,
            Count::SourceToughness => source().now.toughness,
            Count::SourceCounters(kind) => source().counters(kind),
            Count::AllSourceCounters => source().counters.iter().map(|(_, n)| n).sum(),
            Count::TriggerCardPower => ctx
                .cause
                .as_ref()
                .and_then(|c| c.card.as_ref())
                .map_or(0, |c| self.known(c.obj).map_or(c.now.power, |k| k.now.power)),
            Count::TriggerAmount => ctx.cause.as_ref().map_or(0, |c| c.amount),
            Count::Remembered => {
                len(&self.memory(ctx).iter().filter(|t| matches!(t, Target::Card(_))).collect::<Vec<_>>())
            }
            Count::LifeLostThisWay => ctx.life_lost,
            Count::ForAffected(a) => self.amount(a, ctx, steps),
            Count::Var(name, otherwise) => match ctx.vars.iter().chain(&self.chosen(ctx).vars).find(|(k, _)| k == name)
            {
                Some((_, n)) => *n,
                None => otherwise.as_ref().map_or(0, |a| self.amount(a, ctx, steps)),
            },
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
            Count::TypesAmong(zone, f) => {
                let found: Vec<_> = self.find(*zone, f, ctx).iter().map(|id| self.snap(*id)).collect();
                len(&CoreType::ALL.iter().filter(|t| found.iter().any(|c| c.types().is(**t))).collect::<Vec<_>>())
            }
            Count::YourTurn => i32::from(self.active == ctx.you),
            Count::Kicked(yes, no) => self.amount(if ctx.kicked { yes } else { no }, ctx, steps),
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
            PlayerTrait::Drawn => player.drawn,
            PlayerTrait::Discarded => player.discarded,
            PlayerTrait::LandsPlayed => i32::try_from(player.lands_played).unwrap_or(i32::MAX),
            PlayerTrait::Descended => {
                let permanent = |c: &Snap| c.owner == p && !c.token && c.rules.is_permanent();
                let count = self.moves.iter().filter(|m| m.to == Zone::Graveyard && permanent(&m.after)).count();
                i32::try_from(count).unwrap_or(i32::MAX)
            }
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
            Milestone::Hellbent => self.player(p).hand.is_empty(),
            Milestone::Landfall => {
                let land = |c: &Snap| c.controller == p && c.rules.is(CoreType::Land);
                self.moves.iter().any(|m| m.to == Zone::Battlefield && land(&m.after))
            }
            Milestone::Revolt => self.moves.iter().any(|m| m.from == Zone::Battlefield && m.before.controller == p),
        }
    }

    /// The cards of a group, as they are or were, and how many players are in it.
    fn group(&self, group: &Group, ctx: &Ctx, steps: &[Step]) -> (Vec<Arc<Snap>>, Vec<PlayerId>) {
        match group {
            Group::Defined(d) => {
                let (mut cards, mut players) = (Vec::new(), Vec::new());
                for t in unique(self.defined(d, ctx, steps)) {
                    match t {
                        Target::Card(o) => cards.extend(self.known(o).map(|s| self.sized(s))),
                        Target::Player(p) => players.push(p),
                    }
                }
                (cards, players)
            }
            Group::TriggerCard => {
                let card = ctx.cause.as_ref().and_then(|c| c.card.clone());
                (card.map(|c| self.sized(self.known(c.obj).unwrap_or(c))).into_iter().collect(), Vec::new())
            }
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
        let (mut cards, players) = self.group(group, ctx, steps);
        if let Measure::Each(_, Trait::Power | Trait::Toughness) = measure {
            cards = cards.into_iter().map(|c| self.sized(c)).collect();
        }
        let value = |t: &Trait, c: &Snap| match t {
            Trait::Power => c.now.power,
            Trait::Toughness => c.now.toughness,
            Trait::ManaValue => mana_value(c),
            Trait::Colors => c.rules.colors.count() as i32,
            Trait::Counters(kind) => c.counters(kind),
            Trait::AllCounters => c.counters.iter().map(|(_, n)| n).sum(),
            Trait::X => c.x_paid,
            Trait::Symbols(colors) => c
                .rules
                .mana_cost
                .as_ref()
                .map_or(0, |m| m.symbols.iter().filter(|s| s.colors().intersects(*colors)).count() as i32),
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

    // --- memory ---

    /// What the source remembers. It is kept on the card itself, or on its last known copy.
    /// The source as it last was, if this is about a card that has moved since. All abilities of a
    /// card that is gone share what it remembers, as they do in Java, where the old card is still there.
    fn gone<'a>(&'a self, ctx: &'a Ctx) -> &'a Snap {
        let source = ctx.source.obj;
        self.card(source.id).last.as_ref().filter(|s| s.obj == source).unwrap_or(&ctx.source)
    }

    fn gone_mut<'a>(&'a mut self, ctx: &'a mut Ctx) -> &'a mut Snap {
        let source = ctx.source.obj;
        match &mut self.card_mut(source.id).last {
            Some(s) if s.obj == source => Arc::make_mut(s),
            _ => Arc::make_mut(&mut ctx.source),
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
        if self.is_current(source) { &self.card(source.id).chosen } else { &self.gone(ctx).chosen }
    }

    pub(crate) fn chosen_mut<'a>(&'a mut self, ctx: &'a mut Ctx) -> &'a mut Chosen {
        let source = ctx.source.obj;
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

    /// Power and toughness that a card works out for itself count wherever it is.
    pub(crate) fn own_size(&self, snap: &Arc<Snap>) -> Option<(i32, i32)> {
        let mut size = None;
        for s in &snap.rules.statics {
            if let Static::Continuous { affected: Affected::Source, modifiers: m, conditions } = &**s
                && conditions.is_empty()
                && (m.set_power.is_some() || m.set_toughness.is_some())
            {
                let ctx = self.ctx_of(Arc::clone(snap));
                let eval = |a: &Option<Amount>, old| a.as_ref().map_or(old, |a| self.amount(a, &ctx, &[]));
                size = Some((eval(&m.set_power, snap.now.power), eval(&m.set_toughness, snap.now.toughness)));
            }
        }
        size
    }

    pub(crate) fn defined(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<Target> {
        let cause = ctx.cause.as_deref();
        let players = |list: Vec<PlayerId>| list.into_iter().map(Target::Player).collect();
        let targeted = |steps: &[Step]| -> Vec<Target> {
            steps
                .iter()
                .rev()
                .find(|s| s.effect.target.is_some())
                .map_or_else(Vec::new, |s| s.targets.iter().map(|t| self.follow(*t)).collect())
        };
        let snap = |t: &Target| match t {
            Target::Card(o) => self.known(*o),
            Target::Player(_) => None,
        };
        let host = || {
            let source = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
            source.attached_to
        };
        let d_kind = d;
        match d {
            Defined::Source => {
                let o = ctx.source.obj;
                // CR 400.7: an ability can find its source after one move to a public zone
                let moved = Obj { stay: o.stay + 1, ..o };
                let public = matches!(self.card(o.id).zone, Zone::Graveyard | Zone::Exile);
                vec![Target::Card(if public && self.is_current(moved) { moved } else { o })]
            }
            Defined::You => vec![Target::Player(ctx.you)],
            Defined::Opponents => players(self.opponents(ctx.you)),
            Defined::Players => players(self.alive()),
            Defined::Targets => targeted(steps),
            Defined::AllTargets => ctx.targets.iter().map(|t| self.follow(*t)).collect(),
            Defined::ParentTargets if steps.is_empty() => ctx.parent.clone(),
            Defined::TargetedPlayers | Defined::TargetedCards => {
                let wanted = |t: &&Target| matches!(t, Target::Player(_)) == matches!(d, Defined::TargetedPlayers);
                let chosen = |s: &Step| s.targets.iter().filter(wanted).copied().collect::<Vec<_>>();
                let near = steps.iter().rev().map(chosen).find(|l| !l.is_empty());
                near.unwrap_or_else(|| ctx.targets.iter().filter(wanted).copied().collect())
            }
            Defined::ParentTargets => targeted(steps.split_last().map_or(&[], |(_, before)| before)),
            Defined::Remembered => {
                let now = |t| if let Target::Card(o) = t { Target::Card(self.obj(o.id)) } else { t };
                self.memory(ctx).into_iter().map(now).collect()
            }
            Defined::RememberedLki => self.memory(ctx).into_iter().map(|t| self.follow(t)).collect(),
            Defined::Imprinted => {
                let now = |t| if let Target::Card(o) = t { Target::Card(self.obj(o.id)) } else { t };
                self.imprinted(ctx).into_iter().map(now).collect()
            }
            Defined::ExiledWith => {
                let with = |id: &CardId| self.card(*id).exiled_with == Some(ctx.source.obj);
                let cards = self.cards_in(Zone::Exile).into_iter().filter(with);
                cards.map(|id| Target::Card(self.obj(id))).collect()
            }
            Defined::TopOfLibrary(n) => {
                let n = usize::try_from(self.amount(n, ctx, steps)).unwrap_or(0);
                self.player(ctx.you).library.iter().take(n).map(|id| Target::Card(self.obj(*id))).collect()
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
                found.retain(|t| match t {
                    Target::Card(o) => self.known(*o).is_some_and(|s| self.matches(f, &s, ctx)),
                    Target::Player(p) => self.player_matches(f, *p, ctx),
                });
                found
            }
            Defined::All(list) => unique(list.iter().flat_map(|d| self.defined(d, ctx, steps)).collect()),
            Defined::HostOf(d) => {
                let hosts = self.defined(d, ctx, steps).into_iter().filter_map(|t| snap(&t)?.attached_to);
                hosts.map(|id| Target::Card(self.obj(id))).collect()
            }
            Defined::AttachmentsOf(d) => {
                let hosts = self.defined(d, ctx, steps);
                let known = hosts.iter().filter_map(|t| if let Target::Card(o) = t { self.known(*o) } else { None });
                // whatever has become of them since, as Java asks for their current state
                known.flat_map(|h| h.attachments.clone()).map(|o| Target::Card(self.obj(o.id))).collect()
            }
            Defined::AttachedTo => host().map(|id| Target::Card(self.obj(id))).into_iter().collect(),
            Defined::TriggerCard => {
                let card = cause.and_then(|c| c.moved.or_else(|| c.card.as_ref().map(|s| s.obj)));
                card.map(Target::Card).into_iter().collect()
            }
            Defined::TriggerTarget => cause.and_then(|c| c.target).into_iter().collect(),
            Defined::Now(d) => {
                let now = |t| if let Target::Card(o) = t { Target::Card(self.obj(o.id)) } else { t };
                self.defined(d, ctx, steps).into_iter().map(now).collect()
            }
            Defined::TriggerPlayer => cause.and_then(|c| c.player).map(Target::Player).into_iter().collect(),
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
            Defined::ActivePlayer => players(vec![self.active]),
            Defined::ChosenCards => self.chosen(ctx).cards.iter().map(|id| Target::Card(self.obj(*id))).collect(),
            Defined::ChosenPlayer => self.chosen(ctx).player.map(Target::Player).into_iter().collect(),
            Defined::Except(all, some) => {
                let some = self.defined_players(some, ctx, steps);
                let all = self.defined_players(all, ctx, steps).into_iter();
                all.filter(|p| !some.contains(p)).map(Target::Player).collect()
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
                    Defined::TriggerTarget => cause.and_then(|c| c.target_snap.clone()).into_iter().collect(),
                    d => self.defined(d, ctx, steps).iter().filter_map(snap).collect(),
                };
                let controller = matches!(d_kind, Defined::ControllerOf(_));
                let players = cards.iter().map(|c| Target::Player(if controller { c.controller } else { c.owner }));
                players.collect()
            }
        }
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
            d => self.defined(d, ctx, steps).into_iter().filter_map(snap).collect(),
        }
    }

    /// Each player once, even if several things refer to them.
    pub(crate) fn defined_players(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<PlayerId> {
        unique(self.defined_players_each_time(d, ctx, steps))
    }

    /// Players as often as they are referred to. Drawing and gaining life count that.
    pub(crate) fn defined_players_each_time(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<PlayerId> {
        let players = self.defined(d, ctx, steps).into_iter().filter_map(|t| match t {
            Target::Player(p) if !self.player(p).lost => Some(p),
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
    "Shrine", "Shard", "Attraction", "Blood", "Bobblehead", "Book", "Clue", "Communicator", "Equipment", "Food",
    "Fortification", "Gold", "Heartwood", "Incubator", "Infinity", "Junk", "Lander", "Map", "Mutagen", "Powerstone",
    "Spacecraft", "Stone", "Treasure", "Vehicle", "Vibranium",
];

pub(crate) fn creature_types(card: &Snap) -> Vec<&str> {
    let types = card.types();
    if !types.is(CoreType::Creature) && !types.is(CoreType::Kindred) {
        return Vec::new();
    }
    types.subtypes.iter().map(String::as_str).filter(|t| !OTHER_SUBTYPES.contains(t)).collect()
}

fn card_types(cards: &[Arc<Snap>], permanent: bool) -> i32 {
    let spell = |t: &CoreType| matches!(t, CoreType::Instant | CoreType::Sorcery | CoreType::Kindred);
    let types = cards.iter().flat_map(|c| &c.types().core).filter(|t| !permanent || !spell(t));
    len(&unique(types.collect()))
}

pub(crate) fn shares(what: Shared, a: &Snap, b: &Snap) -> bool {
    match what {
        Shared::Name => a.rules.name == b.rules.name,
        Shared::Color => a.rules.colors.intersects(b.rules.colors),
        Shared::CreatureType => creature_types(a).iter().any(|t| creature_types(b).contains(t)),
        Shared::CardType => a.types().core.iter().any(|t| b.types().is(*t)),
        Shared::ManaValue => mana_value(a) == mana_value(b),
    }
}

pub(crate) fn mana_value(card: &Snap) -> i32 {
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
