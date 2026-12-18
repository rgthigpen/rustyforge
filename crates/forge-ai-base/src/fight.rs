//! What a fight between creatures comes to, and how to block: the parts of Forge's `ComputerUtilCombat` and
//! `AiBlockController` that the computer player needs.
//!
//! Everything here works on [`Fighter`]s (what a creature is worth in a fight, written down once) and on a [`Scene`]
//! (attackers, blockers and who may block whom), so that it can be asked many times without asking the game again, and
//! so that equal creatures cost the same as one.

use forge_engine::rules::Kw;
use forge_engine::state::{CardId, Game};

use crate::eval::creature_value;

/// A creature as it counts in a fight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fighter {
    pub id: CardId,
    pub power: i32,
    /// Toughness less the damage that it has.
    pub left: i32,
    pub first: bool,
    pub double: bool,
    pub death: bool,
    pub indestructible: bool,
    pub trample: bool,
    pub infect: bool,
    pub wither: bool,
    pub lifelink: bool,
    pub flying: bool,
    pub value: i64,
    /// How many blockers it takes to block it.
    pub need: usize,
}

impl Fighter {
    pub fn of(g: &Game, id: CardId) -> Self {
        let c = g.card(id);
        let kw = |k: Kw| c.now.kws.has(k);
        Self {
            id,
            power: c.now.power.max(0),
            left: (c.now.toughness - c.damage).max(0),
            first: kw(Kw::FirstStrike),
            double: kw(Kw::DoubleStrike),
            death: kw(Kw::Deathtouch),
            indestructible: kw(Kw::Indestructible),
            trample: kw(Kw::Trample),
            infect: kw(Kw::Infect),
            wither: kw(Kw::Wither),
            lifelink: kw(Kw::Lifelink),
            flying: kw(Kw::Flying),
            value: creature_value(g, id),
            need: if kw(Kw::Menace) { 2 } else { 1 },
        }
    }

    /// What it assigns in one step that it deals damage in.
    pub fn strikes(&self) -> i32 {
        if self.double { 2 } else { 1 }
    }

    /// Whether it deals damage in the first step.
    pub fn early(&self) -> bool {
        self.first || self.double
    }

    /// What it adds up to in the most damage that it can deal to a player, if nothing stops it.
    pub fn damage(&self) -> i32 {
        self.power * self.strikes()
    }

    /// Everything that matters in a fight, to tell what is equal and to cache by.
    pub fn kind(&self) -> (i32, i32, [bool; 8], i64, usize) {
        (
            self.power,
            self.left,
            [
                self.first,
                self.double,
                self.death,
                self.indestructible,
                self.trample,
                self.infect,
                self.wither,
                self.lifelink,
            ],
            self.value,
            self.need,
        )
    }
}

/// What it takes to destroy `b` with `a`'s damage: Java `ComputerUtilCombat.getEnoughDamageToKill`.
pub fn cost_to_kill(a: &Fighter, b: &Fighter) -> i32 {
    if b.indestructible {
        i32::MAX / 4
    } else if a.death {
        1
    } else {
        b.left.max(1)
    }
}

/// What `a` deals to `b` in one step, which protection can prevent.
fn blow(g: &Game, a: &Fighter, b: &Fighter) -> i32 {
    if a.power <= 0 || g.is_guarded_from(b.id, a.id) { 0 } else { a.power }
}

/// Whether the damage that `a` deals in one step already destroys `b`.
fn kills_at_once(g: &Game, a: &Fighter, b: &Fighter) -> bool {
    let hit = blow(g, a, b);
    hit > 0 && !b.indestructible && (a.death || hit >= b.left)
}

/// Whether the damage that `a` deals in all steps (a double striker deals it twice) destroys `b`.
fn kills(g: &Game, a: &Fighter, b: &Fighter) -> bool {
    let hit = blow(g, a, b);
    hit > 0 && !b.indestructible && (a.death || hit * a.strikes() >= b.left)
}

/// Whether `a` destroys `b` in a fight, and lives to deal its damage. Java: `canDestroyAttacker` and
/// `canDestroyBlocker`, which are the same thing with the sides changed.
pub fn can_destroy(g: &Game, a: &Fighter, b: &Fighter) -> bool {
    if !kills(g, a, b) {
        return false;
    }
    // it is dead before it deals damage, if the other one strikes first and kills it
    !(b.early() && !a.early() && kills_at_once(g, b, a))
}

/// What a blocker would deal to this attacker: Java `dealsDamageAsBlocker`.
pub fn damage_as_blocker(g: &Game, a: &Fighter, b: &Fighter) -> i32 {
    if b.early() && !a.early() && kills_at_once(g, a, b) && !a.first {
        return 0;
    }
    let hit = blow(g, b, a);
    if a.indestructible { 0 } else { hit * b.strikes() }
}

/// Everything that one fight needs to know.
pub struct Scene<'a> {
    pub g: &'a Game,
    pub atts: Vec<Fighter>,
    pub blks: Vec<Fighter>,
    /// `can[b][a]`: whether blocker `b` may block attacker `a`.
    pub can: Vec<Vec<bool>>,
    /// Whether the attacker goes for the life of the one who blocks, and not a planeswalker or a battle.
    pub at_me: Vec<bool>,
    pub life: i32,
    pub poison: i32,
    /// How much a trade has to gain before it is made for nothing else: Java's `diff`.
    pub diff: i64,
}

/// Who blocks what: for each attacker, the blockers, and which blockers are used.
#[derive(Clone, Debug)]
pub struct Plan {
    pub by_att: Vec<Vec<usize>>,
    pub used: Vec<bool>,
    /// Blocked but not killed.
    pub unkilled: Vec<bool>,
}

impl Plan {
    pub fn new(atts: usize, blks: usize) -> Self {
        Self { by_att: vec![Vec::new(); atts], used: vec![false; blks], unkilled: vec![false; atts] }
    }

    fn clear(&mut self) {
        self.by_att.iter_mut().for_each(Vec::clear);
        self.used.fill(false);
        self.unkilled.fill(false);
    }

    fn put(&mut self, a: usize, b: usize) {
        self.by_att[a].push(b);
        self.used[b] = true;
    }

    /// The attackers that a blocker blocks.
    pub fn blocks(&self, b: usize) -> Vec<usize> {
        (0..self.by_att.len()).filter(|a| self.by_att[*a].contains(&b)).collect()
    }
}

/// Life that a player has to keep, besides what a fight takes (Java: `AI_IN_DANGER_THRESHOLD`).
const THRESHOLD: i32 = 4;

impl Scene<'_> {
    /// The order to look at attackers in: the most dangerous first (Java: `sortPotentialAttackers`).
    pub fn order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.atts.len()).collect();
        order.sort_by_key(|a| (std::cmp::Reverse(self.atts[*a].power), std::cmp::Reverse(self.atts[*a].value)));
        order
    }

    fn open(&self, p: &Plan, a: usize, solo: bool) -> Vec<usize> {
        (0..self.blks.len()).filter(|b| !p.used[*b] && self.can[*b][a] && !(solo && self.atts[a].need > 1)).collect()
    }

    /// What the attacker deals to the player, and the poison counters, as the blocks are.
    fn through(&self, p: &Plan, a: usize) -> (i32, i32) {
        let f = &self.atts[a];
        let blockers = &p.by_att[a];
        let amount = if blockers.is_empty() {
            f.damage()
        } else if f.trample {
            // dead before it hits anything
            let slain = !f.early() && blockers.iter().any(|b| kills_at_once(self.g, &self.blks[*b], f));
            let soaked: i32 = blockers.iter().map(|b| cost_to_kill(f, &self.blks[*b])).sum();
            if slain { 0 } else { (f.damage() - soaked).max(0) }
        } else {
            0
        };
        if f.infect { (0, amount) } else { (amount, 0) }
    }

    /// Life and poison counters that would be left. Java: `lifeThatWouldRemain`, `resultingPoison`.
    pub fn remaining(&self, p: &Plan) -> (i32, i32) {
        let (mut life, mut poison) = (0, 0);
        for a in (0..self.atts.len()).filter(|a| self.at_me[*a]) {
            let (l, c) = self.through(p, a);
            life += l;
            poison += c;
        }
        (self.life - life, self.poison + poison)
    }

    /// Java: `lifeInDanger`.
    pub fn danger(&self, p: &Plan) -> bool {
        let (life, poison) = self.remaining(p);
        poison > self.poison.max(7) || life < THRESHOLD.min(self.life)
    }

    /// Java: `lifeInSeriousDanger`.
    pub fn serious(&self, p: &Plan) -> bool {
        let (life, poison) = self.remaining(p);
        poison >= 10 || life < 1
    }

    fn worst(&self, from: &[usize]) -> Option<usize> {
        from.iter().copied().min_by_key(|b| self.blks[*b].value)
    }

    /// Java: `makeGoodBlocks`.
    fn good(&self, p: &mut Plan) {
        for a in self.order() {
            if !p.by_att[a].is_empty() || self.atts[a].need > 1 {
                continue;
            }
            let att = &self.atts[a];
            let open = self.open(p, a, true);
            let safe: Vec<usize> = open.iter().copied().filter(|b| !can_destroy(self.g, att, &self.blks[*b])).collect();
            let mut pick = None;
            if !safe.is_empty() {
                let killing: Vec<usize> =
                    safe.iter().copied().filter(|b| can_destroy(self.g, &self.blks[*b], att)).collect();
                if !killing.is_empty() {
                    pick = self.worst(&killing);
                } else if let Some(b) = self.worst(&safe) {
                    // better to take a blocker to something that cannot trample over it, if that hurts more
                    let me = &self.blks[b];
                    let better = att.trample
                        && self.atts.iter().enumerate().any(|(o, other)| {
                            o != a
                                && p.by_att[o].is_empty()
                                && self.can[b][o]
                                && !other.trample
                                && !can_destroy(self.g, other, me)
                                && other.power > me.left
                        });
                    if !better {
                        pick = Some(b);
                        p.unkilled[a] = true;
                    }
                }
            } else {
                let killing: Vec<usize> =
                    open.iter().copied().filter(|b| can_destroy(self.g, &self.blks[*b], att)).collect();
                if let Some(b) = self.worst(&killing)
                    && self.blks[b].value + self.diff < att.value
                {
                    pick = Some(b);
                }
            }
            if let Some(b) = pick {
                p.put(a, b);
            }
        }
    }

    /// Java: `makeGangBlocks`: two or three blockers that kill an attacker without losing all of them.
    fn gang(&self, p: &mut Plan, danger: bool) {
        for a in self.order() {
            let att = &self.atts[a];
            if !p.by_att[a].is_empty() || att.indestructible || att.need > 3 {
                continue;
            }
            let mut usable: Vec<usize> = self
                .open(p, a, false)
                .into_iter()
                .filter(|b| {
                    let blk = &self.blks[*b];
                    // against a first striker, only those that strike first help
                    (!att.early() || blk.early())
                        && (danger || blk.value + self.diff < att.value)
                        && !(att.early() && !blk.early() && kills_at_once(self.g, att, blk))
                })
                .collect();
            if usable.len() < 2 {
                continue;
            }
            usable.sort_by_key(|b| self.blks[*b].value);
            usable.truncate(6);
            let mut best: Option<(i64, Vec<usize>)> = None;
            let mut consider = |group: Vec<usize>| {
                if group.len() < att.need {
                    return;
                }
                let blockers: Vec<&Fighter> = group.iter().map(|b| &self.blks[*b]).collect();
                let dealt: i32 = blockers.iter().map(|b| damage_as_blocker(self.g, att, b)).sum();
                let kills =
                    (blockers.iter().any(|b| b.death && damage_as_blocker(self.g, att, b) > 0)) || dealt >= att.left;
                if !kills {
                    return;
                }
                // what it can kill: one blocker has to be left
                let mut costs: Vec<i32> = blockers.iter().map(|b| cost_to_kill(att, b)).collect();
                costs.sort_unstable();
                let mut power = att.damage();
                let mut dead = 0;
                for c in costs {
                    if power >= c {
                        power -= c;
                        dead += 1;
                    }
                }
                if dead >= group.len() {
                    return;
                }
                let lost: i64 = blockers.iter().map(|b| b.value).sum();
                if best.as_ref().is_none_or(|(l, _)| lost < *l) {
                    best = Some((lost, group));
                }
            };
            for (i, x) in usable.iter().enumerate() {
                for (j, y) in usable.iter().enumerate().skip(i + 1) {
                    consider(vec![*x, *y]);
                    if att.need <= 3 {
                        for z in usable.iter().skip(j + 1) {
                            consider(vec![*x, *y, *z]);
                        }
                    }
                }
            }
            if let Some((_, group)) = best {
                for b in group {
                    p.put(a, b);
                }
            }
        }
    }

    /// Java: `makeTradeBlocks`, which only happens when life is in danger here.
    fn trade(&self, p: &mut Plan) {
        for a in self.order() {
            if !p.by_att[a].is_empty() || self.atts[a].need > 1 {
                continue;
            }
            let att = &self.atts[a];
            let killing: Vec<usize> =
                self.open(p, a, true).into_iter().filter(|b| can_destroy(self.g, &self.blks[*b], att)).collect();
            if let Some(b) = self.worst(&killing) {
                p.put(a, b);
            }
        }
    }

    /// Java: `makeChumpBlocks` and `makeMultiChumpBlocks`: only as long as life is in danger.
    fn chump(&self, p: &mut Plan) {
        let order: Vec<usize> = self.order();
        for &a in &order {
            if !self.danger(p) {
                return;
            }
            if !p.by_att[a].is_empty() || !self.at_me[a] {
                continue;
            }
            let att = &self.atts[a];
            if att.need > 1 {
                let open = self.open(p, a, false);
                if open.len() >= att.need {
                    let mut cheap = open;
                    cheap.sort_by_key(|b| self.blks[*b].value);
                    for b in cheap.into_iter().take(att.need) {
                        p.put(a, b);
                    }
                    p.unkilled[a] = true;
                }
                continue;
            }
            let chump = self.open(p, a, true);
            let Some(blocker) = self.worst(&chump) else { continue };
            let mut target = a;
            if att.trample && att.power > self.blks[blocker].left {
                // better to stop something without trample that hits as hard as the blocker is big
                let absorbed = self.blks[blocker].left;
                if let Some(other) = order.iter().copied().find(|o| {
                    *o != a
                        && p.by_att[*o].is_empty()
                        && self.at_me[*o]
                        && self.atts[*o].power >= absorbed
                        && !self.atts[*o].trample
                        && self.atts[*o].need == 1
                        && self.can[blocker][*o]
                }) {
                    target = other;
                }
            }
            p.put(target, blocker);
            p.unkilled[target] = true;
        }
    }

    /// Java: `reinforceBlockersAgainstTrample`.
    fn reinforce_trample(&self, p: &mut Plan) {
        for a in self.order() {
            if !self.danger(p) {
                return;
            }
            if !self.atts[a].trample || p.by_att[a].is_empty() || !self.at_me[a] {
                continue;
            }
            loop {
                let open = self.open(p, a, false);
                let Some(b) = self.worst(&open) else { break };
                if !self.danger(p) {
                    break;
                }
                let before = self.through(p, a).0;
                p.by_att[a].push(b);
                p.used[b] = true;
                if self.through(p, a).0 >= before {
                    p.by_att[a].pop();
                    p.used[b] = false;
                    break;
                }
            }
        }
    }

    /// Java: `reinforceBlockersToKill`: more blockers for what is blocked but not killed, if they do not die.
    fn reinforce_kill(&self, p: &mut Plan) {
        for a in self.order() {
            if p.by_att[a].is_empty() || !p.unkilled[a] {
                continue;
            }
            let att = &self.atts[a];
            let dealt = |p: &Plan| -> i32 {
                p.by_att[a].iter().map(|b| damage_as_blocker(self.g, att, &self.blks[*b])).sum::<i32>()
            };
            let deadly = |p: &Plan| {
                p.by_att[a].iter().any(|b| self.blks[*b].death && damage_as_blocker(self.g, att, &self.blks[*b]) > 0)
                    || dealt(p) >= att.left
            };
            if att.indestructible || deadly(p) {
                continue;
            }
            let mut safe: Vec<usize> = self
                .open(p, a, false)
                .into_iter()
                .filter(|b| !can_destroy(self.g, att, &self.blks[*b]) && !(att.early() && !self.blks[*b].early()))
                .collect();
            safe.sort_by_key(|b| std::cmp::Reverse(self.blks[*b].power));
            let mut added = Vec::new();
            for b in safe {
                p.by_att[a].push(b);
                added.push(b);
                if deadly(p) {
                    break;
                }
            }
            if deadly(p) {
                for b in added {
                    p.used[b] = true;
                }
                p.unkilled[a] = false;
            } else {
                for _ in &added {
                    p.by_att[a].pop();
                }
            }
        }
    }

    /// Who blocks what, as Java's `assignBlockers` decides it.
    pub fn plan(&self) -> Plan {
        let mut p = Plan::new(self.atts.len(), self.blks.len());
        if self.atts.is_empty() || self.blks.is_empty() {
            return p;
        }
        // 1. the best blocks first
        self.good(&mut p);
        self.gang(&mut p, false);
        let mut danger = self.danger(&p);
        if danger {
            self.trade(&mut p);
            self.chump(&mut p);
        }
        if danger && self.danger(&p) {
            self.reinforce_trample(&mut p);
        } else {
            danger = false;
        }
        if !danger {
            self.reinforce_kill(&mut p);
        }
        // 2. if life is still in danger, a safer way
        danger = self.danger(&p);
        if danger {
            p.clear();
            self.trade(&mut p);
            self.good(&mut p);
            self.chump(&mut p);
            if self.danger(&p) {
                self.reinforce_trample(&mut p);
            } else {
                danger = false;
            }
            self.gang(&mut p, true);
            self.reinforce_kill(&mut p);
        }
        // 3. and in serious danger an even safer one
        if danger && self.serious(&p) {
            p.clear();
            self.chump(&mut p);
            if self.danger(&p) {
                self.trade(&mut p);
            }
            if self.danger(&p) {
                self.reinforce_trample(&mut p);
            }
            if !self.danger(&p) {
                self.good(&mut p);
            }
            self.gang(&mut p, true);
            self.reinforce_kill(&mut p);
        }
        p
    }
}

/// Whether the attacker would die if the other side blocked it as well as it can: Java
/// `ComputerUtilCard.canBeBlockedProfitably`.
pub fn blocked_profitably(g: &Game, att: &Fighter, blockers: &[Fighter], can: &[bool], life: i32) -> bool {
    let scene = Scene {
        g,
        atts: vec![att.clone()],
        blks: blockers.to_vec(),
        can: can.iter().map(|c| vec![*c]).collect(),
        at_me: vec![true],
        life,
        poison: 0,
        diff: i64::from(life) * 2 - 5,
    };
    let plan = scene.plan();
    let group = &plan.by_att[0];
    if group.is_empty() {
        return false;
    }
    let dealt: i32 = group.iter().map(|b| damage_as_blocker(g, att, &blockers[*b])).sum();
    group.iter().any(|b| blockers[*b].death && damage_as_blocker(g, att, &blockers[*b]) > 0) || dealt >= att.left
}
