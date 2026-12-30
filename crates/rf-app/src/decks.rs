//! Decks: Forge's `.dck` files, where they are kept, and what the window shows of each one.
//!
//! Forge's own decks are its precons (`res/quest/precons`), its Commander precons (`res/quest/commanderprecons`) and
//! the decks its genetic AI made (`res/geneticaidecks`). A player's own decks are RustyForge's (its folder in the
//! application data) and, only to read, those in Forge's decks folder. Java: `DeckSerializer`, `ForgeConstants`,
//! `ForgeProfileProperties`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rf_cards::CoreType;
use rf_cards::mana::Colors;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cards::Cards;

/// One line of a deck: how many, the card's name, and the printing it names, if any: an edition, and in it an art
/// index (`2`) or a collector number (`[123]`), as Forge writes them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub count: usize,
    pub name: String,
    #[serde(default)]
    pub set: Option<String>,
    #[serde(default)]
    pub art: Option<String>,
}

impl Line {
    pub fn new(count: usize, name: &str) -> Self {
        Self { count, name: name.to_owned(), ..Self::default() }
    }

    /// `Name|SET|[123]`, as a `.dck` file and the picture notes want it.
    pub fn request(&self) -> String {
        match (&self.set, &self.art) {
            (Some(set), Some(art)) => format!("{}|{set}|{art}", self.name),
            (Some(set), None) => format!("{}|{set}", self.name),
            _ => self.name.clone(),
        }
    }

    /// What the window asks for to show the printing the line names (see `pics::Want`): `c|name||SET|[123]`, or
    /// `a|...` for its art only.
    pub fn picture(&self, kind: char) -> String {
        match &self.set {
            Some(set) => format!("{kind}|{}||{set}|{}", self.name, self.art.as_deref().unwrap_or_default()),
            None => format!("{kind}|{}|", self.name),
        }
    }
}

/// A deck as its file says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deck {
    pub name: String,
    pub main: Vec<Line>,
    pub sideboard: Vec<Line>,
    pub commander: Vec<Line>,
    /// What else the file has under `[Attractions]`, `[Contraptions]` and the like, which go with the main deck.
    pub extra: Vec<Line>,
    /// What the file has under `[Planes]`: the planar deck that goes with the deck, or the one that was chosen for it
    /// for a game of Planechase. Nothing of it is played unless the game is one.
    pub planes: Vec<Line>,
    /// The rest of `[metadata]`, kept as it was: `Deck Type`, `Comment`, `Format` and the like.
    pub meta: Vec<(String, String)>,
}

impl Deck {
    /// Java: `DeckSerializer.fromSections`.
    pub fn parse(text: &str, fallback_name: &str) -> Self {
        let mut deck = Self::default();
        let mut section = String::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            if let Some(name) = line.strip_prefix('[') {
                section = name.trim_end_matches(']').to_ascii_lowercase();
                continue;
            }
            match section.as_str() {
                "metadata" => {
                    if let Some(name) = line.strip_prefix("Name=") {
                        deck.name = name.trim().to_owned();
                    } else if let Some((k, v)) = line.split_once('=') {
                        deck.meta.push((k.trim().to_owned(), v.trim().to_owned()));
                    }
                }
                "main" | "sideboard" | "commander" | "planes" | "attractions" | "contraptions" | "stickers" => {
                    let Some(l) = card_line(line) else { continue };
                    match section.as_str() {
                        "main" => deck.main.push(l),
                        "sideboard" => deck.sideboard.push(l),
                        "commander" => deck.commander.push(l),
                        "planes" => deck.planes.push(l),
                        _ => deck.extra.push(l),
                    }
                }
                _ => {}
            }
        }
        if deck.name.is_empty() {
            fallback_name.clone_into(&mut deck.name);
        }
        deck
    }

    /// The file again, as Forge writes one.
    pub fn text(&self) -> String {
        let mut out = format!("[metadata]\nName={}\n", self.name);
        for (k, v) in &self.meta {
            out += &format!("{k}={v}\n");
        }
        let mut part = |title: &str, lines: &[Line]| {
            if lines.is_empty() {
                return;
            }
            out += &format!("[{title}]\n");
            for l in lines {
                out += &format!("{} {}\n", l.count, l.request());
            }
        };
        part("Commander", &self.commander);
        part("Main", &self.main);
        part("Sideboard", &self.sideboard);
        part("Planes", &self.planes);
        out
    }

    /// A value of `[metadata]` other than the name.
    pub fn meta(&self, key: &str) -> Option<&str> {
        self.meta.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
    }

    pub fn set_meta(&mut self, key: &str, value: Option<&str>) {
        self.meta.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
        if let Some(v) = value {
            self.meta.push((key.to_owned(), v.to_owned()));
        }
    }

    pub fn main_count(&self) -> usize {
        self.main.iter().map(|l| l.count).sum()
    }

    /// Main deck, sideboard and commanders. Java: `Deck.getAllCardsInASinglePool`.
    pub fn all(&self) -> impl Iterator<Item = &Line> {
        self.main.iter().chain(&self.sideboard).chain(&self.commander)
    }

    /// The colours its cards (or its commanders) allow.
    pub fn identity(&self, cards: &Cards) -> Colors {
        let from = if self.commander.is_empty() { &self.main } else { &self.commander };
        from.iter().filter_map(|l| cards.get(&l.name)).fold(Colors::NONE, |c, card| c.union(card.identity))
    }

    /// The card that lies on top of the deck, in the printing that most of its copies are: its commander, else its first
    /// planeswalker, else what it has most of, the costliest first.
    pub fn top(&self, cards: &Cards) -> Option<&Line> {
        if let Some(first) = self.commander.first() {
            return Some(first);
        }
        // a card has a line for each of its printings
        let mut copies: HashMap<&str, usize> = HashMap::new();
        for l in &self.main {
            *copies.entry(&l.name).or_default() += l.count;
        }
        let shown = |name: &str| self.main.iter().rev().filter(|l| l.name == name).max_by_key(|l| l.count);
        let known = || self.main.iter().filter_map(|l| Some((l, cards.get(&l.name)?)));
        if let Some((l, _)) = known().find(|(_, c)| c.is(CoreType::Planeswalker)) {
            return shown(&l.name);
        }
        let spells = known().filter(|(_, c)| !c.is(CoreType::Land));
        let best =
            spells.max_by_key(|(l, c)| (copies[l.name.as_str()], c.mana_value, std::cmp::Reverse(l.name.clone())));
        best.or_else(|| known().next()).and_then(|(l, _)| shown(&l.name))
    }
}

/// `4 Lightning Bolt|M10|1`.
fn card_line(line: &str) -> Option<Line> {
    let (count, rest) = line.split_once(' ')?;
    let count = count.trim_end_matches('x').parse().ok()?;
    let mut parts = rest.split('|');
    let name = parts.next()?.trim().trim_end_matches('+').to_owned();
    let set = parts.next().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let art = parts.next().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty() && set.is_some());
    (!name.is_empty()).then_some(Line { count, name, set, art })
}

/// Where a deck comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// RustyForge's own decks folder.
    Own,
    /// Forge's decks folder, only read.
    ForgeUser,
    Precon,
    CommanderPrecon,
    Genetic,
}

impl Source {
    pub const ALL: [Self; 5] = [Self::Own, Self::ForgeUser, Self::Precon, Self::CommanderPrecon, Self::Genetic];

    pub fn key(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::ForgeUser => "forge-user",
            Self::Precon => "precon",
            Self::CommanderPrecon => "commander-precon",
            Self::Genetic => "genetic",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    /// The deck picker's tab: the player's own, or Forge's.
    pub fn yours(self) -> bool {
        matches!(self, Self::Own | Self::ForgeUser)
    }
}

/// The folders decks are read from.
#[derive(Debug)]
pub struct Folders {
    pub res: PathBuf,
    /// The player's own decks; it can be moved (the settings).
    own: std::sync::RwLock<PathBuf>,
    pub forge_user: Option<PathBuf>,
}

impl Folders {
    pub fn new(res: &Path) -> Self {
        Self { res: res.to_owned(), own: std::sync::RwLock::new(own_dir()), forge_user: forge_decks_dir(res) }
    }

    /// The folder of the player's own decks.
    pub fn own(&self) -> PathBuf {
        self.own.read().map(|p| p.clone()).unwrap_or_default()
    }

    pub fn set_own(&self, dir: PathBuf) {
        if let Ok(mut own) = self.own.write() {
            *own = dir;
        }
    }

    pub fn dir(&self, source: Source) -> Option<PathBuf> {
        match source {
            Source::Own => Some(self.own()),
            Source::ForgeUser => self.forge_user.clone(),
            Source::Precon => Some(self.res.join("quest").join("precons")),
            Source::CommanderPrecon => Some(self.res.join("quest").join("commanderprecons")),
            Source::Genetic => Some(self.res.join("geneticaidecks")),
        }
    }

    /// Every deck file of a source, with its path under the source's folder.
    pub fn files(&self, source: Source) -> Vec<String> {
        let Some(dir) = self.dir(source) else { return Vec::new() };
        let mut out = Vec::new();
        walk(&dir, &dir, &mut out);
        out.sort();
        out
    }

    /// Reads a deck by source and path. The path has to stay inside the source's folder.
    pub fn read(&self, source: Source, path: &str) -> Result<Deck, String> {
        let dir = self.dir(source).ok_or("There is no such folder.")?;
        if path.split(['/', '\\']).any(|p| p == ".." || p.is_empty()) {
            return Err(format!("No deck at {path}"));
        }
        let file = dir.join(path);
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Deck::parse(&text, &stem))
    }
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(root, &path, out);
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dck"))
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// RustyForge's own folder in the application data: its decks, settings and last setup.
pub fn app_dir() -> PathBuf {
    let home = crate::savefile::home();
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/RustyForge")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map_or_else(|| home.join("AppData/Roaming"), PathBuf::from).join("RustyForge")
    } else {
        std::env::var_os("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from).join("rustyforge")
    }
}

/// RustyForge's decks; made the first time. The folder the settings name, if they name one.
pub fn own_dir() -> PathBuf {
    let chosen: crate::setup::Settings = crate::setup::load(&crate::setup::settings_file());
    let dir = if chosen.decks_folder.trim().is_empty() {
        app_dir().join("decks")
    } else {
        PathBuf::from(chosen.decks_folder)
    };
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Moves every deck file of one folder into another (the folders under it too), keeping what is already in the new
/// folder. Returns how many were moved. Only `.dck` files are touched.
pub fn move_decks(from: &Path, to: &Path) -> Result<usize, String> {
    if from == to {
        return Ok(0);
    }
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let mut moved = 0;
    let mut files = Vec::new();
    walk(from, from, &mut files);
    for rel in files {
        let (src, dst) = (from.join(&rel), to.join(&rel));
        if dst.exists() {
            continue;
        }
        if let Some(dir) = dst.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        // across disks a rename fails: copy, then delete
        if std::fs::rename(&src, &dst).is_err() {
            std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
            std::fs::remove_file(&src).map_err(|e| format!("{}: {e}", src.display()))?;
        }
        moved += 1;
    }
    Ok(moved)
}

/// Forge's decks folder, as `ForgeProfileProperties` finds it: `decksDir` or `userDir` in `forge.profile.properties`
/// next to Forge's `res`, else the user folder Forge uses on this system. `None` if there is none.
pub fn forge_decks_dir(res: &Path) -> Option<PathBuf> {
    let props = res.parent().map(|p| p.join("forge.profile.properties"));
    let text = props.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let value = |key: &str| {
        text.lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim() == key).map(|(_, v)| {
            // a properties file escapes its backslashes
            PathBuf::from(v.trim().replace("\\\\", "\\"))
        })
    };
    let home = crate::savefile::home();
    let user = value("userDir").unwrap_or_else(|| {
        if cfg!(target_os = "macos") {
            home.join("Library/Application Support/Forge")
        } else if cfg!(windows) {
            std::env::var_os("APPDATA").map_or_else(|| home.join(".forge"), PathBuf::from).join("Forge")
        } else {
            home.join(".forge")
        }
    });
    let decks = value("decksDir").unwrap_or_else(|| user.join("decks"));
    decks.is_dir().then_some(decks)
}

/// What the window shows of a deck.
pub fn summary(source: Source, path: &str, deck: &Deck, cards: &Cards) -> Value {
    let colors = deck.identity(cards);
    let top = deck.top(cards).and_then(|line| {
        let c = cards.get(&line.name)?;
        let line = Line { name: c.name.clone(), ..line.clone() };
        Some(json!({ "name": c.name, "cost": c.cost, "types": c.types, "colors": letters(c.colors), "img": line.picture('c') }))
    });
    json!({
        "id": format!("{}:{path}", source.key()),
        "name": deck.name,
        "yours": source.yours(),
        "commanders": deck.commander.iter().map(|l| l.name.clone()).collect::<Vec<_>>(),
        "top": top,
        "colors": letters(colors),
        "planes": deck.planes.len(),
        "plane_names": deck.planes.iter().map(|l| l.name.clone()).collect::<Vec<_>>(),
        "walks": deck.all().chain(&deck.extra).any(|l| cards.get(&l.name).is_some_and(|c| c.walks)),
        "size": deck.main_count() + deck.commander.iter().map(|l| l.count).sum::<usize>(),
    })
}

pub fn letters(c: Colors) -> String {
    "WUBRG".chars().enumerate().filter(|(i, _)| c.0 & (1 << i) != 0).map(|(_, l)| l).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_planes_section_is_kept() {
        let text = "[metadata]\nName=Planar\n[Main]\n2 Plains\n[Planes]\n1 Akoum\n1 Chaotic Aether\n";
        let deck = Deck::parse(text, "file");
        assert_eq!(deck.planes.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Akoum", "Chaotic Aether"]);
        assert_eq!(deck.main_count(), 2);
        assert_eq!(Deck::parse(&deck.text(), "other"), deck);
    }

    #[test]
    fn reads_and_writes_a_deck() {
        let text = "[metadata]\nName=Test Deck\n[Commander]\n1 Edgar Markov|C17\n[Main]\n4 Lightning Bolt|M10|1\n\
                    2 Plains\n[Sideboard]\n1 Duress\n[shop]\nCredits=1\n";
        let deck = Deck::parse(text, "file");
        assert_eq!(deck.name, "Test Deck");
        assert_eq!(
            deck.commander,
            vec![Line { count: 1, name: "Edgar Markov".into(), set: Some("C17".into()), art: None }]
        );
        assert_eq!(deck.main[0].art.as_deref(), Some("1"));
        assert_eq!(deck.main.len(), 2);
        assert_eq!(deck.main_count(), 6);
        assert_eq!(deck.sideboard[0].name, "Duress");
        let again = Deck::parse(&deck.text(), "other");
        assert_eq!(again, deck);
        assert_eq!(Deck::parse("[Main]\n1 Island\n", "Nameless").name, "Nameless");
    }

    #[test]
    fn the_card_on_top_is_the_printing_the_deck_has() {
        let Some(w) = crate::stats::tests::world() else { return };
        let shown = |text: &str| {
            let deck = Deck::parse(text, "Test");
            summary(Source::Own, "test.dck", &deck, &w.cards)["top"]["img"].as_str().map(str::to_owned)
        };
        let shows = |text: &str, img: &str| assert_eq!(shown(text).as_deref(), Some(img), "{text}");
        shows("[Commander]\n1 Edgar Markov|C17|[36]\n[Main]\n4 Shock\n", "c|Edgar Markov||C17|[36]");
        shows("[Commander]\n1 Edgar Markov|C17\n", "c|Edgar Markov||C17|");
        shows("[Commander]\n1 Edgar Markov\n", "c|Edgar Markov|");
        // without a commander: the printing that most copies are, the first of them if there are as many of each
        shows("[Main]\n1 Shock|M19|[156]\n3 Shock|M21|[159]\n3 Duress\n", "c|Shock||M21|[159]");
        shows("[Main]\n2 Shock|M19|[156]\n2 Shock|M21|[159]\n3 Duress\n", "c|Shock||M19|[156]");
    }

    #[test]
    fn paths_stay_in_their_folder() {
        let folders =
            Folders { res: PathBuf::from("/nowhere"), own: PathBuf::from("/nowhere/own").into(), forge_user: None };
        assert!(folders.read(Source::Own, "../secret.dck").is_err());
        assert!(folders.read(Source::ForgeUser, "a.dck").is_err());
    }
}
