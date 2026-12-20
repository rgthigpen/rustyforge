//! Sectors of the battlefield, which a card with space sculptor divides it into.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType};

use super::{Act, Aim, Io};
use crate::decide::{Choice, Question, Wanted};
use crate::log::Kind;
use crate::lower::{Lower, Lowered, Reader};
use crate::rules::Op;
use crate::state::{CardId, Ctx, Game, PlayerId, Step};
use crate::turn::Stop;

const SECTORS: [&str; 3] = ["Alpha", "Beta", "Gamma"];

/// Java: `ChooseSectorEffect`.
#[derive(Debug)]
struct ChooseSector;

pub(super) fn lower(_: Lower<'_>, api: ApiType, _: &Reader<'_>, _: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    Ok((api == ApiType::ChooseSector).then(|| Op::Act(Arc::new(ChooseSector))))
}

impl Act for ChooseSector {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let id = ctx.source.obj.id;
        let sector = g.choose_sector(io, g.card(id).controller, id)?;
        g.card_mut(id).marks.chosen_sector = sector;
        Ok(())
    }
}

impl Game {
    fn choose_sector(&self, io: Io<'_, '_>, p: PlayerId, about: CardId) -> Result<u8, Stop> {
        let choices = SECTORS.iter().map(|s| Choice::Text((*s).to_owned())).collect();
        let picked = self.ask(io, p, Question::Choose(Wanted::Sector), Some(about), choices, 1, 1)?;
        Ok(picked.first().map_or(1, |i| *i as u8 + 1))
    }

    /// Creatures without a sector are put into one, those of players without a space sculptor first. Java:
    /// `GameAction.stateBasedAction704_5u`.
    pub(crate) fn assign_sectors(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        let sculpts = |id: &&CardId| self.card(**id).rules.sculptor;
        let sculptors: Vec<_> = self.battlefield.iter().filter(sculpts).map(|id| self.card(*id).controller).collect();
        if sculptors.is_empty() {
            return Ok(false);
        }
        let mut changed = false;
        let mut players = self.alive();
        players.sort_by_key(|p| sculptors.contains(p));
        for p in players {
            for id in self.battlefield.clone() {
                let c = self.card(id);
                if c.controller == p && c.rules.is(CoreType::Creature) && c.marks.sector == 0 {
                    let sector = self.choose_sector(io, p, id)?;
                    self.card_mut(id).marks.sector = sector;
                    self.note(Kind::Other, |s| {
                        s.card(id).verb("is").text(format!(" in sector {}", SECTORS[usize::from(sector) - 1]))
                    });
                    changed = true;
                }
            }
        }
        Ok(changed)
    }
}
