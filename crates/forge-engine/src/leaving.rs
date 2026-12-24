//! What becomes of the cards of a player who has lost while the others go on (CR 800.4a).
//!
//! Java: `Game.onPlayerLost` and `GameAction.ceaseToExist`.

use std::sync::Arc;

use crate::effects::Io;
use crate::events::Happened;
use crate::lasting::Until;
use crate::layers::What;
use crate::rules::Zone;
use crate::state::{CardId, Cause, Game, PlayerId, Snap, Target};
use crate::turn::Stop;

impl Game {
    /// Everything the players who have just lost own leaves with them, and nothing stays under their
    /// control.
    pub(crate) fn remove_losers(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let losers: Vec<_> = self.player_ids().filter(|p| self.player(*p).lost && !self.player(*p).gone).collect();
        for p in losers {
            let inside = self.player_ids().filter(|p| !self.player(*p).gone).count();
            self.player_mut(p).gone = true;
            // CR 901.15b: the next one in turn order who stays is the planar controller of a communal deck, and owns it
            if self.communal_planar && self.card_owner_of_communal() == Some(p) {
                let to = if self.active == p { self.next_player(p) } else { self.active };
                self.communal_owner_is(to);
            }
            let planes = self.active_planes().to_vec();
            let controlled = planes.iter().any(|id| self.card(*id).controller == p);
            let owned: Vec<_> = planes.iter().copied().filter(|id| self.card(*id).owner == p).collect();
            let leaving: Vec<_> = owned.iter().map(|id| self.snap(*id)).collect();
            // nothing leaves with the last one. Java: `Game.onPlayerLost` asks whether there are more than two
            if inside <= 2 {
                // the planes are looked after even then, as Java's `onPlayerLost` does before it goes on
                if !self.alive().is_empty() {
                    self.planes_after_loss(io, p, controlled, &leaving)?;
                    // what the plane that is turned up now does at once does not wait for a game that is over:
                    // Agyrem's effect for chaos ends (seed 97200, game 130)
                    let over = self.winner.take();
                    let done = self.run_static_waiting(io);
                    self.winner = over;
                    done?;
                }
                if !self.alive().is_empty() {
                    self.replace_lost_monarch();
                    self.replace_lost_initiative();
                }
                self.stack.retain(|s| s.ctx.you != p);
                continue;
            }
            for lasting in &mut self.lasting {
                lasting.what.retain(|w| !matches!(w, What::Control(q) if *q == p));
            }
            let field = Arc::new(self.battlefield.iter().map(|id| self.snap(*id)).collect::<Vec<_>>());
            for id in self.all_in_order() {
                if self.card(id).owner == p {
                    self.cease(id, p, &field);
                } else {
                    self.take_back(io, id, p)?;
                }
            }
            // what those had exiled until they leave is back at once. Java: `Card.runLeavesPlayCommands`
            self.return_cards(io)?;
            self.leaving = Some(p);
            let walked = self.planes_after_loss(io, p, controlled, &leaving);
            // Java looks at what only depends on how things are as it moves the plane, with them still in the game
            if walked.is_ok() && !leaving.is_empty() {
                self.refresh();
                self.state_triggers();
            }
            self.leaving = None;
            walked?;
            // an effect that had come to them from somebody who lost before is not passed on again. Java:
            // `Game.onPlayerLost` only does that for their own, and nobody looks at their zones any more
            for id in self.player(p).command.clone() {
                if self.card(id).owner != p {
                    self.end_effect(id);
                }
            }
            // what is phased out and enchants them does not any more either
            for card in &mut self.cards {
                card.marks.enchants = card.marks.enchants.filter(|q| *q != p || card.zone != Zone::PhasedOut);
            }
            self.replace_lost_monarch();
            self.replace_lost_initiative();
            self.stack.retain(|s| s.ctx.you != p);
            self.pending.retain(|t| t.ctx.you != p);
            self.at_end_of_combat.retain(|t| t.ctx.you != p);
            self.leave_watches.retain(|w| w.ctx.you != p);
            self.delayed.retain(|d| d.from.you != p);
        }
        // nothing is worked out again once the game is over
        if self.winner.is_none() {
            self.refresh();
            // what an Aura of theirs made a creature is none any more, and stops attacking. Java:
            // `Combat.removeAbsentCombatants` (Wind Zendikon, rec-p6200, game 8)
            self.leave_combat();
        }
        Ok(())
    }

    /// CR 800.4m: what lasts until some time in the next turn of a player who has left lasts until that turn
    /// would have begun.
    ///
    /// Java: `PhaseHandler.handleMultiplayerEffects`.
    pub(crate) fn pass_losers(&mut self, previous: PlayerId) {
        let n = self.players.len();
        let mut at = usize::from(previous.0);
        while at != usize::from(self.active.0) {
            at = (at + 1) % n;
            let p = PlayerId(at as u8);
            if self.player(p).lost {
                self.do_phasing(p);
                self.end(|u| match u {
                    Until::UntapOver(q) | Until::Upkeep(q) | Until::EndStepOf(q) | Until::Turn(q) => *q == p,
                    Until::EndOfTurnOf { player, armed } => *player == p && *armed,
                    _ => false,
                });
            }
        }
    }

    /// The order in which Java goes through them. Java: `Game.getCardsInGame`.
    fn all_in_order(&self) -> Vec<CardId> {
        let mut all = Vec::new();
        for p in self.player_ids() {
            let player = self.player(p);
            let field = self.battlefield.iter().chain(self.phased.iter().map(|p| &p.card));
            all.extend(player.graveyard.iter().chain(&player.hand).chain(&player.library));
            all.extend(field.filter(|id| self.card(**id).controller == p));
            all.extend(player.exile.iter().chain(&player.command));
            all.extend(player.attraction_deck.iter().chain(&player.contraption_deck).chain(&player.planar_deck));
            all.extend(player.junkyard.iter().chain(&player.sheets));
        }
        all.extend(self.stack.iter().filter_map(|s| s.spell));
        all
    }

    /// Takes a card out of the game. Only what leaves the battlefield is noticed.
    /// Takes a card out of the game without anything noticing. Java: `GameAction.ceaseToExist` without triggers.
    pub(crate) fn vanish(&mut self, id: CardId) {
        if self.card(id).zone == Zone::Nowhere {
            return;
        }
        let old = self.take_out(id);
        if old.zone == Zone::Battlefield {
            self.host_left(old.obj);
        }
    }

    fn take_out(&mut self, id: CardId) -> Arc<Snap> {
        let old = self.snap(id);
        self.stack.retain(|s| s.spell != Some(id));
        self.battlefield.retain(|c| *c != id);
        self.phased.retain(|c| c.card != id);
        if old.zone != Zone::PhasedOut
            && let Some(list) = self.zone_list(old.owner, old.zone)
        {
            list.retain(|c| *c != id);
        }
        let hosted: Vec<_> =
            self.battlefield.iter().copied().filter(|o| self.card(*o).attached_to == Some(id)).collect();
        // Java: `Card.removeAttachedTo`, with which nothing triggers and a bestowed card stays an Aura
        for other in hosted {
            self.card_mut(other).attached_to = None;
        }
        // also from what nobody sees at the moment
        for other in self.phased.iter().map(|p| p.card).collect::<Vec<_>>() {
            let card = self.card_mut(other);
            card.attached_to = card.attached_to.filter(|host| *host != id);
        }
        let card = self.card_mut(id);
        card.zone = Zone::Nowhere;
        card.stay += 1;
        card.last = Some(Arc::clone(&old));
        card.attached_to = None;
        old
    }

    fn cease(&mut self, id: CardId, p: PlayerId, field: &Arc<Vec<Arc<Snap>>>) {
        let old = self.snap(id);
        let emblem = old.rules.name.starts_with("Emblem");
        if old.zone == Zone::Command && self.card(id).effect_of.is_some() && !emblem {
            // an effect goes on without the player
            let next = self.next_player(p);
            self.player_mut(p).command.retain(|c| *c != id);
            self.player_mut(next).command.push(id);
            return;
        }
        let old = self.take_out(id);
        // nothing remembers it any more, wherever it was: what a phased-out card of theirs had been remembered for, such as
        // by The Doctor's Childhood Barn, is forgotten without anything that ends the effect. Java: `Game.onPlayerLost`
        // takes it out of `Card.removeRemembered` of every card in the game (rec-p6200, game 22)
        if old.zone != Zone::Battlefield {
            for card in &mut self.cards {
                let other = |t: &Target| !matches!(t, Target::Card(o) if o.id == id);
                card.remembered.retain(other);
                card.imprinted.retain(other);
            }
            return;
        }
        self.host_left(old.obj);
        // what the loser controlled triggers no more
        if old.controller != p {
            self.departed.push(Arc::clone(&old));
        }
        let new = self.obj(id);
        let cause =
            Cause { card: Some(Arc::clone(&old)), moved: Some(new), player: Some(old.controller), ..Cause::default() };
        let obj = old.obj;
        // what it got as it entered ends with it, if nothing else got the same. Java:
        // `GameAction.cleanStaticEffect`
        for effect in self.cards_in(Zone::Command) {
            let card = self.card(effect);
            let only = card.remembered.iter().all(|t| matches!(t, Target::Card(o) if o.id == id));
            if only && !card.remembered.is_empty() && card.rules.name == "Static Effect" {
                self.end_effect(effect);
            }
        }
        // nothing remembers it any more when that is noticed
        for card in &mut self.cards {
            let other = |t: &Target| !matches!(t, Target::Card(o) if o.id == id);
            card.remembered.retain(other);
            card.imprinted.retain(other);
        }
        let after = Arc::clone(&old);
        let happened = Happened::Moved { from: Zone::Battlefield, to: Zone::Nowhere, card: old, after };
        self.happen_later(happened, cause, Arc::clone(field));
        self.watch_leaving(obj, new, Zone::Nowhere);
    }

    /// Ends the control of a player over something. It is exiled if that was not only for a while.
    fn take_back(&mut self, io: Io<'_, '_>, id: CardId, p: PlayerId) -> Result<(), Stop> {
        let card = self.card_mut(id);
        card.changes.retain(|a| !matches!(a.what, What::Control(q) if q == p));
        card.apply_control();
        // a plane is the planar controller's, not a thing that they hold on to
        if card.controller == p && !card.rules.is_planar() {
            self.stack.retain(|s| s.spell != Some(id));
            self.move_cards(io, &[id], Zone::Exile)?;
        }
        Ok(())
    }
}
