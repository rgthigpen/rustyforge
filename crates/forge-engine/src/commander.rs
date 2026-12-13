//! Commanders and the command zone (CR 903).
//!
//! Java: `Player.addCommander` and what is next to it, `GameAction.stateBasedAction_Commander`,
//! `CostAdjustment.adjust` for the tax and `Player.checkLoseCondition` for the damage.

use std::sync::Arc;

use crate::decide::Question;
use crate::effects::Io;
use crate::rules::{CardRules, Zone};
use crate::state::{CardId, Game, PlayerId, Snap};
use crate::turn::Stop;

/// The life a player with a commander starts with.
const LIFE: i32 = 40;
/// This much combat damage by one commander loses the game.
const DAMAGE: i32 = 21;

impl Game {
    /// Gives a player commanders before the game begins.
    pub fn add_commanders(&mut self, p: PlayerId, commanders: Vec<Arc<CardRules>>) {
        for rules in commanders {
            let id = self.create(rules, p, Zone::Command, false);
            self.card_mut(id).commander = true;
            let player = self.player_mut(p);
            player.commanders.push(id);
            // each goes in front of what is there
            player.command.insert(0, id);
            (player.life, player.starting_life) = (LIFE, LIFE);
        }
    }

    /// How often it was cast from the command zone.
    pub(crate) fn commander_casts(&self, id: CardId) -> i32 {
        self.card(id).commander_casts
    }

    /// CR 903.8: what casting it from where it is costs on top.
    pub(crate) fn commander_tax(&self, id: CardId) -> i32 {
        let c = self.card(id);
        if c.commander && c.zone == Zone::Command { 2 * c.commander_casts } else { 0 }
    }

    /// CR 903.10a
    pub(crate) fn commander_damage(&mut self, source: &Snap, p: PlayerId, n: i32) {
        if source.commander {
            let dealt = &mut self.player_mut(p).commander_damage;
            match dealt.iter_mut().find(|(id, _)| *id == source.obj.id) {
                Some((_, sum)) => *sum += n,
                None => dealt.push((source.obj.id, n)),
            }
        }
    }

    pub(crate) fn has_lost_to_commander(&self, p: PlayerId) -> bool {
        self.player(p).commander_damage.iter().any(|(_, n)| *n >= DAMAGE)
    }

    /// CR 903.9a: a commander that has just gone to a graveyard or to exile can go back to the
    /// command zone. True if one did.
    pub(crate) fn return_commanders(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        for p in self.player_ids().filter(|p| !self.player(*p).lost).collect::<Vec<_>>() {
            let player = self.player(p);
            let there = player.graveyard.iter().chain(&player.exile).copied();
            let there: Vec<_> = there.filter(|id| self.card(*id).commander).collect();
            let mut moved = false;
            for id in there {
                if std::mem::take(&mut self.card_mut(id).just_moved) {
                    let question = Question::May(format!("Put {} into the command zone", self.name(id)));
                    if self.ask_yes(io, p, question, Some(id))? {
                        self.move_cards(&[id], Zone::Command);
                        moved = true;
                    }
                }
            }
            if moved {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
