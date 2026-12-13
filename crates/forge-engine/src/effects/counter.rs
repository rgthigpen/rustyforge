//! Countering spells that then go somewhere else than the graveyard.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::events::Arrival;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Op, Zone};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// Java: `CounterEffect` with `Destination`.
#[derive(Debug)]
struct CounterTo {
    zone: Zone,
    bottom: bool,
}

pub(super) fn lower(_: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::Counter {
        return Ok(None);
    }
    if !aim.targets || r.get("TargetType").is_some_and(|t| t != "Spell") {
        return Err("value Counter TargetType".to_owned());
    }
    aim.mark();
    let (zone, bottom) = match r.need("Destination")? {
        "Exile" => (Zone::Exile, false),
        "Hand" => (Zone::Hand, false),
        "Graveyard" => (Zone::Graveyard, false),
        "TopOfLibrary" => (Zone::Library, false),
        "BottomOfLibrary" => (Zone::Library, true),
        z => return Err(r.bad("Destination", z)),
    };
    Ok(Some(Op::Act(Arc::new(CounterTo { zone, bottom }))))
}

impl Act for CounterTo {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let how = Arrival { bottom: self.bottom, ..Arrival::default() };
        for o in g.defined_cards(&Defined::Targets, ctx, steps) {
            g.counter_spell(io, o, self.zone, &how)?;
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}
