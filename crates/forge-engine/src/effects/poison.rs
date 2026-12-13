//! Poison and rad counters.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::poison::{poison, rad};
use crate::rules::{Amount, CounterKind, Defined, Op};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// Java: `PoisonEffect`, `RadiationEffect`.
#[derive(Debug)]
struct Poison {
    kind: CounterKind,
    who: Defined,
    amount: Amount,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let kind = match api {
        ApiType::Poison => poison(),
        ApiType::Radiation => rad(),
        _ => return Ok(None),
    };
    let poison = Poison { kind, who: aim.targets_first("You")?, amount: l.amount(r.need("Num")?)? };
    Ok(Some(Op::Act(Arc::new(poison))))
}

impl Act for Poison {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.amount, ctx, steps);
        for p in g.defined_players(&self.who, ctx, steps) {
            if n >= 0 {
                g.add_player_counters(p, &self.kind, n);
            } else {
                g.remove_player_counters(p, &self.kind, -n);
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}
