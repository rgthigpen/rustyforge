//! Characteristics of permanents, and everything that asks about them: filters and amounts.

use std::sync::Arc;

use forge_cards::mana::Colors;
use forge_cards::{CoreType, Supertype};

use crate::rules::{Alternative, Amount, Base, Condition, Count, Defined, Filter, Kw, MathOp, Prop, Static, Zone};
use crate::state::{CardId, Ctx, Game, Obj, PlayerId, Snap, Step, Target};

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
            root: None,
            item: 0,
        }
    }

    // --- rules from static abilities ---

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
        self.guarded_from_blocks(attacker, blocker)
            || self.battlefield.iter().any(|id| {
                self.card(*id).rules.statics.iter().any(|s| match &**s {
                    Static::CantBlockBy { attacker: a, blocker: b, conditions } => {
                        let ctx = self.ctx(*id);
                        self.matches(a, attacker, &ctx)
                            && self.matches(b, blocker, &ctx)
                            && self.all_hold(conditions, &ctx)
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
            Prop::SelfCard => card.obj == ctx.source.obj,
            Prop::Other => card.obj != ctx.source.obj,
            Prop::YouControl => card.controller == ctx.you,
            Prop::YouDontControl => card.controller != ctx.you,
            Prop::YouOwn => card.owner == ctx.you,
            Prop::YouDontOwn => card.owner != ctx.you,
            Prop::IsYou | Prop::IsOpponent => false,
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
            Prop::Enchanted => {
                card.attachments.map_or_else(|| self.has_attached(card.obj.id, "Aura"), |(enchanted, _)| enchanted)
            }
            Prop::Equipped => {
                card.attachments.map_or_else(|| self.has_attached(card.obj.id, "Equipment"), |(_, equipped)| equipped)
            }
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
                    Prop::Remembered => self.remembers(ctx, Target::Player(p)),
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
        self.cards_in(zone).into_iter().filter(|id| self.matches(f, &self.look(*id), ctx)).collect()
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
            Count::ForAffected(a) => self.amount(a, ctx, steps),
            Count::Outgrown => {
                let creature = |s: &Arc<Snap>| s.types().is(CoreType::Creature);
                let moved = ctx.cause.as_ref().and_then(|c| c.moved).and_then(|o| self.known(o)).filter(creature);
                let source = Some(source()).filter(creature);
                let bigger = moved
                    .zip(source)
                    .is_some_and(|(m, s)| m.now.power > s.now.power || m.now.toughness > s.now.toughness);
                i32::from(bigger)
            }
            Count::YourTurn => i32::from(self.active == ctx.you),
            Count::Kicked(yes, no) => self.amount(if ctx.kicked { yes } else { no }, ctx, steps),
            Count::Morbid(yes, no) => self.amount(if self.creature_died { yes } else { no }, ctx, steps),
        }
    }

    // --- memory ---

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
            Defined::TriggerTarget => cause.map_or_else(Vec::new, |c| {
                c.target.into_iter().chain(c.more_targets.iter().map(|s| Target::Card(s.obj))).collect()
            }),
            Defined::Now(d) => {
                let now = |t| if let Target::Card(o) = t { Target::Card(self.obj(o.id)) } else { t };
                self.defined(d, ctx, steps).into_iter().map(now).collect()
            }
            Defined::TriggerPlayer => cause.and_then(|c| c.player).map(Target::Player).into_iter().collect(),
            Defined::DefendingPlayer => cause.and_then(|c| c.defender).map(Target::Player).into_iter().collect(),
            Defined::ControllerOf(d) | Defined::OwnerOf(d) => {
                let cards: Vec<_> = match &**d {
                    // these are judged as they were when it happened
                    Defined::TriggerCard => cause.and_then(|c| c.card.clone()).into_iter().collect(),
                    Defined::TriggerTarget => {
                        cause.map_or_else(Vec::new, |c| c.target_snap.iter().chain(&c.more_targets).cloned().collect())
                    }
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
