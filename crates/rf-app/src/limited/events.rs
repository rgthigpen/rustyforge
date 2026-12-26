//! Events kept on disk: a sealed pool or a draft, with what everybody has and the decks, as one JSON file each in the
//! folder `limited` of the application's data. An unfinished draft keeps its state and can be taken up again, and
//! so does an event whose deck is not chosen yet or whose rounds are not all played.

use std::path::{Path, PathBuf};

use super::Limited;
use super::build::Built;
use super::commander::Lead;
use super::draft::Draft;
use super::packs::Card;
use super::pods::PodRound;
use super::products::Product;
use super::rounds::{ROUNDS, Round};
use super::sealed::Sealed;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventKind {
    Sealed,
    Draft,
}

/// What one seat of the table has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatRecord {
    /// `You`, or `Opponent 3`.
    pub name: String,
    pub pool: Vec<Card>,
    pub deck: Built,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub kind: EventKind,
    pub name: String,
    pub product: Product,
    /// `yyyy-mm-dd`.
    pub date: String,
    pub seed: i64,
    /// The draft, while it is not over.
    pub draft: Option<Draft>,
    /// The sealed pools as they were made.
    pub sealed: Option<Sealed>,
    pub seats: Vec<SeatRecord>,
    /// The name of the person's deck.
    #[serde(default)]
    pub deck_name: String,
    /// The rounds that were paired, the last one the round being played; none while the deck is not chosen.
    #[serde(default)]
    pub rounds: Vec<Round>,
    /// A Commander draft: the rounds are played at tables of four instead (`pods.rs`), and the person's choice of
    /// commander or two, from the draft, goes into the deck.
    #[serde(default)]
    pub commander: bool,
    #[serde(default)]
    pub lead: Lead,
    #[serde(default)]
    pub pods: Vec<PodRound>,
}

/// What a list of events shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub id: String,
    pub kind: EventKind,
    pub name: String,
    pub date: String,
    /// Not over: a draft to go on with, a deck to choose, or rounds to play.
    pub unfinished: bool,
}

/// The folder events are kept in, inside the data folder of RustyForge.
pub fn dir() -> PathBuf {
    crate::decks::app_dir().join("limited")
}

fn new_id(kind: EventKind, seed: i64) -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    format!("{}-{secs}-{seed}", if kind == EventKind::Draft { "draft" } else { "sealed" })
}

impl Event {
    /// A new event for a draft that has just started, or is over: with the seats' decks once it is.
    pub fn of_draft(l: &Limited, product: &Product, draft: &Draft, only_playable: bool) -> Result<Self, String> {
        let mut event = Self {
            id: new_id(EventKind::Draft, draft.seed),
            kind: EventKind::Draft,
            name: draft.name.clone(),
            product: product.clone(),
            date: crate::printings::today(),
            seed: draft.seed,
            draft: Some(draft.clone()),
            sealed: None,
            seats: Vec::new(),
            deck_name: String::new(),
            rounds: Vec::new(),
            commander: draft.is_commander(),
            lead: Lead::default(),
            pods: Vec::new(),
        };
        event.update_draft(l, draft, only_playable)?;
        Ok(event)
    }

    /// Takes a draft that went on. Once it is over, the pools and decks of every seat are written down.
    pub fn update_draft(&mut self, l: &Limited, draft: &Draft, only_playable: bool) -> Result<(), String> {
        if !draft.is_over() {
            self.draft = Some(draft.clone());
            return Ok(());
        }
        let decks = draft.decks(l, only_playable, false)?;
        // a person builds their own Commander deck, round the commander that they chose
        let deck = if draft.is_commander() { Built::default() } else { draft.suggest_deck(l, only_playable)? };
        let mut seats = vec![SeatRecord { name: "You".to_owned(), pool: draft.picks().to_vec(), deck }];
        self.lead = draft.lead(0).cloned().unwrap_or_default();
        for (i, deck) in decks.into_iter().enumerate() {
            let pool = draft.seat(i + 1).map(|(p, _)| p.to_vec()).unwrap_or_default();
            seats.push(SeatRecord { name: format!("Opponent {}", i + 1), pool, deck });
        }
        self.seats = seats;
        self.draft = None;
        Ok(())
    }

    pub fn of_sealed(product: &Product, sealed: &Sealed, you: Built) -> Self {
        let mut seats = vec![SeatRecord { name: "You".to_owned(), pool: sealed.pool(), deck: you }];
        for (i, o) in sealed.opponents.iter().enumerate() {
            seats.push(SeatRecord { name: format!("Opponent {}", i + 1), pool: o.pool.clone(), deck: o.deck.clone() });
        }
        Self {
            id: new_id(EventKind::Sealed, sealed.seed),
            kind: EventKind::Sealed,
            name: sealed.name.clone(),
            product: product.clone(),
            date: crate::printings::today(),
            seed: sealed.seed,
            draft: None,
            sealed: Some(sealed.clone()),
            seats,
            deck_name: String::new(),
            rounds: Vec::new(),
            commander: false,
            lead: Lead::default(),
            pods: Vec::new(),
        }
    }

    /// One person's part of an event that is kept in memory only (with friends, `online/event.rs`): what they have to
    /// build from. Nothing is opened from it again, so that the seed is any number.
    pub fn of_one(kind: EventKind, name: &str, product: &Product, land_set: Option<String>, seed: i64) -> Self {
        Self {
            id: String::new(),
            kind,
            name: name.to_owned(),
            product: Product { land_set: land_set.or_else(|| product.land_set.clone()), ..product.clone() },
            date: crate::printings::today(),
            seed,
            draft: None,
            sealed: None,
            seats: vec![SeatRecord { name: "You".to_owned(), pool: Vec::new(), deck: Built::default() }],
            deck_name: String::new(),
            rounds: Vec::new(),
            commander: false,
            lead: Lead::default(),
            pods: Vec::new(),
        }
    }

    /// Whether the deck is chosen and the rounds are going: the first round is paired.
    pub fn started(&self) -> bool {
        if self.commander { !self.pods.is_empty() } else { !self.rounds.is_empty() }
    }

    /// Whether all the rounds are paired and played.
    pub fn is_over(&self) -> bool {
        if self.commander {
            return self.draft.is_none()
                && self.pods.len() >= ROUNDS
                && self.pods.last().is_some_and(PodRound::all_done);
        }
        self.draft.is_none() && self.rounds.len() >= ROUNDS && self.rounds.last().is_some_and(Round::all_done)
    }

    /// Writes the event as `<id>.json` in `folder` (`dir()`).
    pub fn save(&self, folder: &Path) -> Result<(), String> {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        // written aside and moved, so that a crash leaves the old file whole
        let tmp = folder.join(format!("{}.json.tmp", self.id));
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, folder.join(format!("{}.json", self.id))).map_err(|e| e.to_string())
    }
}

fn path_of(folder: &Path, id: &str) -> Result<PathBuf, String> {
    if id.is_empty() || id.contains(['/', '\\', '.']) {
        return Err(format!("not an event: {id}"));
    }
    Ok(folder.join(format!("{id}.json")))
}

pub fn load(folder: &Path, id: &str) -> Result<Event, String> {
    let text = std::fs::read_to_string(path_of(folder, id)?).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

pub fn delete(folder: &Path, id: &str) -> Result<(), String> {
    std::fs::remove_file(path_of(folder, id)?).map_err(|e| e.to_string())
}

/// The events kept in `folder`, the newest first.
pub fn list(folder: &Path) -> Vec<Summary> {
    let mut out: Vec<(std::time::SystemTime, Summary)> = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let Some(id) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
        if let Ok(ev) = load(folder, &id) {
            let when = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            out.push((
                when,
                Summary { id, kind: ev.kind, name: ev.name.clone(), date: ev.date.clone(), unfinished: !ev.is_over() },
            ));
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.0));
    out.into_iter().map(|(_, s)| s).collect()
}
