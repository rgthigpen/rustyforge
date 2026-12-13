//! Sacrificing certain permanents.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Filter, Op, Zone};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// Java: `SacrificeAllEffect`.
#[derive(Debug)]
struct SacrificeAll {
    what: Which,
    /// Only those that these players control.
    whose: Option<Defined>,
}

#[derive(Debug)]
enum Which {
    Defined(Defined),
    Matching(Option<Filter>),
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::SacrificeAll {
        return Ok(None);
    }
    if aim.targets {
        return Err("param SacrificeAll ValidTgts".to_owned());
    }
    let what = match r.get("Defined") {
        Some(d) => Which::Defined(l.defined(d)?),
        None => Which::Matching(r.get("ValidCards").map(|f| l.filter(f)).transpose()?),
    };
    let whose = r.get("Controller").map(|d| l.defined(d)).transpose()?;
    Ok(Some(Op::Act(Arc::new(SacrificeAll { what, whose }))))
}

impl Act for SacrificeAll {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut cards = match &self.what {
            Which::Defined(d) => {
                let cards = g.defined_cards(d, ctx, steps).into_iter();
                cards.filter(|o| g.on_battlefield(*o)).map(|o| o.id).collect()
            }
            Which::Matching(Some(f)) => g.find(Zone::Battlefield, f, ctx),
            Which::Matching(None) => g.battlefield.clone(),
        };
        if let Some(whose) = &self.whose {
            let players = g.defined_players(whose, ctx, steps);
            cards.retain(|id| players.contains(&g.card(*id).controller));
        }
        cards.retain(|id| !g.cant_sacrifice(*id));
        let cards = g.in_graveyard_order(io, &cards);
        g.sacrifice(io, &cards)
    }

    fn is_harmful(&self) -> bool {
        true
    }
}
