//! The person's own cubes: one `.dck` file each in RustyForge's `cubes` folder, which is made when the first is saved.
//! A cube is a deck of every card it has (`[Main]`) and what it is dealt as (`[metadata]`): `Packs` for a draft,
//! `Cards` in a pack, and for a copy of a built-in cube whose packs have slots of their own (`5 Rare, 5 Common`) also
//! `Booster`, `LandSet` and `Rankings`, which it keeps from the cube. Its id is `own/` and the file's name, so that it
//! can never be one of `res/draft`, whose ids are file names alone; the file never changes name, so an event or a
//! chosen product that has the id finds the cube after it was renamed.
//!
//! The editor (`ui/cube.js`) works on a [`Draft`] with `cube` set, as the deck builder does on a deck.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use super::Limited;
use super::packs::Template;
use super::products::Cube;
use crate::builder::{Draft, write_safely};
use crate::decks::{Deck, Line};

/// What comes before a file's name in the id of a cube of the person's own.
pub const PREFIX: &str = "own/";

/// The most packs of a draft and cards in a pack that the editor offers.
pub const PACKS: std::ops::RangeInclusive<usize> = 1..=6;
pub const CARDS: std::ops::RangeInclusive<usize> = 5..=20;

/// The folder of the cubes, and the cubes read from it until one is saved.
pub struct Own {
    dir: PathBuf,
    cache: Option<Vec<Arc<Cube>>>,
}

impl Own {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, cache: None }
    }
}

/// What a cube is dealt as, from the `[metadata]` of its file or of a draft being edited.
struct Settings {
    packs: usize,
    cards: usize,
    booster: Option<String>,
    land_set: Option<String>,
    rankings: Option<String>,
}

fn meta<'a>(meta: &'a [(String, String)], key: &str) -> Option<&'a str> {
    meta.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.trim()).filter(|v| !v.is_empty())
}

impl Settings {
    /// Numbers outside what the editor offers are brought into it. A `Booster` whose cards are not the number of
    /// `Cards` is dropped: the person changed the size of a pack that had slots, and the packs are that many cards of
    /// any kind.
    fn of(m: &[(String, String)]) -> Self {
        let number = |k: &str| meta(m, k).and_then(|v| v.parse::<usize>().ok());
        let packs = number("Packs").unwrap_or(3).clamp(*PACKS.start(), *PACKS.end());
        let cards = number("Cards").unwrap_or(15).clamp(*CARDS.start(), *CARDS.end());
        let booster =
            meta(m, "Booster").filter(|b| Template::parse(None, b).cards() as usize == cards).map(str::to_owned);
        Self {
            packs,
            cards,
            booster,
            land_set: meta(m, "LandSet").map(str::to_owned),
            rankings: meta(m, "Rankings").map(str::to_owned),
        }
    }

    fn template(&self) -> Template {
        match &self.booster {
            Some(b) => Template::parse(None, b),
            None => Template::parse(None, &format!("{} Any", self.cards)),
        }
    }

    /// The lines of `[metadata]` after the name.
    fn lines(&self) -> Vec<(String, String)> {
        let mut out = vec![("Packs".to_owned(), self.packs.to_string()), ("Cards".to_owned(), self.cards.to_string())];
        for (k, v) in [("Booster", &self.booster), ("LandSet", &self.land_set), ("Rankings", &self.rankings)] {
            if let Some(v) = v {
                out.push((k.to_owned(), v.clone()));
            }
        }
        out
    }
}

/// A line of a cube's deck, as `Limited::pool` reads it.
fn text_of(l: &Line) -> String {
    format!("{} {}", l.count, l.request())
}

/// A file's name (without `.dck`) that is only a name: no folder, no `..`.
fn plain(stem: &str) -> bool {
    !stem.is_empty() && !stem.contains(['/', '\\', '\0']) && !stem.contains("..")
}

/// A name for a file from a cube's name that no other cube has.
fn stem_for(dir: &Path, name: &str) -> String {
    let base: String =
        name.chars().filter(|c| c.is_alphanumeric() || " -_'(),".contains(*c)).collect::<String>().trim().to_owned();
    let base = if base.is_empty() { "Cube".to_owned() } else { base };
    let (mut stem, mut n) = (base.clone(), 2);
    while dir.join(format!("{stem}.dck")).exists() {
        stem = format!("{base} ({n})");
        n += 1;
    }
    stem
}

/// What the editor shows of a cube beside its cards.
pub struct Checked {
    /// How many cards, however many are known.
    pub count: usize,
    /// How many can sit down to a draft with its packs, and to sealed with six: the same as the product says.
    pub draft: usize,
    pub sealed: usize,
    /// The cards that are not known: they are never dealt.
    pub unknown: Vec<String>,
}

impl Limited {
    /// Moves the person's cubes to another folder (the tests'): what was read is forgotten.
    pub fn set_cubes_dir(&self, dir: PathBuf) {
        if let Ok(mut own) = self.own.lock() {
            *own = Own::new(dir);
        }
    }

    pub fn cubes_dir(&self) -> PathBuf {
        self.own.lock().map(|o| o.dir.clone()).unwrap_or_default()
    }

    /// The person's cubes, the one saved last first. Read from the folder when asked after a save, else kept.
    pub fn own_cubes(&self) -> Vec<Arc<Cube>> {
        let Ok(mut own) = self.own.lock() else { return Vec::new() };
        if own.cache.is_none() {
            own.cache = Some(read_dir(&own.dir));
        }
        own.cache.clone().unwrap_or_default()
    }

    /// A cube to edit: a new one, or one by its id (`cube:own/Name`, `cube:LSVCube`). A cube of the others is always
    /// a copy, with no id, so that saving makes a cube of the person's own; `copy` makes one of an own cube too.
    pub fn cube_draft(&self, id: Option<&str>, copy: bool) -> Result<Draft, String> {
        let base = Draft {
            name: "New cube".to_owned(),
            kind: "duel".into(),
            format: "Any".into(),
            limited: true,
            cube: true,
            ..Draft::default()
        };
        let Some(id) = id else {
            return Ok(Draft { meta: Settings::of(&[]).lines(), ..base });
        };
        let id = id.strip_prefix("cube:").unwrap_or(id);
        let cube = self.cube(id).ok_or_else(|| format!("No cube {id}"))?;
        // conspiracies are not in this app's cards: a copy leaves them out
        let main = Deck::parse(&format!("[Main]\n{}\n", cube.main.join("\n")), &cube.name).main;
        let meta = if cube.is_own() {
            self.read_file(&cube.id).map(|d| d.meta).unwrap_or_default()
        } else {
            let slots = cube.template.slots.iter().any(|(s, _)| !s.eq_ignore_ascii_case("any"));
            let booster = cube
                .template
                .slots
                .iter()
                .map(|(s, n)| format!("{n} {}", s.replace(',', ";")))
                .collect::<Vec<_>>()
                .join(", ");
            let mut m = vec![
                ("Packs".to_owned(), cube.packs.to_string()),
                ("Cards".to_owned(), cube.template.cards().to_string()),
            ];
            if slots {
                m.push(("Booster".to_owned(), booster));
            }
            if let Some(l) = &cube.land_set {
                m.push(("LandSet".to_owned(), l.clone()));
            }
            m.push(("Rankings".to_owned(), cube.rankings.clone()));
            m
        };
        let own = cube.is_own() && !copy;
        Ok(Draft { id: own.then(|| format!("cube:{}", cube.id)), name: cube.name.clone(), main, meta, ..base })
    }

    /// Takes one cube of the person's own out of the folder (`cube:own/Name`). The events that have its cards keep
    /// them; nothing else is touched.
    pub fn delete_cube(&self, id: &str, remove: crate::builder::Remove) -> Result<(), String> {
        let stem = id
            .strip_prefix("cube:")
            .and_then(|i| i.strip_prefix(PREFIX))
            .filter(|s| plain(s))
            .ok_or("Only your own cubes can be deleted")?;
        let mut own = self.own.lock().map_err(|_| "The cubes are busy")?;
        let done = crate::builder::file_inside(&own.dir, &format!("{stem}.dck")).and_then(|f| remove(&f));
        own.cache = None;
        done
    }

    /// A file of the cubes folder as a deck.
    fn read_file(&self, id: &str) -> Option<Deck> {
        let stem = id.strip_prefix(PREFIX)?;
        let text = std::fs::read_to_string(self.cubes_dir().join(format!("{stem}.dck"))).ok()?;
        Some(Deck::parse(&text, stem))
    }

    /// Saves a cube: over its own file if it has one, else in a new file named from the cube's name. The id. A cube
    /// of no cards, or too few to be dealt, is saved as well; it just cannot be opened yet.
    pub fn save_cube(&self, d: &Draft) -> Result<String, String> {
        let mut own = self.own.lock().map_err(|_| "The cubes are busy")?;
        let dir = own.dir.clone();
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let known =
            d.id.as_deref()
                .and_then(|i| i.strip_prefix("cube:"))
                .and_then(|i| i.strip_prefix(PREFIX))
                .filter(|s| plain(s) && dir.join(format!("{s}.dck")).is_file());
        let name: String = d.name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let name = name.trim();
        let name = if name.is_empty() { "New cube" } else { name };
        let stem = known.map_or_else(|| stem_for(&dir, name), str::to_owned);
        let deck = Deck {
            name: name.to_owned(),
            main: d.main.iter().filter(|l| l.count > 0 && !l.name.trim().is_empty()).cloned().collect(),
            meta: Settings::of(&d.meta).lines(),
            ..Deck::default()
        };
        write_safely(&dir.join(format!("{stem}.dck")), &deck.text())?;
        own.cache = None;
        Ok(format!("cube:{PREFIX}{stem}"))
    }

    /// How a cube as it is now would be dealt, from the same functions as the product of a saved one.
    pub fn check_cube(&self, d: &Draft) -> Checked {
        let cube = cube_of(d);
        let mut unknown: Vec<String> = Vec::new();
        for (card, _) in self.pool(&cube.main).iter() {
            if let Err(name) = card
                && !unknown.contains(name)
            {
                unknown.push(name.clone());
            }
        }
        Checked {
            count: d.main.iter().map(|l| l.count).sum(),
            draft: self.cube_players(&cube, cube.packs),
            sealed: self.cube_players(&cube, 6),
            unknown,
        }
    }

    /// What the editor shows of a cube as it is now: its numbers (`count`, `draft`, `sealed`, `unknown`) and, with
    /// `cards`, its cards as the deck builder shows a deck's.
    pub fn cube_view(&self, d: &Draft, cards: bool) -> serde_json::Value {
        let checked = self.check_cube(d);
        let mut v =
            if cards { crate::builder::check(&self.world, self.world.index(), d) } else { serde_json::json!({}) };
        v["count"] = serde_json::json!(checked.count);
        v["draft"] = serde_json::json!(checked.draft);
        v["sealed"] = serde_json::json!(checked.sealed);
        v["unknown"] = serde_json::json!(checked.unknown);
        v
    }

    /// The card that a cube's pack shows: the one that `Deck::top` picks.
    pub fn cube_art(&self, cube: &Cube) -> Option<String> {
        cube.art
            .get_or_init(|| {
                let deck = Deck::parse(&format!("[Main]\n{}\n", cube.main.join("\n")), &cube.name);
                deck.top(&self.world.cards).map(|n| format!("a|{n}|"))
            })
            .clone()
    }
}

/// A draft of a cube as a cube that has no file.
fn cube_of(d: &Draft) -> Cube {
    let s = Settings::of(&d.meta);
    Cube::own(
        String::new(),
        d.name.clone(),
        s.template(),
        s.packs,
        s.land_set.clone(),
        s.rankings.clone(),
        d.main.iter().filter(|l| l.count > 0).map(text_of).collect(),
    )
}

/// The cubes of a folder, the newest file first.
fn read_dir(dir: &Path) -> Vec<Arc<Cube>> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<(SystemTime, Cube)> = Vec::new();
    for path in entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "dck")) {
        let (Some(stem), Ok(text)) =
            (path.file_stem().map(|s| s.to_string_lossy().into_owned()), std::fs::read_to_string(&path))
        else {
            continue;
        };
        let deck = Deck::parse(&text, &stem);
        let s = Settings::of(&deck.meta);
        let saved = path.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        let main = deck.main.iter().map(text_of).collect();
        found.push((
            saved,
            Cube::own(
                format!("{PREFIX}{stem}"),
                deck.name.clone(),
                s.template(),
                s.packs,
                s.land_set,
                s.rankings,
                main,
            ),
        ));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    found.into_iter().map(|(_, c)| Arc::new(c)).collect()
}
