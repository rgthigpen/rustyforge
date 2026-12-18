//! Blocking and dividing combat damage: Forge's `AiBlockController` and the damage part of `ComputerUtilCombat`.

use std::collections::HashMap;
use std::rc::Rc;

use forge_cards::CoreType;
use forge_engine::decide::{Choice, Decision};
use forge_engine::state::{CardId, Game, PlayerId, Target};

use crate::fight::{Fighter, Scene, Tables, can_destroy, cost_to_kill};
use crate::group;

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
///
/// Attackers are looked at one by one, blockers by kind: that a 4/4 blocks one of the attacker's many 1/1 Elves is
/// the same whichever Elf, and which of its own identical creatures does it is the same too. So the plan is made in
/// counts ("two Bears each block an Elf") and only then given to real creatures: the first of a kind that is free.
pub fn plan(g: &Game, me: PlayerId) -> Blocks {
    let _t = crate::prof::span("  block::plan");
    let mut out = Blocks { key: key(g, me), map: HashMap::new() };
    let Some(combat) = &g.combat else { return out };
    let attacks: Vec<_> =
        combat.attacks.iter().filter(|a| g.defends(me, combat, a) && g.on_battlefield(a.attacker)).collect();
    // what could block: the creatures of the player
    let mine: Vec<CardId> = g
        .battlefield
        .iter()
        .copied()
        .filter(|id| g.card(*id).controller == me && g.card(*id).rules.is(CoreType::Creature))
        .collect();
    if attacks.is_empty() || mine.is_empty() {
        return out;
    }
    // attackers that are the same, and attack the same, are one kind
    let att_ids: Vec<CardId> = attacks.iter().map(|a| a.attacker.id).collect();
    let how: HashMap<CardId, (Target, usize)> = attacks.iter().map(|a| (a.attacker.id, (a.defender, a.band))).collect();
    let akinds = group::kinds(g, &att_ids, |id| how[&id]);
    let bkinds: Vec<Vec<CardId>> = group::kinds(g, &mine, |_| ());
    // whether a kind of blocker could block a kind of attacker
    let mut can: Vec<Vec<bool>> = Vec::new();
    for b in &bkinds {
        can.push(
            akinds
                .iter()
                .map(|a| {
                    let attack = attacks.iter().find(|x| x.attacker.id == a[0]).expect("an attack for each attacker");
                    g.can_block(b[0], a[0]) && g.defends(me, combat, attack)
                })
                .collect(),
        );
    }
    // kinds that cannot block anything are not asked about
    let keep: Vec<usize> = (0..bkinds.len()).filter(|b| can[*b].iter().any(|c| *c)).collect();
    if keep.is_empty() {
        return out;
    }
    let bkinds: Vec<Vec<CardId>> = keep.iter().map(|b| bkinds[*b].clone()).collect();
    let can: Vec<Vec<bool>> = keep.iter().map(|b| can[*b].clone()).collect();
    let kind_of: HashMap<CardId, usize> =
        akinds.iter().enumerate().flat_map(|(k, m)| m.iter().map(move |id| (*id, k))).collect();
    let slot: Vec<usize> = att_ids.iter().map(|id| kind_of[id]).collect();
    let afighters: Vec<Fighter> = akinds.iter().map(|m| Fighter::of(g, m[0])).collect();
    let bfighters: Vec<Fighter> = bkinds.iter().map(|m| Fighter::of(g, m[0])).collect();
    let at_me: Vec<bool> = akinds.iter().map(|m| how[&m[0]].0 == Target::Player(me)).collect();
    let life = g.player(me).life;
    let tables = Rc::new(Tables::new(g, &afighters, &bfighters));
    let scene = Scene::new(
        afighters,
        slot,
        bfighters,
        bkinds.iter().map(Vec::len).collect(),
        can,
        at_me,
        tables,
        life,
        poison_of(g, me),
        i64::from(life) * 2 - 5,
    );
    let plan = scene.plan();
    // to real creatures: the next one of the kind
    let mut next = vec![0; bkinds.len()];
    for (b, members) in bkinds.iter().enumerate() {
        for id in members {
            out.map.insert(*id, Vec::new());
        }
        let _ = b;
    }
    for (a, kinds) in plan.by_att.iter().enumerate() {
        for k in kinds {
            let blocker = bkinds[*k][next[*k]];
            next[*k] += 1;
            out.map.entry(blocker).or_default().push(att_ids[a]);
        }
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
