//! Making something a Borg of one's own. Java: `AssimilateEffect`.

use std::sync::Arc;

use forge_cards::ApiType;
use forge_cards::compile::line;
use forge_cards::params::Params;

use super::{Act, Io};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::Op;
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// What it is while it stays on the battlefield.
const BORG: &str =
    "Mode$ Continuous | Affected$ Card.IsRemembered | AddType$ Artifact & Creature & Borg | RemoveCreatureTypes$ True";

/// What happens to a permanent, and then to cards that are elsewhere. Each leaves the others alone.
#[derive(Debug)]
struct Assimilate(Vec<Op>);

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
    Ok(Some(Op::Act(Arc::new(Assimilate(vec![
        part(ApiType::GainControl, "NewController$ You")?,
        part(ApiType::PutCounter, "CounterType$ P1P1 | CounterNum$ 1")?,
        part(ApiType::Animate, borg)?,
        part(ApiType::ChangeZone, enters)?,
        // what something has found there, which is no target
        if aim.targets { Op::Nothing } else { part(ApiType::ChangeZone, found)? },
    ])))))
}

impl Act for Assimilate {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        self.0.iter().try_for_each(|op| g.run(io, op, ctx, steps))
    }
}
