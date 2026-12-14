//! Automatic players.

use forge_cards::CoreType;

use crate::decide::{Agent, Choice, Decision, Question};
use crate::rng::JavaRandom;
use crate::rules::{CardRules, Kw, Op, Pay, Phase, What, Zone};
use crate::state::{CardId, Game, PlayerId, Target};

/// Picks anything allowed. Finds engine bugs that sensible play never reaches.
pub struct Random(JavaRandom);

impl Random {
    pub fn new(seed: i64) -> Self {
        Self(JavaRandom::new(seed))
    }
}

impl Agent for Random {
    fn decide(&mut self, _: &Game, d: &Decision) -> Vec<usize> {
        if d.question == Question::Mulligan && self.0.below(4) > 0 {
            return vec![1];
        }
        // free abilities could otherwise go on for a very long time
        if d.question == Question::Priority && self.0.below(2) == 0 {
            return vec![0];
        }
        let most = d.max.min(d.choices.len());
        let n = d.min + self.0.below(most - d.min + 1);
        let mut all: Vec<_> = (0..d.choices.len()).collect();
        self.0.shuffle(&mut all);
        all.truncate(n);
        all
    }
}

/// Plays on curve, removes what it can and attacks when that looks good. It does not look ahead.
#[derive(Default)]
pub struct Simple {
    /// Abilities already used this turn, so nothing is repeated forever.
    used: Vec<(CardId, usize)>,
    turn: u32,
}

impl Simple {
    fn priority(&mut self, g: &Game, d: &Decision) -> usize {
        if self.turn != g.turn {
            (self.turn, self.used) = (g.turn, Vec::new());
        }
        let me = d.player;
        let best = d.choices.iter().enumerate().filter_map(|(i, c)| {
            let worth = match c {
                Choice::PlayLand(_) | Choice::PlayLandAs(..) => Some(1000),
                Choice::Cast(id) => cast_worth(g, me, &g.card(*id).rules),
                Choice::CastAs(id, way) => cast_worth(g, me, &g.as_face(*id, way.face).rules),
                Choice::Activate(id, n) if !self.used.contains(&(*id, *n)) => ability_worth(g, me, *id, *n),
                _ => None,
            };
            worth.map(|w| (w, i))
        });
        let Some((_, i)) = best.max_by_key(|(w, i)| (*w, std::cmp::Reverse(*i))) else { return 0 };
        if let Choice::Activate(id, n) = d.choices[i] {
            self.used.push((id, n));
        }
        i
    }
}

fn creature_value(g: &Game, id: CardId) -> i32 {
    let c = g.card(id);
    if !c.rules.is(CoreType::Creature) {
        return c.rules.mana_cost.as_ref().map_or(0, |m| m.mana_value());
    }
    2 * c.now.power.max(0) + c.now.toughness.max(0) + c.now.kws.iter().count() as i32
}

fn creatures(g: &Game, p: PlayerId) -> Vec<CardId> {
    let all = g.battlefield.iter().copied();
    all.filter(|id| g.card(*id).controller == p && g.card(*id).rules.is(CoreType::Creature)).collect()
}

fn own_main(g: &Game, me: PlayerId) -> bool {
    g.active == me && matches!(g.phase, Phase::Main1 | Phase::Main2) && g.stack.is_empty()
}

fn cast_worth(g: &Game, me: PlayerId, rules: &CardRules) -> Option<i32> {
    let cost = rules.mana_cost.as_ref().map_or(0, |m| m.mana_value());
    let Some(effect) = &rules.spell else { return own_main(g, me).then_some(100 + cost) };
    effect_worth(g, me, effect).map(|w| w + cost)
}

fn ability_worth(g: &Game, me: PlayerId, id: CardId, index: usize) -> Option<i32> {
    let card = g.card(id);
    let a = &card.rules.activated[index];
    if a.zone == Zone::Hand {
        // cycle what cannot be cast
        return (own_main(g, me) && card.rules.mana_cost.as_ref().is_some_and(|m| m.mana_value() > 5)).then_some(5);
    }
    if matches!(a.effect.op, Op::AttachSource) && card.attached_to.is_some() {
        return None;
    }
    let gives_up =
        |p: &crate::rules::Part| matches!(p.pay, Pay::Sacrifice(What::Cards(_)) | Pay::Discard(What::Cards(_)));
    if a.cost.parts.iter().any(gives_up) || a.cost.uses_up_source() && g.turn < 8 {
        return None;
    }
    effect_worth(g, me, &a.effect)
}

/// How much casting this now is worth, or `None` to hold it.
fn effect_worth(g: &Game, me: PlayerId, effect: &crate::rules::Effect) -> Option<i32> {
    let in_combat = g.phase == Phase::DeclareBlockers && g.stack.is_empty();
    let theirs = || g.opponents(me).into_iter().any(|p| !creatures(g, p).is_empty());
    match &effect.op {
        Op::CounterSpell => g.stack.last().is_some_and(|s| s.ctx.you != me).then_some(200),
        Op::Damage { .. } => own_main(g, me).then_some(50),
        Op::Pump { .. } if effect.is_harmful() => (own_main(g, me) && theirs()).then_some(40),
        Op::Pump { .. } => {
            let fighting = g.combat.iter().flat_map(|c| &c.attacks).any(|a| g.card(a.attacker.id).controller == me);
            (in_combat && fighting).then_some(30)
        }
        _ if effect.target.is_some() && effect.is_harmful() => (own_main(g, me) && theirs()).then_some(60),
        Op::AttachSource | Op::PutCounters { .. } => (own_main(g, me) && !creatures(g, me).is_empty()).then_some(45),
        Op::DamageAll { .. } | Op::DestroyAll { .. } => {
            let count = |p| creatures(g, p).len();
            let more = g.opponents(me).into_iter().map(count).sum::<usize>() > count(me) + 1;
            (own_main(g, me) && more).then_some(70)
        }
        _ => own_main(g, me).then_some(35),
    }
}

fn pick_targets(g: &Game, d: &Decision, harmful: bool) -> Vec<usize> {
    let worth = |c: &Choice| match c {
        Choice::Card(id) => {
            let theirs = g.card(*id).controller != d.player;
            let value = creature_value(g, *id);
            if theirs == harmful { 10 + value } else { -10 - value }
        }
        Choice::Player(p) => {
            let theirs = *p != d.player;
            let low = if g.player(*p).life <= 5 { 30 } else { 0 };
            if theirs == harmful { 12 + low } else { -50 }
        }
        _ => 0,
    };
    let mut order: Vec<_> = (0..d.choices.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(worth(&d.choices[*i])));
    let good = order.iter().filter(|i| worth(&d.choices[**i]) > 0).count();
    order.truncate(good.clamp(d.min, d.max.min(d.choices.len())));
    order
}

fn defending(g: &Game, t: Target) -> PlayerId {
    match t {
        Target::Player(p) => p,
        Target::Card(o) => g.card(o.id).controller,
        Target::Ability(a) => a.you,
    }
}

fn attackers(g: &Game, d: &Decision) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for (i, c) in d.choices.iter().enumerate() {
        let Choice::Attack(id, defender) = c else { continue };
        let a = &g.card(*id).now;
        if a.power <= 0 || out.iter().any(|o| matches!(d.choices[*o], Choice::Attack(other, _) if other == *id)) {
            continue;
        }
        let blockers: Vec<_> =
            creatures(g, defending(g, *defender)).into_iter().filter(|b| g.can_block(*b, *id)).collect();
        // fine if nothing blocks it well: whatever kills it would die too
        let safe = blockers.iter().all(|b| {
            let b = &g.card(*b).now;
            b.power < a.toughness || a.power >= b.toughness
        });
        let outnumbered = creatures(g, d.player).len() > 2 * blockers.len() + 1;
        if safe || outnumbered {
            out.push(i);
        }
    }
    out
}

fn block(g: &Game, d: &Decision, blocker: CardId) -> Vec<usize> {
    let b = g.card(blocker);
    let attacks = || g.combat.iter().flat_map(|c| &c.attacks).filter(|a| defending(g, a.defender) == d.player);
    let incoming: i32 =
        attacks().filter(|a| a.blockers.is_empty()).map(|a| g.card(a.attacker.id).now.power.max(0)).sum();
    let dying = incoming >= g.player(d.player).life;
    let worth = |c: &Choice| {
        let Choice::Card(id) = c else { return -1 };
        if !dying && (g.has(*id, Kw::Menace) || attacks().any(|a| a.attacker.id == *id && !a.blockers.is_empty())) {
            return -1;
        }
        let a = g.card(*id);
        let (kills, dies) = (b.now.power >= a.now.toughness, a.now.power >= b.now.toughness);
        match (kills, dies) {
            (true, false) => 100 + creature_value(g, *id),
            (false, false) => 50 + a.now.power,
            (true, true) if creature_value(g, *id) >= creature_value(g, blocker) => 20,
            _ if dying => 1 + a.now.power,
            _ => -1,
        }
    };
    let best = d.choices.iter().enumerate().max_by_key(|(_, c)| worth(c));
    best.filter(|(_, c)| worth(c) >= 0).map(|(i, _)| i).into_iter().collect()
}

impl Agent for Simple {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let value = |c: &Choice| match c {
            Choice::Card(id) if g.card(*id).zone == Zone::Battlefield => creature_value(g, *id),
            Choice::Card(id) => g.card(*id).rules.mana_cost.as_ref().map_or(1, |m| 2 + m.mana_value()),
            Choice::Number(n) => *n,
            _ => 0,
        };
        let sorted = |best_first: bool, n: usize| {
            let mut order: Vec<_> = (0..d.choices.len()).collect();
            order.sort_by_key(|i| if best_first { -value(&d.choices[*i]) } else { value(&d.choices[*i]) });
            order.truncate(n);
            order
        };
        let most = d.max.min(d.choices.len());
        match &d.question {
            Question::Priority => vec![self.priority(g, d)],
            Question::Mulligan => {
                let hand = &g.player(d.player).hand;
                let lands = hand.iter().filter(|id| g.card(**id).rules.is(CoreType::Land)).count();
                vec![usize::from((2..=5).contains(&lands) || hand.len() < 7)]
            }
            Question::Target { harmful, .. } => pick_targets(g, d, *harmful),
            Question::Attack => attackers(g, d),
            Question::Block(id) => match block(g, d, *id) {
                // it may have to block something
                answer if answer.is_empty() && d.min > 0 => vec![0],
                answer => answer,
            },
            Question::Extra(_)
            | Question::Exert
            | Question::Gift
            | Question::PayAttack(_)
            | Question::Enlist(_)
            | Question::May(_)
            | Question::PayUnless { paid: false, .. }
            | Question::PayTrigger(_)
            | Question::Untap
            | Question::DiscardInstead => vec![0],
            Question::PayUnless { paid: true, .. } => vec![1],
            // what its own text does is better
            Question::KeepTargets { .. } => vec![1],
            Question::Replacement | Question::DamageSource => vec![0],
            Question::Source => vec![0],
            Question::X | Question::Times(_) | Question::MoreMana { .. } | Question::DrawUpTo => sorted(true, 1),
            Question::Find(_) | Question::KeepLegend | Question::UntapSome => sorted(true, most),
            Question::Discard | Question::Sacrifice | Question::Bottom => sorted(false, d.min),
            Question::ScryBottom | Question::Surveil => Vec::new(),
            // the first amount offered is the usual one
            Question::CombatDamage(..) => vec![0],
            Question::Assist | Question::Help => (0..d.min).collect(),
            _ => (0..d.min.max(1).min(most)).collect(),
        }
    }
}

/// Plays like `inner` and writes down every answer.
pub struct Recorder<'a> {
    pub inner: Box<dyn Agent + 'a>,
    pub answers: std::rc::Rc<std::cell::RefCell<Vec<Vec<usize>>>>,
}

impl Agent for Recorder<'_> {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let answer = self.inner.decide(g, d);
        self.answers.borrow_mut().push(answer.clone());
        answer
    }
}

/// Gives recorded answers again, in order. All players share one list.
pub struct Replay(pub std::rc::Rc<std::cell::RefCell<std::vec::IntoIter<Vec<usize>>>>);

impl Agent for Replay {
    fn decide(&mut self, _: &Game, _: &Decision) -> Vec<usize> {
        // too few answers shows up as an illegal one
        self.0.borrow_mut().next().unwrap_or_else(|| vec![usize::MAX])
    }
}
