//! What attacking costs, and what can be done for an attack. Java: the end of
//! `PhaseHandler.declareAttackersTurnBasedAction` and `CombatUtil.checkPropagandaEffects`.

use std::sync::Arc;

use forge_cards::CoreType;

use crate::decide::{Agent, Choice, Question};
use crate::effects::named;
use crate::lower::simple;
use crate::rules::{Cost, Event, Filter, Kw, Op, Phase, Static, Trigger};
use crate::state::{CardId, Cause, Ctx, Game, PendingTrigger, PlayerId};
use crate::turn::Stop;

type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

const ENLISTED: &str = "When you do, add its power to this creature's until end of turn.";

impl Game {
    /// Pays for each attacker what it costs. One that is not paid for does not attack after all.
    pub(crate) fn pay_for_attacks(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        attacks: &mut Vec<(CardId, PlayerId)>,
    ) -> Result<(), Stop> {
        let costs: Vec<_> = attacks.iter().map(|(id, defender)| self.attack_cost(*id, *defender)).collect();
        let enlists = |g: &Self, id: CardId| g.has(id, Kw::Enlist);
        if costs.iter().all(Option::is_none) && !attacks.iter().any(|(id, _)| enlists(self, *id)) {
            return Ok(());
        }
        // attackers are tapped already when it comes to paying, but nothing notices that yet
        let tapping: Vec<_> = attacks.iter().map(|(id, _)| *id).filter(|id| !self.has(*id, Kw::Vigilance)).collect();
        for id in &tapping {
            self.card_mut(*id).tapped = true;
        }
        let all: Vec<_> = attacks.iter().map(|(id, _)| *id).collect();
        let mut kept = Vec::new();
        for ((id, defender), cost) in attacks.drain(..).zip(costs) {
            let ctx = self.ctx(id);
            if let Some(cost) = cost {
                let question = Question::PayAttack(id);
                let paid = self.can_pay(&cost, 0, p, &ctx)
                    && self.ask_yes(io, p, question, Some(id))?
                    && self.pay(io, &cost, 0, p, &ctx)?;
                if !paid {
                    continue;
                }
            }
            if enlists(self, id) {
                self.enlist(io, p, id, &all, &ctx)?;
            }
            kept.push((id, defender));
        }
        for id in tapping {
            self.card_mut(id).tapped = false;
        }
        // something can have been sacrificed to pay for another
        kept.retain(|(id, _)| self.card(*id).zone == crate::rules::Zone::Battlefield);
        *attacks = kept;
        Ok(())
    }

    /// Everything that has to be paid for this attack, if anything.
    fn attack_cost(&self, id: CardId, defender: PlayerId) -> Option<Cost> {
        let mut total: Option<Cost> = None;
        let attacker = self.snap(id);
        for source in self.battlefield.iter().copied() {
            for s in &self.card(source).rules.statics {
                let Static::AttackCost { attacker: f, defender: d, cost, conditions } = &**s else { continue };
                let ctx = self.ctx(source);
                if self.matches(f, &attacker, &ctx)
                    && d.as_ref().is_none_or(|d| self.player_matches(d, defender, &ctx))
                    && self.all_hold(conditions, &ctx)
                {
                    let total = total.get_or_insert_with(Cost::default);
                    total.mana.generic += cost.mana.generic;
                    total.mana.symbols.extend(&cost.mana.symbols);
                    total.sacrifice = total.sacrifice.take().or_else(|| cost.sacrifice.clone());
                }
            }
        }
        total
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
        self.tap(helper);
        let trigger = Trigger {
            event: Event::Phase { phase: Phase::DeclareAttackers, player: Filter(Vec::new()) },
            effect: simple(Op::Act(named::enlisted())),
            optional: false,
            conditions: Vec::new(),
            per_turn: None,
            text: ENLISTED.to_owned(),
        };
        let cause = Cause { card: Some(self.snap(helper)), ..Cause::default() };
        let ctx = Ctx { cause: Some(Arc::new(cause)), ..ctx.clone() };
        self.pending.push(PendingTrigger { trigger: Arc::new(trigger), ctx });
        Ok(())
    }
}
