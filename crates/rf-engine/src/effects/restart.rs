//! Beginning the game again: Karn Liberated. Java: `RestartGameEffect`.

use std::sync::Arc;

use rf_cards::ApiType;

use super::{Act, Io};
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Face, Filter, Op, Zone};
use crate::state::{CardId, Ctx, Game, Player, PlayerId, Step};
use crate::turn::Stop;

#[derive(Debug)]
struct Restart {
    /// Which exiled cards are shuffled into the libraries. The others stay where they are.
    exiled: Filter,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, _: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::RestartGame {
        return Ok(None);
    }
    match r.need("RestrictFromZone")? {
        "Exile" => {}
        zone => return Err(r.bad("RestrictFromZone", zone)),
    }
    Ok(Some(Op::Act(Arc::new(Restart { exiled: l.filter(r.need("RestrictFromValid")?)? }))))
}

impl Act for Restart {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        g.note(Kind::Game, |s| s.t("The game begins again"));
        g.forget_the_game();
        for p in g.alive() {
            let mut cards: Vec<CardId> =
                g.battlefield.iter().copied().filter(|id| g.card(*id).controller == p).collect();
            cards.extend(g.phased.iter().map(|c| c.card).filter(|id| g.card(*id).controller == p));
            // the parts of a creature that has mutated or melded are cards of their own again
            let parts: Vec<_> = cards.iter().flat_map(|id| g.card(*id).merged.clone()).collect();
            cards.extend(parts.into_iter().filter(|id| !cards.contains(id)).collect::<Vec<_>>());
            let player = g.player(p);
            cards.extend(player.library.iter().chain(&player.graveyard).chain(&player.hand).copied());
            let exile = player.exile.iter().copied();
            cards.extend(exile.filter(|id| g.matches(&self.exiled, &g.snap(*id), ctx)));
            let own_decks = player.command.iter().chain(&player.junkyard);
            cards.extend(own_decks.copied().filter(|id| g.card(*id).rules.own_deck().is_some()));
            for id in cards {
                g.begin_again(id);
            }
            g.clear_command_zone(p);
            g.shuffle(io, p);
        }
        // CR 727.2: commanders start in the command zone
        for p in g.alive() {
            let mut commanders = g.player(p).library.clone();
            commanders.retain(|id| g.card(*id).commander);
            for id in commanders {
                g.player_mut(p).library.retain(|c| *c != id);
                g.player_mut(p).command.push(id);
                g.card_mut(id).zone = Zone::Command;
            }
            if !g.player(p).commanders.is_empty() {
                g.allow_commanders(p);
            }
        }
        // nothing that happened here triggers anything
        g.waiting.clear();
        g.active = ctx.you;
        g.restarted = true;
        Ok(())
    }
}

impl Game {
    /// Everything that is about the game so far, and not about cards that will still be there.
    fn forget_the_game(&mut self) {
        // spells are in none of the zones that Java takes cards from
        for id in self.cards_in(Zone::Stack) {
            self.card_mut(id).zone = Zone::Nowhere;
        }
        let fresh = Self::new(self.library.clone(), Vec::new(), 0, false);
        let old = std::mem::replace(self, fresh);
        self.cards = old.cards;
        self.battlefield = old.battlefield;
        self.phased = old.phased;
        self.first_seat = old.first_seat;
        self.rng = old.rng;
        self.drawn = old.drawn;
        self.timestamp = old.timestamp;
        self.log = old.log;
        (self.resolving, self.resolving_item, self.frozen) = (old.resolving, old.resolving_item, true);
        for player in old.players {
            self.annals.players.push(Default::default());
            if player.lost {
                self.players.push(player);
                continue;
            }
            let standing = player.standing.begin_again();
            self.players.push(Player {
                name: player.name,
                life: player.starting_life,
                starting_life: player.starting_life,
                hand_size: player.hand_size,
                max_hand: Some(player.hand_size),
                land_plays: Some(1),
                library: player.library,
                hand: player.hand,
                graveyard: player.graveyard,
                exile: player.exile,
                command: player.command,
                attraction_deck: player.attraction_deck,
                contraption_deck: player.contraption_deck,
                planar_deck: player.planar_deck,
                sheets: player.sheets,
                junkyard: player.junkyard,
                // Java: `RestartGameEffect` does not touch the sideboard
                sideboard: player.sideboard,
                commanders: player.commanders,
                standing,
                ..Player::default()
            });
        }
    }

    /// Makes a card what it was before the game, on top of the deck that it belongs to.
    fn begin_again(&mut self, id: CardId) {
        let card = self.card(id);
        let (owner, zone, stay) = (card.owner, card.zone, card.stay);
        if let Some(list) = self.zone_list(owner, zone) {
            list.retain(|c| *c != id);
        }
        self.phased.retain(|c| c.card != id);
        let card = self.card(id);
        // tokens and what stands for an effect are no cards
        if card.token || card.effect_of.is_some() {
            let card = self.card_mut(id);
            (card.zone, card.stay) = (Zone::Nowhere, stay + 1);
            return;
        }
        // with all its faces and the front up, whatever it was last
        self.show_face(id, Face::Original);
        let card = self.card(id);
        let whole = card.specialized.as_ref().map_or(&card.whole, |(_, front)| front);
        let (whole, commander) = (Arc::clone(whole), card.commander);
        let deck = whole.own_deck().unwrap_or(Zone::Library);
        let new = self.create(whole, owner, deck, false);
        let mut card = self.cards.pop().expect("it has just been made");
        debug_assert_eq!(self.cards.len(), new.0 as usize, "it is the last one");
        (card.stay, card.commander) = (stay + 1, commander);
        self.cards[id.0 as usize] = card;
        if let Some(list) = self.zone_list(owner, deck) {
            list.insert(0, id);
        }
    }

    /// Only commanders stay there. Java: `command.setCards(CardLists.filter(..., Card::isCommander))`.
    fn clear_command_zone(&mut self, p: PlayerId) {
        for id in std::mem::take(&mut self.player_mut(p).command) {
            if self.card(id).commander {
                self.player_mut(p).command.push(id);
            } else {
                let card = self.card_mut(id);
                card.zone = Zone::Nowhere;
                card.stay += 1;
            }
        }
    }
}
