//! Poison counters.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::poison::poison;
use crate::rules::{Amount, Defined, Op};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// Java: `PoisonEffect`.
#[derive(Debug)]
struct Poison {
    who: Defined,
    amount: Amount,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::Poison {
        return Ok(None);
    }
    let poison = Poison { who: aim.targets_first("You")?, amount: l.amount(r.need("Num")?)? };
    Ok(Some(Op::Act(Arc::new(poison))))
}

impl Act for Poison {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.amount, ctx, steps);
        for p in g.defined_players(&self.who, ctx, steps) {
            if n >= 0 {
                g.add_player_counters(p, &poison(), n);
            } else {
                g.remove_player_counters(p, &poison(), -n);
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}
