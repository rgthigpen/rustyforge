//! Putting the cards of a graveyard in another order.

use std::sync::Arc;

use rf_cards::ApiType;

use super::{Act, Io};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Op, Zone};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

pub(super) fn lower(_: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::ReorderZone {
        return Ok(None);
    }
    match r.need("Zone")? {
        "Graveyard" => {}
        zone => return Err(r.bad("Zone", zone)),
    }
    Ok(Some(Op::Act(Arc::new(Reorder { who: aim.who("You")?, random: r.get("Random").is_some() }))))
}

/// Java: `ReorderZoneEffect`.
#[derive(Debug)]
struct Reorder {
    who: Defined,
    random: bool,
}

impl Act for Reorder {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.who, ctx, steps) {
            let mut ids = g.cards_of_player(p, Zone::Graveyard);
            let order = if self.random {
                // `java.util.Collections.shuffle`
                for i in (1..ids.len()).rev() {
                    ids.swap(i, g.roll("ReorderZoneEffect", i + 1));
                }
                ids
            } else {
                let words = g.order_words(p, &ids, Zone::Graveyard, 0);
                g.in_order_of(io, p, ids, Some(ctx.source.obj.id), words)?
            };
            g.player_mut(p).graveyard = order;
        }
        Ok(())
    }
}
