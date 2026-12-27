//! A person's decks as the host of an ordinary room last told them (`ToClient::Yours`): the sideboard screen is
//! answered from them, and an arrangement that is sent waits here for what the host says of it.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::proto::ToHost;
use crate::decks::Deck;

/// How long the host's answer is waited for.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Held {
    /// The texts of the deck that was brought and of the deck as it is now.
    decks: Option<(String, String)>,
    /// How many times the decks were told, and a deck refused, and why the last one was.
    told: u64,
    refused: u64,
    why: String,
}

#[derive(Default)]
pub struct Yours {
    held: Mutex<Held>,
    came: Condvar,
}

impl Yours {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn told(&self, brought: String, now: String) {
        let mut held = self.held();
        held.decks = Some((brought, now));
        held.told += 1;
        self.came.notify_all();
    }

    pub fn refused(&self, why: String) {
        let mut held = self.held();
        held.why = why;
        held.refused += 1;
        self.came.notify_all();
    }

    /// The room is left, or another is joined.
    pub fn clear(&self) {
        self.held().decks = None;
    }

    pub fn decks(&self) -> Option<(Deck, Deck)> {
        let held = self.held();
        held.decks.as_ref().map(|(b, n)| (Deck::parse(b, "Deck"), Deck::parse(n, "Deck")))
    }

    /// Sends the deck for the next game with `send`, and waits until the host has taken or refused it.
    pub fn send(&self, deck: &Deck, send: &dyn Fn(&ToHost) -> bool) -> Result<(), String> {
        let (told, refused) = {
            let held = self.held();
            (held.told, held.refused)
        };
        let unreachable = || "The host can't be reached.".to_owned();
        if !send(&ToHost::Sideboard { text: deck.text() }) {
            return Err(unreachable());
        }
        let end = Instant::now() + PATIENCE;
        let mut held = self.held();
        loop {
            if held.refused > refused {
                return Err(held.why.clone());
            }
            let taken = |now: &str| {
                let now = Deck::parse(now, "Deck");
                now.main == deck.main && now.sideboard == deck.sideboard
            };
            if held.told > told && held.decks.as_ref().is_some_and(|(_, now)| taken(now)) {
                return Ok(());
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(unreachable());
            }
            held = self.came.wait_timeout(held, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}
