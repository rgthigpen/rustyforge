//! Ward: whoever targets it with a spell or ability pays, or that is countered.
//!
//! Java: the `Ward` part of `CardFactoryUtil.addTriggerAbility`, `TriggerBecomesTarget` and
//! `CounterEffect`.

use std::sync::Arc;

use crate::effects::{Act, Io};
use crate::events::{Arrival, Happened};
use crate::rules::{CardRules, Cost, Defined, Effect, Event, Op, Trigger, Unless, Zone};
use crate::state::{Cause, Ctx, Game, Obj, PlayerId, Step, Target};
use crate::turn::Stop;

pub(crate) fn add(cost: Cost, text: String, rules: &mut CardRules) {
    let unless =
        Unless { cost, cost_of: None, payer: Defined::TriggerPlayer, switched: false, then: None, remember: false };
    let effect = Effect { unless: Some(unless), ..Effect::new(Op::Act(Arc::new(CounterCause))) };
    rules.triggers.push(Arc::new(Trigger::new(Event::TargetedByOpponent, Arc::new(effect), text)));
}

/// The same where they choose what to pay. What they cannot pay they cannot choose.
pub(crate) fn add_either(costs: Vec<(Cost, String)>, text: String, rules: &mut CardRules) {
    let counter = || Effect::new(Op::Act(Arc::new(CounterCause)));
    let choice = |(cost, text): (Cost, String)| {
        let unless =
            Unless { cost, cost_of: None, payer: Defined::TriggerPlayer, switched: false, then: None, remember: false };
        (Arc::new(Effect { unless: Some(unless), ..counter() }), text)
    };
    let choices = costs.into_iter().map(choice).collect();
    let effect = crate::effects::control::either(Defined::TriggerPlayer, choices, Arc::new(counter()));
    let effect = Arc::new(Effect::new(Op::Act(effect)));
    rules.triggers.push(Arc::new(Trigger::new(Event::TargetedByOpponent, effect, text)));
}

/// Counters the spell or ability that the event was about.
#[derive(Debug)]
struct CounterCause;

impl Act for CounterCause {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let item = ctx.cause.as_ref().and_then(|c| c.item);
        let Some(at) = g.stack.iter().position(|s| Some(s.ctx.item) == item) else { return Ok(()) };
        if let Some(id) = g.stack[at].spell {
            g.counter_spell(io, g.obj(id), Zone::Graveyard, &Arrival::default())?;
            return Ok(());
        }
        let gone = g.stack.remove(at);
        g.say(|_| format!("{} is countered", gone.text));
        Ok(())
    }
}

impl Game {
    /// Gives what was just put on the stack the number that it keeps, for what triggers on it.
    pub(crate) fn number_top(&mut self) {
        let number = self.tick();
        if let Some(top) = self.stack.last_mut() {
            top.ctx.item = number;
            self.lined_up.push(number);
        }
    }

    /// What is on top of the stack now has targets that may notice.
    pub(crate) fn ward_event(&mut self) {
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
        let known = self.lined_up.iter().position(|n| *n == top.ctx.item);
        let item = match known {
            Some(i) => self.lined_up.remove(i),
            None => self.tick(),
        };
        if let Some(top) = self.stack.last_mut() {
            top.ctx.item = item;
        }
        self.notice_targets(by, item, targets);
    }

    /// These are targeted now by what `by` controls, which is this item on the stack.
    pub(crate) fn notice_targets(&mut self, by: PlayerId, item: u64, targets: Vec<Obj>) {
        for o in targets.into_iter().filter(|o| self.on_battlefield(*o)).collect::<Vec<_>>() {
            let card = self.snap(o.id);
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(by), item: Some(item), ..Cause::default() };
            self.happen(Happened::Targeted { card, by }, cause);
        }
    }
}
