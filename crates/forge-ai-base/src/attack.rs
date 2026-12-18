//! Who attacks, and whom: Forge's `AiAttackController`.
//!
//! The engine only offers attacks that the rules allow, so what is chosen here is a subset of those.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use forge_cards::CoreType;
use forge_engine::decide::{Choice, Decision};
use forge_engine::rng::JavaRandom;
use forge_engine::rules::{Event, Kw};
use forge_engine::state::{CardId, Game, PlayerId, Target};

use crate::eval::creature_value;
use crate::fight::{Fighter, Scene, Tables, blocked_profitably, can_destroy, cost_to_kill, damage_as_blocker};
use crate::group;

/// Whether to keep creatures at home that could be needed to block, as Forge does for a deck that is not an aggro deck
/// (`pilotsNonAggroDeck`): one stays only if what it would block costs more life than it deals.
const KEEPS_BLOCKERS: bool = true;

/// What came of looking at the attack.
#[derive(Clone, Debug, Default)]
pub struct Attacks {
    /// Indices into the choices.
    pub picks: Vec<usize>,
    /// All out, because it wins this turn.
    pub assault: bool,
    /// How aggressive it was: 0 to 6, Forge's `aiAggression`.
    pub aggression: u8,
}

pub fn creatures(g: &Game, p: PlayerId) -> Vec<CardId> {
    g.battlefield
        .iter()
        .copied()
        .filter(|id| g.card(*id).controller == p && g.card(*id).rules.is(CoreType::Creature))
        .collect()
}

fn poison_of(g: &Game, p: PlayerId) -> i32 {
    g.player(p)
        .counters
        .iter()
        .filter(|(k, _)| matches!(k, forge_engine::rules::CounterKind::Named(n) if &**n == "POISON"))
        .map(|(_, n)| *n)
        .sum()
}

/// Whether a creature can attack next turn, if nothing changes: Java `ComputerUtilCombat.canAttackNextTurn`.
fn can_attack_later(g: &Game, id: CardId) -> bool {
    let c = g.card(id);
    !c.now.kws.has(Kw::Defender) && !c.now.kws.has(Kw::CantAttack) && c.rules.is(CoreType::Creature)
}

/// Whether `b` could block `a` if it were untapped and it were not stopped by anything but evasion.
fn could_block(g: &Game, b: CardId, a: CardId) -> bool {
    let (x, y) = (&g.card(a).now.kws, &g.card(b).now.kws);
    !x.has(Kw::Unblockable)
        && !y.has(Kw::CantBlock)
        && (!x.has(Kw::Flying) || y.has(Kw::Flying) || y.has(Kw::Reach))
        && x.has(Kw::Shadow) == y.has(Kw::Shadow)
        && (!x.has(Kw::Horsemanship) || y.has(Kw::Horsemanship))
}

/// The player whose life, or whose planeswalker or battle, is attacked.
fn defending(g: &Game, t: Target) -> Option<PlayerId> {
    match t {
        Target::Player(p) => Some(p),
        Target::Card(o) if g.card(o.id).rules.is(CoreType::Battle) => g.snap(o.id).marks.protector,
        Target::Card(o) => Some(g.card(o.id).controller),
        Target::Ability(_) => None,
    }
}

fn has_attack_effect(g: &Game, id: CardId) -> bool {
    g.card(id).rules.triggers.iter().any(|t| matches!(t.event, Event::Attacks { .. }))
}

/// Java: `AiAttackController.choosePreferredDefenderPlayer`: the opponent that is the most of a threat, a little at random.
fn preferred(g: &Game, foes: &[PlayerId], rng: &JavaRandom) -> PlayerId {
    if foes.len() < 2 {
        return foes[0];
    }
    let threat = |p: PlayerId| -> i64 {
        let board: i64 = creatures(g, p).iter().map(|id| creature_value(g, *id)).sum();
        let lands = g
            .battlefield
            .iter()
            .filter(|id| g.card(**id).controller == p && g.card(**id).rules.is(CoreType::Land))
            .count() as i64;
        let life = i64::from(g.player(p).life);
        let low = if life > 0 && life < 20 { (20 - life) * (20 - life) } else { 0 };
        board + lands * 10 + g.player(p).hand.len() as i64 * 5 + low
    };
    let scores: Vec<(PlayerId, i64)> = foes.iter().map(|p| (*p, threat(*p))).collect();
    let top = scores.iter().map(|(_, s)| *s).max().unwrap_or(0);
    let limit = top - 10 - i64::from(g.turn);
    let near: Vec<PlayerId> = scores.iter().filter(|(_, s)| *s >= limit).map(|(p, _)| *p).collect();
    near[rng.below(near.len())]
}

/// Everything about one attack on one opponent.
///
/// Attackers are listed one by one (each is a kind of attacker); what could block them is listed by kind, with the
/// number of each: blockers that are the same are the same question (see [`crate::group`]).
struct Raid<'a> {
    g: &'a Game,
    me: PlayerId,
    foe: PlayerId,
    /// The attackers that may attack this opponent, or what it has.
    ids: Vec<CardId>,
    fighters: Vec<Fighter>,
    /// The kind of each attacker.
    akind: Vec<usize>,
    /// The kinds of the opponent's creatures that can block at all, what they are in a fight, and how many there are.
    blks: Vec<Fighter>,
    count: Vec<usize>,
    /// `can[b][k]`: whether blockers of kind `b` can block attackers of kind `k`.
    can: Vec<Vec<bool>>,
    /// The kind of each blocker in the order that the game lists them.
    seq: Vec<usize>,
    life: i32,
}

impl<'a> Raid<'a> {
    fn new(g: &'a Game, me: PlayerId, foe: PlayerId, ids: Vec<CardId>) -> Self {
        let _t = crate::prof::span("  Raid::new (kinds, can_block, Fighter::of)");
        let akinds = group::kinds(g, &ids, |_| ());
        let kind_of: HashMap<CardId, usize> =
            akinds.iter().enumerate().flat_map(|(k, m)| m.iter().map(move |id| (*id, k))).collect();
        let afighters: Vec<Fighter> = akinds.iter().map(|m| Fighter::of(g, m[0])).collect();
        let _u = crate::prof::span("  Raid::new rest");
        let untapped: Vec<CardId> = creatures(g, foe).into_iter().filter(|b| !g.card(*b).tapped).collect();
        let mut blockers = group::kinds(g, &untapped, |_| ());
        let _v = crate::prof::span("  Raid::new can_block");
        let mut can: Vec<Vec<bool>> =
            blockers.iter().map(|b| akinds.iter().map(|a| g.can_block(b[0], a[0])).collect()).collect();
        drop(_v);
        // kinds that can block none of these are not looked at
        let seq_all: Vec<usize> = {
            let place: HashMap<CardId, usize> =
                blockers.iter().enumerate().flat_map(|(k, m)| m.iter().map(move |id| (*id, k))).collect();
            untapped.iter().filter_map(|id| place.get(id).copied()).collect()
        };
        let mut at = 0;
        blockers.retain(|_| {
            at += 1;
            can[at - 1].iter().any(|c| *c)
        });
        // the numbers of the kinds that stay
        let mut renumber = vec![usize::MAX; can.len()];
        let mut stays = 0;
        for (k, row) in can.iter().enumerate() {
            if row.iter().any(|c| *c) {
                renumber[k] = stays;
                stays += 1;
            }
        }
        let seq: Vec<usize> = seq_all.iter().filter(|k| renumber[**k] != usize::MAX).map(|k| renumber[*k]).collect();
        can.retain(|row| row.iter().any(|c| *c));
        let akind: Vec<usize> = ids.iter().map(|id| kind_of[id]).collect();
        let fighters = ids
            .iter()
            .zip(&akind)
            .map(|(id, k)| {
                let mut f = afighters[*k].clone();
                f.id = *id;
                f
            })
            .collect();
        Self {
            g,
            me,
            foe,
            fighters,
            akind,
            blks: blockers.iter().map(|b| Fighter::of(g, b[0])).collect(),
            count: blockers.iter().map(Vec::len).collect(),
            ids,
            can,
            seq,
            life: g.player(foe).life,
        }
    }

    /// Whether blockers of kind `b` can block attacker `a`.
    fn can(&self, b: usize, a: usize) -> bool {
        self.can[b][self.akind[a]]
    }

    /// Java: `doAssault`: whether what attacks gets the opponent dead whatever blocks, if the best blocks are made.
    fn assault(&self) -> bool {
        let _t = crate::prof::span("  Raid::assault");
        if self.life <= 0 || self.fighters.is_empty() {
            return false;
        }
        let mut order: Vec<usize> = (0..self.fighters.len()).collect();
        order.sort_by_key(|a| std::cmp::Reverse(self.fighters[*a].power));
        let mut left: Vec<usize> = Vec::new();
        let mut unblocked: Vec<usize> = Vec::new();
        for a in order {
            if (0..self.blks.len()).any(|b| self.can(b, a)) { left.push(a) } else { unblocked.push(a) }
        }
        // each blocker is presumed to take the strongest attacker that it can
        let mut blocked: Vec<(usize, usize)> = Vec::new();
        for b in &self.seq {
            if let Some(pos) = left.iter().position(|a| self.can(*b, *a)) {
                blocked.push((left.remove(pos), *b));
            }
        }
        unblocked.extend(left);
        let mut damage = 0;
        let mut poison = 0;
        for (a, b) in &blocked {
            let f = &self.fighters[*a];
            if f.trample {
                let through = (f.damage() - cost_to_kill(f, &self.blks[*b])).max(0);
                if f.infect { poison += through } else { damage += through }
            }
        }
        for a in &unblocked {
            let f = &self.fighters[*a];
            if f.infect { poison += f.damage() } else { damage += f.damage() }
        }
        damage >= self.life || poison >= 10 - poison_of(self.g, self.foe)
    }

    /// Whether it does something to attack: Java `isEffectiveAttacker`.
    fn effective(&self, a: usize) -> bool {
        let f = &self.fighters[a];
        f.power > 0 || has_attack_effect(self.g, f.id)
    }

    /// Java: `shouldAttack`, with the aggression it is asked at.
    fn should_attack(&self, a: usize, aggression: u8) -> bool {
        let _t = crate::prof::span("  should_attack");
        if !self.effective(a) {
            return false;
        }
        let f = &self.fighters[a];
        let g = self.g;
        let attack_effect = has_attack_effect(g, f.id);
        let combat_effect = f.wither || f.lifelink;
        let valid: Vec<usize> = (0..self.blks.len()).filter(|b| self.can(*b, a)).collect();
        let tramples_over = f.trample
            && f.power > valid.iter().map(|b| self.blks[*b].left.saturating_mul(self.count[*b] as i32)).sum::<i32>();
        let dangerous_present = valid.iter().any(|b| self.blks[*b].lifelink || self.blks[*b].wither);
        let def_power: i32 = valid.iter().map(|b| self.blks[*b].power.saturating_mul(self.count[*b] as i32)).sum();

        let (mut can_be_killed, mut killed_by_one, mut kills_all, mut kills_dangerous) = (false, false, true, true);
        let mut worth_less = true;
        let mut possible = 0;
        // a blocker is as good as the others of its kind, and what it does to the answer does not change when it is
        // looked at again: three of a kind show everything that there is to see, as "one", "two" and "more than two"
        'looking: for b in &valid {
            let blk = &self.blks[*b];
            for _ in 0..self.count[*b].min(3) {
                if !(worth_less || kills_dangerous || possible < 2) {
                    break 'looking;
                }
                possible += 1;
                if worth_less && can_destroy(g, blk, f) {
                    killed_by_one = true;
                    if blk.value <= f.value {
                        worth_less = false;
                    }
                }
                if kills_dangerous && !can_destroy(g, f, blk) {
                    kills_all = false;
                    if blk.lifelink || blk.wither {
                        kills_dangerous = false;
                    }
                    if kills_dangerous && def_power >= f.left {
                        kills_dangerous = false;
                    }
                }
            }
        }
        // killed by what the other side would block it with, if it blocked as well as it could
        if (kills_dangerous || !can_be_killed) && !valid.is_empty() {
            let can: Vec<bool> = (0..self.blks.len()).map(|b| self.can(b, a)).collect();
            if blocked_profitably(g, f, &self.blks, &self.count, &can, self.life) {
                kills_dangerous = false;
                can_be_killed = true;
            }
        }
        let blockable = possible > 2 || possible >= 1 && f.need <= 1 || possible == 2;
        // cannot block, and kills all: it might as well attack
        let cant_block = g.card(f.id).now.kws.has(Kw::CantBlock);
        if cant_block && kills_all && worth_less {
            return true;
        }
        if !can_be_killed && !dangerous_present && tramples_over {
            return true;
        }
        if (2..5).contains(&aggression) && self.deathtouch_tax(a) {
            return true;
        }
        match aggression {
            6 => (kills_all && worth_less) || !blockable,
            5 => true,
            4 => kills_all || (dangerous_present && kills_dangerous && !killed_by_one) || !blockable || def_power == 0,
            3 => {
                (kills_all && worth_less)
                    || (((dangerous_present && kills_dangerous) || attack_effect || combat_effect) && !killed_by_one)
                    || !blockable
            }
            2 => {
                !blockable
                    || ((kills_all || attack_effect || combat_effect)
                        && !killed_by_one
                        && ((dangerous_present && kills_dangerous) || !can_be_killed))
            }
            1 => !blockable || (possible == 1 && kills_all && !killed_by_one),
            _ => false,
        }
    }

    /// Java: `worthTheDeathtouchTax`: there are more attackers than deathtouch blockers, so some get through.
    fn deathtouch_tax(&self, a: usize) -> bool {
        let f = &self.fighters[a];
        let hit: Vec<usize> = (0..self.blks.len())
            .filter(|b| self.can(*b, a) && self.blks[*b].death && self.blks[*b].power > 0 && !f.indestructible)
            .collect();
        if hit.is_empty() {
            return false;
        }
        // only if every other blocker that can block it is harmless to it
        let others = (0..self.blks.len())
            .filter(|b| self.can(*b, a) && !hit.contains(b))
            .any(|b| can_destroy(self.g, &self.blks[b], f));
        if others {
            return false;
        }
        let strikers = (0..self.fighters.len()).filter(|x| hit.iter().any(|b| self.can(*b, *x))).count();
        let hitters: usize = hit.iter().map(|b| self.count[*b]).sum();
        strikers > hitters && f.value <= 2 * hit.iter().map(|b| self.blks[*b].value).max().unwrap_or(0)
    }
}

/// What the opponents would do to the player next turn, worked out for any number of blockers at home: the parts that
/// do not change are worked out once.
struct Next {
    /// What the player has at home of each kind of its creatures.
    mine: Vec<Fighter>,
    foes: Vec<Coming>,
    life: i32,
    poison: i32,
}

/// What one opponent can attack with next turn.
struct Coming {
    kinds: Vec<Fighter>,
    slot: Vec<usize>,
    can: Vec<Vec<bool>>,
    tables: Rc<Tables>,
}

impl Next {
    /// `mine` are the player's creatures, by kind (first of each is shown).
    fn new(g: &Game, me: PlayerId, mine: &[Vec<CardId>]) -> Self {
        let fighters: Vec<Fighter> = mine.iter().map(|m| Fighter::of(g, m[0])).collect();
        let mut foes = Vec::new();
        for foe in g.opponents(me) {
            let theirs: Vec<CardId> = creatures(g, foe).into_iter().filter(|id| can_attack_later(g, *id)).collect();
            if theirs.is_empty() {
                continue;
            }
            let kinds = group::kinds(g, &theirs, |_| ());
            let kind_of: HashMap<CardId, usize> =
                kinds.iter().enumerate().flat_map(|(k, m)| m.iter().map(move |id| (*id, k))).collect();
            let afighters: Vec<Fighter> = kinds.iter().map(|m| Fighter::of(g, m[0])).collect();
            let can = mine.iter().map(|b| kinds.iter().map(|a| could_block(g, b[0], a[0])).collect()).collect();
            let tables = Rc::new(Tables::new(g, &afighters, &fighters));
            foes.push(Coming { slot: theirs.iter().map(|id| kind_of[id]).collect(), kinds: afighters, can, tables });
        }
        Self { mine: fighters, foes, life: g.player(me).life, poison: poison_of(g, me) }
    }

    /// Java `ComputerUtil.predictNextCombatsRemainingLife`, with `home[k]` creatures of kind `k` at home: the life
    /// left (`i32::MIN` if it would be dead).
    fn life(&self, home: &[usize]) -> i32 {
        let _t = crate::prof::span("  Next::life");
        let mut worst = i32::MAX;
        for foe in &self.foes {
            let scene = Scene::new(
                foe.kinds.clone(),
                foe.slot.clone(),
                self.mine.clone(),
                home.to_vec(),
                foe.can.clone(),
                vec![true; foe.kinds.len()],
                Rc::clone(&foe.tables),
                self.life,
                self.poison,
                i64::from(self.life) * 2 - 5,
            );
            let plan = scene.plan();
            let (life, poison) = scene.remaining(&plan);
            worst = worst.min(if life < 1 || poison >= 10 { i32::MIN } else { life });
        }
        worst
    }
}

/// Java: `notNeededAsBlockers`: of these attackers the ones that can attack without leaving the player open to the next
/// attack.
fn not_needed(g: &Game, me: PlayerId, attacking: &[CardId], potential: &[CardId]) -> Vec<CardId> {
    let _t = crate::prof::span("  not_needed");
    let theirs: Vec<CardId> = g
        .opponents(me)
        .into_iter()
        .flat_map(|p| creatures(g, p))
        .filter(|id| can_attack_later(g, *id) && g.card(*id).now.power > 0)
        .collect();
    let vigilant = |id: &CardId| g.card(*id).now.kws.has(Kw::Vigilance);
    // what can block any of theirs may be needed: all of a kind can, or none
    let kinds = group::kinds(g, potential, |_| ());
    let attackers = group::kinds(g, &theirs, |_| ());
    let needed = |c: CardId| attackers.iter().any(|t| could_block(g, c, t[0]));
    let blocks: Vec<bool> = kinds.iter().map(|k| needed(k[0])).collect();
    if !blocks.iter().any(|b| *b) {
        return potential.to_vec();
    }
    let mut free: Vec<CardId> = Vec::new();
    for (k, members) in kinds.iter().enumerate() {
        if !blocks[k] {
            free.extend(members);
        }
    }
    // creatures at home count whatever happens: those that do not attack, and those that stay untapped
    let potential_set: HashSet<CardId> = potential.iter().copied().collect();
    let always: Vec<CardId> = creatures(g, me)
        .into_iter()
        .filter(|c| !potential_set.contains(c) && !attacking.contains(c) && !g.card(*c).tapped || vigilant(c))
        .collect();
    // the player's creatures by kind, and how many of each are at home when nothing of `potential` is away
    let mut mine: Vec<CardId> = creatures(g, me);
    mine.sort();
    let mine_kinds = group::kinds(g, &mine, |_| ());
    let of_kind: HashMap<CardId, usize> =
        mine_kinds.iter().enumerate().flat_map(|(k, m)| m.iter().map(move |id| (*id, k))).collect();
    let mut home = vec![0usize; mine_kinds.len()];
    let mut fixed: Vec<CardId> = always;
    fixed.extend(attacking.iter().copied().filter(|c| vigilant(c)));
    fixed.sort();
    fixed.dedup();
    for id in &fixed {
        home[of_kind[id]] += 1;
    }
    // those of `potential` that can be away: the ones that may be needed, if they are not vigilant
    let mut loose: Vec<CardId> = Vec::new();
    for (k, members) in kinds.iter().enumerate() {
        if blocks[k] {
            for c in members.iter().filter(|c| !vigilant(c)) {
                home[of_kind[c]] += 1;
                loose.push(*c);
            }
        }
    }
    // the strongest first, as the player's list has them
    let order: HashMap<CardId, usize> = potential.iter().enumerate().map(|(i, c)| (*c, i)).collect();
    loose.sort_by_key(|c| (std::cmp::Reverse(g.card(*c).now.power), order[c]));
    let next = Next::new(g, me, &mine_kinds);
    // the same creatures at home give the same answer
    let mut known: HashMap<Vec<usize>, i32> = HashMap::new();
    let mut life = |home: &Vec<usize>| *known.entry(home.clone()).or_insert_with(|| next.life(home));
    let mut last = life(&home);
    for c in loose {
        let own = of_kind[&c];
        home[own] -= 1;
        let now = life(&home);
        if now == i32::MIN {
            break;
        }
        if KEEPS_BLOCKERS {
            if i64::from(last.saturating_sub(now)).abs() > i64::from(next.mine[own].damage()) {
                home[own] += 1;
                continue;
            }
            last = now;
        }
        free.push(c);
    }
    // those with vigilance are at home anyway
    let have: HashSet<CardId> = free.iter().copied().collect();
    free.extend(potential.iter().copied().filter(|c| vigilant(c) && !have.contains(c)));
    free
}

/// What to attack with, and whom, among the attacks that the engine offers.
pub fn declare(g: &Game, d: &Decision, rng: &JavaRandom) -> Attacks {
    let me = d.player;
    let mut options: BTreeMap<CardId, Vec<(usize, Target)>> = BTreeMap::new();
    for (i, c) in d.choices.iter().enumerate() {
        if let Choice::Attack(id, t) = c {
            options.entry(*id).or_default().push((i, *t));
        }
    }
    let mut foes: Vec<PlayerId> = options
        .values()
        .flatten()
        .filter_map(|(_, t)| defending(g, *t))
        .filter(|p| *p != me && g.alive().contains(p))
        .collect();
    foes.sort();
    foes.dedup();
    if foes.is_empty() {
        return Attacks::default();
    }
    let ids_against = |foe: PlayerId| -> Vec<CardId> {
        options
            .iter()
            .filter(|(_, o)| o.iter().any(|(_, t)| defending(g, *t) == Some(foe)))
            .map(|(id, _)| *id)
            .collect()
    };
    // an opponent that can be killed this turn is the one to attack
    let raids: Vec<Raid> = foes.iter().map(|f| Raid::new(g, me, *f, ids_against(*f))).collect();
    let killable: Vec<&Raid> = raids.iter().filter(|r| r.assault()).collect();
    let first = if let Some(r) = killable.iter().min_by_key(|r| r.life) { r.foe } else { preferred(g, &foes, rng) };
    let mut order = vec![first];
    order.extend(foes.iter().copied().filter(|f| *f != first));
    for foe in order {
        let raid = raids.iter().find(|r| r.foe == foe).expect("a raid for each opponent");
        let attacks = one_foe(g, raid, &options);
        if !attacks.picks.is_empty() {
            return attacks;
        }
    }
    Attacks::default()
}

/// Java: `declareAttackers` against one opponent.
fn one_foe(g: &Game, raid: &Raid<'_>, options: &BTreeMap<CardId, Vec<(usize, Target)>>) -> Attacks {
    let me = raid.me;
    let pick = |id: CardId, whom: &dyn Fn(Target) -> bool| -> Option<usize> {
        options.get(&id)?.iter().find(|(_, t)| whom(*t)).map(|(i, _)| *i)
    };
    let at_player = |t: Target| t == Target::Player(raid.foe);
    let assault = raid.assault();
    if assault {
        let picks =
            (0..raid.ids.len()).filter(|a| raid.effective(*a)).filter_map(|a| pick(raid.ids[a], &at_player)).collect();
        return Attacks { picks, assault: true, aggression: 5 };
    }
    // the defenders in the order that they are attacked: planeswalkers, battles of the player's own, then the player
    let mut walkers: Vec<(i32, Target)> = Vec::new();
    let mut battles: Vec<(i32, Target)> = Vec::new();
    let mut seen: Vec<Target> = Vec::new();
    for t in options.values().flatten().map(|(_, t)| *t) {
        if seen.contains(&t) {
            continue;
        }
        seen.push(t);
        let Target::Card(o) = t else { continue };
        if defending(g, t) != Some(raid.foe) {
            continue;
        }
        let card = g.card(o.id);
        let counters = |name: &str| {
            card.counters
                .iter()
                .filter(|(k, _)| matches!(k, forge_engine::rules::CounterKind::Named(n) if &**n == name))
                .map(|(_, n)| *n)
                .sum::<i32>()
        };
        if card.rules.is(CoreType::Planeswalker) && g.card(o.id).controller == raid.foe {
            let loyalty = g
                .card(o.id)
                .counters
                .iter()
                .filter(|(k, _)| matches!(k, forge_engine::rules::CounterKind::Loyalty))
                .map(|(_, n)| *n)
                .sum::<i32>();
            if loyalty > 0 {
                walkers.push((loyalty, t));
            }
        } else if card.rules.is(CoreType::Battle) && card.controller == me {
            battles.push((counters("DEFENSE"), t));
        }
    }
    walkers.sort_by_key(|(n, _)| *n);
    battles.sort_by_key(|(n, _)| *n);
    let mut defenders: Vec<(Option<i32>, Target)> =
        walkers.iter().chain(battles.iter()).map(|(n, t)| (Some(*n), *t)).collect();
    defenders.push((None, Target::Player(raid.foe)));

    let aggression = aggression(g, raid);
    let attackers = raid.ids.len();
    let all: Vec<CardId> = raid.ids.clone();
    let mut left: Vec<usize> = (0..attackers).collect();
    let free = not_needed(g, me, &[], &all);
    let free: HashSet<CardId> = free.into_iter().collect();
    left.retain(|a| free.contains(&raid.ids[*a]));
    // attack triggers first, for battle cry
    left.sort_by_key(|a| !has_attack_effect(g, raid.ids[*a]));

    let mut cache: HashMap<_, bool> = HashMap::new();
    let mut picks = Vec::new();
    for (need, t) in defenders {
        let mut done = Vec::new();
        let mut damage = 0;
        for a in left.iter().copied() {
            let f = &raid.fighters[a];
            if aggression < 5
                && !f.early()
                && first_strike_power(raid, a) >= f.left
                && !(aggression >= 2 && raid.deathtouch_tax(a))
            {
                continue;
            }
            let Some(index) = pick(raid.ids[a], &|x| x == t) else { continue };
            let key = (f.kind(), t == Target::Player(raid.foe), aggression);
            let wanted = *cache.entry(key).or_insert_with(|| raid.should_attack(a, aggression));
            if wanted {
                picks.push(index);
                done.push(a);
                damage += f.damage();
                // enough to finish a planeswalker or a battle: the rest go on to the next
                if need.is_some_and(|n| damage >= n) {
                    break;
                }
            }
        }
        let done: HashSet<usize> = done.into_iter().collect();
        left.retain(|a| !done.contains(a));
        if left.is_empty() {
            break;
        }
    }
    Attacks { picks, assault: false, aggression }
}

/// What the blockers that strike first deal to this attacker, when all of them block it.
fn first_strike_power(raid: &Raid<'_>, a: usize) -> i32 {
    let f = &raid.fighters[a];
    (0..raid.blks.len())
        .filter(|b| raid.can(*b, a) && raid.blks[*b].early())
        .map(|b| damage_as_blocker(raid.g, f, &raid.blks[b]).saturating_mul(raid.count[b] as i32))
        .sum()
}

/// Java's `aiAggression`: 0 to stay at home, to 5 for all out.
fn aggression(g: &Game, raid: &Raid<'_>) -> u8 {
    let _t = crate::prof::span("  aggression");
    let me = raid.me;
    let attackers = raid.ids.len();
    let mine: Vec<CardId> = creatures(g, me);
    let theirs: Vec<CardId> = creatures(g, raid.foe);

    let mut forces = 0;
    let mut candidates: Vec<CardId> = Vec::new();
    let mut unblocked_damage = 0;
    for id in &mine {
        let f = Fighter::of(g, *id);
        if can_attack_later(g, *id) && f.power > 0 {
            candidates.push(*id);
            unblocked_damage += f.damage();
            forces += 1;
        }
    }
    let mut their_forces = 0;
    let mut counter_damage = 0;
    let mut next_attackers: Vec<CardId> = Vec::new();
    let mut their_blockers = 0;
    for id in &theirs {
        let f = Fighter::of(g, *id);
        if f.power > 0 && can_attack_later(g, *id) {
            next_attackers.push(*id);
            counter_damage += f.power;
            their_forces += 1;
        }
        if candidates.iter().any(|c| could_block(g, *id, *c)) {
            their_blockers += 1;
        }
    }
    let my_life = g.player(me).life;
    let their_life = g.player(raid.foe).life;
    let life_to_damage = if counter_damage > 0 { f64::from(my_life) / f64::from(counter_damage) } else { 1_000_000.0 };
    let their_ratio =
        if unblocked_damage > 0 { f64::from(their_life) / f64::from(unblocked_damage) } else { 1_000_000.0 };
    let outnumber = forces - their_forces;
    let ratio_diff = life_to_damage - their_ratio;

    // attritional attack: keep attacking until they are dead, though some die
    let mut powers: Vec<i32> = raid.fighters.iter().map(|f| f.power).collect();
    powers.sort_unstable();
    let keep = powers.len().saturating_sub(usize::try_from(their_forces).unwrap_or(0));
    let mut group: Vec<i32> = powers[..keep].to_vec();
    let mut life = their_life;
    let mut rounds = 1;
    let mut attritional = false;
    while !group.is_empty() && life > 0 && rounds < 99 {
        life -= group.iter().sum::<i32>();
        for _ in 0..their_blockers {
            group.pop();
        }
        rounds += 1;
        attritional = life <= 0;
    }

    // how long until what cannot be blocked is fatal
    let unblockable: i32 = raid
        .fighters
        .iter()
        .enumerate()
        .filter(|(a, _)| !(0..raid.blks.len()).any(|b| raid.can(b, *a)))
        .map(|(_, f)| f.damage())
        .sum();
    let next_unblockable: i32 = next_attackers
        .iter()
        .filter(|a| !mine.iter().any(|m| could_block(g, *m, **a)))
        .map(|a| Fighter::of(g, *a).damage())
        .sum();
    let turns =
        if unblockable > 0 { 1.0 + f64::from(their_life - unblockable) / f64::from(next_unblockable) } else { 0.0 };

    if ratio_diff > 0.0 && attritional {
        5
    } else if ratio_diff >= 1.0 && attackers > 1 && (their_ratio < 2.0 || outnumber > 0) {
        4
    } else if ratio_diff >= 0.0 && attackers > 1 {
        3
    } else if ratio_diff + f64::from(outnumber) >= -1.0 || life_to_damage > 1.0 || -ratio_diff < turns {
        2
    } else {
        // what cannot be blocked may still go in, if the opponent can lose life at all
        1
    }
}
