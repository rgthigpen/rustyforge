//! Making something a Borg of one's own. Java: `AssimilateEffect`.

use std::sync::Arc;

use forge_cards::ApiType;
use forge_cards::compile::line;
use forge_cards::params::Params;

use super::{Act, Io};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Op, Zone};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// What it is while it stays on the battlefield.
const BORG: &str =
    "Mode$ Continuous | Affected$ Card.IsRemembered | AddType$ Artifact & Creature & Borg | RemoveCreatureTypes$ True";

#[derive(Debug)]
struct Assimilate {
    what: Defined,
    /// What happens to permanents.
    here: Vec<Op>,
    /// What happens to cards in a graveyard or exile.
    there: Vec<Op>,
    /// What happens to what something has found in a library.
    found: Vec<Op>,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::Assimilate {
        return Ok(None);
    }
    let of = if aim.targets {
        aim.mark();
        String::new()
    } else {
        format!(" | Defined$ {}", r.get("Defined").unwrap_or("Self"))
    };
    let mut face = l.script().clone();
    face.svars.insert("AssimilateAnimate", line(BORG));
    let own = l.with_face(&face);
    let part = |api: ApiType, text: &str| {
        let text = format!("{text}{of}");
        let (params, _) = Params::parse(&text);
        let r = Reader::new(api.name(), &params);
        let op = own.op(api, &r, aim.targets)?;
        r.finish()?;
        Ok::<_, String>(op)
    };
    let enters = "Origin$ Graveyard,Exile | Destination$ Battlefield | GainControl$ True \
                  | WithCountersType$ P1P1 | WithCountersAmount$ 1 | StaticEffect$ AssimilateAnimate";
    let borg = "Types$ Artifact,Creature,Borg | RemoveCreatureTypes$ True | Duration$ Permanent";
    let found = "Origin$ Library | Destination$ Battlefield | GainControl$ True | WithCountersType$ P1P1 \
                 | WithCountersAmount$ 1 | StaticEffect$ AssimilateAnimate";
    let what = if aim.targets { Defined::Targets } else { l.defined(r.get("Defined").unwrap_or("Self"))? };
    Ok(Some(Op::Act(Arc::new(Assimilate {
        what,
        here: vec![
            part(ApiType::GainControl, "NewController$ You")?,
            part(ApiType::PutCounter, "CounterType$ P1P1 | CounterNum$ 1")?,
            part(ApiType::Animate, borg)?,
        ],
        there: vec![part(ApiType::ChangeZone, enters)?],
        // that is no target
        found: if aim.targets { Vec::new() } else { vec![part(ApiType::ChangeZone, found)?] },
    }))))
}

impl Act for Assimilate {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        // no script has both kinds at once
        let cards = g.defined_cards(&self.what, ctx, steps);
        let parts = match cards.first().map(|o| g.card(o.id).zone) {
            Some(Zone::Battlefield) => &self.here,
            Some(Zone::Library) => &self.found,
            _ => &self.there,
        };
        parts.iter().try_for_each(|op| g.run(io, op, ctx, steps))
    }
}
