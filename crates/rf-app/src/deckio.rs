//! Decks to and from other programs' text: MTG Arena, Moxfield, MTGO (a list, or a `.dek` file) and Forge's `.dck`.
//! Which one a text is, is found from the text itself. Lines are read as Forge's `DeckRecognizer` reads them, so
//! everything it takes is taken here too (XMage's `SB:` and `[SET:123]`, MTGGoldfish's `<123> [SET]`, `4x`, foil
//! marks, `//` comments, a single slash in split cards); and also `.dek` XML and the blank line before an MTGO
//! sideboard, which Forge's importer does not know.

use regex::Regex;
use std::sync::OnceLock;

use crate::decks::{Deck, Line};
use crate::printings::{Printing, Printings};
use crate::search::{Index, nearest};

/// Where a text came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Arena,
    Moxfield,
    MtgoText,
    MtgoDek,
    ForgeDck,
    /// A list with a header line and a row for each card: CubeCobra's export.
    Csv,
}

impl Style {
    pub fn name(self) -> &'static str {
        match self {
            Self::Arena => "Arena list",
            Self::Moxfield => "Moxfield list",
            Self::MtgoText => "MTGO list",
            Self::MtgoDek => "MTGO .dek file",
            Self::ForgeDck => "Forge .dck file",
            Self::Csv => "CSV list",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Arena => "arena",
            Self::Moxfield => "moxfield",
            Self::MtgoText => "mtgo",
            Self::MtgoDek => "dek",
            Self::ForgeDck => "dck",
            Self::Csv => "csv",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        [Self::Arena, Self::Moxfield, Self::MtgoText, Self::MtgoDek, Self::ForgeDck, Self::Csv]
            .into_iter()
            .find(|s| s.key() == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Main,
    Side,
    Commander,
    /// Maybeboards, tokens and the like, which are not part of the deck.
    Skip,
}

/// What a line is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Blank,
    Header(Section),
    Name(String),
    Card { count: usize, name: String, set: Option<String>, number: Option<String>, section: Section },
    Comment,
    Unknown,
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).unwrap_or_else(|e| panic!("{pattern}: {e}")))
}

/// Which program wrote it.
pub fn detect(text: &str) -> Style {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    if t.starts_with("<?xml") || (t.contains("<Deck") && t.contains("<Cards")) {
        return Style::MtgoDek;
    }
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    if lines.iter().find(|l| !l.is_empty()).is_some_and(|l| csv_columns(l).is_some()) {
        return Style::Csv;
    }
    let forge = |l: &&str| {
        let l = l.to_ascii_lowercase();
        ["[metadata]", "[main]", "[sideboard]", "[commander]"].contains(&l.as_str())
    };
    if lines.iter().any(forge) {
        return Style::ForgeDck;
    }
    let moxfield_head = |l: &&str| {
        ["SIDEBOARD:", "COMMANDER:", "COMPANION:", "MAYBEBOARD:", "COMMANDERS:", "TOKENS:"]
            .contains(&l.to_ascii_uppercase().as_str())
            && l.ends_with(':')
            && l.chars().any(|c| c.is_ascii_uppercase())
            && !l.chars().any(|c| c.is_ascii_lowercase())
    };
    if lines.iter().any(moxfield_head)
        || lines.iter().any(|l| l.ends_with("*F*") || l.ends_with("*E*") || l.contains(" *F* "))
    {
        return Style::Moxfield;
    }
    let arena_head = |l: &&str| ["Deck", "Sideboard", "Commander", "Companion", "About"].contains(l);
    static SET_NUM: OnceLock<Regex> = OnceLock::new();
    let set_num = re(&SET_NUM, r"^\d+x?\s+.+\s\([A-Za-z0-9_]{2,7}\)\s+\S+$");
    if lines.iter().any(arena_head) || lines.iter().any(|l| set_num.is_match(l)) {
        return Style::Arena;
    }
    Style::MtgoText
}

/// The cells of a line of a CSV file: commas split them unless they are in quotes, where `""` is a quote.
fn csv_cells(line: &str) -> Vec<String> {
    let (mut cells, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.trim_end_matches(['\r', '\n']).chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => cells.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    cells.push(cell);
    cells
}

/// Where a CSV file keeps what a cube wants of a card, if its first line is a header that names the cards:
/// the name, the edition, the collector number and the maybeboard mark.
fn csv_columns(header: &str) -> Option<[Option<usize>; 4]> {
    let cells: Vec<String> =
        csv_cells(header.trim_start_matches('\u{feff}')).iter().map(|c| c.trim().to_lowercase()).collect();
    let at = |names: &[&str]| cells.iter().position(|c| names.contains(&c.as_str()));
    let name = at(&["name", "card name", "card"])?;
    let others = cells.len() > 1
        && cells.iter().any(|c| ["set", "cmc", "type", "color", "collector number", "rarity"].contains(&c.as_str()));
    others.then(|| [Some(name), at(&["set", "edition"]), at(&["collector number", "number"]), at(&["maybeboard"])])
}

/// Reads CubeCobra's CSV: a card for each row. Cards of the maybeboard are left out.
fn read_csv(text: &str) -> Vec<(String, What)> {
    let mut out = Vec::new();
    let mut columns = None;
    for raw in text.lines() {
        if raw.trim().is_empty() {
            out.push((raw.to_owned(), What::Blank));
            continue;
        }
        let Some(cols) = columns else {
            columns = csv_columns(raw);
            out.push((raw.to_owned(), if columns.is_some() { What::Header(Section::Skip) } else { What::Unknown }));
            continue;
        };
        let cells = csv_cells(raw);
        let cell = |i: Option<usize>| i.and_then(|i| cells.get(i)).map(|c| c.trim()).filter(|c| !c.is_empty());
        let Some(name) = cell(cols[0]) else {
            out.push((raw.to_owned(), What::Unknown));
            continue;
        };
        let maybe = cell(cols[3]).is_some_and(|m| m.eq_ignore_ascii_case("true"));
        out.push((
            raw.to_owned(),
            What::Card {
                count: 1,
                name: one_slash(name),
                set: cell(cols[1]).map(str::to_uppercase),
                number: cell(cols[2]).map(str::to_owned),
                section: if maybe { Section::Skip } else { Section::Main },
            },
        ));
    }
    out
}

/// Some sites write a split card with one slash.
fn one_slash(name: &str) -> String {
    let name = name.trim().trim_end_matches('+').to_owned();
    if name.contains('/') && !name.contains("//") && !name.contains("Summon:") {
        name.splitn(2, '/').map(str::trim).collect::<Vec<_>>().join(" // ")
    } else {
        name
    }
}

/// The section a heading names, if the line is one: `Sideboard`, `// Sideboard`, `SIDEBOARD:`, `Sideboard (15)`,
/// `[Main]`. Java: `DeckRecognizer.isDeckSectionName`.
fn heading(line: &str) -> Option<Section> {
    let l = line.trim_start_matches(|c: char| !c.is_alphabetic());
    let l = l.split(" (").next().unwrap_or(l);
    let l = l.trim_end_matches(|c: char| !c.is_alphabetic()).to_lowercase();
    Some(match l.as_str() {
        "side" | "sideboard" | "sb" | "companion" => Section::Side,
        "main" | "mainboard" | "maindeck" | "main deck" | "deck" | "card" | "cards" => Section::Main,
        "commander" | "commanders" => Section::Commander,
        "maybeboard" | "maybe" | "considering" | "tokens" | "about" | "attractions" | "contraptions" | "schemes"
        | "planes" | "avatar" | "dungeon" | "stickers" => Section::Skip,
        _ => return None,
    })
}

/// Headings some sites put between kinds of card: `Creatures (20)`, `Lands`, `Instants`.
fn type_heading(line: &str) -> bool {
    let l = line.trim_start_matches(|c: char| !c.is_alphabetic());
    let l = l.split(" (").next().unwrap_or(l).split(':').next().unwrap_or(l);
    let l = l.trim().to_lowercase();
    [
        "creature",
        "creatures",
        "land",
        "lands",
        "instant",
        "instants",
        "sorcery",
        "sorceries",
        "artifact",
        "artifacts",
        "enchantment",
        "enchantments",
        "planeswalker",
        "planeswalkers",
        "spell",
        "spells",
        "other spells",
        "battle",
        "battles",
        "mana",
        "aura",
        "auras",
    ]
    .contains(&l.as_str())
}

/// A deck's name in a line: `Name=Burn`, `Name: Burn`, `Deck: Burn`, `// Name: Burn`. Java: `REX_DECK_NAME`.
fn name_line(line: &str) -> Option<String> {
    static NAME: OnceLock<Regex> = OnceLock::new();
    let r = re(&NAME, r"(?i)^(?://\s*)?(?:deck|name\s?)(?::|=)\s*(.+?)\s*$");
    r.captures(line).map(|c| c[1].to_owned())
}

/// A card line read: how many, the name, the edition and collector number it names, and its own section (`SB:`).
type CardLine = (usize, String, Option<String>, Option<String>, Option<Section>);

/// One card line, as Forge's `DeckRecognizer` patterns read it.
fn card_line(line: &str) -> Option<CardLine> {
    static SECTION: OnceLock<Regex> = OnceLock::new();
    static COUNT: OnceLock<Regex> = OnceLock::new();
    static XMAGE: OnceLock<Regex> = OnceLock::new();
    static GOLDFISH: OnceLock<Regex> = OnceLock::new();
    static ARENA: OnceLock<Regex> = OnceLock::new();
    static BRACKET: OnceLock<Regex> = OnceLock::new();
    static PIPE: OnceLock<Regex> = OnceLock::new();
    static SET_FIRST: OnceLock<Regex> = OnceLock::new();
    let mut l = line.trim().replace('\u{2019}', "'");
    let mut section = None;
    if let Some(c) = re(&SECTION, r"^(MB|SB|CM)\s*:\s*").captures(&l) {
        section = Some(match &c[1] {
            "SB" => Section::Side,
            "CM" => Section::Commander,
            _ => Section::Main,
        });
        l = l[c[0].len()..].to_owned();
    }
    // Deckstats marks the commander after the name
    if let Some(rest) = l.strip_suffix("#!Commander") {
        section = Some(Section::Commander);
        l = rest.trim().to_owned();
    }
    // foil marks and tags at the end
    for mark in ["*F*", "*E*", "(F)"] {
        if let Some(rest) = l.trim_end().strip_suffix(mark) {
            l = rest.trim_end().to_owned();
        }
    }
    while let Some(i) = l.rfind(" #") {
        if l[i + 2..].contains(' ') {
            break;
        }
        l.truncate(i);
    }
    let (count, rest) = match re(&COUNT, r"^(\d{1,3})x?\s+").captures(&l) {
        Some(c) => (c[1].parse().ok()?, l[c[0].len()..].to_owned()),
        None => (1, l.clone()),
    };
    let rest = rest.trim();
    if rest.is_empty() {
        return None;
    }
    let (name, set, number) = if let Some(c) = re(&XMAGE, r"^\[([A-Za-z0-9_]{2,7}):([^\]]+)\]\s+(.+)$").captures(rest) {
        (c[3].to_owned(), Some(c[1].to_owned()), Some(c[2].to_owned()))
    } else if let Some(c) = re(&GOLDFISH, r"^(.+?)\s+<([^>]+)>\s*[\[\(\{]([A-Za-z0-9_]{2,7})[\]\)\}]$").captures(rest) {
        (c[1].to_owned(), Some(c[3].to_owned()), Some(c[2].to_owned()))
    } else if let Some(c) = re(&ARENA, r"^(.+?)\s+[\(\[\{]([A-Za-z0-9_]{2,7})[\)\]\}](?:\s+(\S+))?$").captures(rest) {
        (c[1].to_owned(), Some(c[2].to_owned()), c.get(3).map(|m| m.as_str().to_owned()))
    } else if let Some(c) = re(&BRACKET, r"^(.+?)\s+\[([A-Za-z0-9_]{2,7})\]$").captures(rest) {
        (c[1].to_owned(), Some(c[2].to_owned()), None)
    } else if let Some(c) = re(&PIPE, r"^([^|]+)\|([A-Za-z0-9_]{2,7})(?:\|(.+))?$").captures(rest) {
        (c[1].to_owned(), Some(c[2].to_owned()), c.get(3).map(|m| m.as_str().to_owned()))
    } else if let Some(c) = re(&SET_FIRST, r"^[\(\[\{]([A-Za-z0-9_]{2,7})[\)\]\}]\s*(.+)$").captures(rest) {
        (c[2].to_owned(), Some(c[1].to_owned()), None)
    } else {
        (rest.to_owned(), None, None)
    };
    Some((count, one_slash(&name), set, number, section))
}

/// Reads the lines of a text in a style; the card names are not checked yet.
pub fn read(text: &str, style: Style) -> Vec<(String, What)> {
    read_in(text, style, false)
}

/// The same; for a cube, a blank line does not start a sideboard (a list of names has them between its groups).
pub fn read_in(text: &str, style: Style, cube: bool) -> Vec<(String, What)> {
    match style {
        Style::MtgoDek => return read_dek(text),
        Style::Csv => return read_csv(text),
        _ => {}
    }
    let all: Vec<&str> = text.lines().collect();
    // a list without headings has its sideboard after a blank line (MTGO, MTGGoldfish, an Arena list without them)
    let headed = all.iter().any(|l| heading(l.trim()).is_some() || l.trim().starts_with("SB:"));
    let mut section = Section::Main;
    let mut cards_seen = false;
    let mut about = false;
    let mut out = Vec::new();
    for raw in all {
        let line = raw.trim();
        if line.is_empty() {
            if !headed && cards_seen && style != Style::ForgeDck && !cube {
                section = Section::Side;
            }
            about = false;
            out.push((raw.to_owned(), What::Blank));
            continue;
        }
        if style == Style::ForgeDck {
            if let Some(h) = line.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
                let s = match h.to_lowercase().as_str() {
                    "main" => Section::Main,
                    "sideboard" => Section::Side,
                    "commander" => Section::Commander,
                    _ => Section::Skip,
                };
                section = s;
                out.push((raw.to_owned(), What::Header(s)));
                continue;
            }
            if let Some(name) = line.strip_prefix("Name=") {
                out.push((raw.to_owned(), What::Name(name.trim().to_owned())));
                continue;
            }
            if section == Section::Skip || line.contains('=') {
                out.push((raw.to_owned(), What::Comment));
                continue;
            }
        }
        if let Some(h) = heading(line) {
            about = line.eq_ignore_ascii_case("about");
            section = h;
            out.push((raw.to_owned(), What::Header(h)));
            continue;
        }
        if about && let Some(name) = line.strip_prefix("Name ") {
            out.push((raw.to_owned(), What::Name(name.trim().to_owned())));
            continue;
        }
        if let Some(name) = name_line(line) {
            out.push((raw.to_owned(), What::Name(name)));
            continue;
        }
        if line.starts_with("//") || line.starts_with('#') || type_heading(line) {
            out.push((raw.to_owned(), What::Comment));
            continue;
        }
        match card_line(line) {
            Some((count, name, set, number, own)) => {
                cards_seen = true;
                let section = own.unwrap_or(section);
                out.push((raw.to_owned(), What::Card { count, name, set, number, section }));
            }
            None => out.push((raw.to_owned(), What::Unknown)),
        }
    }
    out
}

/// MTGO's `.dek`: `<Cards CatID="..." Quantity="4" Sideboard="false" Name="Lightning Bolt" />`.
fn read_dek(text: &str) -> Vec<(String, What)> {
    static ATTR: OnceLock<Regex> = OnceLock::new();
    let attr = re(&ATTR, r#"(\w+)="([^"]*)""#);
    let unescape = |s: &str| {
        s.replace("&amp;", "&").replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">")
    };
    text.lines()
        .map(|raw| {
            let line = raw.trim();
            if line.is_empty() {
                return (raw.to_owned(), What::Blank);
            }
            if !line.starts_with("<Cards") {
                return (raw.to_owned(), What::Comment);
            }
            let get = |k: &str| attr.captures_iter(line).find(|c| &c[1] == k).map(|c| unescape(&c[2]));
            let count = get("Quantity").and_then(|q| q.parse().ok()).unwrap_or(1);
            let side = get("Sideboard").is_some_and(|s| s.eq_ignore_ascii_case("true"));
            let what = match get("Name") {
                Some(name) => What::Card {
                    count,
                    name: name.replace('/', " // ").replace("  //  ", " // ").replace(" //  // ", " // "),
                    set: None,
                    number: None,
                    section: if side { Section::Side } else { Section::Main },
                },
                None => What::Unknown,
            };
            (raw.to_owned(), what)
        })
        .collect()
}

/// A line of an import as the window shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub text: String,
    pub what: &'static str,
    /// The card it is, by its proper name.
    pub card: Option<String>,
    /// The nearest name, for a card that is not one.
    pub fix: Option<String>,
}

/// What an import read: the style, the deck's name if it says one, the lines, and the deck.
#[derive(Debug)]
pub struct Imported {
    pub style: Style,
    pub name: Option<String>,
    pub lines: Vec<Shown>,
    pub deck: Deck,
}

/// Reads a text into a deck, against the cards there are. Set codes and collector numbers become the printing
/// where Forge knows the card in that edition; otherwise the line names no printing, and gets the default.
pub fn import(text: &str, ix: &Index, commander_game: bool) -> Imported {
    import_in(text, ix, commander_game, false)
}

/// A cube's list: every card goes in the one list, except those of a sideboard or maybeboard, which are left out.
pub fn import_cube(text: &str, ix: &Index) -> Imported {
    import_in(text, ix, false, true)
}

fn import_in(text: &str, ix: &Index, commander_game: bool, cube: bool) -> Imported {
    let style = detect(text);
    let read = read_in(text, style, cube);
    let mut deck = Deck::default();
    let mut name = None;
    let mut lines = Vec::new();
    for (raw, what) in read {
        let mut shown = Shown { text: raw.trim_end().to_owned(), what: "", card: None, fix: None };
        match what {
            What::Blank => shown.what = "blank",
            What::Header(_) => shown.what = "header",
            What::Comment => shown.what = "comment",
            What::Unknown => shown.what = "unknown",
            What::Name(n) => {
                shown.what = "name";
                name.get_or_insert(n);
            }
            What::Card { count, name: wanted, set, number, section } => {
                // by its own name, or by one that only some printings have, which then says the printing too
                let by = |n: &str| ix.find(n).map(|i| (i, None)).or_else(|| ix.find_other(n));
                let found = by(&wanted).or_else(|| {
                    // Java: `checkDoubleSidedCard`, either half of `A // B`
                    let (a, b) = wanted.split_once("//")?;
                    by(a.trim()).or_else(|| by(b.trim()))
                });
                match found {
                    Some((i, named)) => {
                        let card = ix.items[i].name.clone();
                        shown.what = "card";
                        shown.card = Some(card.clone());
                        let mut line = Line::new(count, &card);
                        let mut printing = named;
                        if let Some(set) = &set {
                            let which = number.as_deref().map(|n| format!("[{n}]"));
                            let p = ix.printings.find(&card, set, which.as_deref()).or_else(|| {
                                // an art index, or a number the edition writes otherwise
                                number.as_deref().and_then(|n| ix.printings.find(&card, set, Some(n)))
                            });
                            let there = |p: &&Printing| ix.printings.find_edition(set) == Some(p.edition);
                            let p = p.or_else(|| {
                                let any = || ix.printings.find(&card, set, None);
                                number.is_none().then(|| named.filter(there).or_else(any)).flatten()
                            });
                            printing = p.or(named);
                        }
                        if let Some(p) = printing {
                            line.set = Some(ix.printings.edition(p).code.clone());
                            line.art = Some(format!("[{}]", p.number));
                        }
                        match section {
                            Section::Main => add(&mut deck.main, line),
                            Section::Commander if cube => add(&mut deck.main, line),
                            Section::Side | Section::Skip if cube => shown.what = "skipped",
                            Section::Side => add(&mut deck.sideboard, line),
                            Section::Commander => add(&mut deck.commander, line),
                            Section::Skip => shown.what = "skipped",
                        }
                    }
                    None => {
                        shown.what = "unknown";
                        let most = (wanted.chars().count() / 5).clamp(2, 4);
                        shown.fix = nearest(ix, &wanted, most);
                    }
                }
            }
        }
        lines.push(shown);
    }
    if commander_game && deck.commander.is_empty() {
        commanders_from_sideboard(&mut deck, ix);
    }
    if let Some(n) = &name {
        deck.name.clone_from(n);
    }
    Imported { style, name, lines, deck }
}

/// A Commander list without a commander heading names its commanders in the sideboard, alone (MTGO).
/// Java: `DeckImportController.checkAndFixCommanderIn`.
fn commanders_from_sideboard(deck: &mut Deck, ix: &Index) {
    let side: usize = deck.sideboard.iter().map(|l| l.count).sum();
    let can_lead = |l: &Line| ix.get(&l.name).is_some_and(|it| it.legendary || it.kind == "planeswalker");
    if (1..=2).contains(&side) && deck.sideboard.iter().all(can_lead) {
        deck.commander = std::mem::take(&mut deck.sideboard);
    }
}

/// Adds a line, or more of a card that is there already in the same printing.
fn add(lines: &mut Vec<Line>, line: Line) {
    match lines.iter_mut().find(|l| l.name == line.name && l.set == line.set && l.art == line.art) {
        Some(l) => l.count += line.count,
        None => lines.push(line),
    }
}

/// The printing a line shows: its own, else the card's default one.
fn printing_of<'a>(l: &Line, ix: &'a Index, printings: &'a Printings) -> Option<(String, String)> {
    let p = match &l.set {
        Some(set) => printings.find(&l.name, set, l.art.as_deref()),
        None => None,
    };
    let p = p.or_else(|| {
        let it = ix.get(&l.name)?;
        it.printings.get(it.default)
    })?;
    Some((printings.edition(p).code.clone(), p.number.clone()))
}

/// A deck as text for another program.
pub fn export(deck: &Deck, style: Style, ix: &Index) -> String {
    let full = |l: &Line| match printing_of(l, ix, &ix.printings) {
        Some((set, number)) => format!("{} {} ({set}) {number}", l.count, l.name),
        None => format!("{} {}", l.count, l.name),
    };
    let short = |l: &Line| format!("{} {}", l.count, l.name);
    let list = |lines: &[Line], f: &dyn Fn(&Line) -> String| lines.iter().map(f).collect::<Vec<_>>().join("\n");
    let mut parts: Vec<String> = Vec::new();
    match style {
        Style::ForgeDck => {
            let mut d = deck.clone();
            for l in d.main.iter_mut().chain(d.sideboard.iter_mut()).chain(d.commander.iter_mut()) {
                if l.set.is_none()
                    && let Some((set, number)) = printing_of(l, ix, &ix.printings)
                {
                    l.set = Some(set);
                    l.art = Some(format!("[{number}]"));
                }
            }
            return d.text();
        }
        Style::MtgoText | Style::MtgoDek | Style::Csv => {
            parts.push(list(&deck.main, &short));
            let side: Vec<Line> = deck.sideboard.iter().chain(&deck.commander).cloned().collect();
            if !side.is_empty() {
                parts.push(list(&side, &short));
            }
        }
        Style::Arena => {
            if !deck.commander.is_empty() {
                parts.push(format!("Commander\n{}", list(&deck.commander, &full)));
            }
            parts.push(format!("Deck\n{}", list(&deck.main, &full)));
            if !deck.sideboard.is_empty() {
                parts.push(format!("Sideboard\n{}", list(&deck.sideboard, &full)));
            }
        }
        Style::Moxfield => {
            parts.push(list(&deck.main, &full));
            if !deck.sideboard.is_empty() {
                parts.push(format!("SIDEBOARD:\n{}", list(&deck.sideboard, &full)));
            }
            if !deck.commander.is_empty() {
                parts.push(format!("COMMANDER:\n{}", list(&deck.commander, &full)));
            }
        }
    }
    parts.join("\n\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    type Read = (usize, String, Option<String>, Option<String>, Section);

    fn cards(text: &str, style: Style) -> Vec<Read> {
        read(text, style)
            .into_iter()
            .filter_map(|(_, w)| match w {
                What::Card { count, name, set, number, section } => Some((count, name, set, number, section)),
                _ => None,
            })
            .collect()
    }

    const ARENA: &str =
        "Deck\n4 Goblin Guide (ZEN) 126\n4 Lightening Bolt (M11) 149\n\nSideboard\n3 Path to Exile (CMD) 25\n";
    const ARENA_CMD: &str = "Commander\n1 Edgar Markov (C17) 36\n\nDeck\n1 Sol Ring (C21) 263\n";
    const MOXFIELD: &str = "4 Lightning Bolt (2X2) 117 *F*\n4 Rift Bolt (TSP) 176\n\nSIDEBOARD:\n2 Rest in Peace (RTR) 18\n\nCOMMANDER:\n1 Edgar Markov (C17) 36\n";
    const MTGO: &str = "4 Goblin Guide\n4 Monastary Swiftspear\n20 Mountain\n\n3 Kor Firewalker\n";
    const DEK: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<Deck xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\">\n  <NetDeckID>0</NetDeckID>\n  <PreconstructedDeckID>0</PreconstructedDeckID>\n  <Cards CatID=\"34465\" Quantity=\"4\" Sideboard=\"false\" Name=\"Lightning Bolt\" Annotation=\"0\" />\n  <Cards CatID=\"1\" Quantity=\"2\" Sideboard=\"true\" Name=\"Fire/Ice\" />\n</Deck>\n";
    const DCK: &str = "[metadata]\nName=Boros Burn\n[Main]\n4 Lightning Bolt|M11|1\n4 Lava Spike|XYZ|1\n[Sideboard]\n2 Rest in Peace|RTR|[18]\n";
    const XMAGE: &str = "4 [M11:149] Lightning Bolt\nSB: 2 [RTR:18] Rest in Peace\n";
    const GOLDFISH: &str =
        "4 Lightning Bolt <149> [M11]\n4x Lava Spike\n// a comment\nCreatures (4)\n4 Goblin Guide (F)\n";

    #[test]
    fn finds_the_style() {
        assert_eq!(detect(ARENA), Style::Arena);
        assert_eq!(detect(ARENA_CMD), Style::Arena);
        assert_eq!(detect(MOXFIELD), Style::Moxfield);
        assert_eq!(detect("4 Lightning Bolt (2X2) 117\n4 Rift Bolt (TSP) 176\n"), Style::Arena);
        assert_eq!(detect(MTGO), Style::MtgoText);
        assert_eq!(detect(DEK), Style::MtgoDek);
        assert_eq!(detect(DCK), Style::ForgeDck);
        assert_eq!(detect(XMAGE), Style::MtgoText);
        assert_eq!(detect(GOLDFISH), Style::MtgoText);
    }

    #[test]
    fn reads_each_style() {
        let a = cards(ARENA, Style::Arena);
        assert_eq!(a[1], (4, "Lightening Bolt".into(), Some("M11".into()), Some("149".into()), Section::Main));
        assert_eq!(a[2].4, Section::Side);
        let c = cards(ARENA_CMD, Style::Arena);
        assert_eq!((c[0].1.as_str(), c[0].4), ("Edgar Markov", Section::Commander));
        assert_eq!(c[1].4, Section::Main);
        let m = cards(MOXFIELD, Style::Moxfield);
        assert_eq!(m[0], (4, "Lightning Bolt".into(), Some("2X2".into()), Some("117".into()), Section::Main));
        assert_eq!((m[2].4, m[3].4), (Section::Side, Section::Commander));
        let o = cards(MTGO, Style::MtgoText);
        assert_eq!(
            o.iter().map(|c| c.4).collect::<Vec<_>>(),
            [Section::Main, Section::Main, Section::Main, Section::Side]
        );
        let d = cards(DEK, Style::MtgoDek);
        assert_eq!(d[0], (4, "Lightning Bolt".into(), None, None, Section::Main));
        assert_eq!((d[1].1.as_str(), d[1].4), ("Fire // Ice", Section::Side));
        let f = cards(DCK, Style::ForgeDck);
        assert_eq!(f[0], (4, "Lightning Bolt".into(), Some("M11".into()), Some("1".into()), Section::Main));
        assert_eq!(f[2], (2, "Rest in Peace".into(), Some("RTR".into()), Some("[18]".into()), Section::Side));
        let x = cards(XMAGE, Style::MtgoText);
        assert_eq!(x[0], (4, "Lightning Bolt".into(), Some("M11".into()), Some("149".into()), Section::Main));
        assert_eq!(x[1], (2, "Rest in Peace".into(), Some("RTR".into()), Some("18".into()), Section::Side));
        let g = read(GOLDFISH, Style::MtgoText);
        assert!(matches!(&g[0].1, What::Card { set: Some(s), number: Some(n), .. } if s == "M11" && n == "149"));
        assert!(matches!(&g[1].1, What::Card { count: 4, name, .. } if name == "Lava Spike"));
        assert_eq!((&g[2].1, &g[3].1), (&What::Comment, &What::Comment));
        assert!(matches!(&g[4].1, What::Card { name, .. } if name == "Goblin Guide"));
        // names and headings
        assert_eq!(name_line("Name=Boros Burn"), Some("Boros Burn".into()));
        assert_eq!(name_line("// Deck: Mono Red"), Some("Mono Red".into()));
        assert_eq!(heading("// Sideboard"), Some(Section::Side));
        assert_eq!(heading("Sideboard (15)"), Some(Section::Side));
        assert_eq!(heading("Lightning Bolt"), None);
    }
}
