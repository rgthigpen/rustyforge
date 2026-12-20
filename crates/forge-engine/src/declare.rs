//! Whether a person could declare an attack or blocks, all of it taken together.
//!
//! This follows Java step by step, also where the rules of the game would have it otherwise: `CombatUtil
//! .validateAttackers` with `AttackConstraints`, and `CombatUtil.validateBlocks`. `forge combats` compares it with what
//! Forge itself says about random boards.

use std::collections::{BTreeSet, HashSet, VecDeque};

use forge_cards::CoreType;
use forge_cards::mana::Colors;

use crate::decide::Refusal;
use crate::quirks::Quirk;
use crate::rules::Kw;
use crate::state::{Attack, CardId, Combat, Game, Obj, PlayerId, Snap, Target};

type Attacks = Vec<(CardId, Target)>;

/// Among how many blocks the nearest right ones are searched for, and how often wrong ones are repaired if that fails.
const MOST_SEARCHED: usize = 2000;
const REPAIRS: usize = 4;

/// Java: `AttackConstraints.Attack`.
#[derive(Clone, Copy)]
struct Wish {
    attacker: CardId,
    defender: Target,
    /// How many requirements this attack would meet.
    requirements: usize,
}

/// Java: `AttackRequirement` and `AttackRestriction` of one creature.
struct Creature {
    id: CardId,
    /// Those it cannot attack are missing.
    open: Vec<Target>,
    /// How many requirements want it to attack each of them. Java: `defenderSpecific`.
    wanted: Vec<(Target, usize)>,
    /// Others that have to attack if it does, and by how many rules.
    causes: Vec<(CardId, usize)>,
}

/// Java: `AttackConstraints`.
struct Constraints<'g> {
    g: &'g Game,
    defenders: Vec<Target>,
    creatures: Vec<Creature>,
    /// Java: `GlobalAttackRestrictions`.
    most: Option<usize>,
    most_at: Vec<(Target, usize)>,
    /// For each rule that makes the player attack, whom.
    player: Vec<Vec<Target>>,
}

impl<'g> Constraints<'g> {
    fn new(g: &'g Game, p: PlayerId, options: &[(CardId, Target)]) -> Self {
        let defenders = g.defenders(p);
        let mut own = g.battlefield.clone();
        own.retain(|id| g.card(*id).controller == p && g.card(*id).rules.is(CoreType::Creature));
        // Java goes through a `HashMap` of cards, which comes down to their ids
        own.sort_unstable();
        let creature = |id: CardId| {
            let has = |k| g.has(id, k);
            let others =
                [Kw::AttacksWithStronger, Kw::AttacksWithBlackOrGreen, Kw::NotAttackingAlone, Kw::AttacksWithTwo];
            let never = has(Kw::AttacksOnlyAlone) && others.into_iter().any(has);
            let open = options.iter().filter(|(a, _)| *a == id && !never).map(|(_, t)| *t).collect();
            let wanted = defenders.iter().copied().zip(g.attack_requirements(id, &defenders)).collect();
            let rest: Vec<_> = own.iter().copied().filter(|o| *o != id).collect();
            Creature { id, open, wanted, causes: g.attack_causes(id, &rest) }
        };
        let creatures = own.iter().copied().map(creature).collect();
        let most_at: Vec<_> = defenders.iter().filter_map(|t| Some((*t, g.attack_limit(Some(*t))?))).collect();
        let mut most = g.attack_limit(None);
        if most_at.len() == defenders.len() {
            let sum = most_at.iter().fold(0_usize, |sum, (_, n)| sum.saturating_add(*n));
            most = Some(most.map_or(sum, |n| n.min(sum)));
        }
        let player = g.player_must_attack(p, &defenders);
        Self { g, defenders, creatures, most, most_at, player }
    }

    fn creature(&self, id: CardId) -> Option<&Creature> {
        self.creatures.iter().find(|c| c.id == id)
    }

    /// Java: the predicates of `AttackRestrictionType`.
    fn company(&self, id: CardId) -> Vec<Kw> {
        let all = [Kw::AttacksWithStronger, Kw::AttacksWithBlackOrGreen, Kw::NotAttackingAlone];
        all.into_iter().filter(|k| self.g.has(id, *k)).collect()
    }

    /// Whether `other` is the company that `id` needs because of this keyword. Anybody will do for what cannot attack
    /// alone, even itself.
    fn is_company(&self, id: CardId, why: Kw, other: CardId) -> bool {
        let (a, b) = (self.g.card(id), self.g.card(other));
        match why {
            Kw::AttacksWithStronger => b.now.power > a.now.power,
            Kw::AttacksWithBlackOrGreen => other != id && b.rules.colors.intersects(Colors::BLACK.union(Colors::GREEN)),
            _ => true,
        }
    }

    /// Whether a restriction is broken. Java: `GlobalAttackRestrictions.isLegal`, `AttackRestriction.canAttack`.
    fn is_restricted(&self, attacks: &Attacks) -> bool {
        let n = attacks.len();
        if self.most.is_some_and(|most| n > most) {
            return true;
        }
        let at = |t: &Target| attacks.iter().filter(|(_, d)| d == t).count();
        if self.most_at.iter().any(|(t, most)| at(t) > *most) {
            return true;
        }
        attacks.iter().any(|(id, whom)| {
            let has = |k| self.g.has(*id, k);
            let with = |k| attacks.iter().any(|(o, _)| self.is_company(*id, k, *o));
            !self.creature(*id).is_some_and(|c| c.open.contains(whom))
                || has(Kw::AttacksOnlyAlone) && n > 1
                || has(Kw::AttacksWithStronger) && !with(Kw::AttacksWithStronger)
                || has(Kw::AttacksWithBlackOrGreen) && !with(Kw::AttacksWithBlackOrGreen)
                || has(Kw::NotAttackingAlone) && n <= 1
                || has(Kw::AttacksWithTwo) && n <= 2
        })
    }

    /// How many requirements are not met, or `None` if a restriction is broken.
    /// Java: `AttackConstraints.countViolations`.
    fn violations(&self, attacks: &Attacks) -> Option<usize> {
        if self.is_restricted(attacks) {
            return None;
        }
        let attacked_by = |id: CardId| attacks.iter().find(|(a, _)| *a == id).map(|(_, t)| *t);
        let mut sum = 0;
        for c in &self.creatures {
            let whom = attacked_by(c.id);
            sum += c.wanted.iter().filter(|(t, _)| Some(*t) != whom).map(|(_, n)| n).sum::<usize>();
            let Some(whom) = whom else { continue };
            if let [(only, _)] = attacks[..]
                && self.g.has(only, Kw::AttacksOnlyAlone)
            {
                continue;
            }
            for (other, n) in &c.causes {
                let counts = !self.g.has(*other, Kw::AttacksOnlyAlone)
                    && self.most.is_none_or(|most| attacks.len() < most)
                    && attacked_by(*other).is_none()
                    && self.creature(*other).is_some_and(|o| !o.open.is_empty())
                    && self.g.attack_cost(*other, whom).is_none();
                sum += if counts { *n } else { 0 };
            }
        }
        sum +=
            self.player.iter().filter(|set| !set.is_empty() && !attacks.iter().any(|(_, t)| set.contains(t))).count();
        Some(sum)
    }

    /// Java: `AttackConstraints.getSortedFilteredRequirements`.
    fn wishes(&self) -> Vec<Wish> {
        let mut all = Vec::new();
        for c in &self.creatures {
            let mut wanted = c.wanted.clone();
            wanted.sort_by_key(|(_, n)| *n);
            let open = wanted.into_iter().filter(|(t, _)| c.open.contains(t));
            all.extend(open.map(|(defender, requirements)| Wish { attacker: c.id, defender, requirements }));
        }
        all.sort_by_key(|w| std::cmp::Reverse(w.requirements));
        // the rules about the player, under each of those that would meet them
        let mut rules: Vec<Vec<Target>> = self.player.clone();
        let mut used: Vec<CardId> = Vec::new();
        while rules.iter().any(|r| !r.is_empty()) {
            let count = |t: &Target| rules.iter().filter(|r| r.contains(t)).count();
            let Some(best) = self.defenders.iter().copied().rev().max_by_key(count) else { break };
            let fits = |w: &&mut Wish| {
                !used.contains(&w.attacker)
                    && w.defender == best
                    && self.g.attack_cost(w.attacker, w.defender).is_none()
            };
            let n = count(&best);
            if let Some(w) = all.iter_mut().find(fits) {
                w.requirements += n;
                used.push(w.attacker);
                rules.retain(|r| !r.contains(&best));
            } else {
                rules.iter_mut().for_each(|r| r.retain(|t| *t != best));
            }
        }
        if !used.is_empty() {
            all.sort_by_key(|w| std::cmp::Reverse(w.requirements));
        }
        all
    }

    /// The attack that leaves the fewest requirements open, and how many. Java: `AttackConstraints.getLegalAttackers`.
    fn best(&self) -> (Attacks, Option<usize>) {
        let most = self.most.unwrap_or(usize::MAX).min(self.creatures.len());
        if most == 0 {
            return (Vec::new(), Some(0));
        }
        let mut wishes = self.wishes();
        let mut possible: Vec<_> = self.creatures.iter().map(|c| c.id).collect();
        // what cannot have enough company
        let few = |id: &CardId| {
            self.g.has(*id, Kw::AttacksWithTwo) && most <= 2 || !self.company(*id).is_empty() && most <= 1
        };
        wishes.retain(|w| !few(&w.attacker));
        possible.retain(|id| !few(id));
        let lonely = |id: &CardId| {
            let nobody = |k| !possible.iter().any(|o| self.is_company(*id, k, *o));
            if self.g.has(*id, Kw::AttacksWithBlackOrGreen) {
                nobody(Kw::AttacksWithBlackOrGreen)
            } else {
                self.g.has(*id, Kw::AttacksWithStronger) && nobody(Kw::AttacksWithStronger)
            }
        };
        let gone: Vec<_> = possible.iter().copied().filter(lonely).collect();
        possible.retain(|id| !gone.contains(id));
        wishes.retain(|w| !gone.contains(&w.attacker));

        let mut found: Vec<(Attacks, Option<usize>)> = Vec::new();
        for id in possible.iter().filter(|id| self.g.has(**id, Kw::AttacksOnlyAlone)) {
            let Some(w) = wishes.iter().find(|w| w.attacker == *id) else { continue };
            let attack = vec![(w.attacker, w.defender)];
            let violations = self.violations(&attack);
            if violations.is_some() {
                found.push((attack, violations));
            }
            wishes.retain(|w| w.attacker != *id);
        }
        let mut legal = Vec::new();
        self.collect(Vec::new(), wishes, Vec::new(), most, &mut legal);
        for attack in legal {
            let violations = self.violations(&attack);
            found.push((attack, violations));
        }
        if let Some(n) = self.violations(&Vec::new()) {
            found.push((Vec::new(), Some(n)));
        }
        // Java has -1 for what breaks a restriction, and that is the least of all
        let least = |(_, n): &&(Attacks, Option<usize>)| n.map_or(-1, |n| i64::try_from(n).unwrap_or(i64::MAX));
        found.iter().min_by_key(least).cloned().unwrap_or((Vec::new(), Some(0)))
    }

    /// Java: `AttackConstraints.collectLegalAttackers`.
    fn collect(
        &self,
        mut attacks: Attacks,
        mut wishes: Vec<Wish>,
        mut reserved: Vec<CardId>,
        most: usize,
        out: &mut Vec<Attacks>,
    ) {
        let mut left = i64::try_from(most).unwrap_or(i64::MAX);
        let limited = self.most.is_some();
        let mut at: Vec<Target> = Vec::new();
        let mut needed = 0_usize;
        'next: while let Some(w) = wishes.first().copied() {
            let spare = !reserved.contains(&w.attacker)
                && (left <= 0 || w.requirements == 0 && needed == 0 && reserved.is_empty());
            let full =
                self.most_at.iter().any(|(t, n)| *t == w.defender && at.iter().filter(|d| *d == t).count() >= *n);
            if spare || full || self.g.attack_cost(w.attacker, w.defender).is_some() {
                wishes.remove(0);
                continue;
            }
            let mut without = false;
            let rest =
                |wishes: &[Wish]| wishes.iter().copied().filter(|o| o.attacker != w.attacker).collect::<Vec<_>>();
            let causes = self.creature(w.attacker).map_or(&[][..], |c| &c.causes);
            if !causes.is_empty() {
                let before = rest(&wishes);
                for (other, n) in causes {
                    wishes.iter_mut().filter(|o| o.attacker == *other).for_each(|o| o.requirements += n);
                }
                if limited {
                    let most = usize::try_from(left).unwrap_or(0);
                    self.collect(attacks.clone(), before, reserved.clone(), most, out);
                    without = true;
                }
            }
            for why in self.company(w.attacker) {
                let fits = |id: CardId| self.is_company(w.attacker, why, id);
                if attacks.iter().map(|(id, _)| *id).chain(reserved.iter().copied()).any(fits) {
                    continue;
                }
                let Some(other) = wishes.iter().map(|o| o.attacker).find(|id| fits(*id)) else {
                    wishes = rest(&wishes);
                    continue 'next;
                };
                if !reserved.contains(&other) {
                    reserved.push(other);
                }
                left -= 1;
                if !without && limited {
                    let most = usize::try_from(left).unwrap_or(0);
                    self.collect(attacks.clone(), rest(&wishes), reserved.clone(), most, out);
                    without = true;
                }
            }
            attacks.push((w.attacker, w.defender));
            at.push(w.defender);
            wishes = rest(&wishes);
            reserved.retain(|id| *id != w.attacker);
            left -= 1;
            // not worked out again when others join later
            let there = attacks.len() + reserved.len();
            if self.g.has(w.attacker, Kw::AttacksWithTwo) {
                let before = needed;
                needed = 3_usize.saturating_sub(there);
                left -= i64::try_from(needed.saturating_sub(before)).unwrap_or(0);
            } else if self.g.has(w.attacker, Kw::NotAttackingAlone) {
                needed = 2_usize.saturating_sub(there);
            }
        }
        if reserved.is_empty() && needed == 0 {
            out.push(attacks);
        }
    }
}

impl Game {
    /// The best attack there is if a person could not declare this one. Java: `CombatUtil.validateAttackers`.
    pub(crate) fn better_attack(
        &self,
        p: PlayerId,
        options: &[(CardId, Target)],
        attacks: &[(CardId, Target)],
    ) -> Option<Vec<(CardId, Target)>> {
        let rules = Constraints::new(self, p, options);
        let mine = rules.violations(&attacks.to_vec());
        let (best, least) = rules.best();
        let fine = mine.is_some_and(|mine| least.is_some_and(|least| mine <= least));
        (!fine).then_some(best)
    }

    /// Whether a creature that does not attack could do so together with those that do.
    ///
    /// Java: `CardProperty` and `CombatUtil.couldAttackButNotAttacking`.
    pub(crate) fn could_attack_too(&self, id: CardId) -> bool {
        let p = self.card(id).controller;
        let mut attacks: Attacks = self
            .combat
            .iter()
            .flat_map(|c| &c.attacks)
            .filter(|a| self.is_current(a.attacker))
            .map(|a| (a.attacker.id, a.defender))
            .collect();
        if p != self.active || attacks.iter().any(|(a, _)| *a == id) {
            return false;
        }
        let options = self.may_attack(p);
        // those that attack could do so before they were tapped for it. Java: `Combat.initConstraints`
        let all: Vec<_> = attacks.iter().chain(&options).copied().collect();
        let rules = Constraints::new(self, p, &all);
        let (_, least) = rules.best();
        options.iter().filter(|(a, _)| *a == id).any(|(_, whom)| {
            attacks.push((id, *whom));
            let mine = rules.violations(&attacks);
            attacks.pop();
            self.attack_cost(id, *whom).is_none() && mine.is_some_and(|mine| least.is_some_and(|least| mine <= least))
        })
    }

    /// Java: `CombatUtil.canBlock(Card)`.
    ///
    /// `card` has to be the card as it is now.
    pub(crate) fn blocks_at_all(&self, card: &Snap) -> bool {
        self.kept_blocks(card.obj.id, || {
            card.types().is(CoreType::Creature)
                && !card.types().is(CoreType::Battle)
                && (!card.tapped || self.is_odd(Quirk::BlocksTapped, Some(card), None))
                && !self.cant_block(card)
                && (!card.now.kws.has(Kw::NotBlockingAlone) || self.creatures_of(card.controller) > 1)
                && self.card(card.obj.id).detained.is_empty()
        })
    }

    fn blocks<'a>(&'a self, p: PlayerId, combat: &'a Combat) -> Blocks<'a> {
        Blocks { g: self, p, combat, limit: self.block_limit(p) }
    }

    /// Whether this creature of `p` could block the attacker of this attack as things are now. Java:
    /// `CombatUtil.canBlock(Card, Card, Combat)`.
    pub(crate) fn may_block_now(&self, p: PlayerId, combat: &Combat, blocker: CardId, attack: usize) -> bool {
        self.at_rest(|g| g.blocks(p, combat).may_block(blocker, &combat.attacks[attack]))
    }

    /// Whether any creature of `p` could block any attacker. Java: `CombatUtil.canBlock(Player, Combat)`.
    pub(crate) fn can_block_any(&self, p: PlayerId, combat: &Combat) -> bool {
        let own = |id: &&CardId| self.card(**id).controller == p && self.card(**id).rules.is(CoreType::Creature);
        let creatures: Vec<CardId> = self.battlefield.iter().filter(own).copied().collect();
        let on = |i: &usize| self.on_battlefield(combat.attacks[*i].attacker);
        let attacks: Vec<usize> = (0..combat.attacks.len()).filter(on).collect();
        creatures.iter().any(|b| attacks.iter().any(|i| self.may_block_now(p, combat, *b, *i)))
    }

    /// Why a person could not declare these blocks. Java: `CombatUtil.validateBlocks`.
    pub(crate) fn refuse_blocks(&self, p: PlayerId, combat: &Combat) -> Option<Refusal> {
        self.at_rest(|g| g.blocks(p, combat).refuse())
    }

    /// Changes the blocks of this player's creatures until the rules allow them, and says what was wrong.
    ///
    /// Nothing is changed if it is enough to take back the blocks of creatures without the company they need. Java does
    /// only that to what its AI declares, and not before costs are paid: the end of `declareBlockersTurnBasedAction`.
    ///
    /// There can be nothing that Java allows, and a person cannot go on there. It happens to what has to block and
    /// cannot do so without two others, or has to block what attacks another player. Then anything goes that breaks no
    /// restriction.
    pub(crate) fn allow_blocks(&self, p: PlayerId, combat: &mut Combat) -> Option<Refusal> {
        self.at_rest(|g| g.allow_blocks_now(p, combat))
    }

    fn allow_blocks_now(&self, p: PlayerId, combat: &mut Combat) -> Option<Refusal> {
        let why = self.refuse_blocks(p, combat)?;
        let mut kept = combat.clone();
        self.keep_blockers_with_company(p, &mut kept);
        if self.refuse_blocks(p, &kept).is_none() {
            return Some(why);
        }
        let is_restricted = |combat: &Combat| {
            let blocks = self.blocks(p, combat);
            blocks.refuse_company(&blocks.blockers()).is_some()
        };
        let restricted = is_restricted(combat);
        *combat = kept;
        if let Some(found) = self.nearest_blocks(p, combat) {
            *combat = found;
            return Some(why);
        }
        let mut repaired = combat.clone();
        for _ in 0..REPAIRS {
            self.repair_blocks(p, &mut repaired);
            if self.refuse_blocks(p, &repaired).is_none() {
                *combat = repaired;
                return Some(why);
            }
        }
        if !restricted {
            return None;
        }
        if !is_restricted(combat) {
            return Some(why);
        }
        if is_restricted(&repaired) {
            let own = |b: &Obj| self.card(b.id).controller == p;
            repaired.attacks.iter_mut().for_each(|a| a.blockers.retain(|b| !own(b)));
        }
        *combat = repaired;
        Some(why)
    }

    /// The blocks that are allowed and differ the least from these, if there are any that do not differ much. What is
    /// declared is only taken back if adding to it does not help.
    fn nearest_blocks(&self, p: PlayerId, combat: &Combat) -> Option<Combat> {
        let own = |id: &CardId| self.card(*id).controller == p;
        let mut able: Vec<(Obj, usize)> = Vec::new();
        for id in self.battlefield.iter().copied().filter(own) {
            // a block is one of the whole band
            let first = |a: &&Attack| self.defends(p, combat, a) && self.on_battlefield(a.attacker);
            let open = combat.attacks.iter().filter(first).filter(|a| self.can_block(id, a.attacker.id));
            let bands: BTreeSet<_> = open.map(|a| a.band).collect();
            able.extend(bands.into_iter().map(|band| (self.obj(id), band)));
        }
        let blocks = |combat: &Combat, (o, band): (Obj, usize)| {
            combat.attacks.iter().any(|a| a.band == band && a.blockers.contains(&o))
        };
        let key = |combat: &Combat| able.iter().map(|pair| blocks(combat, *pair)).collect::<Vec<_>>();
        let mut seen = HashSet::from([key(combat)]);
        let mut open = VecDeque::from([combat.clone()]);
        while let Some(now) = open.pop_front() {
            let (taken, added): (Vec<_>, Vec<_>) = able.iter().copied().partition(|pair| blocks(&now, *pair));
            for (o, band) in added.into_iter().chain(taken) {
                let mut next = now.clone();
                let there = blocks(&now, (o, band));
                if !there && self.blocks(p, &now).blocked_by(o.id).len() >= self.most_blocks(o.id) {
                    continue;
                }
                for a in next.attacks.iter_mut().filter(|a| a.band == band) {
                    if there {
                        a.blockers.retain(|b| *b != o);
                    } else {
                        a.blockers.push(o);
                    }
                }
                if !seen.insert(key(&next)) {
                    continue;
                }
                if self.refuse_blocks(p, &next).is_none() {
                    return Some(next);
                }
                if seen.len() > MOST_SEARCHED {
                    return None;
                }
                open.push_back(next);
            }
        }
        None
    }
}

struct Blocks<'g> {
    g: &'g Game,
    p: PlayerId,
    combat: &'g Combat,
    /// How many creatures may block.
    limit: usize,
}

impl Blocks<'_> {
    fn attacks(&self) -> impl Iterator<Item = &Attack> {
        // what has left is still listed
        let there = |a: &&Attack| self.g.on_battlefield(a.attacker);
        self.combat.attacks.iter().filter(there).filter(|a| !self.combat.excused.contains(&a.attacker.id))
    }

    /// The attackers that it blocks.
    fn blocked_by(&self, id: CardId) -> Vec<CardId> {
        let blocks = |a: &&Attack| a.blockers.iter().any(|b| b.id == id);
        self.combat.attacks.iter().filter(blocks).map(|a| a.attacker.id).collect()
    }

    fn blockers(&self) -> BTreeSet<CardId> {
        let all = self.combat.attacks.iter().flat_map(|a| &a.blockers).map(|b| b.id);
        all.filter(|id| self.g.card(*id).controller == self.p).collect()
    }

    fn can_block_more(&self, id: CardId, blocked: usize) -> bool {
        blocked < self.g.most_blocks(id)
    }

    /// Java: `CombatUtil.canBlock(Card, Combat)`.
    fn blocks_another(&self, id: CardId) -> bool {
        self.can_block_more(id, self.blocked_by(id).len())
            && self.blockers().iter().filter(|o| **o != id).count() < self.limit
            && self.g.blocks_at_all(&self.g.snap(id))
    }

    /// Java: `CombatUtil.canBeBlocked(Card, Combat, Player)`.
    fn can_be_blocked(&self, a: &Attack) -> bool {
        a.blockers.len() != self.g.blocker_limits(a.attacker.id).1 && self.g.defends(self.p, self.combat, a)
    }

    /// Java: `CombatUtil.canBeBlocked(Card, List, Combat)`.
    fn can_be_blocked_by(&self, attacker: CardId, blockers: &[CardId]) -> bool {
        let (min, max) = self.g.blocker_limits(attacker);
        let able = |b: &&CardId| self.g.can_block(**b, attacker);
        // without limits one that can is enough, and a crowd is not counted
        if min <= 1 && max == usize::MAX {
            return blockers.iter().any(|b| able(&b));
        }
        let n = blockers.iter().filter(able).count();
        n > 0 && (min..=max).contains(&n)
    }

    /// Java: `attackerLureSatisfied`, for the keywords that cards here can have.
    fn is_satisfied(&self, attacker: CardId, blocker: CardId, blocking: &[CardId]) -> bool {
        let blockers = blocking.len();
        let has = |k| self.g.has(attacker, k);
        !(has(Kw::Lure)
            || has(Kw::MustBeBlocked) && blockers == 0
            || has(Kw::MustBeBlockedByOne) && blockers != 1
            || has(Kw::MustBeBlockedByTwo) && blockers < 2
            || self.g.is_lured(&self.g.snap(blocker), attacker, blocking))
    }

    fn army(&self) -> Vec<CardId> {
        self.army_of(self.p)
    }

    fn army_of(&self, p: PlayerId) -> Vec<CardId> {
        let own = |id: &CardId| self.g.card(*id).controller == p && self.g.card(*id).rules.is(CoreType::Creature);
        self.g.battlefield.iter().copied().filter(own).collect()
    }

    /// Attackers that an effect says this one has to block.
    fn ordered(&self, id: CardId) -> Vec<CardId> {
        self.g.card(id).marks.must_block.iter().map(|(a, _)| a.id).collect()
    }

    /// What it has to block and does not, if anything. Java: `CombatUtil.mustBlockAnAttacker`.
    fn owes(&self, id: CardId, free: Option<&[CardId]>) -> Option<CardId> {
        let g = self.g;
        // this can be another player, see `Game::defends`
        let attacked = |a: &Attack| g.defending_player(a.defender).map_or_else(Vec::new, |p| self.army_of(p));
        let mut required: Vec<CardId> = Vec::new();
        for a in self.attacks() {
            let attacker = a.attacker.id;
            if self.is_satisfied(attacker, id, &ids(a)) || g.block_cost(id, attacker).is_some() {
                continue;
            }
            if self.can_be_blocked(a)
                && g.can_block(id, attacker)
                && (g.blocker_limits(attacker).0 <= 1 || self.can_be_blocked_by(attacker, &attacked(a)))
            {
                required.push(attacker);
            }
        }
        for attacker in self.ordered(id) {
            let Some(a) = self.attacks().find(|a| a.attacker.id == attacker) else { continue };
            if g.block_cost(id, attacker).is_some() || !self.can_be_blocked(a) || !g.can_block(id, attacker) {
                continue;
            }
            let mut others = free.map_or_else(|| attacked(a), <[CardId]>::to_vec);
            others.retain(|o| *o != id);
            if g.blocker_limits(attacker).0 <= 1 || self.can_be_blocked_by(attacker, &others) {
                required.push(attacker);
            }
        }
        let blocked = self.blocked_by(id);
        let first = *required.iter().find(|a| !blocked.contains(a))?;
        let helps = |o: &CardId| *o != id && self.attacks().any(|a| g.can_block(*o, a.attacker.id));
        if g.has(id, Kw::NotBlockingAlone) && !self.army().iter().any(helps) {
            return None;
        }
        if !self.blocks_another(id) {
            if blocked.is_empty() {
                return None;
            }
            // it blocks as much as it can, but perhaps that is what another requirement is about
            let needed = |a: &Attack| {
                let all = ids(a);
                let others: Vec<_> = all.iter().copied().filter(|b| *b != id).collect();
                others.len() < all.len()
                    && self.is_satisfied(a.attacker.id, id, &all)
                    && !self.is_satisfied(a.attacker.id, id, &others)
            };
            if self.combat.attacks.iter().any(needed) {
                return None;
            }
        }
        blocked.iter().all(|a| !required.contains(a)).then_some(first)
    }

    /// Those that could still help with a requirement. Java: `CombatUtil.findFreeBlockers`.
    fn free(&self) -> Vec<CardId> {
        let free = |id: &CardId| {
            let blocked = self.blocked_by(*id);
            let changes = |attacker: &CardId| {
                let a = self.combat.attacks.iter().find(|a| a.attacker.id == *attacker);
                let rest: Vec<_> = a.into_iter().flat_map(|a| &a.blockers).map(|b| b.id).filter(|b| b != id).collect();
                self.can_block_more(*id, blocked.len()) || self.can_be_blocked_by(*attacker, &rest)
            };
            self.g.blocks_at_all(&self.g.snap(*id))
                && self.owes(*id, None).is_none()
                && (blocked.is_empty() || blocked.iter().any(changes))
        };
        self.army().into_iter().filter(free).collect()
    }

    fn refuse(&self) -> Option<Refusal> {
        let g = self.g;
        let mut free = self.free();
        let blockers = self.blockers();
        for id in self.army() {
            let blocked = self.blocked_by(id);
            for attacker in self.ordered(id) {
                if g.block_cost(id, attacker).is_some() {
                    continue;
                }
                let more = g.blocker_limits_for(attacker, Some(self.p)).0.saturating_sub(1);
                let mut helpers = 0;
                for _ in 0..more {
                    let able = |o: &CardId| *o != id && g.can_block(*o, attacker);
                    helpers += free.iter().filter(|o| able(o)).count();
                    free.retain(|o| !able(o));
                }
                if helpers >= more
                    && !blocked.contains(&attacker)
                    && (self.can_block_more(id, blocked.len()) || free.contains(&id))
                    && self.attacks().any(|a| a.attacker.id == attacker)
                    && g.can_block(id, attacker)
                {
                    return Some(Refusal::MustBlock { blocker: id, attacker });
                }
            }
            if let Some(attacker) = self.owes(id, Some(&free)) {
                return Some(Refusal::MustBlock { blocker: id, attacker });
            }
            if blockers.contains(&id) || !g.has_to_block(&g.snap(id)) {
                continue;
            }
            for a in self.attacks() {
                let attacker = a.attacker.id;
                if g.block_cost(id, attacker).is_some() || !self.may_block(id, a) {
                    continue;
                }
                let mut all = free.clone();
                all.extend(a.blockers.iter().map(|b| b.id));
                if g.blocker_limits_for(attacker, Some(self.p)).0 <= 1 || self.can_be_blocked_by(attacker, &all) {
                    return Some(Refusal::MustBlock { blocker: id, attacker });
                }
            }
        }
        self.refuse_company(&blockers)
    }

    /// Java: `CombatUtil.canBlock(Card, Card, Combat)`.
    fn may_block(&self, id: CardId, a: &Attack) -> bool {
        let attacker = a.attacker.id;
        self.blocks_another(id)
            && self.can_be_blocked(a)
            && !a.blockers.iter().any(|b| b.id == id)
            && (!self.is_satisfied(attacker, id, &ids(a))
                || self.ordered(id).contains(&attacker)
                || self.owes(id, None).is_none())
            && self.g.can_block(id, attacker)
    }

    /// Java: `CombatUtil.validateBlockRestrictions`.
    fn refuse_company(&self, blockers: &BTreeSet<CardId>) -> Option<Refusal> {
        let g = self.g;
        let refuse = |id: CardId| {
            let attacker = self.blocked_by(id).first().copied()?;
            Some(Refusal::MayNotBlock { blocker: id, attacker })
        };
        for id in blockers.iter().copied() {
            let power = g.card(id).now.power;
            if g.has(id, Kw::NotBlockingAlone) && blockers.len() < 2
                || g.has(id, Kw::BlocksWithTwo) && blockers.len() < 3
                || g.has(id, Kw::BlocksWithStronger) && !blockers.iter().any(|o| g.card(*o).now.power > power)
            {
                return refuse(id);
            }
        }
        if blockers.len() > self.limit {
            return blockers.iter().next_back().copied().and_then(refuse);
        }
        let wrong = |a: &&Attack| {
            let (min, max) = g.blocker_limits(a.attacker.id);
            !a.blockers.is_empty() && !(min..=max).contains(&a.blockers.len())
        };
        let a = self.combat.attacks.iter().find(wrong)?;
        Some(Refusal::MayNotBlock { blocker: a.blockers[0].id, attacker: a.attacker.id })
    }
}

fn ids(a: &Attack) -> Vec<CardId> {
    a.blockers.iter().map(|b| b.id).collect()
}
