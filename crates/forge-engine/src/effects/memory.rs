//! Changing what a card remembers and has imprinted, and nothing else.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::chars::same;
use crate::lower::{Aim, Lower, Lowered, Reader, zones};
use crate::rules::{Defined, Filter, Op, Zone};
use crate::state::{Ctx, Game, Step, Target};
use crate::turn::Stop;

/// Java: `BookkeepingEffect`.
#[derive(Debug)]
struct Bookkeeping {
    remember: Option<Defined>,
    remember_all: Option<(Vec<Zone>, Filter)>,
    forget: Option<Defined>,
    imprint: Option<Defined>,
    forget_imprinted: Option<Defined>,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::Bookkeeping {
        return Ok(None);
    }
    // only for whom something is noted, and that is not possible yet
    for key in ["NoteCardsFor", "ClearNotedCardsFor", "NoteNumber"] {
        if r.get(key).is_some() {
            return Err(format!("param Bookkeeping {key}"));
        }
    }
    r.get("Defined");
    let defined = |key: &str| {
        let Some(text) = r.get(key) else { return Ok(None) };
        if aim.targets {
            aim.mark();
        }
        l.defined_with(text, aim.targets).map(Some)
    };
    Ok(Some(Op::Act(Arc::new(Bookkeeping {
        remember: defined("RememberObjects")?,
        remember_all: match r.get("RememberAll") {
            None => None,
            Some(f) => {
                if aim.targets {
                    aim.mark();
                }
                Some((zones(r.get("RememberZone").unwrap_or("Battlefield"))?, l.filter_by_type(f)?))
            }
        },
        forget: defined("ForgetObjects")?,
        imprint: defined("ImprintCards")?,
        forget_imprinted: defined("ForgetImprinted")?,
    }))))
}

impl Act for Bookkeeping {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let find =
            |g: &Game, d: &Option<Defined>, ctx: &Ctx| d.as_ref().map_or_else(Vec::new, |d| g.defined(d, ctx, steps));
        let new = find(g, &self.remember, ctx);
        g.remember(ctx, new);
        if let Some((zones, filter)) = &self.remember_all {
            let all = zones.iter().flat_map(|z| g.find(*z, filter, ctx));
            let all: Vec<_> = all.map(|id| Target::Card(g.obj(id))).collect();
            g.remember(ctx, all);
        }
        let gone = find(g, &self.forget, ctx);
        g.change_memory(ctx, |remembered, _| remembered.retain(|t| !gone.iter().any(|x| same(*x, *t))));
        let cards = find(g, &self.imprint, ctx);
        g.imprint(ctx, cards.into_iter().filter_map(|t| if let Target::Card(o) = t { Some(o) } else { None }));
        let gone = find(g, &self.forget_imprinted, ctx);
        g.change_memory(ctx, |_, imprinted| imprinted.retain(|t| !gone.iter().any(|x| same(*x, *t))));
        Ok(())
    }
}
