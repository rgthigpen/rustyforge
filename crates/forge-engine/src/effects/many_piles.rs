//! Permanents in several piles, one of which is picked at random: Whims of the Fates.

use std::collections::BTreeMap;
use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Effect, Filter, Op, Zone};
use crate::state::{Ctx, Game, Step, Target};
use crate::turn::Stop;

/// Java: `MultiplePilesEffect`.
#[derive(Debug)]
struct ManyPiles {
    who: Defined,
    zone: Zone,
    valid: Filter,
    piles: usize,
    /// What happens to all the piles that were picked, which it remembers meanwhile.
    chosen: Arc<Effect>,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::MultiplePiles {
        return Ok(None);
    }
    // without that nothing would happen to any of them
    if !r.flag("RandomChosen")? {
        return Err("param MultiplePiles without RandomChosen".to_owned());
    }
    let piles = r.need("Piles")?;
    Ok(Some(Op::Act(Arc::new(ManyPiles {
        who: aim.who("You")?,
        zone: r.get("Zone").map_or(Ok(Zone::Battlefield), crate::lower::zone)?,
        valid: l.filter(r.need("ValidCards")?)?,
        piles: piles.parse().map_err(|_| r.bad("Piles", piles))?,
        chosen: l.nested(r.need("ChosenPile")?)?,
    }))))
}

impl Act for ManyPiles {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        // Java keeps them by player in a `HashMap`, which is in the order of their numbers
        let mut all = BTreeMap::new();
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), Some(ctx.you)) {
            let own = g.cards_in(self.zone).into_iter().filter(|id| match self.zone {
                Zone::Battlefield => g.card(*id).controller == p,
                _ => g.card(*id).owner == p,
            });
            let mut pool: Vec<_> = own.map(|id| Target::Card(g.obj(id))).collect();
            pool.retain(|t| g.target_matches(&self.valid, *t, ctx));
            let mut piles = Vec::new();
            for _ in 1..self.piles {
                let pile = g.choose_objects(io, p, ctx.source.obj.id, &pool, (0, pool.len()))?;
                pool.retain(|t| !pile.contains(t));
                piles.push(pile);
            }
            piles.push(pool);
            all.insert(p, piles);
        }
        for (p, mut piles) in all {
            let places: Vec<_> = (0..piles.len()).collect();
            let Some(i) = g.random_one("MultiplePilesEffect", &places) else { continue };
            let pile = piles.swap_remove(i);
            g.note(Kind::Other, |s| {
                let said = s.t("The pile of ").player(p).t(" is ");
                if pile.is_empty() {
                    return said.t("empty");
                }
                pile.iter().enumerate().fold(said, |said, (i, t)| said.t(if i > 0 { ", " } else { "" }).target(*t))
            });
            g.remember(ctx, pile);
        }
        g.run_nested(io, &self.chosen, ctx, steps)?;
        g.forget_all(ctx);
        Ok(())
    }
}
