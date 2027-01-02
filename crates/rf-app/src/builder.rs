//! The deck builder's side in Rust: a deck being built as the window holds it, what is wrong with each of its cards
//! for its game, the bracket of a Commander deck, a card looked at closely, and saving.
//!
//! Which cards a game allows is Forge's: `GameFormat` for constructed formats, `DeckFormat` for the Commander
//! variants (`formats.rs`). A deck from Forge's own folders is only read: saving it writes a copy into RustyForge's.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::decks::{Deck, Line, Source};
use crate::formats::{self, Kind};
use crate::printings::Printing;
use crate::search::{Index, Legal};
use crate::world::World;

/// A deck being built.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Draft {
    /// Where it was read from (`own:Burn.dck`), if anywhere.
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    /// The game it is for, by `Kind::key`; `duel` for a constructed deck.
    pub kind: String,
    /// For a constructed deck: the format, or `Any`.
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub main: Vec<Line>,
    #[serde(default)]
    pub side: Vec<Line>,
    #[serde(default)]
    pub commander: Vec<Line>,
    /// What else the file had, kept as it was.
    #[serde(default)]
    pub meta: Vec<(String, String)>,
    #[serde(default)]
    pub extra: Vec<Line>,
    /// The `[Planes]` of the file, kept as they were.
    #[serde(default)]
    pub planes: Vec<Line>,
    /// A deck built from a draft or sealed pool: `side` is the pool, any number of a card may be played, and 40
    /// cards are enough.
    #[serde(default)]
    pub limited: bool,
    /// A cube being edited: its cards are in `main`, what it is dealt as (`Packs`, `Cards`, ...) in `meta`; it has no
    /// game and no format.
    #[serde(default)]
    pub cube: bool,
}

impl Draft {
    pub fn kind(&self) -> Kind {
        Kind::from_key(&self.kind).unwrap_or(Kind::Duel)
    }

    /// A new empty deck for a game.
    pub fn new(kind: Kind, format: &str) -> Self {
        let kind = if kind == Kind::FreeForAll { Kind::Duel } else { kind };
        let name = if kind.commander() { format!("New {} deck", kind.name()) } else { "New deck".to_owned() };
        let format = if kind.commander() { String::new() } else { format.to_owned() };
        Self { name, kind: kind.key().to_owned(), format, ..Self::default() }
    }

    /// From a deck file: its game is what the file says (`Game`); else a deck with a commander is a Commander deck
    /// of the kind its `Deck Type` or folder names; else the folder or `Deck Type` says.
    pub fn of(deck: Deck, id: Option<String>) -> Self {
        let folder = id.as_deref().and_then(|i| i.split_once(':')).map(|(_, p)| p.split('/').next().unwrap_or(""));
        let by_type = deck.meta("Deck Type").and_then(|t| match t.to_ascii_lowercase().as_str() {
            "commander" => Some(Kind::Commander),
            "brawl" => Some(Kind::Brawl),
            "oathbreaker" => Some(Kind::Oathbreaker),
            "tinyleaders" => Some(Kind::TinyLeaders),
            "constructed" => Some(Kind::Duel),
            _ => None,
        });
        let by_folder = folder.and_then(|f| match f {
            "commander" => Some(Kind::Commander),
            "brawl" => Some(Kind::Brawl),
            "oathbreaker" => Some(Kind::Oathbreaker),
            "tiny_leaders" => Some(Kind::TinyLeaders),
            "constructed" => Some(Kind::Duel),
            _ => None,
        });
        // Forge writes `Deck Type=Constructed` into Commander decks too, so a deck with a commander is one of the
        // Commander games whatever that says
        let leading = |k: &Kind| k.commander();
        let kind = deck.meta("Game").and_then(Kind::from_key).unwrap_or_else(|| {
            if deck.commander.is_empty() {
                by_folder.or(by_type).unwrap_or(Kind::Duel)
            } else {
                by_type.filter(leading).or(by_folder.filter(leading)).unwrap_or(Kind::Commander)
            }
        });
        let kind = if kind == Kind::FreeForAll { Kind::Duel } else { kind };
        let format = if kind.commander() { String::new() } else { deck.meta("Format").unwrap_or("Any").to_owned() };
        let meta =
            deck.meta.into_iter().filter(|(k, _)| !["Game", "Format", "Deck Type"].contains(&k.as_str())).collect();
        Self {
            id,
            name: deck.name,
            kind: kind.key().to_owned(),
            format,
            main: deck.main,
            side: deck.sideboard,
            commander: deck.commander,
            meta,
            extra: deck.extra,
            planes: deck.planes,
            limited: false,
            cube: false,
        }
    }

    /// The deck as a file has it. Forge reads `Deck Type`; RustyForge also writes its game and format.
    pub fn deck(&self) -> Deck {
        let kind = self.kind();
        let mut deck = Deck {
            name: self.name.trim().to_owned(),
            main: self.main.clone(),
            sideboard: self.side.clone(),
            commander: if kind.commander() { self.commander.clone() } else { Vec::new() },
            extra: self.extra.clone(),
            planes: self.planes.clone(),
            meta: self.meta.clone(),
        };
        if self.cube {
            return deck;
        }
        let forge_type = match kind {
            Kind::Duel | Kind::FreeForAll => "Constructed",
            Kind::Brawl => "Brawl",
            Kind::Oathbreaker => "Oathbreaker",
            Kind::TinyLeaders => "TinyLeaders",
            Kind::Commander | Kind::DuelCommander => "Commander",
        };
        deck.set_meta("Deck Type", Some(forge_type));
        deck.set_meta("Game", Some(kind.key()));
        let format =
            (!kind.commander() && !self.format.is_empty() && self.format != "Any").then_some(self.format.as_str());
        deck.set_meta("Format", format);
        deck
    }

    /// Whether it may be saved where it came from: only RustyForge's own decks may.
    pub fn read_only(&self) -> bool {
        self.id.as_deref().is_some_and(|id| !id.starts_with("own:"))
    }
}

/// The constructed formats a deck is sorted under when it does not say, the most restrictive first.
const NARROWEST: [&str; 6] = ["Standard", "Pioneer", "Pauper", "Modern", "Legacy", "Vintage"];

/// The format a deck is filed under: its game for a Commander deck (`Commander`, `Brawl`, ...); for a constructed
/// deck the format it was saved with, else the most restrictive one whose cards it keeps to, else `Other`.
pub fn format_of(deck: &Deck, id: &str, cards: &crate::cards::Cards, formats: &crate::formats::Formats) -> String {
    let draft = Draft::of(deck.clone(), Some(id.to_owned()));
    let kind = draft.kind();
    if kind.commander() {
        return kind.name().to_owned();
    }
    if !draft.format.is_empty() && draft.format != "Any" {
        return draft.format;
    }
    let all: Vec<&Line> = deck.all().collect();
    if all.is_empty() {
        return "Other".into();
    }
    NARROWEST
        .iter()
        .find(|f| formats.get(f).is_some_and(|f| all.iter().all(|l| f.allows(cards, &l.name))))
        .map_or_else(|| "Other".to_owned(), |f| (*f).to_owned())
}

/// The folder of RustyForge's decks a deck is saved in: its format, or its game for a Commander deck.
pub fn folder_of(d: &Draft) -> String {
    let kind = d.kind();
    if kind.commander() {
        return kind.name().to_owned();
    }
    if d.format.is_empty() || d.format == "Any" { "Constructed".to_owned() } else { d.format.clone() }
}

/// Opens a deck by its id, or a new one (`new:duel:Modern`, `new:commander`).
pub fn open(world: &World, id: &str) -> Result<Draft, String> {
    if let Some(rest) = id.strip_prefix("new:") {
        let (kind, format) = rest.split_once(':').unwrap_or((rest, "Any"));
        return Ok(Draft::new(Kind::from_key(kind).unwrap_or(Kind::Duel), format));
    }
    let (source, path) = id.split_once(':').ok_or("No such deck")?;
    let source = Source::from_key(source).ok_or("No such deck")?;
    let deck = world.folders.read(source, path)?;
    Ok(Draft::of(deck, Some(id.to_owned())))
}

/// The printing a line shows: its own, else the card's default.
pub fn printing<'a>(ix: &'a Index, line: &Line) -> Option<&'a Printing> {
    let own = line.set.as_deref().and_then(|set| ix.printings.find(&line.name, set, line.art.as_deref()));
    own.or_else(|| {
        let it = ix.get(&line.name)?;
        it.printings.get(ix.default_of(it))
    })
}

/// How many command-zone places the deck has, and what each is for.
fn slots(world: &World, d: &Draft) -> Vec<&'static str> {
    let kind = d.kind();
    if !kind.commander() {
        return Vec::new();
    }
    if kind == Kind::Oathbreaker {
        return vec!["oathbreaker", "signature spell"];
    }
    let first = d.commander.first().and_then(|l| world.cards.get(&l.name));
    match first {
        Some(c) if c.can_be_partner() || d.commander.len() > 1 => {
            let background = c.has_keyword("Choose a Background");
            vec!["commander", if background { "background" } else { "partner" }]
        }
        _ => vec!["commander"],
    }
}

/// What is wrong with a card of the deck for its game, in a few words; `None` if nothing.
fn mark(
    world: &World,
    ix: &Index,
    d: &Draft,
    line: &Line,
    place: &str,
    copies: &HashMap<String, usize>,
    identity: Option<u8>,
) -> Option<String> {
    let kind = d.kind();
    let Some(card) = world.cards.get(&line.name) else { return Some("no such card".into()) };
    let item = ix.get(&line.name)?;
    if d.limited {
        return None;
    }
    let n = copies.get(&line.name.to_lowercase()).copied().unwrap_or(0);
    let rules = kind.rules();
    if kind.commander() {
        if place == "commander" {
            let slot = d.commander.iter().position(|l| l == line).unwrap_or(0);
            let ok = match (kind, slot) {
                (Kind::Oathbreaker, 0) => card.can_be_oathbreaker(),
                (Kind::Oathbreaker, _) => card.can_be_signature_spell(),
                _ => rules.legal_commander(card, &world.formats),
            };
            if !ok {
                return Some(
                    if kind == Kind::Oathbreaker && slot > 0 { "not a signature spell" } else { "can't lead the deck" }
                        .into(),
                );
            }
        }
        if !rules.legal_card(card, &world.cards, &world.formats) {
            let fname = rules.format.unwrap_or(kind.name());
            let banned = rules.format.and_then(|f| world.formats.get(f)).is_some_and(|f| f.banned.contains(&card.name));
            return Some(format!("{} in {fname}", if banned { "banned" } else { "not legal" }));
        }
        if let Some(id) = identity
            && item.identity & !id != 0
            && !(place == "commander" && kind != Kind::Oathbreaker)
        {
            return Some("outside the commander's colours".into());
        }
        if n > 1 && !card.any_number() && card.deck_limit().is_none_or(|l| n > l) {
            return Some("more than one".into());
        }
        return None;
    }
    if d.format != "Any" && !d.format.is_empty() {
        match ix.legality(item, &d.format).or_else(|| {
            let f = world.formats.get(&d.format)?;
            Some(if f.banned.contains(&card.name) {
                Legal::Banned
            } else if f.allows(&world.cards, &card.name) {
                Legal::Yes
            } else {
                Legal::No
            })
        }) {
            Some(Legal::Banned) => return Some(format!("banned in {}", d.format)),
            Some(Legal::No) => return Some(format!("not legal in {}", d.format)),
            Some(Legal::Restricted) if n > 1 => return Some(format!("restricted in {}", d.format)),
            _ => {}
        }
    }
    let most = if card.any_number() { usize::MAX } else { card.deck_limit().unwrap_or(rules.copies) };
    (n > most).then(|| format!("more than {most}"))
}

/// What the builder shows of a deck: its cards with their printings and what is wrong with each, its count, its
/// colours, the command zone's places, what Forge would say is wrong with it, and its bracket.
pub fn check(world: &World, ix: &Index, d: &Draft) -> Value {
    let kind = d.kind();
    let mut copies: HashMap<String, usize> = HashMap::new();
    let counted = d.main.iter().chain(&d.side).chain(if kind.commander() { &d.commander[..] } else { &[] });
    for l in counted {
        *copies.entry(l.name.to_lowercase()).or_default() += l.count;
    }
    let identity = if kind.commander() && !d.commander.is_empty() {
        let leaders = if kind == Kind::Oathbreaker { &d.commander[..1] } else { &d.commander[..] };
        Some(leaders.iter().filter_map(|l| ix.get(&l.name)).fold(0u8, |c, it| c | it.identity))
    } else {
        None
    };
    let lines = |place: &str, list: &[Line]| -> Vec<Value> {
        list.iter()
            .map(|l| {
                let item = ix.get(&l.name);
                let mut v = match item {
                    Some(it) => ix.card_json(it, printing(ix, l)),
                    None => json!({ "name": l.name, "img": format!("c|{}|", l.name), "kind": "other", "mv": 0, "playable": false }),
                };
                v["count"] = json!(l.count);
                v["own"] = json!(l.set.clone());
                v["art"] = json!(l.art.clone());
                v["bad"] = json!(mark(world, ix, d, l, place, &copies, identity));
                v["makes"] = json!(crate::stats::makes(world, &l.name));
                v
            })
            .collect()
    };
    let main = lines("main", &d.main);
    let side = lines("side", &d.side);
    let commander = if kind.commander() { lines("commander", &d.commander) } else { Vec::new() };
    let mut shards: HashMap<char, usize> = HashMap::new();
    for l in &d.main {
        if let Some(cost) = ix.get(&l.name).and_then(|it| it.cost.as_deref()) {
            for c in cost.chars().filter(|c| "WUBRG".contains(*c)) {
                *shards.entry(c).or_default() += l.count;
            }
        }
    }
    let shards: Vec<Value> =
        "WUBRG".chars().filter_map(|c| shards.get(&c).map(|n| json!([c.to_string(), n]))).collect();
    let deck = d.deck();
    let format = if kind.commander() { None } else { world.format(&d.format) };
    let problem = if d.limited { None } else { formats::check(kind, format, &deck, &world.cards, &world.formats) };
    let rules = kind.rules();
    let places = slots(world, d);
    let target = if d.limited { 40 } else { rules.main.0 }
        + match kind {
            Kind::Oathbreaker => 2,
            k if k.commander() => 1,
            _ => 0,
        };
    let count = d.main.iter().map(|l| l.count).sum::<usize>()
        + if kind.commander() { d.commander.iter().map(|l| l.count).sum() } else { 0 };
    let bracket = (kind == Kind::Commander).then(|| {
        let names: HashSet<String> = d
            .main
            .iter()
            .chain(&d.commander)
            .flat_map(|l| {
                let mut all = vec![l.name.to_lowercase()];
                all.extend(l.name.split(" // ").map(str::to_lowercase));
                all
            })
            .collect();
        let proper = |n: &str| -> String {
            n.split(" + ")
                .map(|x| ix.get(x).map_or_else(|| x.to_owned(), |it| it.name.clone()))
                .collect::<Vec<_>>()
                .join(" + ")
        };
        let why: Vec<String> = world.brackets.reasons(&names).iter().map(|n| proper(n)).collect();
        json!({ "n": world.brackets.bracket(&names), "why": why })
    });
    json!({
        "main": main,
        "side": side,
        "commander": commander,
        "count": count,
        "target": target,
        "shards": shards,
        "identity": identity.map(|i| crate::decks::letters(rf_cards::mana::Colors(i))),
        "slots": places,
        "problem": problem,
        "bracket": bracket,
        "readOnly": d.read_only(),
    })
}

/// A card looked at closely: its text, every printing, and where it may be played.
pub fn detail(ix: &Index, name: &str) -> Option<Value> {
    let item = ix.get(name)?;
    let mut v = ix.card_json(item, None);
    v["text"] = json!(item.text);
    let printings: Vec<Value> = item
        .printings
        .iter()
        .map(|p| {
            let e = ix.printings.edition(p);
            json!({
                "set": e.code,
                "setName": e.name,
                "number": p.number,
                "year": e.year(),
                "rarity": p.rarity.to_string(),
                "artist": p.artist,
                "img": format!("c|{}||{}|[{}]", item.name, e.code, p.number),
            })
        })
        .collect();
    v["printings"] = json!(printings);
    v["default"] = json!(ix.default_of(item));
    let formats: Vec<Value> =
        ix.shown_formats(item).into_iter().map(|(f, l)| json!({ "name": f, "legal": l.word() })).collect();
    v["formats"] = json!(formats);
    Some(v)
}

/// The Oracle text of the card or token that a picture shows, by what the window asks the picture with (`Want`): all
/// its faces, the one that is shown first. `None` if it has no text.
pub fn text(library: &rf_engine::Library, img: &str) -> Option<String> {
    let want = crate::pics::Want::parse(img)?;
    let token = |name: &str| library.tokens.values().find(|e| e.card.name().eq_ignore_ascii_case(name));
    let entry = if want.token {
        library.tokens.get(&want.name)
    } else {
        library.cards.get(&want.name).or_else(|| token(&want.name))
    }?;
    let mut faces: Vec<_> = entry.card.faces.iter().map(|(_, f)| f.oracle.replace("\\n", "\n")).collect();
    if want.face == "back" && faces.len() > 1 {
        faces.rotate_left(1);
    }
    faces.retain(|t| !t.trim().is_empty());
    (!faces.is_empty()).then(|| faces.join("\n//\n"))
}

/// A deck as the players may look it up when decklists are public: its commanders and main deck, one entry for each
/// name with how many there are (`count`). The sideboard is nobody else's.
pub fn list(world: &World, deck: &Deck) -> Value {
    let ix = world.index();
    let cards = |lines: &[Line]| -> Vec<Value> {
        let mut out: Vec<(String, Value, usize)> = Vec::new();
        for l in lines {
            let name = l.name.to_lowercase();
            if let Some(had) = out.iter_mut().find(|(n, _, _)| *n == name) {
                had.2 += l.count;
                continue;
            }
            let card = match ix.get(&l.name) {
                Some(it) => ix.card_json(it, printing(ix, l)),
                None => json!({ "name": l.name, "img": format!("c|{}|", l.name), "types": "", "colors": "", "mv": 0 }),
            };
            out.push((name, card, l.count));
        }
        out.into_iter()
            .map(|(_, mut card, n)| {
                card["count"] = json!(n);
                card
            })
            .collect()
    };
    json!({ "commander": cards(&deck.commander), "main": cards(&deck.main) })
}

/// A file name for a deck name, in RustyForge's folder, that no other deck has.
fn file_for(dir: &Path, name: &str) -> String {
    let base: String =
        name.chars().filter(|c| c.is_alphanumeric() || " -_'(),".contains(*c)).collect::<String>().trim().to_owned();
    let base = if base.is_empty() { "Deck".to_owned() } else { base };
    let mut file = format!("{base}.dck");
    let mut n = 2;
    while dir.join(&file).exists() {
        file = format!("{base} ({n}).dck");
        n += 1;
    }
    file
}

/// Saves a deck into RustyForge's folder: over itself if it came from there, else as a new file. Its id.
pub fn save(world: &World, d: &Draft) -> Result<String, String> {
    let id = save_in(&world.folders.own(), d)?;
    world.read_decks();
    Ok(id)
}

/// Writes a file the safe way: a part file first, then the rename, so that a file is never half written.
pub fn write_safely(file: &Path, text: &str) -> Result<(), String> {
    let part = file.with_extension("part");
    std::fs::write(&part, text).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, file).map_err(|e| format!("{}: {e}", file.display()))
}

/// Saves a deck into a folder, as `save` does: in the subfolder of its format (`Modern/Burn.dck`). A deck of
/// RustyForge's that changed format moves to the new subfolder; a subfolder the player made stays where it is.
pub fn save_in(dir: &Path, d: &Draft) -> Result<String, String> {
    let own =
        d.id.as_deref()
            .and_then(|id| id.strip_prefix("own:"))
            .filter(|p| !p.split(['/', '\\']).any(|x| x == ".." || x.is_empty()))
            .filter(|p| dir.join(p).exists());
    let folder = folder_of(d);
    let known = ["Constructed", "Commander", "Brawl", "Oathbreaker", "Tiny Leaders", "Duel Commander"];
    let path = match own {
        Some(p) => {
            let (parent, _) = p.rsplit_once('/').unwrap_or(("", p));
            // a deck in a folder of formats that now has another format moves; one in the player's own stays
            let ours = parent.is_empty() || known.contains(&parent) || crate::search::SHOWN_FORMATS.contains(&parent);
            if !ours || parent == folder {
                p.to_owned()
            } else {
                let file = file_for(&dir.join(&folder), &d.name);
                format!("{folder}/{file}")
            }
        }
        None => format!("{folder}/{}", file_for(&dir.join(&folder), &d.name)),
    };
    let file = dir.join(&path);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    write_safely(&file, &d.deck().text())?;
    if let Some(old) = own
        && old != path
    {
        let _ = std::fs::remove_file(dir.join(old));
    }
    Ok(format!("own:{path}"))
}

/// What takes a file out of the way: the system's Trash in the app, a folder of the tests' in the tests.
pub type Remove<'a> = &'a dyn Fn(&Path) -> Result<(), String>;

/// Moves a file to the system's Trash, where the person can take it back. On a Mac through the file manager, so that
/// Finder is not asked.
pub fn to_trash(file: &Path) -> Result<(), String> {
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut ctx = trash::TrashContext::default();
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        ctx.set_delete_method(DeleteMethod::NsFileManager);
    }
    ctx.delete(file).map_err(|e| format!("{}: {e}", file.display()))
}

/// The `.dck` file that a path under a folder names, if it is one plain file that is really in the folder: no `..`,
/// no absolute path, no link in the way.
pub fn file_inside(dir: &Path, path: &str) -> Result<PathBuf, String> {
    let bad = path.is_empty()
        || path.starts_with(['/', '\\'])
        || path.contains('\0')
        || path.split(['/', '\\']).any(|p| p.is_empty() || p == "." || p == "..")
        || !Path::new(path).extension().is_some_and(|x| x.eq_ignore_ascii_case("dck"));
    if bad {
        return Err(format!("No deck at {path}"));
    }
    let file = dir.join(path);
    let plain = file.symlink_metadata().is_ok_and(|m| m.is_file());
    let inside = match (file.canonicalize(), dir.canonicalize()) {
        (Ok(f), Ok(d)) => f.starts_with(d),
        _ => false,
    };
    if !plain || !inside {
        return Err(format!("No deck at {path}"));
    }
    Ok(file)
}

/// Takes one deck of RustyForge's folder (`own:Modern/Burn.dck`) out of it; nothing else is touched.
pub fn delete_in(dir: &Path, id: &str, remove: Remove) -> Result<(), String> {
    let path = id.strip_prefix("own:").ok_or("Only your own decks can be deleted")?;
    remove(&file_inside(dir, path)?)
}

/// Deletes one of the person's own decks and reads the decks again.
pub fn delete(world: &World, id: &str, remove: Remove) -> Result<(), String> {
    let done = delete_in(&world.folders.own(), id, remove);
    world.read_decks();
    done
}
