//! What becomes of the cards of a player who has lost while the others go on (CR 800.4a).
//!
//! Java: `Game.onPlayerLost` and `GameAction.ceaseToExist`.

use std::sync::Arc;

use crate::events::{Arrival, Happened};
use crate::layers::What;
use crate::rules::{Face, Zone};
use crate::state::{Card, CardId, Cause, Game, PlayerId, Snap};

impl Card {
    /// Whether its zone knows about it. A token that has left the battlefield is nowhere to be found,
    /// although it is not gone yet. Java: `Zone.add`.
    pub(crate) fn is_listed(&self) -> bool {
        !self.token
            || matches!(self.zone, Zone::Battlefield | Zone::PhasedOut | Zone::Stack)
            || self.face == Face::PreparedSpell
    }
}

impl Game {
    /// Everything these players own leaves with them, and nothing stays under their control.
    pub(crate) fn remove_losers(&mut self, losers: &[PlayerId]) {
        for &p in losers {
            for lasting in &mut self.lasting {
                lasting.what.retain(|w| !matches!(w, What::Control(q) if *q == p));
            }
            let field: Vec<_> = self.battlefield.iter().map(|id| self.snap(*id)).collect();
            for id in self.all_in_order() {
                if self.card(id).owner == p {
                    self.cease(id, p, &field);
                } else {
                    self.take_back(id, p);
                }
            }
            self.replace_lost_monarch();
            self.stack.retain(|s| s.ctx.you != p);
            self.pending.retain(|t| t.ctx.you != p);
            self.at_end_of_combat.retain(|t| t.ctx.you != p);
            self.leave_watches.retain(|w| w.ctx.you != p);
            self.waiting.retain(|w| w.by() != p);
        }
        self.refresh();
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
        }
        all.extend(self.stack.iter().filter_map(|s| s.spell));
        all
    }

    /// Takes a card out of the game. Only what leaves the battlefield is noticed.
    fn cease(&mut self, id: CardId, p: PlayerId, field: &[Arc<Snap>]) {
        let old = self.snap(id);
        self.stack.retain(|s| s.spell != Some(id));
        self.battlefield.retain(|c| *c != id);
        self.phased.retain(|c| c.card != id);
        if old.zone != Zone::PhasedOut
            && let Some(list) = self.zone_list(old.owner, old.zone)
        {
            list.retain(|c| *c != id);
        }
        let card = self.card_mut(id);
        card.zone = Zone::Nowhere;
        card.stay += 1;
        card.last = Some(Arc::clone(&old));
        card.attached_to = None;
        for other in &mut self.cards {
            if other.attached_to == Some(id) {
                other.attached_to = None;
            }
        }
        if old.zone != Zone::Battlefield {
            return;
        }
        self.host_left(old.obj);
        // what the loser controlled triggers no more
        if old.controller != p {
            self.departed.push(Arc::clone(&old));
        }
        let cause = Cause {
            card: Some(Arc::clone(&old)),
            moved: Some(self.obj(id)),
            player: Some(old.controller),
            ..Cause::default()
        };
        let happened = Happened::Moved { from: Zone::Battlefield, to: Zone::Nowhere, card: &old };
        self.happen_after(&happened, &cause, field);
        self.watch_leaving(old.obj, self.obj(id), Zone::Nowhere);
    }

    /// Ends the control of a player over something. It is exiled if that was not only for a while.
    fn take_back(&mut self, id: CardId, p: PlayerId) {
        let card = self.card_mut(id);
        card.changes.retain(|a| !matches!(a.what, What::Control(q) if q == p));
        card.apply_control();
        if card.controller == p {
            self.stack.retain(|s| s.spell != Some(id));
            self.move_cards_with(&[id], Zone::Exile, Arrival::default());
        }
    }
}
