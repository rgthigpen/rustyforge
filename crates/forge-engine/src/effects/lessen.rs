//! Effects that take abilities away or demand a block.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::continuous::lost_keywords;
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{AbilityChange, Defined, Duration, Op, Zone};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// Java: `DebuffEffect`.
#[derive(Debug)]
struct Debuff {
    what: Defined,
    change: Arc<AbilityChange>,
    duration: Duration,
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
        ApiType::Debuff => {
            let (lose_kws, mut lose_named) = lost_keywords(r.get("Keywords"))?;
            match r.get("AllSuffixKeywords") {
                None => {}
                Some("walk") => lose_named.push("Landwalk".to_owned()),
                Some(k) => return Err(r.bad("AllSuffixKeywords", k)),
            }
            // Java splits protection from several colours first
            if lose_named.iter().any(|n| n.starts_with("Protection") || n.starts_with("Prevent")) {
                return Err("param Debuff Keywords of protection".to_owned());
            }
            Arc::new(Debuff {
                what: aim.targets_first("Self")?,
                change: Arc::new(AbilityChange { lose_kws, lose_named, ..AbilityChange::default() }),
                duration: l.duration(r)?,
            })
        }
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
        if let Some(until) = g.until(self.duration, ctx) {
            g.alter(affected, vec![What::Abilities(Arc::clone(&self.change))], until);
        }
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
