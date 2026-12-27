//! A table of a server, where nobody who plays runs the room: who opened it has the owner's token and is its host,
//! does by message what a host's window does, and nobody can take anybody out of a match but who has been away for a
//! while. In a room of an app none of this is on (`Room::table` is `None`).

use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::keeping::unhex_16;
use super::{Phase, Room, Slot, same_token};
use crate::formats::Kind;
use crate::online::deal::hex;
use crate::online::event::PICK_TIMES;
use crate::online::event_msg::Stage;
use crate::online::net::Key;
use crate::online::proto::{MOST_DECK, Manage, ToClient, why};
use crate::setup;

pub(super) struct Table {
    /// Secret between the server and who opened the table.
    owner: [u8; 16],
    /// Whether the owner was here: the table passes on only from somebody who had it.
    held: bool,
    /// How long somebody has to be away before they can be taken out.
    away_after: Duration,
    /// The seats that could be, when everybody was last told.
    removable: Vec<usize>,
}

/// What of a table is kept on disk (`room/keeping.rs`), in a file that only its owner may read.
#[derive(Serialize, Deserialize)]
pub(super) struct SavedTable {
    owner: String,
    held: bool,
    away_secs: u64,
}

impl Table {
    pub(super) fn saved(&self) -> SavedTable {
        SavedTable { owner: hex(&self.owner), held: self.held, away_secs: self.away_after.as_secs() }
    }

    pub(super) fn restored(t: SavedTable) -> Option<Table> {
        let owner = unhex_16(&t.owner)?;
        Some(Table { owner, held: t.held, away_after: Duration::from_secs(t.away_secs), removable: Vec::new() })
    }
}

/// What a server looks at to say what goes on at a table, and to close it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableState {
    /// People with a seat, away or not.
    pub people: usize,
    /// Those of them whose connection is there.
    pub here: usize,
    pub phase: Phase,
    /// Where the draft or sealed event is, if it has begun.
    pub event: Option<Stage>,
}

impl Room {
    /// Makes this a server's table: who says `owner` is its host, and the room goes on by itself between games.
    pub fn serve_as_table(&mut self, owner: [u8; 16], away_after: Duration) {
        self.table = Some(Table { owner, held: false, away_after, removable: Vec::new() });
        self.auto_next = true;
        self.touch();
    }

    /// The owner's token of a server's table, for who saves it. Never to be shown or logged.
    pub fn owner_token(&self) -> Option<[u8; 16]> {
        self.table.as_ref().map(|t| t.owner)
    }

    pub fn table_state(&self) -> TableState {
        TableState {
            people: self.people.len(),
            here: self.people.values().filter(|p| !p.away && !p.leaving).count(),
            phase: self.phase(),
            event: self.event_stage(),
        }
    }

    /// Whether the person in this seat of the room is the owner of a server's table.
    pub(super) fn owns(&self, seat: Option<usize>) -> bool {
        self.table.is_some()
            && seat.is_some()
            && self.host.and_then(|k| self.people.get(&k)).and_then(|p| p.seat) == seat
    }

    /// Somebody said the owner's token (or what they think it is).
    pub(super) fn claim(&mut self, key: Key, token: &str) {
        if !self.people.contains_key(&key) {
            return;
        }
        let Some(table) = &mut self.table else { return };
        if same_token(hex(&table.owner).as_bytes(), token.as_bytes()) {
            table.held = true;
            self.host = Some(key);
            self.broadcast();
        }
    }

    pub(super) fn away_for(&self, key: Key) -> Option<u64> {
        self.table.as_ref()?;
        self.people.get(&key)?.away_since.map(|t| t.elapsed().as_secs())
    }

    /// Whether the person in this seat of the room has been away long enough to be taken out at all.
    fn long_away(&self, seat: usize) -> bool {
        let (Some(table), Some(Slot::Person(k))) = (&self.table, self.seats.get(seat)) else { return false };
        self.people.get(k).is_some_and(|p| !p.leaving && p.away_since.is_some_and(|t| t.elapsed() >= table.away_after))
    }

    /// Whether who sits in `you` may take out who sits in `seat`: away long enough, and not in a match that the other
    /// is not in.
    pub(super) fn may_remove_away(&self, you: usize, seat: usize) -> bool {
        let playing = self.of(seat).filter(|i| !self.set || self.matches[*i].phase != Phase::Over);
        you != seat && self.long_away(seat) && playing.is_none_or(|i| self.matches[i].has(you))
    }

    /// Passes the table on when its owner is gone for good, and tells everybody when somebody can be taken out.
    pub(super) fn look_after_table(&mut self) {
        let Some(table) = &self.table else { return };
        let owner_here = self.host.and_then(|k| self.people.get(&k)).is_some_and(|p| !p.leaving);
        let next = (table.held && !owner_here)
            .then(|| self.people.iter().filter(|(_, p)| !p.leaving).min_by_key(|(_, p)| p.arrived).map(|(k, _)| *k))
            .flatten();
        let now: Vec<usize> = (0..self.seats.len()).filter(|i| self.long_away(*i)).collect();
        let changed = self.table.as_ref().is_some_and(|t| t.removable != now);
        if let Some(t) = &mut self.table {
            t.removable = now;
        }
        if let Some(next) = next {
            self.host = Some(next);
            self.event_again(next);
        }
        if changed || next.is_some() {
            self.broadcast();
            self.event_tell();
        }
    }

    fn answer(&self, key: Key, seq: u32, done: Result<(), String>) {
        if let Some(p) = self.people.get(&key) {
            p.line.tell(&ToClient::Managed { seq, error: done.err() });
        }
    }

    /// What the owner asks of their table.
    pub(super) fn manage(&mut self, key: Key, seq: u32, what: Manage) {
        // in a room of an app the host has a window for this
        if self.table.is_none() {
            return self.strike(key);
        }
        if !self.may_switch(key) {
            return;
        }
        if self.host != Some(key) {
            self.answer(key, seq, Err("Only who opened the table can do that.".into()));
            return self.strike(key);
        }
        let done = self.managed(key, what);
        self.answer(key, seq, done);
    }

    fn managed(&mut self, key: Key, what: Manage) -> Result<(), String> {
        match what {
            Manage::Kind { kind } => self.set_kind(Kind::from_key(&kind).ok_or("No such game.")?),
            Manage::Format { format } => self.set_format(&format),
            Manage::Planechase { on } => self.set_planechase(on),
            Manage::Communal { on } => self.set_communal(on),
            Manage::Games { games } => self.set_games(games),
            Manage::Open { seat } => self.open_seat(seat),
            Manage::Nobody { seat } => self.seat_nobody(seat),
            Manage::Computer { seat, ai, deck } => {
                if !setup::AIS.contains(&ai.as_str()) {
                    return Err("No such computer player.".into());
                }
                if deck.as_ref().is_some_and(|d| d.len() > MOST_DECK) {
                    return Err("That is too much text for a deck.".into());
                }
                self.seat_computer(seat, &ai, deck.as_deref())
            }
            Manage::Remove { seat } => {
                self.in_lobby().map_err(|_| {
                    "Nobody can be removed during a match, but for who has been away too long.".to_owned()
                })?;
                self.remove_person(seat)
            }
            Manage::Start => self.start(),
            Manage::PickTime { seconds } => {
                if !PICK_TIMES.contains(&seconds) {
                    return Err("No such time.".into());
                }
                self.set_pick_time(seconds)
            }
            Manage::RemoveFromEvent { seat } => {
                let mine = self.people.get(&key).and_then(|p| p.seat).ok_or("You have no seat.")?;
                let room_seat = self.event_room_seat(seat).ok_or("Nobody sits there.")?;
                if !self.may_remove_away(mine, room_seat) {
                    return Err("Only who has been away for a while can be removed.".into());
                }
                self.remove_person(room_seat)
            }
        }
    }

    /// Anybody at the same match takes out somebody who has been away too long.
    pub(super) fn remove_away(&mut self, key: Key, seat: usize) {
        if self.table.is_none() {
            return self.strike(key);
        }
        if !self.may_switch(key) {
            return;
        }
        let Some(mine) = self.people.get(&key).and_then(|p| p.seat) else { return };
        // the seats as this person was told them
        let room_seat = match self.of(mine) {
            Some(i) => self.matches[i].seats.get(seat).copied(),
            None => Some(seat),
        };
        let done = match room_seat.and_then(|s| Some((s, self.seats.get(s)?.clone()))) {
            Some((s, Slot::Person(k))) if self.may_remove_away(mine, s) => {
                self.drop_person(k, why::REMOVED);
                Ok(())
            }
            _ => Err("Only who has been away for a while can be removed.".into()),
        };
        self.answer(key, 0, done);
    }
}
