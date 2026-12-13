//! Ward: whoever targets it with a spell or ability pays, or that is countered.
//!
//! Java: the `Ward` part of `CardFactoryUtil.addTriggerAbility`, `TriggerBecomesTarget` and
//! `CounterEffect`.

use std::sync::Arc;

use crate::effects::{Act, Io};
use crate::events::Happened;
use crate::rules::{CardRules, Cost, Defined, Effect, Event, Op, Trigger, Unless, Zone};
use crate::state::{CardId, Cause, Ctx, Game, Step, Target};
use crate::turn::Stop;

pub(crate) fn add(cost: Cost, text: String, rules: &mut CardRules) {
    let unless = Unless { cost, payer: Defined::TriggerPlayer, switched: false, then: None };
    let effect = Effect { unless: Some(unless), ..Effect::new(Op::Act(Arc::new(CounterCause))) };
    rules.triggers.push(Arc::new(Trigger {
        event: Event::TargetedByOpponent,
        effect: Arc::new(effect),
        at_once: false,
        optional: false,
        conditions: Vec::new(),
        per_turn: None,
        text,
    }));
}

/// Counters the spell or ability that the event was about.
#[derive(Debug)]
struct CounterCause;

impl Act for CounterCause {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let item = ctx.cause.as_ref().and_then(|c| c.item);
        let Some(at) = g.stack.iter().position(|s| Some(s.ctx.item) == item) else { return Ok(()) };
        let spell = g.stack[at].spell;
        if spell.is_some_and(|id| !g.can_be_countered(id)) {
            return Ok(());
        }
        let gone = g.stack.remove(at);
        g.say(|_| format!("{} is countered", gone.text));
        if let Some(id) = spell {
            g.leave_stack(io, id, Zone::Graveyard, true)?;
        }
        Ok(())
    }
}

impl Game {
    /// Its own text or the mana spent on it can keep a spell from being countered.
    pub(crate) fn can_be_countered(&self, id: CardId) -> bool {
        let card = self.card(id);
        !card.rules.cant_be_countered && !card.cant_be_countered
    }

    /// What is on top of the stack now has targets that may notice.
    pub(crate) fn targets_event(&mut self) {
        let Some(top) = self.stack.last() else { return };
        let by = top.ctx.you;
        let mut targets: Vec<_> = Vec::new();
        for t in top.steps.iter().flat_map(|s| &s.targets) {
            if let Target::Card(o) = t
                && !targets.contains(o)
            {
                targets.push(*o);
            }
        }
        if targets.is_empty() {
            return;
        }
        let item = self.tick();
        if let Some(top) = self.stack.last_mut() {
            top.ctx.item = item;
        }
        for o in targets.into_iter().filter(|o| self.on_battlefield(*o)).collect::<Vec<_>>() {
            let card = self.snap(o.id);
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(by), item: Some(item), ..Cause::default() };
            self.happen(&Happened::Targeted { card: &card, by }, &cause);
        }
    }
}
