//! Effects that take abilities away or demand a block.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::lower::{Aim, Lower, Lowered, Reader, evergreen};
use crate::rules::{Defined, KwSet, Op, Zone};
use crate::state::{Ctx, Game, Lasting, Step};
use crate::turn::Stop;

/// Java: `DebuffEffect`.
#[derive(Debug)]
struct Debuff {
    what: Defined,
    lost: KwSet,
    until_end_of_turn: bool,
}

/// Java: `MustBlockEffect`.
#[derive(Debug)]
struct MustBlock {
    blockers: Defined,
    attacker: Defined,
    this_combat: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    Ok(Some(Op::Act(match api {
        ApiType::Debuff => Arc::new(Debuff {
            lost: r.need("Keywords")?.split(" & ").try_fold(KwSet::EMPTY, |set, name| {
                evergreen(name).map(|k| set.with(k)).ok_or_else(|| format!("keyword {name} to lose"))
            })?,
            what: aim.targets_first("Self")?,
            until_end_of_turn: match r.get("Duration") {
                None => true,
                Some("Permanent") => false,
                Some(d) => return Err(r.bad("Duration", d)),
            },
        }),
        ApiType::MustBlock => Arc::new(MustBlock {
            attacker: r.get("DefinedAttacker").map_or(Ok(Defined::Source), |d| l.defined_with(d, true))?,
            blockers: aim.targets_first("Self")?,
            this_combat: match r.get("Duration") {
                None => false,
                Some("UntilEndOfCombat") => true,
                Some(d) => return Err(r.bad("Duration", d)),
            },
        }),
        _ => return Ok(None),
    })))
}

impl Act for Debuff {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut affected = g.defined_cards(&self.what, ctx, steps);
        affected.retain(|o| g.on_battlefield(*o));
        let time = g.tick();
        g.lasting.push(Lasting {
            affected,
            power: 0,
            toughness: 0,
            kws: KwSet::EMPTY,
            lost: self.lost,
            time,
            until_end_of_turn: self.until_end_of_turn,
        });
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Act for MustBlock {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(attacker) = g.defined_cards(&self.attacker, ctx, steps).first().copied() else { return Ok(()) };
        for o in g.defined_cards(&self.blockers, ctx, steps) {
            if g.card(o.id).zone == Zone::Battlefield {
                g.card_mut(o.id).marks.must_block.push((attacker, self.this_combat));
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}
