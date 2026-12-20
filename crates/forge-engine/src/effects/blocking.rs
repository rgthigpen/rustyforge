//! Changing who blocks what once blocks are declared.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::replace::What;
use crate::rules::{Defined, Op};
use crate::state::{Attack, CardId, Ctx, Game, Obj, Step, Target};
use crate::turn::Stop;

/// Java: `BlockEffect`.
#[derive(Debug)]
struct Block {
    attackers: Defined,
    blockers: Defined,
}

/// Java: `SwitchBlockEffect`.
#[derive(Debug)]
struct SwitchBlock {
    attackers: Defined,
    blockers: Defined,
    /// Whether the attackers are targeted, and not the blockers.
    by_attackers: bool,
    /// Whether they block anew, so that this triggers.
    again: bool,
}

/// Java: `CamouflageEffect`, which replaces the declaration of blockers. The player who would declare them divides
/// creatures into piles, one for each attacker, and the piles go to the attackers at random.
#[derive(Debug)]
struct Camouflage;

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api == ApiType::Camouflage {
        // the player who would declare blockers and the one whose they are, which is all that the effect knows of
        match (r.get("Defined"), r.get("Defender")) {
            (Some("ReplacedPlayer"), Some("ReplacedDefendingPlayer")) => {}
            (d, e) => return Err(format!("param Camouflage Defined$ {d:?} Defender$ {e:?}")),
        }
        if l.replacing != Some(forge_cards::ReplacementType::DeclareBlocker) {
            return Err("param Camouflage outside a replacement".to_owned());
        }
        return Ok(Some(Op::Act(Arc::new(Camouflage))));
    }
    if !matches!(api, ApiType::Block | ApiType::SwitchBlock) {
        return Ok(None);
    }
    aim.mark();
    let attackers = l.defined_with(r.need("DefinedAttacker")?, aim.targets)?;
    let blockers = l.defined_with(r.need("DefinedBlocker")?, aim.targets)?;
    Ok(Some(Op::Act(if api == ApiType::Block {
        Arc::new(Block { attackers, blockers })
    } else {
        let by_attackers = r.get("DefinedAttacker") == Some("Targeted") && r.get("DefinedBlocker") != Some("Targeted");
        Arc::new(SwitchBlock { attackers, blockers, by_attackers, again: r.get("RemoveFromCombat").is_some() })
    })))
}

impl Game {
    fn attack_of(&self, attacker: Obj) -> Option<&Attack> {
        self.combat.iter().flat_map(|c| &c.attacks).find(|a| a.attacker == attacker)
    }

    fn is_blocking(&self, blocker: Obj, attacker: Obj) -> bool {
        self.attack_of(attacker).is_some_and(|a| a.blockers.contains(&blocker))
    }

    /// What this creature blocks.
    fn blocked_by(&self, blocker: Obj) -> Vec<Obj> {
        let attacks = self.combat.iter().flat_map(|c| &c.attacks);
        attacks.filter(|a| a.blockers.contains(&blocker)).map(|a| a.attacker).collect()
    }

    /// Makes a creature block this attacker and the others in its band. Java: `Combat.addBlocker`.
    fn add_block(&mut self, blocker: Obj, attacker: Obj) {
        let Some(band) = self.attack_of(attacker).map(|a| a.band) else { return };
        let Some(combat) = &mut self.combat else { return };
        for a in combat.attacks.iter_mut().filter(|a| a.band == band && !a.blockers.contains(&blocker)) {
            a.blockers.push(blocker);
        }
        if !combat.blocking.contains(&blocker) {
            combat.blocking.push(blocker);
        }
    }

    /// Java: `Card.addBlockedThisTurn`.
    fn note_block(&mut self, blocker: CardId, attacker: CardId) {
        self.blocked_this_turn.push(self.obj(blocker));
        self.blocks_this_turn.push([self.snap(blocker), self.snap(attacker)]);
        self.note(Kind::Block, |s| s.card(blocker).size(blocker).verb("blocks").t(" ").card(attacker));
    }

    /// A creature enters blocking. Java: `SpellAbilityEffect.addToCombat`.
    pub(super) fn enter_blocking(&mut self, blocker: CardId, attacker: Obj) {
        let Some(attack) = self.attack_of(attacker).cloned() else { return };
        let card = self.card(blocker);
        if !card.rules.is(CoreType::Creature) || self.defending_player(attack.defender) != Some(card.controller) {
            return;
        }
        self.add_block(self.obj(blocker), attacker);
        self.blocked_by_event(attacker.id, blocker);
        if !attack.blocked {
            let blockers = self.attack_of(attacker).map_or_else(Vec::new, |a| a.blockers.clone());
            let blockers: Vec<_> = blockers.iter().map(|b| b.id).collect();
            self.became_blocked_event(attacker.id, attack.defender, &blockers);
            self.set_blocked(attacker, true);
        }
    }

    /// Whether an attacker, with its band, counts as blocked. Java: `Combat.setBlocked`.
    fn set_blocked(&mut self, attacker: Obj, blocked: bool) {
        let Some(band) = self.attack_of(attacker).map(|a| a.band) else { return };
        let attacks = self.combat.iter_mut().flat_map(|c| &mut c.attacks);
        attacks.filter(|a| a.band == band).for_each(|a| a.blocked = blocked);
    }

    /// What only this creature blocks is no longer blocked. Java: `UnblockCreaturesBlockedOnlyBy`.
    pub(super) fn unblock_only_by(&mut self, blocker: Obj) {
        for attacker in self.blocked_by(blocker) {
            if self.attack_of(attacker).is_some_and(|a| a.blockers == [blocker]) {
                self.set_blocked(attacker, false);
            }
        }
    }
}

impl Act for Block {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut attackers = g.defined_cards(&self.attackers, ctx, steps);
        attackers.retain(|o| g.attack_of(*o).is_some());
        let mut blockers = g.defined_cards(&self.blockers, ctx, steps);
        blockers.retain(|o| g.on_battlefield(*o) && g.card(o.id).rules.is(CoreType::Creature));
        if blockers.is_empty() {
            return Ok(());
        }
        for attacker in attackers {
            let Some(before) = g.attack_of(attacker).cloned() else { continue };
            for blocker in &blockers {
                if g.is_blocking(*blocker, attacker) {
                    continue;
                }
                g.add_block(*blocker, attacker);
                g.note_block(blocker.id, attacker.id);
                g.blocked_by_event(attacker.id, blocker.id);
                g.block_event(blocker.id, &[attacker.id]);
            }
            if !before.blocked {
                g.set_blocked(attacker, true);
                let blockers: Vec<_> = blockers.iter().map(|b| b.id).collect();
                g.became_blocked_event(attacker.id, before.defender, &blockers);
            }
        }
        Ok(())
    }
}

impl SwitchBlock {
    fn block(&self, g: &mut Game, blocker: Obj, attacker: Obj) {
        g.add_block(blocker, attacker);
        if !self.by_attackers {
            g.note_block(blocker.id, attacker.id);
        }
        if self.again {
            g.blocked_by_event(attacker.id, blocker.id);
            g.block_event(blocker.id, &[attacker.id]);
        }
    }
}

impl Act for SwitchBlock {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut attackers = g.defined_cards(&self.attackers, ctx, steps);
        attackers.retain(|o| g.attack_of(*o).is_some());
        let mut blockers = g.defined_cards(&self.blockers, ctx, steps);
        blockers.retain(|o| !g.blocked_by(*o).is_empty());
        // each pair of a blocker and the attacker it has afterwards
        let mut after: Vec<(Obj, Obj)> = Vec::new();
        if self.by_attackers {
            let [a, b] = attackers[..] else { return Ok(()) };
            if g.attack_of(a).map(|a| a.band) == g.attack_of(b).map(|b| b.band) {
                return Ok(());
            }
            for blocker in &blockers {
                after.extend(g.is_blocking(*blocker, a).then_some((*blocker, b)));
                after.extend(g.is_blocking(*blocker, b).then_some((*blocker, a)));
            }
        } else {
            let [a, b] = blockers[..] else { return Ok(()) };
            let too_many = |blocker: Obj, other: Obj| g.blocked_by(blocker).len() > g.most_blocks(other.id);
            if too_many(a, b) || too_many(b, a) {
                return Ok(());
            }
            for attacker in &attackers {
                after.extend(g.is_blocking(a, *attacker).then_some((b, *attacker)));
                after.extend(g.is_blocking(b, *attacker).then_some((a, *attacker)));
            }
        }
        if after.iter().any(|(blocker, attacker)| !g.can_block(blocker.id, attacker.id)) {
            return Ok(());
        }
        let switched = |a: &Attack| !self.by_attackers || attackers.contains(&a.attacker);
        let attacks = g.combat.iter_mut().flat_map(|c| &mut c.attacks);
        attacks.filter(|a| switched(a)).for_each(|a| a.blockers.retain(|b| !blockers.contains(b)));
        for (blocker, attacker) in after {
            self.block(g, blocker, attacker);
        }
        Ok(())
    }
}

impl Act for Camouflage {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let Some(event) = ctx.attempt.as_deref() else { return Ok(()) };
        let (Target::Player(defender), What::DeclareBlockers { declarer }) = (event.affected, &event.what) else {
            return Ok(());
        };
        let declarer = *declarer;
        let Some(mut combat) = g.combat.clone() else { return Ok(()) };
        let n = combat.attacks.len();
        let mut piles: Vec<Vec<Obj>> = Vec::new();
        if io[g.who_decides(declarer)].makes_piles(g, declarer) {
            let own = |id: &&CardId| g.card(**id).controller == defender && g.card(**id).rules.is(CoreType::Creature);
            let mut pool: Vec<CardId> = g.battlefield.iter().filter(own).copied().collect();
            pool.retain(|id| g.blocks_at_all(&g.snap(*id)));
            let mut so_far = vec![0; pool.len()];
            for _ in 0..n {
                let from: Vec<Target> = pool.iter().map(|id| Target::Card(g.obj(*id))).collect();
                let picked = g.choose_objects(io, declarer, ctx.source.obj.id, &from, (0, from.len()))?;
                let pile: Vec<Obj> =
                    picked.iter().filter_map(|t| if let Target::Card(o) = t { Some(*o) } else { None }).collect();
                // what can block no more is not offered for the next pile
                for b in &pile {
                    let Some(at) = pool.iter().position(|id| *id == b.id) else { continue };
                    so_far[at] += 1;
                    if so_far[at] >= g.most_blocks(b.id) {
                        pool.remove(at);
                        so_far.remove(at);
                    }
                }
                piles.push(pile);
            }
        } else {
            // Forge's AI declares blockers as usual, and they are taken back as the piles
            g.ask_for_blocks(io, defender, declarer, &mut combat)?;
            for i in 0..n {
                let pile = combat.attacks[i].blockers.clone();
                for a in &mut combat.attacks {
                    a.blockers.retain(|b| !pile.contains(b));
                }
                piles.push(pile);
            }
        }
        // Java: `CardLists.shuffle` of the attackers
        let mut order: Vec<usize> = (0..n).collect();
        for i in (2..=n).rev() {
            order.swap(i - 1, g.roll("CamouflageEffect", i));
        }
        for (pile, at) in piles.into_iter().zip(order) {
            let attacker = combat.attacks[at].attacker.id;
            let mut pile: Vec<Obj> =
                pile.into_iter().filter(|b| g.may_block_now(defender, &combat, b.id, at)).collect();
            let (min, max) = g.blocker_limits_for(attacker, Some(defender));
            if pile.len() < min {
                continue;
            }
            if max < pile.len() {
                let from: Vec<Target> = pile.iter().map(|o| Target::Card(*o)).collect();
                let picked = g.choose_objects(io, declarer, ctx.source.obj.id, &from, (1, 1))?;
                pile = picked.iter().filter_map(|t| if let Target::Card(o) = t { Some(*o) } else { None }).collect();
            }
            let band = combat.attacks[at].band;
            for b in pile {
                for a in combat.attacks.iter_mut().filter(|a| a.band == band && !a.blockers.contains(&b)) {
                    a.blockers.push(b);
                }
            }
        }
        g.combat = Some(combat);
        Ok(())
    }
}
