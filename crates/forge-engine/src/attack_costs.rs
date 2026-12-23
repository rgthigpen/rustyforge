//! What attacking and blocking cost, and what can be done for an attack. Java: the end of
//! `PhaseHandler.declareAttackersTurnBasedAction` and `CombatUtil.checkPropagandaEffects`.

use std::sync::Arc;

use forge_cards::CoreType;

use crate::cost::{Bill, Of};
use crate::decide::{Agent, Choice, Question};
use crate::effects::named;
use crate::lower::simple;
use crate::rules::{Cost, Event, Filter, Kw, Op, Phase, Price, Static, Trigger, Use};
use crate::state::{Attack, CardId, Cause, Combat, Ctx, Game, PendingTrigger, PlayerId, Target};
use crate::turn::Stop;

type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

const ENLISTED: &str = "When you do, add its power to this creature's until end of turn.";

impl Game {
    /// Pays for each attacker what it costs. One that is not paid for does not attack after all.
    /// False if the others cannot attack without it. What was paid is gone.
    pub(crate) fn pay_for_attacks(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        attacks: &mut Vec<(CardId, Target)>,
    ) -> Result<bool, Stop> {
        let costs: Vec<_> = attacks.iter().map(|(id, defender)| self.attack_cost(*id, *defender)).collect();
        let enlists = |g: &Self, id: CardId| g.has(id, Kw::Enlist);
        if costs.iter().all(Option::is_none) && !attacks.iter().any(|(id, _)| enlists(self, *id)) {
            return Ok(true);
        }
        // attackers are tapped already when it comes to paying, but nothing notices that yet
        let tapping: Vec<_> = attacks.iter().map(|(id, _)| *id).filter(|id| !self.has(*id, Kw::Vigilance)).collect();
        for id in &tapping {
            self.card_mut(*id).tapped = true;
        }
        // they count as attacking already. Java: `PhaseHandler.declareAttackersTurnBasedAction`
        let before = self.combat.clone();
        let attack = |(i, (id, defender)): (usize, &(CardId, Target))| Attack {
            attacker: self.obj(*id),
            defender: *defender,
            band: i,
            blocked: false,
            blockers: Vec::new(),
        };
        let early = attacks.iter().enumerate().map(attack).collect();
        self.combat = Some(Combat { attacks: early, ..Combat::default() });
        let done = self.pay_for_each(io, p, attacks, costs, &tapping);
        self.combat = before;
        done
    }

    fn pay_for_each(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        attacks: &mut Vec<(CardId, Target)>,
        costs: Vec<Option<Cost>>,
        tapping: &[CardId],
    ) -> Result<bool, Stop> {
        let enlists = |g: &Self, id: CardId| g.has(id, Kw::Enlist);
        let all: Vec<_> = attacks.iter().map(|(id, _)| *id).collect();
        let mut kept = std::mem::take(attacks);
        for ((id, _), cost) in kept.clone().into_iter().zip(costs) {
            let ctx = self.ctx(id);
            if let Some(cost) = cost
                && !self.pay_in_combat(io, id, &cost)?
            {
                kept.retain(|(a, _)| *a != id);
                // from now on it can be tapped to pay for the others, and is none of the attackers
                self.card_mut(id).tapped &= !tapping.contains(&id);
                if let Some(combat) = &mut self.combat {
                    combat.attacks.retain(|a| a.attacker.id != id);
                }
                if self.attackers_have_company(&kept) {
                    continue;
                }
                for id in tapping {
                    self.card_mut(*id).tapped = false;
                }
                return Ok(false);
            }
            if enlists(self, id) {
                self.enlist(io, p, id, &all, &ctx)?;
            }
        }
        for id in tapping.iter().filter(|id| kept.iter().any(|(a, _)| a == *id)) {
            self.card_mut(*id).tapped = false;
        }
        // something can have been sacrificed to pay for another
        kept.retain(|(id, _)| self.card(*id).zone == crate::rules::Zone::Battlefield);
        *attacks = kept;
        Ok(true)
    }

    /// Everything that has to be paid for this attack, if anything.
    pub fn attack_cost(&self, id: CardId, defender: Target) -> Option<Cost> {
        let attacker = self.snap(id);
        self.total_cost(id, |s, ctx| match s {
            Static::AttackCost { attacker: f, defender: d, cost, conditions }
                if self.matches(f, &attacker, ctx)
                    && d.as_ref().is_none_or(|d| self.target_matches(d, defender, ctx))
                    && self.all_hold(conditions, ctx) =>
            {
                Some(cost.clone())
            }
            _ => None,
        })
    }

    /// The same for a block.
    pub fn block_cost(&self, blocker: CardId, attacker: CardId) -> Option<Cost> {
        let id = blocker;
        let (blocker, attacker) = (self.snap(blocker), self.snap(attacker));
        self.total_cost(id, |s, ctx| match s {
            Static::BlockCost { blocker: f, attacker: a, cost, conditions }
                if self.matches(f, &blocker, ctx)
                    && a.as_ref().is_none_or(|a| self.matches(a, &attacker, ctx))
                    && self.all_hold(conditions, ctx) =>
            {
                Some(cost.clone())
            }
            _ => None,
        })
    }

    fn total_cost(&self, payer: CardId, of: impl Fn(&Static, &Ctx) -> Option<Price>) -> Option<Cost> {
        let mut total: Option<Cost> = None;
        for source in self.static_sources() {
            for s in &self.card(source).rules.statics {
                if !matches!(**s, Static::AttackCost { .. } | Static::BlockCost { .. }) {
                    continue;
                }
                let ctx = self.ctx(source);
                let Some(price) = of(s, &ctx) else { continue };
                crate::seen::worked(&**s);
                let total = total.get_or_insert_with(Cost::default);
                match price {
                    Price::Mana(n) => total.mana.generic += self.amount(&n, &ctx, &[]).max(0),
                    Price::OfAttacker(n) => {
                        total.mana.generic += self.amount(&n, &self.ctx(payer), &[]).max(0);
                    }
                    Price::Cost(cost) => total.add(&cost, true),
                }
            }
        }
        total
    }

    /// Pays for a creature in combat. False if it is not paid for.
    pub(crate) fn pay_in_combat(&mut self, io: Io<'_, '_>, id: CardId, cost: &Cost) -> Result<bool, Stop> {
        let (p, ctx) = (self.card(id).controller, self.ctx(id));
        let bill = Bill { ctx: &ctx, payer: p, of: Of::Effect, steps: Some(&[]) };
        Ok(self.can_pay(cost, &bill)
            && self.ask_yes(io, p, Question::PayAttack(id), Some(id))?
            && self.pay(io, cost, &bill, None)?.is_some())
    }

    fn enlist(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, attackers: &[CardId], ctx: &Ctx) -> Result<(), Stop> {
        let can = |g: &Self, c: &CardId| {
            let card = g.card(*c);
            card.controller == p
                && card.rules.is(CoreType::Creature)
                && !card.tapped
                && (card.settled || g.has(*c, Kw::Haste))
                && !attackers.contains(c)
        };
        let choices: Vec<_> = self.battlefield.iter().copied().filter(|c| can(self, c)).map(Choice::Card).collect();
        let chosen = self.ask_cards(io, p, Question::Enlist(id), Some(id), choices, 0, 1)?;
        let Some(helper) = chosen.first().copied() else { return Ok(()) };
        if self.tap_by(io, helper, Some(p))? {
            self.tapped_together(&[helper]);
            self.card_mut(id).enlisted = true;
        }
        let (by, card) = (self.snap(id), self.snap(helper));
        self.used_event(Use::Enlist, &by, &card);
        let trigger = Trigger::new(
            Event::Phase {
                phases: vec![Phase::DeclareAttackers],
                player: Filter(Vec::new()),
                second_main: false,
                first_ever: false,
            },
            simple(Op::Act(named::enlisted())),
            ENLISTED.to_owned(),
        );
        let cause = Cause { card: Some(self.snap(helper)), ..Cause::default() };
        let ctx = Ctx { cause: Some(Arc::new(cause)), ..ctx.clone() };
        self.pending.push(PendingTrigger { trigger: Arc::new(trigger), ctx, ability: None, ask_first: false });
        Ok(())
    }
}
