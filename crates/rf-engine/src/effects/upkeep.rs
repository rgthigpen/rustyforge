//! Paying every upkeep, or losing the permanent: echo and cumulative upkeep.

use rf_cards::TriggerType;
use std::sync::Arc;

use super::{Act, Io};
use crate::cost::{Bill, Of};
use crate::decide::Question;
use crate::quirks::Quirk;
use crate::rules::{Amount, Cost, CounterKind, Part};
use crate::state::{Cause, Ctx, Game, Step};
use crate::turn::Stop;
use crate::watched::{Flag, Key, Thing};

/// Java: `SacrificeEffect` with `Echo` or `CumulativeUpkeep`.
#[derive(Debug)]
pub(crate) struct Keep {
    pub cost: Cost,
    /// The cost grows with an age counter each time.
    pub cumulative: bool,
}

/// The same cost `n` times.
fn times(cost: &Cost, n: i32) -> Cost {
    let mut total = Cost { x: cost.x.clone(), ..Cost::default() };
    for _ in 0..n {
        total.add(cost, true);
    }
    total
}

impl Act for Keep {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        let here = |g: &Game| g.on_battlefield(o);
        let mut cost = self.cost.clone();
        if self.cumulative {
            let age = CounterKind::Named("AGE".into());
            if here(g) {
                g.add_counters(io, ctx.you, o.id, &age, 1)?;
            }
            cost = times(&cost, g.known(o).map_or(0, |s| s.counters(&age)));
        }
        let you = ctx.you;
        let bill =
            Bill { ctx, payer: you, of: if self.cumulative { Of::Upkeep } else { Of::Effect }, steps: Some(steps) };
        let text =
            || Question::PayUnless { text: format!("keep {}", ctx.source.rules.name), paid: false, switched: false };
        let free = !self.cumulative
            && g.is_odd(Quirk::FreeEcho, None, Some(you))
            && g.ask_yes(io, you, Question::May("pay {0} for echo".to_owned()), Some(o.id))?;
        let receipt = if free {
            None
        } else if g.can_pay(&cost, &bill) && g.ask_yes(io, you, text(), Some(o.id))? {
            g.pay(io, &cost, &bill, None)?
        } else {
            None
        };
        let paid = free || receipt.is_some();
        {
            let mode = if self.cumulative { TriggerType::PayCumulativeUpkeep } else { TriggerType::PayEcho };
            let card = g.known(o).unwrap_or_else(|| Arc::clone(&ctx.source));
            let spent = receipt.iter().flat_map(|r| &r.mana).map(|m| m.kind).collect();
            let cause = Cause { card: Some(Arc::clone(&card)), spent, ..Cause::default() }.flag(Flag::Paid, paid);
            g.happen_watched(mode, cause.with(Key::Card, [Thing::Card(card)]));
        }
        if !paid && here(g) && g.card(o.id).controller == you {
            g.sacrifice(io, &[o.id])?;
        }
        Ok(())
    }
}

/// Parts with an amount that is worked out could not be added up.
pub(crate) fn can_add_up(cost: &Cost) -> bool {
    cost.parts.iter().all(|p: &Part| matches!(p.amount, Amount::Fixed(_)))
}
