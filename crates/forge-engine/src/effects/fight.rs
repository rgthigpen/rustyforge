//! Creatures dealing damage to each other. Also the model for an effect in a file of its own.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Op};
use crate::state::{Ctx, Game, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
struct Fight {
    a: Defined,
    b: Defined,
}

/// Java: `DamageResolveEffect`.
#[derive(Debug)]
struct Resolve;

/// Java: `FightEffect`.
pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api == ApiType::DamageResolve {
        return Ok(Some(Op::Act(Arc::new(Resolve))));
    }
    if api != ApiType::Fight {
        return Ok(None);
    }
    match (r.get("Defined"), aim.targets) {
        (Some(d), true) => {
            aim.mark();
            Ok(Some(Op::Act(Arc::new(Fight { a: l.defined(d)?, b: Defined::Targets }))))
        }
        _ => Err("param Fight without Defined and target".to_owned()),
    }
}

impl Act for Fight {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let fighter = |d: &Defined| {
            let o = *g.defined_cards(d, ctx, steps).first()?;
            (g.on_battlefield(o) && g.card(o.id).rules.is(CoreType::Creature)).then(|| g.snap(o.id))
        };
        if let (Some(a), Some(b)) = (fighter(&self.a), fighter(&self.b)) {
            let hits = vec![
                (Arc::clone(&a), Target::Card(b.obj), a.now.power),
                (Arc::clone(&b), Target::Card(a.obj), b.now.power),
            ];
            g.deal(io, ctx, hits)?;
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Act for Resolve {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let hits = ctx.gathered.take().unwrap_or_default();
        g.deal_damage(io, &hits, false)?;
        Ok(())
    }
}
