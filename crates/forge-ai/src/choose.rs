//! Whole plans for the attack and for the blocks, to be played out against each other ([`playout`](crate::playout)).
//!
//! Today's heuristics ([`attack::declare`], [`block::plan`]) make one plan; here are a few others that differ from it
//! in the way that a mediocre player would think of: not attacking, everything attacking, only what is safe, no chump
//! blocks, only good blocks, the most damage stopped. Nothing is scored per card: the play-outs say which plan wins.
//!
//! - **Counts, not creatures:** identical creatures are one kind ([`group`]); a plan is how many of each kind do what,
//!   so "three of the eight Goblins attack" is one plan, not many, and "this blocker or that one of the same kind" is
//!   no choice. Plans that come to the same count per kind are one, whichever members they name.
//! - **One blocker blocks one attacker** (as often as the engine allows), never "a blocker that blocks a whole group".
//! - **Only what the engine allows:** an attack or blocks that the rules would refuse are left out, not repaired.

use std::collections::{BTreeMap, HashMap, HashSet};

use forge_cards::CoreType;
use forge_engine::decide::{Choice, Decision};
use forge_engine::state::{CardId, Game, PlayerId, Target};

use crate::block::Blocks;
use crate::fight::{Fighter, can_destroy, damage_as_blocker};
use crate::group;

/// A plan, and what it is called.
pub type Named<T> = (&'static str, T);

/// Whether `b` blocking `a` is a chump block: the blocker dies and the attacker does not.
fn chump(g: &Game, a: &Fighter, b: &Fighter) -> bool {
    can_destroy(g, a, b) && !can_destroy(g, b, a)
}

/// Whether a creature that is blocked by `b` is fine with it: it lives, or it is an even trade or better.
fn fine_against(g: &Game, a: &Fighter, b: &Fighter) -> bool {
    !can_destroy(g, b, a) || (can_destroy(g, a, b) && a.value <= b.value)
}

fn blockers_of(g: &Game, foe_of: PlayerId) -> Vec<CardId> {
    g.battlefield
        .iter()
        .copied()
        .filter(|id| {
            let c = g.card(*id);
            c.controller != foe_of && c.rules.is(CoreType::Creature) && !c.tapped
        })
        .collect()
}

/// The plans for the attack: `default` (the picks of [`crate::attack::declare`], as indices into the choices) and a few
/// others, no two the same, the usual one first. The attack is whole: who attacks and whom.
pub fn attack_plans(g: &Game, d: &Decision, default: &[usize], limit: usize) -> Vec<Named<Vec<usize>>> {
    let me = d.player;
    let mut by: BTreeMap<CardId, Vec<usize>> = BTreeMap::new();
    for (i, c) in d.choices.iter().enumerate() {
        if let Choice::Attack(id, _) = c {
            by.entry(*id).or_default().push(i);
        }
    }
    let target = |i: usize| match d.choices[i] {
        Choice::Attack(_, t) => Some(t),
        _ => None,
    };
    let mut plans: Vec<Named<Vec<usize>>> = vec![("default", default.to_vec())];
    if by.is_empty() || limit < 2 {
        return plans;
    }
    let ids: Vec<CardId> = by.keys().copied().collect();
    let kinds = group::kinds(g, &ids, |_| ());
    let kind_of: HashMap<CardId, usize> =
        kinds.iter().enumerate().flat_map(|(k, m)| m.iter().map(move |id| (*id, k))).collect();
    // whom: what the usual attack goes for, else the opponent with the least life
    let mut tally: Vec<(Target, usize)> = Vec::new();
    for i in default {
        if let Some(t) = target(*i) {
            match tally.iter_mut().find(|(x, _)| *x == t) {
                Some((_, n)) => *n += 1,
                None => tally.push((t, 1)),
            }
        }
    }
    let modal = tally.iter().fold(None, |best: Option<(Target, usize)>, (t, n)| match best {
        Some((_, m)) if m >= *n => best,
        _ => Some((*t, *n)),
    });
    let weakest = by
        .values()
        .flatten()
        .filter_map(|i| match target(*i) {
            Some(Target::Player(p)) if p != me && !g.player(p).lost => Some(p),
            _ => None,
        })
        .min_by_key(|p| (g.player(*p).life, p.0));
    let goal = modal.map(|(t, _)| t).or(weakest.map(Target::Player));
    let at = |id: CardId| -> usize {
        let opts = &by[&id];
        let find = |want: &dyn Fn(Target) -> bool| opts.iter().copied().find(|i| target(*i).is_some_and(want));
        goal.and_then(|t| find(&|x| x == t)).or_else(|| find(&|x| matches!(x, Target::Player(_)))).unwrap_or(opts[0])
    };
    let in_default: HashSet<CardId> = default
        .iter()
        .filter_map(|i| match d.choices.get(*i) {
            Some(Choice::Attack(id, _)) => Some(*id),
            _ => None,
        })
        .collect();

    // which kinds could attack and not be lost to a block, or be traded for something as good
    let potential = blockers_of(g, me);
    let bkinds = group::kinds(g, &potential, |_| ());
    let bfight: Vec<Fighter> = bkinds.iter().map(|m| Fighter::of(g, m[0])).collect();
    let safe: Vec<bool> = kinds
        .iter()
        .map(|m| {
            let a = Fighter::of(g, m[0]);
            bkinds.iter().zip(&bfight).all(|(b, bf)| !g.can_block(b[0], m[0]) || fine_against(g, &a, bf))
        })
        .collect();
    let value = |k: usize| Fighter::of(g, kinds[k][0]).value;

    let all_of = |ks: &dyn Fn(usize) -> bool| -> Vec<usize> {
        ids.iter().filter(|id| ks(kind_of[*id])).map(|id| at(*id)).collect()
    };
    plans.push(("none", Vec::new()));
    plans.push(("safe", all_of(&|k| safe[k])));
    // the usual attack without the kind that it risks the most, and with the safe kind that it leaves at home
    let risky = (0..kinds.len())
        .filter(|k| !safe[*k] && kinds[*k].iter().any(|id| in_default.contains(id)))
        .max_by_key(|k| (value(*k), usize::MAX - *k));
    if let Some(k) = risky {
        let kept = default
            .iter()
            .copied()
            .filter(|i| matches!(d.choices.get(*i), Some(Choice::Attack(id, _)) if kind_of[id] != k))
            .collect();
        plans.push(("minus a kind", kept));
    }
    let idle = (0..kinds.len())
        .filter(|k| safe[*k] && kinds[*k].iter().any(|id| !in_default.contains(id)))
        .max_by_key(|k| (Fighter::of(g, kinds[*k][0]).power, usize::MAX - *k));
    if let Some(k) = idle {
        let mut more = default.to_vec();
        more.extend(kinds[k].iter().filter(|id| !in_default.contains(id)).map(|id| at(*id)));
        plans.push(("plus a kind", more));
    }
    plans.push(("all", all_of(&|_| true)));

    // no two the same: by how many of each kind attack whom
    let signature = |picks: &[usize]| -> Vec<(usize, String)> {
        let mut s: Vec<(usize, String)> = picks
            .iter()
            .filter_map(|i| match d.choices.get(*i) {
                Some(Choice::Attack(id, t)) => Some((kind_of[id], format!("{t:?}"))),
                _ => None,
            })
            .collect();
        s.sort();
        s
    };
    let mut seen: Vec<Vec<(usize, String)>> = Vec::new();
    let mut out: Vec<Named<Vec<usize>>> = Vec::new();
    for (name, picks) in plans {
        let sig = signature(&picks);
        if seen.contains(&sig) {
            continue;
        }
        // whether the rules allow exactly this attack: the usual one is the engine's business
        if !out.is_empty() {
            let attacks: Vec<(CardId, Target)> = picks
                .iter()
                .filter_map(|i| match d.choices.get(*i) {
                    Some(Choice::Attack(id, t)) => Some((*id, *t)),
                    _ => None,
                })
                .collect();
            let (allowed, why) = g.allowed_attack(g.active, &attacks);
            if why.is_some() || allowed.len() != attacks.len() {
                continue;
            }
        }
        seen.push(sig);
        out.push((name, picks));
        if out.len() >= limit {
            break;
        }
    }
    out
}

/// The plans for the blocks of `me`: `default` (what [`crate::block::plan`] made) and a few others, no two the same, the
/// usual one first.
pub fn block_plans(g: &Game, me: PlayerId, default: &Blocks, limit: usize) -> Vec<Named<Blocks>> {
    let mut plans: Vec<Named<Blocks>> = vec![("default", default.clone())];
    let Some(combat) = &g.combat else { return plans };
    if limit < 2 || default.map.is_empty() {
        return plans;
    }
    let attacks: Vec<_> =
        combat.attacks.iter().filter(|a| g.defends(me, combat, a) && g.on_battlefield(a.attacker)).collect();
    let att_ids: Vec<CardId> = attacks.iter().map(|a| a.attacker.id).collect();
    let how: HashMap<CardId, (Target, usize)> = attacks.iter().map(|a| (a.attacker.id, (a.defender, a.band))).collect();
    let mut mine: Vec<CardId> = default.map.keys().copied().collect();
    mine.sort();
    let akinds = group::kinds(g, &att_ids, |id| how[&id]);
    let bkinds = group::kinds(g, &mine, |_| ());
    let kind_in = |kinds: &[Vec<CardId>]| -> HashMap<CardId, usize> {
        kinds.iter().enumerate().flat_map(|(k, m)| m.iter().map(move |id| (*id, k))).collect()
    };
    let (akind_of, bkind_of) = (kind_in(&akinds), kind_in(&bkinds));
    let mut fighters: HashMap<CardId, Fighter> = HashMap::new();
    for id in att_ids.iter().chain(&mine) {
        fighters.insert(*id, Fighter::of(g, *id));
    }
    let empty = || Blocks { key: default.key, map: default.map.keys().map(|b| (*b, Vec::new())).collect() };
    let mut count: HashMap<CardId, usize> = HashMap::new();
    for a in default.map.values().flatten() {
        *count.entry(*a).or_default() += 1;
    }
    let keep = |keep: &dyn Fn(CardId, CardId) -> bool| -> Blocks {
        let mut out = empty();
        for (b, atts) in &default.map {
            out.map.insert(*b, atts.iter().copied().filter(|a| keep(*b, *a)).collect());
        }
        out
    };

    plans.push(("none", empty()));
    plans.push(("no chumps", keep(&|b, a| count[&a] > 1 || !chump(g, &fighters[&a], &fighters[&b]))));
    plans.push((
        "good blocks",
        keep(&|b, a| {
            let (af, bf) = (&fighters[&a], &fighters[&b]);
            if count[&a] == 1 {
                return fine_against(g, af, bf);
            }
            // together they kill it
            let dealt: i32 = default
                .map
                .iter()
                .filter(|(_, atts)| atts.contains(&a))
                .map(|(x, _)| damage_as_blocker(g, af, &fighters[x]))
                .sum();
            dealt >= af.left || default.map.iter().any(|(x, atts)| atts.contains(&a) && fighters[x].death)
        }),
    ));

    // the most damage stopped: the hardest hitters are blocked first, by what is not lost, else what is worth the least
    let mut prevent = empty();
    let mut free: Vec<CardId> = mine.clone();
    free.sort();
    let mut order: Vec<CardId> = att_ids.clone();
    order.sort_by_key(|a| (std::cmp::Reverse(fighters[a].damage()), a.0));
    for a in order {
        let af = &fighters[&a];
        if af.damage() <= 0 {
            continue;
        }
        let mut able: Vec<CardId> = free.iter().copied().filter(|b| g.can_block(*b, a)).collect();
        able.sort_by_key(|b| {
            let bf = &fighters[b];
            (can_destroy(g, af, bf), bf.value, b.0)
        });
        if able.len() < af.need {
            continue;
        }
        for b in able.into_iter().take(af.need) {
            free.retain(|x| *x != b);
            prevent.map.entry(b).or_default().push(a);
        }
    }
    plans.push(("most prevented", prevent));

    let signature = |plan: &Blocks| -> Vec<(usize, usize)> {
        let mut s: Vec<(usize, usize)> = plan
            .map
            .iter()
            .flat_map(|(b, atts)| atts.iter().map(|a| (bkind_of[b], akind_of[a])).collect::<Vec<_>>())
            .collect();
        s.sort();
        s
    };
    let mut seen: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut out: Vec<Named<Blocks>> = Vec::new();
    for (name, plan) in plans {
        let sig = signature(&plan);
        if seen.contains(&sig) {
            continue;
        }
        if !out.is_empty() {
            let pairs: Vec<(CardId, CardId)> =
                plan.map.iter().flat_map(|(b, atts)| atts.iter().map(|a| (*b, *a)).collect::<Vec<_>>()).collect();
            if g.refuses_blocks(me, &pairs).is_some() {
                continue;
            }
        }
        seen.push(sig);
        out.push((name, plan));
        if out.len() >= limit {
            break;
        }
    }
    out
}
