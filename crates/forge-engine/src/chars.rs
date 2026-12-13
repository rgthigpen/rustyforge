//! Characteristics of permanents, and everything that asks about them: filters and amounts.

use std::sync::Arc;

use forge_cards::mana::Colors;
use forge_cards::{CoreType, Supertype};

use crate::replace::{Attempt, What};
use crate::rules::{
    Affected, Alternative, Amount, Base, Condition, Count, CounterKind, Defined, Filter, Kw, KwSet, MathOp, Prop,
    Static, Whose, Zone,
};
use crate::state::{AbilityKind, CardId, Chars, Chosen, Ctx, Game, Obj, PlayerId, Snap, Step, Target};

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
            kicked: source.kicked,
            source,
            cause: None,
            life_lost: 0,
            targets: Vec::new(),
            gathered: None,
            recalled: Vec::new(),
            recalled_amount: 0,
            attempt: None,
        }
    }

    // --- continuous effects ---

    /// Works out every permanent's characteristics again (CR 613).
    ///
    /// Abilities are added before power and toughness, so later layers can depend on earlier ones.
    pub(crate) fn refresh(&mut self) {
        let ids = self.battlefield.clone();
        for &id in &ids {
            let c = self.card_mut(id);
            c.rules = Arc::clone(&c.printed);
            c.now = Chars { power: c.rules.power, toughness: c.rules.toughness, kws: c.rules.kws };
        }
        let mut statics: Vec<(u64, CardId, Arc<Static>)> = Vec::new();
        // effects in the command zone work too, but nothing affects them
        for &id in ids.iter().chain(&self.cards_in(Zone::Command)) {
            let c = self.card(id);
            statics.extend(c.rules.statics.iter().map(|s| (c.timestamp, id, Arc::clone(s))));
        }
        statics.sort_by_key(|(time, ..)| *time);

        // layer 6: abilities
        for (_, id, s) in &statics {
            if let Static::Continuous { affected, modifiers, conditions } = &**s
                && modifiers.kws != KwSet::EMPTY
            {
                for target in self.affected(*id, affected, conditions) {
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
            let card = self.card(id);
            let n = card.counters(&CounterKind::P1P1) - card.counters(&CounterKind::M1M1);
            let now = &mut self.card_mut(id).now;
            now.power += n;
            now.toughness += n;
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

    // --- filters ---

    pub(crate) fn matches(&self, f: &Filter, card: &Snap, ctx: &Ctx) -> bool {
        f.0.iter().any(|a| self.alternative_matches(a, card, ctx))
    }

    fn alternative_matches(&self, a: &Alternative, card: &Snap, ctx: &Ctx) -> bool {
        let types = card.types();
        let base = match &a.base {
            Base::Card => !card.effect,
            Base::Emblem => card.effect && card.rules.name.starts_with("Emblem"),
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
            // it is still the same card once it has moved
            Prop::SelfCard => card.obj.id == ctx.source.obj.id,
            Prop::Other => card.obj.id != ctx.source.obj.id,
            Prop::YouControl => card.controller == ctx.you,
            Prop::YouDontControl => card.controller != ctx.you,
            Prop::YouOwn => card.owner == ctx.you,
            Prop::YouDontOwn => card.owner != ctx.you,
            Prop::IsYou
            | Prop::IsOpponent
            | Prop::IsActive
            | Prop::ControlsHost
            | Prop::OwnsSource
            | Prop::ControlsSource
            | Prop::Controls(..)
            | Prop::LifeTotal(..) => false,
            Prop::Remembered => self.remembers(ctx, Target::Card(card.obj)),
            Prop::ChosenColor => card.rules.colors.intersects(self.chosen(ctx).colors),
            Prop::ChosenType => {
                self.chosen(ctx).kind.is_some_and(|t| types.has_subtype(&t) || types.core.iter().any(|c| c.name() == t))
            }
            Prop::ChosenPlayer => false,
            Prop::Imprinted => self.chosen(ctx).imprinted.iter().any(|o| o.id == card.obj.id),
            Prop::ChosenCard(strict) => {
                self.chosen(ctx).cards.iter().any(|o| o.id == card.obj.id && (!strict || o.stay == card.obj.stay))
            }
            Prop::Recalled => ctx.recalled.iter().any(|t| matches!(t, Target::Card(o) if o.id == card.obj.id)),
            Prop::EffectSource => {
                self.card(ctx.source.obj.id).effect_of.as_ref().is_some_and(|s| s.obj.id == card.obj.id)
            }
            Prop::Core(t) => types.is(*t),
            Prop::Super(t) => types.supertypes.contains(t),
            Prop::Sub(t) => types.has_subtype(t),
            Prop::Color(c) => card.rules.colors.intersects(*c),
            Prop::Colorless => card.rules.colors == Colors::NONE,
            Prop::Multicolor => card.rules.colors.count() > 1,
            Prop::Monocolor => card.rules.colors.count() == 1,
            Prop::Kw(k) => card.now.kws.has(*k),
            Prop::ControlledBy(whose) => self.is_theirs(whose, card.controller, ctx),
            Prop::OwnedBy(whose) => self.is_theirs(whose, card.owner, ctx),
            Prop::ActivePlayerControls => card.controller == self.active,
            Prop::ChosenPlayerControls => self.chosen(ctx).player == Some(card.controller),
            Prop::DefenderControls => {
                let attacks = self.combat.iter().flat_map(|c| &c.attacks);
                attacks.filter(|a| a.attacker.id == ctx.source.obj.id).any(|a| a.defender == card.controller)
            }
            Prop::InZone(zone) => card.zone == *zone,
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
        }
    }

    fn is_theirs(&self, whose: &Whose, p: PlayerId, ctx: &Ctx) -> bool {
        match whose {
            Whose::Filter(f) => self.player_matches(f, p, ctx),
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
                    Prop::IsOpponent => p != ctx.you,
                    Prop::Remembered => self.remembers(ctx, Target::Player(p)),
                    Prop::ChosenPlayer => self.chosen(ctx).player == Some(p),
                    Prop::IsActive => self.active == p,
                    Prop::OwnsSource => ctx.source.owner == p,
                    Prop::ControlsSource => ctx.source.controller == p,
                    Prop::ControlsHost => {
                        let source = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
                        source.attached_to.is_some_and(|id| self.card(id).controller == p)
                    }
                    Prop::Controls(f, cmp, n) => {
                        let mut own = self.find(Zone::Battlefield, f, ctx);
                        own.retain(|id| self.card(*id).controller == p);
                        cmp.test(len(&own), self.amount(n, ctx, &[]))
                    }
                    Prop::LifeTotal(cmp, n) => cmp.test(self.player(p).life, self.amount(n, ctx, &[])),
                    _ => false,
                };
                holds != *negated
            });
            (base && props) != a.negated
        })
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
                    MathOp::NotNegative => n.max(0),
                    MathOp::Negate => n.saturating_neg(),
                }
            }),
        }
    }

    fn count(&self, c: &Count, ctx: &Ctx, steps: &[Step]) -> i32 {
        let source = || self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let nearest = || self.defined(&Defined::Targets, ctx, steps).first().copied();
        let target = || match nearest().or_else(|| ctx.targets.first().copied()).as_ref() {
            Some(Target::Card(o)) => self.known(*o),
            _ => None,
        };
        let players = |d: &Defined| self.defined_players(d, ctx, steps);
        let recalled = || -> Vec<Arc<Snap>> {
            let cards = ctx.recalled.iter().filter_map(|t| if let Target::Card(o) = t { self.known(*o) } else { None });
            cards.collect()
        };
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
            Count::TargetPower => target().map_or(0, |t| t.now.power),
            Count::TargetToughness => target().map_or(0, |t| t.now.toughness),
            Count::TargetManaValue => target().map_or(0, |t| mana_value(&t)),
            Count::TriggerCardPower => ctx
                .cause
                .as_ref()
                .and_then(|c| c.card.as_ref())
                .map_or(0, |c| self.known(c.obj).map_or(c.now.power, |k| k.now.power)),
            Count::TriggerAmount => ctx.cause.as_ref().map_or(0, |c| c.amount),
            Count::Remembered => len(&self.memory(ctx)),
            Count::LifeLostThisWay => ctx.life_lost,
            Count::Recalled => len(&recalled()),
            Count::RecalledAmount => ctx.recalled_amount,
            Count::RecalledPower => recalled().iter().map(|c| c.now.power).sum(),
            Count::RecalledToughness => recalled().iter().map(|c| c.now.toughness).sum(),
            Count::RecalledManaValue => recalled().iter().map(|c| mana_value(c)).sum(),
            Count::CardTypes(zone) => {
                let own = self.cards_in(*zone).into_iter().filter(|id| self.card(*id).owner == ctx.you);
                let mut types: Vec<CoreType> = Vec::new();
                for t in own.flat_map(|id| self.card(id).rules.types.core.clone()) {
                    if !types.contains(&t) {
                        types.push(t);
                    }
                }
                len(&types)
            }
            Count::DamageTaken(d) => players(d).iter().map(|p| self.player(*p).damage_taken).sum(),
            Count::Revolt => i32::from(self.left_this_turn.contains(&ctx.you)),
            Count::PhaseIs(phases) => i32::from(phases.contains(&self.phase)),
            Count::ChosenNumber => self.card(ctx.source.obj.id).chosen_number.unwrap_or(0),
            Count::Shield(start) => self.card(ctx.source.obj.id).shield.unwrap_or(*start),
            Count::Replaced => ctx.attempt.as_ref().map_or(0, |e| e.counting.unwrap_or_else(|| e.amount())),
            Count::Matching(d, f) => {
                let fits = |t: &Target| match t {
                    Target::Player(p) => self.player_matches(f, *p, ctx),
                    Target::Card(o) => self.known(*o).is_some_and(|c| self.matches(f, &c, ctx)),
                };
                len(&self.defined(d, ctx, steps).into_iter().filter(fits).collect::<Vec<_>>())
            }
            Count::ForAffected(a) => self.amount(a, ctx, steps),
            Count::YourTurn => i32::from(self.active == ctx.you),
            Count::Kicked(yes, no) => self.amount(if ctx.kicked { yes } else { no }, ctx, steps),
            Count::Morbid(yes, no) => self.amount(if self.creature_died { yes } else { no }, ctx, steps),
        }
    }

    // --- memory ---

    /// What was chosen for the source, also while it is still on its way to the battlefield.
    pub(crate) fn chosen(&self, ctx: &Ctx) -> Chosen {
        let o = ctx.source.obj;
        if let Some(Attempt { what: What::Move { how, .. }, affected, .. }) = ctx.attempt.as_deref()
            && *affected == Target::Card(o)
        {
            return how.chosen.clone();
        }
        if self.is_current(o) { self.card(o.id).chosen.clone() } else { ctx.source.chosen.clone() }
    }

    /// What the source remembers. It is kept on the card itself, or on its last known copy.
    pub(crate) fn memory(&self, ctx: &Ctx) -> Vec<Target> {
        let source = ctx.source.obj;
        if self.is_current(source) { self.card(source.id).remembered.clone() } else { ctx.source.remembered.clone() }
    }

    /// A card stays remembered wherever it goes.
    fn remembers(&self, ctx: &Ctx, t: Target) -> bool {
        self.memory(ctx).into_iter().any(|r| match (r, t) {
            (Target::Card(a), Target::Card(b)) => a.id == b.id,
            (a, b) => a == b,
        })
    }

    pub(crate) fn remember(&mut self, ctx: &mut Ctx, new: impl IntoIterator<Item = Target>) {
        for t in new {
            if !self.remembers(ctx, t) {
                let source = ctx.source.obj;
                if self.is_current(source) {
                    self.card_mut(source.id).remembered.push(t);
                } else {
                    Arc::make_mut(&mut ctx.source).remembered.push(t);
                }
            }
        }
    }

    pub(crate) fn forget_all(&mut self, ctx: &mut Ctx) {
        self.card_mut(ctx.source.obj.id).remembered.clear();
        Arc::make_mut(&mut ctx.source).remembered.clear();
    }

    // --- references ---

    /// Java keeps the same object when a card moves to the battlefield, so a target that was put
    /// there is still the target.
    fn follow(&self, t: Target) -> Target {
        match t {
            Target::Card(o) if !self.is_current(o) => {
                let card = self.card(o.id);
                let arrived = card.zone == Zone::Battlefield && card.last.as_ref().is_some_and(|l| l.obj == o);
                Target::Card(if arrived { self.obj(o.id) } else { o })
            }
            t => t,
        }
    }

    /// Keywords a card has wherever it is because of what it says about itself, such as flash while
    /// you control something.
    pub(crate) fn own_keywords(&self, snap: &Arc<Snap>) -> KwSet {
        let mut kws = snap.now.kws;
        for s in &snap.rules.statics {
            if let Static::Continuous { affected: Affected::Source, modifiers, conditions } = &**s
                && modifiers.kws != KwSet::EMPTY
                && self.all_hold(conditions, &self.ctx_of(Arc::clone(snap)))
            {
                kws = kws.union(modifiers.kws);
            }
        }
        kws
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
            Defined::ParentTargets => targeted(steps.split_last().map_or(&[], |(_, before)| before)),
            Defined::Remembered => {
                let now = |t| if let Target::Card(o) = t { Target::Card(self.obj(o.id)) } else { t };
                self.memory(ctx).into_iter().map(now).collect()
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
            Defined::EffectSource => {
                let mut root = self.card(ctx.source.obj.id).effect_of.clone();
                // an effect can come from another effect
                while let Some(from) = root.as_ref().and_then(|s| self.card(s.obj.id).effect_of.clone()) {
                    root = Some(from);
                }
                root.map(|s| Target::Card(s.obj)).into_iter().collect()
            }
            Defined::Valid(zone, f) => {
                self.find(*zone, f, ctx).into_iter().map(|id| Target::Card(self.obj(id))).collect()
            }
            Defined::Recalled => ctx.recalled.clone(),
            Defined::Imprinted => self.chosen(ctx).imprinted.into_iter().map(Target::Card).collect(),
            Defined::ChosenCard => self.chosen(ctx).cards.into_iter().map(Target::Card).collect(),
            Defined::ChosenPlayer => self.chosen(ctx).player.map(Target::Player).into_iter().collect(),
            Defined::Replaced => {
                let more = |e: &crate::replace::Attempt| match &e.what {
                    What::Damage(d) => d.more_targets.clone(),
                    _ => Vec::new(),
                };
                ctx.attempt.iter().flat_map(|e| std::iter::once(e.affected).chain(more(e))).collect()
            }
            Defined::ReplacedSource => match ctx.attempt.as_ref().map(|e| &e.what) {
                Some(What::Damage(d)) => d.sources.iter().map(|s| Target::Card(s.obj)).collect(),
                _ => Vec::new(),
            },
            Defined::DefendingPlayer => cause.and_then(|c| c.defender).map(Target::Player).into_iter().collect(),
            Defined::Both(a, b) => {
                let mut both = self.defined(a, ctx, steps);
                both.extend(self.defined(b, ctx, steps));
                both
            }
            Defined::OrController(d) => {
                let whose = |t: Target| match t {
                    Target::Player(_) => Some(t),
                    t => snap(&t).map(|c| Target::Player(c.controller)),
                };
                self.defined(d, ctx, steps).into_iter().filter_map(whose).collect()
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

pub(crate) fn mana_value(card: &Snap) -> i32 {
    let x = if card.zone == Zone::Stack { card.x_paid } else { 0 };
    card.rules.mana_cost.as_ref().map_or(0, |m| {
        let xs = m.symbols.iter().filter(|s| **s == forge_cards::mana::ManaSymbol::X).count();
        m.mana_value() + x * i32::try_from(xs).unwrap_or(0)
    })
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
