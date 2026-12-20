//! The game's log as one player reads it.
//!
//! The engine writes entries made of parts (`forge_engine::log`), and what only some players may know is in `own`. Here
//! each player's entries are made once, when the table looks at the game, and kept in a [`Book`]: the page asks for
//! what it lacks (`ToHost::Log` over the internet, a command in the window), so a board or question never carries them,
//! only how many there are. An entry has nothing in it that is not this player's to know, and no number of the engine
//! or of this player's cards: a card is its name and its picture.

use std::collections::HashMap;
use std::sync::Mutex;

use forge_engine::log::{Entry, Part, second_person};
use forge_engine::{Game, PlayerId};
use serde_json::{Value, json};

use super::{Eyes, Printings};

/// The most entries in one answer to the page, and the most bytes of them.
pub const CHUNK: usize = 120;
pub const CHUNK_BYTES: usize = 48 * 1024;
/// The most entries that a game keeps for a player. A game that goes on longer stops telling.
const MOST: usize = 40_000;

/// The entries that one player was told so far, as the page reads them.
#[derive(Debug, Default)]
pub struct Book {
    entries: Mutex<Vec<Value>>,
}

impl Book {
    pub fn len(&self) -> usize {
        self.entries.lock().map_or(0, |e| e.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(super) fn add_all(&self, more: Vec<Value>) {
        if let Ok(mut e) = self.entries.lock() {
            let room = MOST.saturating_sub(e.len());
            e.extend(more.into_iter().take(room));
        }
    }

    /// The entries from this one on, as many as one message holds: `from` (where they begin) and `total` (how many
    /// there are) come with them. Asking for more than there is gives no entries. Cheap: it only copies a few.
    pub fn chunk(&self, from: usize) -> Value {
        let Ok(all) = self.entries.lock() else { return json!({ "from": from, "total": 0, "entries": [] }) };
        let from = from.min(all.len());
        let mut bytes = 0;
        let mut taken = Vec::new();
        for e in all[from..].iter().take(CHUNK) {
            bytes += e.to_string().len();
            if bytes > CHUNK_BYTES && !taken.is_empty() {
                break;
            }
            taken.push(e.clone());
        }
        json!({ "from": from, "total": all.len(), "entries": taken })
    }
}

/// How one player's entries are made: which entries were read, and the numbers of stack objects, which are made for
/// this player in the order that they first show up.
#[derive(Clone, Debug, Default)]
pub struct Reader {
    cursor: usize,
    items: HashMap<u64, u32>,
}

impl Reader {
    /// Makes the entries of `game` that this reader has not read yet, for `me`.
    pub fn read(&mut self, eyes: &Eyes) -> Vec<Value> {
        let log = eyes.game.log.as_deref().unwrap_or_default();
        // a log that is shorter than what was read is another game's
        if log.len() < self.cursor {
            *self = Self::default();
        }
        let out = log[self.cursor..].iter().map(|e| self.entry(eyes, e)).collect();
        self.cursor = log.len();
        out
    }

    /// Reads no further back than `len`: what comes after it is new. For a game that was played again up to there.
    pub fn read_from(&mut self, len: usize) {
        self.cursor = len;
    }

    /// Whether the game has entries that were not read.
    pub fn pending(&self, game: &Game) -> bool {
        game.log.as_ref().is_some_and(|l| l.len() != self.cursor)
    }

    fn item(&mut self, key: u64) -> u32 {
        if key == 0 {
            return 0;
        }
        let next = u32::try_from(self.items.len() + 1).unwrap_or(u32::MAX);
        *self.items.entry(key).or_insert(next)
    }

    fn entry(&mut self, eyes: &Eyes, e: &Entry) -> Value {
        let mut out = serde_json::Map::new();
        out.insert("k".into(), json!(e.kind.key()));
        out.insert("p".into(), Value::Array(parts(eyes, e.parts_for(eyes.me))));
        if let Some(d) = &e.detail {
            out.insert("d".into(), json!(d));
        }
        let (item, during) = (self.item(e.item), self.item(e.during));
        if item != 0 {
            out.insert("i".into(), json!(item));
        }
        if during != 0 {
            out.insert("u".into(), json!(during));
        }
        out.insert("t".into(), json!(e.turn));
        out.insert("f".into(), json!(format!("{:?}", e.phase)));
        Value::Object(out)
    }
}

/// The parts of an entry for `eyes.me`: "You" and "your" for them, a verb that fits, and a card with its picture.
fn parts(eyes: &Eyes, list: &[Part]) -> Vec<Value> {
    let me = eyes.me;
    let mut out: Vec<Value> = Vec::new();
    // whether the last word that was said, apart from spaces, is this player as the subject
    let mut subject = false;
    let mut first = true;
    let push_text = |out: &mut Vec<Value>, text: String, first: &mut bool| {
        if text.is_empty() {
            return;
        }
        let text = if *first { capital(&text) } else { text };
        *first = false;
        match out.last_mut() {
            Some(Value::String(last)) => last.push_str(&text),
            _ => out.push(Value::String(text)),
        }
    };
    for part in list {
        match part {
            Part::Text(t) => {
                if !t.trim().is_empty() {
                    subject = false;
                }
                push_text(&mut out, t.clone(), &mut first);
            }
            Part::Verb(v) => {
                let said = if subject { second_person(v) } else { v.clone() };
                subject = false;
                push_text(&mut out, said, &mut first);
            }
            Part::Their(p) => {
                subject = false;
                push_text(&mut out, if *p == me { "your" } else { "their" }.to_owned(), &mut first);
            }
            Part::Of(p, name) => {
                subject = false;
                if *p == me {
                    push_text(&mut out, "your".to_owned(), &mut first);
                } else {
                    out.push(json!({ "p": name, "s": p.0, "of": true }));
                    first = false;
                }
            }
            Part::Player(p, name) => {
                subject = *p == me;
                let (text, you) =
                    if *p == me { (if first { "You" } else { "you" }.to_owned(), true) } else { (name.clone(), false) };
                first = false;
                out.push(json!({ "p": text, "s": p.0, "me": you }));
            }
            Part::Card(id, name) => {
                subject = false;
                first = false;
                let c = eyes.game.card(*id);
                // only a picture of what the text says: the card as it may be now says nothing more
                let image = (c.token || c.whole.name == *name).then(|| eyes.image(c, false));
                out.push(json!({ "c": name, "img": image }));
            }
        }
    }
    out
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// Every entry of the game for this player, in one go: for the pictures of the page, and for tests.
pub fn all(game: &Game, me: PlayerId, printings: &[Printings]) -> Vec<Value> {
    let eyes = Eyes::with(game, me, None, printings);
    Reader::default().read(&eyes)
}
