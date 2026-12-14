//! Locking and unlocking the doors of Rooms. Java: `UnlockDoorEffect`.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Face, Filter, Op, Zone};
use crate::state::{Ctx, Game, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
struct Doors {
    of: Defined,
    /// One of these that the player chooses, and not that.
    choices: Option<Filter>,
    /// An open door can be locked as well.
    lock: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::UnlockDoor {
        return Ok(None);
    }
    let lock = match r.need("Mode")? {
        "Unlock" => false,
        "LockOrUnlock" => true,
        other => return Err(r.bad("Mode", other)),
    };
    let choices = r.get("Choices").map(|f| l.filter(f)).transpose()?;
    let of = if choices.is_some() { Defined::Source } else { aim.who("Self")? };
    Ok(Some(Op::Act(Arc::new(Doors { of, choices, lock }))))
}

impl Act for Doors {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let rooms = match &self.choices {
            None => g.defined_cards(&self.of, ctx, steps),
            Some(f) => {
                let open = g.find(Zone::Battlefield, f, ctx).into_iter().map(|id| Target::Card(g.obj(id)));
                let chosen = g.choose_objects(io, ctx.you, ctx.source.obj.id, &open.collect::<Vec<_>>(), (1, 1))?;
                chosen.into_iter().filter_map(|t| if let Target::Card(o) = t { Some(o) } else { None }).collect()
            }
        };
        for room in rooms {
            if !g.on_battlefield(room) {
                continue;
            }
            let id = room.id;
            let mut doors = vec![Face::LeftSplit, Face::RightSplit];
            // a fully open Room can only have a door locked, one with a locked door is asked about both
            doors.retain(|d| self.lock || g.is_locked(id, *d));
            let choices = doors.iter().map(|d| Choice::Text(g.as_face(id, *d).rules.name.clone())).collect();
            let picked = g.ask(io, ctx.you, Question::Door(doors.clone()), Some(id), choices, 1, 1)?;
            match picked.first().map(|i| doors[*i]) {
                Some(door) if g.is_locked(id, door) => g.unlock(id, ctx.you, door),
                Some(door) => g.lock(id, door),
                None => {}
            }
        }
        Ok(())
    }
}
