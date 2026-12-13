//! Untapping permanents that a player picks as it happens.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Defined, Filter, Op, Zone};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// Java: `UntapEffect` with `UntapUpTo`.
#[derive(Debug)]
struct UntapSome {
    who: Defined,
    filter: Filter,
    n: Amount,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::Untap || r.get("UntapUpTo").is_none() || aim.targets {
        return Ok(None);
    }
    Ok(Some(Op::Act(Arc::new(UntapSome {
        who: aim.who("You")?,
        filter: l.filter(r.need("UntapType")?)?,
        n: l.amount(r.need("Amount")?)?,
    }))))
}

impl Act for UntapSome {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = usize::try_from(g.amount(&self.n, ctx, steps)).unwrap_or(0);
        for p in g.defined_players(&self.who, ctx, steps) {
            let mut able = g.find(Zone::Battlefield, &self.filter, ctx);
            able.retain(|id| g.can_untap(*id, None));
            let n = n.min(able.len());
            let choices = able.into_iter().map(Choice::Card).collect();
            for id in g.ask_cards(io, p, Question::UntapSome, Some(ctx.source.obj.id), choices, 0, n)? {
                g.untap(id, None);
            }
        }
        Ok(())
    }
}
