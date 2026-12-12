//! Characteristics of permanents, and everything that asks about them: filters and amounts.

use std::sync::Arc;

use forge_cards::mana::Colors;
use forge_cards::{CoreType, Supertype};

use crate::rules::{
    Affected, Alternative, Amount, Base, Condition, Count, CounterKind, Defined, Filter, Kw, KwSet, MathOp, Prop,
    Static, Zone,
};
use crate::state::{CardId, Chars, Ctx, Game, Obj, PlayerId, Snap, Step, Target};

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
            remembered: Vec::new(),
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
            c.now = Chars { power: c.rules.power, toughness: c.rules.toughness, kws: c.rules.kws };
        }
        let mut statics: Vec<(u64, CardId, Arc<Static>)> = Vec::new();
        for &id in &ids {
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
                let ctx = self.ctx(*id);
                let (p, t) = self.pair(&m.set_power, &m.set_toughness, &ctx);
                for target in self.affected(*id, affected, conditions) {
                    let now = &mut self.card_mut(target).now;
                    now.power = p.unwrap_or(now.power);
                    now.toughness = t.unwrap_or(now.toughness);
                }
            }
        }

        // layer 7c: counters and everything that adds
        for &id in &ids {
            let snap = self.snap(id);
            let n = snap.counters(&CounterKind::P1P1) - snap.counters(&CounterKind::M1M1);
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
                let ctx = self.ctx(*id);
                let (p, t) = self.pair(&m.power, &m.toughness, &ctx);
                for target in self.affected(*id, affected, conditions) {
                    let now = &mut self.card_mut(target).now;
                    now.power += p.unwrap_or(0);
                    now.toughness += t.unwrap_or(0);
                }
            }
        }
    }

    fn pair(&self, p: &Option<Amount>, t: &Option<Amount>, ctx: &Ctx) -> (Option<i32>, Option<i32>) {
        (p.as_ref().map(|a| self.amount(a, ctx, &[])), t.as_ref().map(|a| self.amount(a, ctx, &[])))
    }

    fn affected(&self, source: CardId, affected: &Affected, conditions: &[Condition]) -> Vec<CardId> {
        let ctx = self.ctx(source);
        if !self.all_hold(conditions, &ctx) {
            return Vec::new();
        }
        match affected {
            Affected::Source => vec![source],
            Affected::AttachedTo(f) => {
                let to = self.card(source).attached_to.filter(|to| self.card(*to).zone == Zone::Battlefield);
                to.filter(|to| self.matches(f, &self.snap(*to), &ctx)).into_iter().collect()
            }
            Affected::Filter(f) => {
                self.battlefield.iter().copied().filter(|id| self.matches(f, &self.snap(*id), &ctx)).collect()
            }
        }
    }

    /// Whether a static on the battlefield stops `blocker` from blocking `attacker`.
    pub(crate) fn block_forbidden(&self, attacker: &Snap, blocker: &Snap) -> bool {
        self.battlefield.iter().any(|id| {
            self.card(*id).rules.statics.iter().any(|s| match &**s {
                Static::CantBlockBy { attacker: a, blocker: b, conditions } => {
                    let ctx = self.ctx(*id);
                    self.matches(a, attacker, &ctx) && self.matches(b, blocker, &ctx) && self.all_hold(conditions, &ctx)
                }
                Static::Continuous { .. } => false,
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
            Prop::SelfCard => card.obj == ctx.source.obj,
            Prop::Other => card.obj != ctx.source.obj,
            Prop::YouControl => card.controller == ctx.you,
            Prop::YouDontControl => card.controller != ctx.you,
            Prop::YouOwn => card.owner == ctx.you,
            Prop::YouDontOwn => card.owner != ctx.you,
            Prop::IsYou | Prop::IsOpponent => false,
            Prop::Remembered => ctx.remembered.contains(&Target::Card(card.obj)),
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
                    Prop::Remembered => ctx.remembered.contains(&Target::Player(p)),
                    _ => false,
                };
                holds != *negated
            });
            (base && props) != a.negated
        })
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
                    MathOp::Negate => n.saturating_neg(),
                }
            }),
        }
    }

    fn count(&self, c: &Count, ctx: &Ctx, steps: &[Step]) -> i32 {
        let source = || self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let target = || match self.defined(&Defined::Targets, ctx, steps).first() {
            Some(Target::Card(o)) => self.known(*o),
            _ => None,
        };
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
            Count::TargetPower => target().map_or(0, |t| t.now.power),
            Count::TargetToughness => target().map_or(0, |t| t.now.toughness),
            Count::TargetManaValue => target().map_or(0, |t| mana_value(&t)),
            Count::TriggerCardPower => ctx
                .cause
                .as_ref()
                .and_then(|c| c.card.as_ref())
                .map_or(0, |c| self.known(c.obj).map_or(c.now.power, |k| k.now.power)),
            Count::TriggerAmount => ctx.cause.as_ref().map_or(0, |c| c.amount),
            Count::Remembered => len(&ctx.remembered),
            Count::YourTurn => i32::from(self.active == ctx.you),
            Count::Kicked(yes, no) => self.amount(if ctx.kicked { yes } else { no }, ctx, steps),
            Count::Morbid(yes, no) => self.amount(if self.creature_died { yes } else { no }, ctx, steps),
        }
    }

    // --- references ---

    pub(crate) fn defined(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<Target> {
        let cause = ctx.cause.as_deref();
        let players = |list: Vec<PlayerId>| list.into_iter().map(Target::Player).collect();
        let targeted = |steps: &[Step]| {
            steps.iter().rev().find(|s| s.effect.target.is_some()).map_or_else(Vec::new, |s| s.targets.clone())
        };
        let snap = |t: &Target| match t {
            Target::Card(o) => self.known(*o),
            Target::Player(_) => None,
        };
        let host = || {
            let source = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
            source.attached_to
        };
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
            Defined::EarlierTargets => targeted(steps.split_last().map_or(&[], |(_, before)| before)),
            Defined::TargetController => targeted(steps)
                .iter()
                .map(|t| match t {
                    Target::Player(p) => Some(*p),
                    Target::Card(_) => snap(t).map(|s| s.controller),
                })
                .filter_map(|p| p.map(Target::Player))
                .collect(),
            Defined::TargetOwner => {
                targeted(steps).iter().filter_map(|t| snap(t).map(|s| Target::Player(s.owner))).collect()
            }
            Defined::Remembered => ctx.remembered.clone(),
            Defined::RememberedController => {
                ctx.remembered.iter().filter_map(|t| snap(t).map(|s| Target::Player(s.controller))).collect()
            }
            Defined::AttachedTo => host().map(|id| Target::Card(self.obj(id))).into_iter().collect(),
            Defined::AttachedToController => {
                host().map(|id| Target::Player(self.card(id).controller)).into_iter().collect()
            }
            Defined::TriggerCard => {
                let card = cause.and_then(|c| c.moved.or_else(|| c.card.as_ref().map(|s| s.obj)));
                card.map(Target::Card).into_iter().collect()
            }
            Defined::TriggerCardController => {
                cause.and_then(|c| c.card.as_ref()).map(|s| Target::Player(s.controller)).into_iter().collect()
            }
            Defined::TriggerCardOwner => {
                cause.and_then(|c| c.card.as_ref()).map(|s| Target::Player(s.owner)).into_iter().collect()
            }
            Defined::TriggerTarget => cause.and_then(|c| c.target).into_iter().collect(),
            Defined::TriggerTargetController => {
                let player = cause.and_then(|c| match c.target {
                    Some(Target::Player(p)) => Some(p),
                    _ => c.target_snap.as_ref().map(|s| s.controller),
                });
                player.map(Target::Player).into_iter().collect()
            }
            Defined::TriggerPlayer => cause.and_then(|c| c.player).map(Target::Player).into_iter().collect(),
            Defined::DefendingPlayer => cause.and_then(|c| c.defender).map(Target::Player).into_iter().collect(),
        }
    }

    pub(crate) fn defined_players(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<PlayerId> {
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
        cards.collect()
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
