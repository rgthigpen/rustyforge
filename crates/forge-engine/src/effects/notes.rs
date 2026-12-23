//! Notes that players keep about cards, such as who chose which of two things.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Defined, Op};
use crate::state::{Ctx, Game, PlayerId, Step};
use crate::turn::Stop;

/// Java: `BookkeepingEffect`, the part about notes.
#[derive(Debug)]
struct Notes {
    who: Defined,
    /// Which cards, and under which name.
    note: Option<(Defined, String)>,
    /// Names under which nothing is noted any more.
    clear: Vec<String>,
    /// A number for cards with the name of the source.
    number: Option<Amount>,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    // what it also remembers is done by `control`, which comes to these as well
    let also = ["RememberObjects", "RememberAll", "ForgetObjects", "ImprintCards", "ForgetImprinted"];
    if api != ApiType::Bookkeeping || also.iter().any(|key| r.peek(key).is_some()) {
        return Ok(None);
    }
    Ok(build(l, r, aim)?.map(Op::Act))
}

/// The notes of a `Bookkeeping` effect, if it has any.
pub(super) fn build(l: Lower<'_>, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Arc<dyn Act>>> {
    let keys = ["NoteCardsFor", "ClearNotedCardsFor", "NoteNumber"];
    if keys.iter().all(|key| r.peek(key).is_none()) {
        return Ok(None);
    }
    let note = match r.get("NoteCardsFor") {
        None => None,
        Some(name) => Some((l.defined_with(r.need("NoteCards")?, aim.targets)?, name.to_owned())),
    };
    Ok(Some(Arc::new(Notes {
        who: aim.targets_first("You")?,
        note,
        number: r.get("NoteNumber").map(|n| l.amount(n)).transpose()?,
        clear: r.get("ClearNotedCardsFor").into_iter().flat_map(|n| n.split(',')).map(str::to_owned).collect(),
    })))
}

impl Act for Notes {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let players = g.defined_players(&self.who, ctx, steps);
        if let Some((cards, name)) = &self.note {
            let cards = g.defined_cards(cards, ctx, steps);
            for p in &players {
                let notes = &mut g.player_mut(*p).notes;
                notes.extend(cards.iter().map(|o| (name.clone(), o.id)));
            }
        }
        if let Some(n) = &self.number {
            // Java: `Card.getName`, so what has just been exiled face down is noted as nothing at all
            let source = g.card(ctx.source.obj.id);
            let hidden = g.is_current(ctx.source.obj) && source.face.is_down();
            let name = if hidden { source.rules.name.clone() } else { ctx.source.rules.name.clone() };
            let n = g.amount(n, ctx, steps);
            for p in &players {
                let noted = &mut g.player_mut(*p).noted_numbers;
                noted.retain(|(have, _)| *have != name);
                noted.push((name.clone(), n));
            }
        }
        for p in players {
            g.player_mut(p).notes.retain(|(name, _)| !self.clear.contains(name));
        }
        Ok(())
    }
}

impl Game {
    /// Whether this player has noted the card under this name. Java: `PlayerProperty`.
    pub(crate) fn has_noted(&self, p: PlayerId, name: &str, card: crate::state::CardId) -> bool {
        self.player(p).notes.iter().any(|(n, id)| n == name && *id == card)
    }
}
