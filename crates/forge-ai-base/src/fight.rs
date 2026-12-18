//! What a fight between creatures comes to, and how to block: the parts of Forge's `ComputerUtilCombat` and
//! `AiBlockController` that the computer player needs.
//!
//! Everything here works on [`Fighter`]s (what a creature is worth in a fight, written down once) and on a [`Scene`]
//! (attackers, blockers and who may block whom), so that it can be asked many times without asking the game again, and
//! so that equal creatures cost the same as one.

use std::rc::Rc;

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

/// What each kind of attacker and each kind of blocker does to the other, asked of the game once. A kind stands for
/// all of its members: they are the same in a fight (see [`crate::group`]).
#[derive(Debug)]
pub struct Tables {
    nb: usize,
    /// `[a * nb + b]`: whether attacker kind `a` destroys blocker kind `b` and lives to deal its damage.
    destroy: Vec<bool>,
    /// The same the other way: blocker kind `b` destroys attacker kind `a`.
    destroyed: Vec<bool>,
    /// What blocker `b` deals to attacker `a`: Java `dealsDamageAsBlocker`.
    dealt: Vec<i32>,
    /// What it takes `a` to destroy `b`.
    cost: Vec<i32>,
    /// Whether the damage that blocker `b` deals in one step already destroys attacker `a`, and the other way.
    slain: Vec<bool>,
    slays: Vec<bool>,
}

impl Tables {
    pub fn new(g: &Game, atts: &[Fighter], blks: &[Fighter]) -> Self {
        let nb = blks.len();
        let mut t = Self {
            nb,
            destroy: Vec::new(),
            destroyed: Vec::new(),
            dealt: Vec::new(),
            cost: Vec::new(),
            slain: Vec::new(),
            slays: Vec::new(),
        };
        for a in atts {
            for b in blks {
                t.destroy.push(can_destroy(g, a, b));
                t.destroyed.push(can_destroy(g, b, a));
                t.dealt.push(damage_as_blocker(g, a, b));
                t.cost.push(cost_to_kill(a, b));
                t.slain.push(kills_at_once(g, b, a));
                t.slays.push(kills_at_once(g, a, b));
            }
        }
        t
    }
}

/// Everything that one fight needs to know. Attackers are listed one by one, each of a kind; blockers are kinds with
/// the number of each, so that the same blocker is never tried twice.
pub struct Scene {
    pub akinds: Vec<Fighter>,
    /// The kind of each attacker.
    pub slot: Vec<usize>,
    pub bkinds: Vec<Fighter>,
    /// How many blockers of each kind there are.
    pub count: Vec<usize>,
    /// `can[b][a]`: whether blockers of kind `b` may block attackers of kind `a`.
    pub can: Vec<Vec<bool>>,
    /// Whether attackers of this kind go for the life of the one who blocks, and not a planeswalker or a battle.
    pub at_me: Vec<bool>,
    pub tables: Rc<Tables>,
    pub life: i32,
    pub poison: i32,
    /// How much a trade has to gain before it is made for nothing else: Java's `diff`.
    pub diff: i64,
    order: Vec<usize>,
}

/// Who blocks what: for each attacker, the kinds of its blockers (one entry for each blocker), and how many of each
/// kind are left.
#[derive(Clone, Debug)]
pub struct Plan {
    pub by_att: Vec<Vec<usize>>,
    pub left: Vec<usize>,
    /// Blocked but not killed.
    pub unkilled: Vec<bool>,
    /// What each attacker deals to the player, and the poison it gives, with the blocks it has.
    through: Vec<(i32, i32)>,
    lost: i32,
    poisoned: i32,
}

impl Plan {
    /// The number of blockers of a kind that block `a`.
    pub fn blockers_of(&self, a: usize, kind: usize) -> usize {
        self.by_att[a].iter().filter(|k| **k == kind).count()
    }
}

/// Life that a player has to keep, besides what a fight takes (Java: `AI_IN_DANGER_THRESHOLD`).
const THRESHOLD: i32 = 4;

impl Scene {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        akinds: Vec<Fighter>,
        slot: Vec<usize>,
        bkinds: Vec<Fighter>,
        count: Vec<usize>,
        can: Vec<Vec<bool>>,
        at_me: Vec<bool>,
        tables: Rc<Tables>,
        life: i32,
        poison: i32,
        diff: i64,
    ) -> Self {
        // the most dangerous first (Java: `sortPotentialAttackers`)
        let mut order: Vec<usize> = (0..slot.len()).collect();
        order.sort_by_key(|a| {
            let f = &akinds[slot[*a]];
            (std::cmp::Reverse(f.power), std::cmp::Reverse(f.value))
        });
        Self { akinds, slot, bkinds, count, can, at_me, tables, life, poison, diff, order }
    }

    /// One attacker against some kinds of blockers, each with its number.
    pub fn one(g: &Game, att: &Fighter, blockers: &[Fighter], count: Vec<usize>, can: &[bool], life: i32) -> Self {
        let tables = Rc::new(Tables::new(g, std::slice::from_ref(att), blockers));
        Self::new(
            vec![att.clone()],
            vec![0],
            blockers.to_vec(),
            count,
            can.iter().map(|c| vec![*c]).collect(),
            vec![true],
            tables,
            life,
            0,
            i64::from(life) * 2 - 5,
        )
    }

    fn att(&self, a: usize) -> &Fighter {
        &self.akinds[self.slot[a]]
    }

    fn can(&self, b: usize, a: usize) -> bool {
        self.can[b][self.slot[a]]
    }

    fn at(&self, a: usize) -> usize {
        self.slot[a]
    }

    fn destroys(&self, a: usize, b: usize) -> bool {
        self.tables.destroy[self.slot[a] * self.tables.nb + b]
    }

    fn destroyed_by(&self, a: usize, b: usize) -> bool {
        self.tables.destroyed[self.slot[a] * self.tables.nb + b]
    }

    fn dealt(&self, a: usize, b: usize) -> i32 {
        self.tables.dealt[self.slot[a] * self.tables.nb + b]
    }

    fn cost(&self, a: usize, b: usize) -> i32 {
        self.tables.cost[self.slot[a] * self.tables.nb + b]
    }

    fn slain(&self, a: usize, b: usize) -> bool {
        self.tables.slain[self.slot[a] * self.tables.nb + b]
    }

    fn slays(&self, a: usize, b: usize) -> bool {
        self.tables.slays[self.slot[a] * self.tables.nb + b]
    }

    /// What the attacker deals to the player, and the poison counters, as the blocks are.
    fn through_of(&self, a: usize, blockers: &[usize]) -> (i32, i32) {
        let f = self.att(a);
        let amount = if blockers.is_empty() {
            f.damage()
        } else if f.trample {
            // dead before it hits anything
            let slain = !f.early() && blockers.iter().any(|b| self.slain(a, *b));
            let soaked: i32 = blockers.iter().map(|b| self.cost(a, *b)).sum();
            if slain { 0 } else { (f.damage() - soaked).max(0) }
        } else {
            0
        };
        if f.infect { (0, amount) } else { (amount, 0) }
    }

    /// A plan without any block.
    pub fn empty(&self) -> Plan {
        let mut p = Plan {
            by_att: vec![Vec::new(); self.slot.len()],
            left: self.count.clone(),
            unkilled: vec![false; self.slot.len()],
            through: vec![(0, 0); self.slot.len()],
            lost: 0,
            poisoned: 0,
        };
        self.reset_through(&mut p);
        p
    }

    fn reset_through(&self, p: &mut Plan) {
        (p.lost, p.poisoned) = (0, 0);
        for a in 0..self.slot.len() {
            p.through[a] = self.through_of(a, &p.by_att[a]);
            if self.at_me[self.slot[a]] {
                p.lost += p.through[a].0;
                p.poisoned += p.through[a].1;
            }
        }
    }

    fn clear(&self, p: &mut Plan) {
        p.by_att.iter_mut().for_each(Vec::clear);
        p.left.clone_from(&self.count);
        p.unkilled.fill(false);
        self.reset_through(p);
    }

    fn update(&self, p: &mut Plan, a: usize) {
        let now = self.through_of(a, &p.by_att[a]);
        if self.at_me[self.slot[a]] {
            p.lost += now.0 - p.through[a].0;
            p.poisoned += now.1 - p.through[a].1;
        }
        p.through[a] = now;
    }

    /// A blocker of this kind blocks `a`, and is used up.
    fn put(&self, p: &mut Plan, a: usize, b: usize) {
        p.by_att[a].push(b);
        p.left[b] -= 1;
        self.update(p, a);
    }

    /// Like `put`, but the blocker stays free until it is kept (see `keep`).
    fn try_put(&self, p: &mut Plan, a: usize, b: usize) {
        p.by_att[a].push(b);
        self.update(p, a);
    }

    fn undo(&self, p: &mut Plan, a: usize) {
        p.by_att[a].pop();
        self.update(p, a);
    }

    fn keep(&self, p: &mut Plan, b: usize) {
        p.left[b] -= 1;
    }

    /// The order to look at attackers in.
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    /// The kinds of blockers that are free to block this attacker, and how many blockers that is.
    fn open(&self, p: &Plan, a: usize, solo: bool) -> Vec<usize> {
        let ak = self.slot[a];
        (0..self.bkinds.len())
            .filter(|b| p.left[*b] > 0 && self.can[*b][ak] && !(solo && self.akinds[ak].need > 1))
            .collect()
    }

    /// Life and poison counters that would be left. Java: `lifeThatWouldRemain`, `resultingPoison`.
    pub fn remaining(&self, p: &Plan) -> (i32, i32) {
        (self.life - p.lost, self.poison + p.poisoned)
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

    /// The cheapest of these kinds (the first of equal ones).
    fn worst(&self, from: &[usize]) -> Option<usize> {
        from.iter().copied().min_by_key(|b| self.bkinds[*b].value)
    }

    /// Java: `makeGoodBlocks`.
    fn good(&self, p: &mut Plan) {
        for &a in self.order() {
            if !p.by_att[a].is_empty() || self.att(a).need > 1 {
                continue;
            }
            let att = self.att(a);
            let open = self.open(p, a, true);
            let safe: Vec<usize> = open.iter().copied().filter(|b| !self.destroys(a, *b)).collect();
            let mut pick = None;
            if !safe.is_empty() {
                let killing: Vec<usize> = safe.iter().copied().filter(|b| self.destroyed_by(a, *b)).collect();
                if !killing.is_empty() {
                    pick = self.worst(&killing);
                } else if let Some(b) = self.worst(&safe) {
                    // better to take a blocker to something that cannot trample over it, if that hurts more
                    let me = &self.bkinds[b];
                    let better = att.trample
                        && (0..self.slot.len()).any(|o| {
                            let other = self.att(o);
                            o != a
                                && p.by_att[o].is_empty()
                                && self.can(b, o)
                                && !other.trample
                                && !self.destroys(o, b)
                                && other.power > me.left
                        });
                    if !better {
                        pick = Some(b);
                        p.unkilled[a] = true;
                    }
                }
            } else {
                let killing: Vec<usize> = open.iter().copied().filter(|b| self.destroyed_by(a, *b)).collect();
                if let Some(b) = self.worst(&killing)
                    && self.bkinds[b].value + self.diff < att.value
                {
                    pick = Some(b);
                }
            }
            if let Some(b) = pick {
                self.put(p, a, b);
            }
        }
    }

    /// Java: `makeGangBlocks`: two or three blockers that kill an attacker without losing all of them.
    fn gang(&self, p: &mut Plan, danger: bool) {
        for &a in self.order() {
            let att = self.att(a);
            if !p.by_att[a].is_empty() || att.indestructible || att.need > 3 {
                continue;
            }
            // the cheapest six blockers that help, a kind as often as it has blockers
            let mut usable: Vec<usize> = Vec::new();
            for b in self.open(p, a, false) {
                let blk = &self.bkinds[b];
                // against a first striker, only those that strike first help
                if (!att.early() || blk.early())
                    && (danger || blk.value + self.diff < att.value)
                    && !(att.early() && !blk.early() && self.slays(a, b))
                {
                    usable.extend(std::iter::repeat_n(b, p.left[b].min(6)));
                }
            }
            if usable.len() < 2 {
                continue;
            }
            usable.sort_by_key(|b| self.bkinds[*b].value);
            usable.truncate(6);
            let mut best: Option<(i64, Vec<usize>)> = None;
            let mut consider = |group: Vec<usize>| {
                if group.len() < att.need {
                    return;
                }
                let dealt: i32 = group.iter().map(|b| self.dealt(a, *b)).sum();
                let kills = group.iter().any(|b| self.bkinds[*b].death && self.dealt(a, *b) > 0) || dealt >= att.left;
                if !kills {
                    return;
                }
                // what it can kill: one blocker has to be left
                let mut costs: Vec<i32> = group.iter().map(|b| self.cost(a, *b)).collect();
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
                let lost: i64 = group.iter().map(|b| self.bkinds[*b].value).sum();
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
                    self.put(p, a, b);
                }
            }
        }
    }

    /// Java: `makeTradeBlocks`, which only happens when life is in danger here.
    fn trade(&self, p: &mut Plan) {
        for &a in self.order() {
            if !p.by_att[a].is_empty() || self.att(a).need > 1 {
                continue;
            }
            let killing: Vec<usize> = self.open(p, a, true).into_iter().filter(|b| self.destroyed_by(a, *b)).collect();
            if let Some(b) = self.worst(&killing) {
                self.put(p, a, b);
            }
        }
    }

    /// Java: `makeChumpBlocks` and `makeMultiChumpBlocks`: only as long as life is in danger.
    fn chump(&self, p: &mut Plan) {
        for &a in self.order() {
            if !self.danger(p) {
                return;
            }
            if !p.by_att[a].is_empty() || !self.at_me[self.at(a)] {
                continue;
            }
            let att = self.att(a);
            if att.need > 1 {
                let open = self.open(p, a, false);
                if open.iter().map(|b| p.left[*b]).sum::<usize>() >= att.need {
                    let mut cheap: Vec<usize> = Vec::new();
                    for b in open {
                        cheap.extend(std::iter::repeat_n(b, p.left[b].min(att.need)));
                    }
                    cheap.sort_by_key(|b| self.bkinds[*b].value);
                    for b in cheap.into_iter().take(att.need) {
                        self.put(p, a, b);
                    }
                    p.unkilled[a] = true;
                }
                continue;
            }
            let chump = self.open(p, a, true);
            let Some(blocker) = self.worst(&chump) else { continue };
            let mut target = a;
            if att.trample && att.power > self.bkinds[blocker].left {
                // better to stop something without trample that hits as hard as the blocker is big
                let absorbed = self.bkinds[blocker].left;
                if let Some(other) = self.order().iter().copied().find(|o| {
                    *o != a
                        && p.by_att[*o].is_empty()
                        && self.at_me[self.at(*o)]
                        && self.att(*o).power >= absorbed
                        && !self.att(*o).trample
                        && self.att(*o).need == 1
                        && self.can(blocker, *o)
                }) {
                    target = other;
                }
            }
            self.put(p, target, blocker);
            p.unkilled[target] = true;
        }
    }

    /// Java: `reinforceBlockersAgainstTrample`.
    fn reinforce_trample(&self, p: &mut Plan) {
        for &a in self.order() {
            if !self.danger(p) {
                return;
            }
            if !self.att(a).trample || p.by_att[a].is_empty() || !self.at_me[self.at(a)] {
                continue;
            }
            loop {
                let open = self.open(p, a, false);
                let Some(b) = self.worst(&open) else { break };
                if !self.danger(p) {
                    break;
                }
                let before = p.through[a].0;
                self.put(p, a, b);
                if p.through[a].0 >= before {
                    self.undo(p, a);
                    p.left[b] += 1;
                    break;
                }
            }
        }
    }

    /// Java: `reinforceBlockersToKill`: more blockers for what is blocked but not killed, if they do not die.
    fn reinforce_kill(&self, p: &mut Plan) {
        for &a in self.order() {
            if p.by_att[a].is_empty() || !p.unkilled[a] {
                continue;
            }
            let att = self.att(a);
            let dealt = |p: &Plan| -> i32 { p.by_att[a].iter().map(|b| self.dealt(a, *b)).sum::<i32>() };
            let deadly = |p: &Plan| {
                p.by_att[a].iter().any(|b| self.bkinds[*b].death && self.dealt(a, *b) > 0) || dealt(p) >= att.left
            };
            if att.indestructible || deadly(p) {
                continue;
            }
            // the strongest first, as often as there are blockers of the kind (no more are needed than there are
            // attackers' worth of toughness)
            let mut safe: Vec<usize> = self
                .open(p, a, false)
                .into_iter()
                .filter(|b| !self.destroys(a, *b) && !(att.early() && !self.bkinds[*b].early()))
                .collect();
            safe.sort_by_key(|b| std::cmp::Reverse(self.bkinds[*b].power));
            let mut added = Vec::new();
            'adding: for b in safe {
                for _ in 0..p.left[b] {
                    self.try_put(p, a, b);
                    added.push(b);
                    if deadly(p) {
                        break 'adding;
                    }
                }
            }
            if deadly(p) {
                for b in added {
                    self.keep(p, b);
                }
                p.unkilled[a] = false;
            } else {
                for _ in &added {
                    self.undo(p, a);
                }
            }
        }
    }

    /// Who blocks what, as Java's `assignBlockers` decides it.
    pub fn plan(&self) -> Plan {
        let _t = crate::prof::span("  Scene::plan");
        let mut p = self.empty();
        if self.slot.is_empty() || self.count.iter().all(|n| *n == 0) {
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
            self.clear(&mut p);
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
            self.clear(&mut p);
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
/// `ComputerUtilCard.canBeBlockedProfitably`. The blockers are kinds, each with its number.
pub fn blocked_profitably(
    g: &Game,
    att: &Fighter,
    blockers: &[Fighter],
    count: &[usize],
    can: &[bool],
    life: i32,
) -> bool {
    let scene = Scene::one(g, att, blockers, count.to_vec(), can, life);
    let plan = scene.plan();
    let group = &plan.by_att[0];
    if group.is_empty() {
        return false;
    }
    let dealt: i32 = group.iter().map(|b| scene.dealt(0, *b)).sum();
    group.iter().any(|b| blockers[*b].death && scene.dealt(0, *b) > 0) || dealt >= att.left
}
