//! Locking and unlocking the doors of Rooms. Java: `UnlockDoorEffect`.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::lower::{Aim, Lowered, Reader};
use crate::rules::{Defined, Face, Op};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

#[derive(Debug)]
struct Doors {
    of: Defined,
    /// An open door can be locked as well.
    lock: bool,
}

pub(super) fn lower(api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::UnlockDoor {
        return Ok(None);
    }
    let lock = match r.need("Mode")? {
        "Unlock" => false,
        "LockOrUnlock" => true,
        other => return Err(r.bad("Mode", other)),
    };
    Ok(Some(Op::Act(Arc::new(Doors { of: aim.who("Self")?, lock }))))
}

impl Act for Doors {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for room in g.defined_cards(&self.of, ctx, steps) {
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
