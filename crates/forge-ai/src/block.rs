//! Blocking and dividing combat damage: Forge's `AiBlockController` and the damage part of `ComputerUtilCombat`.

use std::collections::HashMap;

use forge_engine::decide::{Choice, Decision};
use forge_engine::state::{CardId, Game, PlayerId, Target};

use crate::fight::{Fighter, Scene, can_destroy, cost_to_kill};

/// What each creature of the player blocks, worked out once for all blockers of one combat.
#[derive(Clone, Debug, Default)]
pub struct Blocks {
    pub key: (u32, u8, u64),
    pub map: HashMap<CardId, Vec<CardId>>,
}

fn poison_of(g: &Game, p: PlayerId) -> i32 {
    g.player(p)
        .counters
        .iter()
        .filter(|(k, _)| matches!(k, forge_engine::rules::CounterKind::Named(n) if &**n == "POISON"))
        .map(|(_, n)| *n)
        .sum()
}

/// A number for what is attacking, so that a plan is made again when that changes.
pub fn key(g: &Game, me: PlayerId) -> (u32, u8, u64) {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for a in g.combat.iter().flat_map(|c| &c.attacks) {
        h = (h ^ u64::from(a.attacker.id.0)).wrapping_mul(0x100_0000_01b3);
    }
    (g.turn, me.0, h)
}

/// Who blocks what for this player, as Java's `assignBlockersForCombat` has it.
pub fn plan(g: &Game, me: PlayerId) -> Blocks {
    let mut out = Blocks { key: key(g, me), map: HashMap::new() };
    let Some(combat) = &g.combat else { return out };
    let attacks: Vec<_> =
        combat.attacks.iter().filter(|a| g.defends(me, combat, a) && g.on_battlefield(a.attacker)).collect();
    let options = g.block_options(me);
    if attacks.is_empty() || options.is_empty() {
        return out;
    }
    let att_ids: Vec<CardId> = attacks.iter().map(|a| a.attacker.id).collect();
    let can = options.iter().map(|(_, open, _)| att_ids.iter().map(|a| open.contains(a)).collect()).collect();
    let life = g.player(me).life;
    let scene = Scene {
        g,
        atts: att_ids.iter().map(|id| Fighter::of(g, *id)).collect(),
        blks: options.iter().map(|(b, ..)| Fighter::of(g, *b)).collect(),
        can,
        at_me: attacks.iter().map(|a| a.defender == Target::Player(me)).collect(),
        life,
        poison: poison_of(g, me),
        diff: i64::from(life) * 2 - 5,
    };
    let plan = scene.plan();
    for (b, (id, ..)) in options.iter().enumerate() {
        let to: Vec<CardId> = plan.blocks(b).into_iter().map(|a| att_ids[a]).collect();
        out.map.insert(*id, to);
    }
    out
}

/// The answer to "which attacker does this creature block?", from the plan; a creature that has to block takes the least
/// bad block if the plan has none.
pub fn answer(g: &Game, d: &Decision, blocker: CardId, plan: &Blocks) -> Vec<usize> {
    let planned = plan.map.get(&blocker).cloned().unwrap_or_default();
    let mut picks: Vec<usize> = d
        .choices
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c, Choice::Card(a) if planned.contains(a)))
        .map(|(i, _)| i)
        .collect();
    picks.truncate(d.max);
    if picks.len() < d.min {
        // has to block: what it survives, and kills, is best
        let me = Fighter::of(g, blocker);
        let worth = |c: &Choice| -> i64 {
            let Choice::Card(a) = c else { return i64::MIN };
            let att = Fighter::of(g, *a);
            let dies = can_destroy(g, &att, &me);
            let kills = can_destroy(g, &me, &att);
            i64::from(!dies) * 2000 + i64::from(kills) * 1000 + att.value - if dies { me.value } else { 0 }
        };
        let mut order: Vec<usize> = (0..d.choices.len()).filter(|i| !picks.contains(i)).collect();
        order.sort_by_key(|i| std::cmp::Reverse(worth(&d.choices[*i])));
        picks.extend(order.into_iter().take(d.min - picks.len()));
    }
    picks
}

/// How much damage `from` deals to `to` among the blockers that it has not assigned damage to yet: kill what is worth the
/// most, and with trample give the rest to the player once everything is dead.
pub fn damage(g: &Game, d: &Decision, from: CardId, to: CardId) -> Option<Vec<usize>> {
    let attack = g.combat.iter().flat_map(|c| &c.attacks).find(|a| a.attacker.id == from)?;
    let at = attack.blockers.iter().position(|b| b.id == to)?;
    let rest: Vec<CardId> = attack.blockers[at..].iter().map(|b| b.id).collect();
    let amounts: Vec<i32> = d.choices.iter().map(|c| if let Choice::Number(n) = c { *n } else { 0 }).collect();
    let left = amounts.iter().copied().max()?;
    let att = Fighter::of(g, from);
    let theirs: Vec<Fighter> = rest.iter().map(|b| Fighter::of(g, *b)).collect();
    let costs: Vec<i32> = theirs.iter().map(|b| cost_to_kill(&att, b)).collect();
    let can_kill = |i: usize| !theirs[i].indestructible;
    // which to kill: all of them if that is possible, else the most valuable that fit
    let mut chosen = vec![false; theirs.len()];
    let total: i32 = costs.iter().enumerate().filter(|(i, _)| can_kill(*i)).map(|(_, c)| *c).sum();
    if total <= left {
        for (i, c) in chosen.iter_mut().enumerate() {
            *c = can_kill(i);
        }
    } else if theirs.len() <= 10 {
        let mut best = (-1_i64, 0_u32);
        for mask in 0..(1_u32 << theirs.len()) {
            let (mut value, mut spent) = (0, 0);
            for i in (0..theirs.len()).filter(|i| mask >> i & 1 == 1) {
                if !can_kill(i) {
                    value = -1;
                    break;
                }
                value += theirs[i].value;
                spent += costs[i];
            }
            if value >= 0 && spent <= left && value > best.0 {
                best = (value, mask);
            }
        }
        for (i, c) in chosen.iter_mut().enumerate() {
            *c = best.1 >> i & 1 == 1;
        }
    } else {
        let mut order: Vec<usize> = (0..theirs.len()).filter(|i| can_kill(*i)).collect();
        order.sort_by_key(|i| std::cmp::Reverse(theirs[*i].value / i64::from(costs[*i]).max(1)));
        let mut spent = 0;
        for i in order {
            if spent + costs[i] <= left {
                spent += costs[i];
                chosen[i] = true;
            }
        }
    }
    let want = if chosen[0] { costs[0] } else { 0 };
    // the nearest amount that is allowed: the smallest that is enough, else the largest
    let pick = amounts
        .iter()
        .enumerate()
        .filter(|(_, n)| **n >= want)
        .min_by_key(|(_, n)| **n)
        .or_else(|| amounts.iter().enumerate().max_by_key(|(_, n)| **n))
        .map(|(i, _)| i)?;
    Some(vec![pick])
}
