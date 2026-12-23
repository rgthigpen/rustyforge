//! Card pictures, got the way Forge gets them: from Scryfall, by edition and collector number, one at a time when a
//! card is first shown, and kept on disk. Java: `ImageFetcher`, `SwingImageFetcher`, `ImageUtil.getScryfallDownloadUrl`
//! and `ScryfallRateLimiter`.
//!
//! Which printing: the edition a deck names for the card, else the newest edition with the card (Forge's default,
//! `CardArtPreference.LATEST_ART_ALL_EDITIONS`). If Scryfall has no picture of that one, older printings are tried,
//! and the picture is kept under the name of the first, so it is not asked for again.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

/// The API, which answers a picture request with a redirect to its picture server. Java: `URL_PIC_SCRYFALL_DOWNLOAD`.
const API: &str = "https://api.scryfall.com/cards/";
/// Scryfall asks for at most ten requests a second to its API. Java: `ScryfallRateLimiter.DEFAULT_INTERVAL_MS`.
const PACE: Duration = Duration::from_millis(100);
/// How long to leave Scryfall alone after it said "too many requests" without saying for how long.
const COOLDOWN: Duration = Duration::from_secs(30);
/// Scryfall wants to know what asks; nothing about the person who plays.
const USER_AGENT: &str = "RustyForge/0.1";
/// How many printings to try for one picture.
const TRIES: usize = 4;

/// The sections of an edition that list cards with collector numbers. Java: `CardEdition.EditionSectionWithCollectorNumbers`.
const SECTIONS: [&str; 21] = [
    "cards",
    "special slot",
    "precon product",
    "borderless",
    "etched",
    "showcase",
    "full art",
    "extended art",
    "alternate art",
    "retro frame",
    "buy a box",
    "promo",
    "prerelease promo",
    "bundle",
    "box topper",
    "jumpstart",
    "rebalanced",
    "eternal",
    "conjured",
    "scheme",
    "printsheets",
];

/// What the window asks a picture of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Want {
    pub token: bool,
    /// Only the picture's art, cropped by Scryfall (`art_crop`), for the fronts of booster packs.
    pub art: bool,
    /// The name of a card, or the script of a token.
    pub name: String,
    /// `""` for a card with one face, else `front` or `back`.
    pub face: String,
    /// A printing asked for by its edition, and in it the art index (`2`) or collector number (`[123]`).
    pub set: Option<(String, String)>,
}

impl Want {
    /// `c|name|face` or `t|script|face`, as the window writes it; `c|name|face|SET|[123]` for one printing. `a|` asks
    /// for the art of a card only.
    pub fn parse(key: &str) -> Option<Self> {
        let mut parts = key.splitn(5, '|');
        let (token, art) = match parts.next()? {
            "c" => (false, false),
            "a" => (false, true),
            "t" => (true, false),
            _ => return None,
        };
        let name = parts.next()?.to_owned();
        let face = parts.next().unwrap_or("").to_owned();
        if name.is_empty() || !matches!(face.as_str(), "" | "front" | "back") {
            return None;
        }
        let set = parts.next().filter(|s| !s.is_empty()).map(|s| (s.to_owned(), parts.next().unwrap_or("").to_owned()));
        Some(Self { token, art, name, face, set })
    }
}

#[derive(Clone, Debug, Default)]
struct Edition {
    code: String,
    /// Other codes that decks use for it. Java: `CardEdition.getCode2` and `getAlias`.
    also: Vec<String>,
    date: String,
    name: String,
    /// Java: `CardEdition.getScryfallCode`, lower case.
    scryfall: String,
    /// Java: `CardEdition.getTokensCode`, lower case.
    tokens: String,
    /// Java: `CardEdition.getCardsLangCode`.
    lang: String,
    /// `Core`, `Expansion`, ...
    kind: String,
}

/// One printing: which edition, and its collector number there.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Print {
    edition: usize,
    number: String,
}

#[derive(Default)]
struct Index {
    editions: Vec<Edition>,
    /// By lower-case card name, the newest first.
    cards: HashMap<String, Vec<Print>>,
    /// By token script, the newest first.
    tokens: HashMap<String, Vec<Print>>,
}

impl Index {
    fn load(res: &Path) -> Self {
        let mut editions = Vec::new();
        let mut lists = Vec::new();
        if let Ok(dir) = std::fs::read_dir(res.join("editions")) {
            for entry in dir.flatten() {
                let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
                let (edition, cards, tokens) = parse_edition(&text);
                if !edition.code.is_empty() {
                    editions.push(edition);
                    lists.push((cards, tokens));
                }
            }
        }
        Self::of(editions, lists)
    }

    #[allow(clippy::type_complexity)]
    fn of(editions: Vec<Edition>, lists: Vec<(Vec<(String, String)>, Vec<(String, String)>)>) -> Self {
        let mut order: Vec<usize> = (0..editions.len()).collect();
        // the newest first. Java: `CardEdition.compareTo`, by date and then by name
        order.sort_by(|a, b| (&editions[*b].date, &editions[*b].name).cmp(&(&editions[*a].date, &editions[*a].name)));
        let mut index = Self { editions, ..Self::default() };
        for e in order {
            let (cards, tokens) = &lists[e];
            for (number, name) in cards {
                let print = Print { edition: e, number: number.clone() };
                index.cards.entry(name.to_lowercase()).or_default().push(print);
            }
            for (number, script) in tokens {
                index.tokens.entry(script.clone()).or_default().push(Print { edition: e, number: number.clone() });
            }
        }
        index
    }

    /// The printings to try for a card, the one a deck names first.
    fn prints(&self, name: &str, wanted: Option<&(String, String)>, rule: crate::printings::Rule) -> Vec<Print> {
        let all = self.cards.get(&name.to_lowercase()).or_else(|| {
            // a card with two halves is listed by its whole name, or by its first half
            let first = name.split(" // ").next()?;
            self.cards.get(&first.to_lowercase())
        });
        let Some(all) = all else { return Vec::new() };
        let mut out = Vec::new();
        if let Some((code, which)) = wanted {
            let named =
                |e: &Edition| e.code.eq_ignore_ascii_case(code) || e.also.iter().any(|a| a.eq_ignore_ascii_case(code));
            let same = all.iter().filter(|p| named(&self.editions[p.edition]));
            // the deck's art index counts the entries of the card in that edition, in the order they are listed
            let mut same: Vec<&Print> = same.collect();
            same.sort_by_key(|p| natural(&p.number));
            let which = which.trim();
            let by_number = |n: &str| same.iter().find(|p| p.number.eq_ignore_ascii_case(n)).copied();
            let found = match which.strip_prefix('[').and_then(|w| w.strip_suffix(']')) {
                Some(n) => by_number(n),
                None => match which.parse::<usize>() {
                    Ok(art) => same.get(art.saturating_sub(1)).copied().or_else(|| by_number(which)),
                    Err(_) => by_number(which),
                },
            };
            if let Some(p) = found.or(same.first().copied()) {
                out.push(p.clone());
            }
        }
        // the newest first, or the oldest; sets sold in boxes before the others unless any set will do
        let regular = |p: &Print| {
            let e = &self.editions[p.edition];
            crate::printings::REGULAR.contains(&e.kind.as_str())
                && !crate::printings::NOT_REGULAR.contains(&e.code.as_str())
        };
        let mut order: Vec<&Print> = if rule.original { all.iter().rev().collect() } else { all.iter().collect() };
        if !rule.any_set {
            order.sort_by_key(|p| !regular(p));
        }
        for p in order {
            if out.len() >= TRIES {
                break;
            }
            if !out.contains(p) && !out.iter().any(|o| o.edition == p.edition) {
                out.push(p.clone());
            }
        }
        out
    }
}

impl Index {
    /// Which of the card's entries in its edition a printing is, by collector number, from 1.
    fn art_of(&self, name: &str, print: &Print) -> usize {
        let all =
            self.cards.get(&name.to_lowercase()).or_else(|| self.cards.get(&name.split(" // ").next()?.to_lowercase()));
        let Some(all) = all else { return 1 };
        let mut same: Vec<&Print> = all.iter().filter(|p| p.edition == print.edition).collect();
        same.sort_by_key(|p| natural(&p.number));
        same.iter().position(|p| *p == print).map_or(1, |i| i + 1)
    }
}

/// Sorts collector numbers as numbers where they are.
fn natural(number: &str) -> (u64, String) {
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    (digits.parse().unwrap_or(u64::MAX), number.to_owned())
}

/// An edition file: what it is, its cards with their collector numbers, and its tokens. Java: `CardEdition.Reader`.
#[allow(clippy::type_complexity)]
fn parse_edition(text: &str) -> (Edition, Vec<(String, String)>, Vec<(String, String)>) {
    let mut edition = Edition::default();
    let (mut scryfall, mut tokens_code, mut lang) = (None, None, None);
    let (mut cards, mut tokens) = (Vec::new(), Vec::new());
    let mut section = String::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[') {
            section = name.trim_end_matches(']').to_ascii_lowercase();
            continue;
        }
        if section == "metadata" {
            if let Some((key, value)) = line.split_once('=') {
                let value = value.trim().to_owned();
                match key.trim().to_ascii_lowercase().as_str() {
                    "code" => edition.code = value,
                    "code2" | "alias" => edition.also.push(value),
                    "date" => edition.date = value,
                    "name" => edition.name = value,
                    "scryfallcode" => scryfall = Some(value),
                    "tokenscode" => tokens_code = Some(value),
                    "cardlang" => lang = Some(value),
                    "type" => edition.kind = value,
                    _ => {}
                }
            }
        } else if section == "tokens" {
            if let Some((number, script)) = numbered(line) {
                tokens.push((number.to_owned(), script.to_owned()));
            }
        } else if SECTIONS.contains(&section.as_str())
            && let Some((number, rest)) = numbered(line)
        {
            // a rarity may come before the name
            let name = match rest.split_once(' ') {
                Some((r, name)) if r.len() == 1 && "SCURML".contains(r) => name,
                _ => rest,
            };
            cards.push((number.to_owned(), name.trim().to_owned()));
        }
    }
    edition.scryfall = scryfall.unwrap_or_else(|| edition.code.clone()).to_lowercase();
    edition.tokens = tokens_code.unwrap_or_else(|| format!("T{}", edition.scryfall)).to_lowercase();
    edition.lang = lang.unwrap_or_else(|| "en".to_owned()).to_lowercase();
    (edition, cards, tokens)
}

/// `12a R Name @Artist ${...}`: the collector number and the rest up to the artist. `None` without a number, which
/// Forge does not ask Scryfall about either (`IPaperCard.NO_COLLECTOR_NUMBER`).
fn numbered(line: &str) -> Option<(&str, &str)> {
    let line = line.split(" ${").next()?;
    let line = line.split(" @").next()?.trim();
    let (number, rest) = line.split_once(' ')?;
    number.chars().any(|c| c.is_ascii_digit()).then_some((number, rest.trim()))
}

/// The address of one printing's picture. Java: `ImageUtil.getScryfallDownloadUrl` and `getScryfallTokenDownloadUrl`.
fn address(edition: &Edition, number: &str, token: bool, face: &str, art: bool) -> String {
    let mut set = if token { edition.tokens.clone() } else { edition.scryfall.clone() };
    let mut number = number.to_owned();
    // old Planechase cards are kept in sets of their own on Scryfall
    for (prefix, code) in [("OHOP", "ohop"), ("OPCA", "opca"), ("OPC2", "opc2")] {
        if let Some(rest) = number.strip_prefix(prefix) {
            set = code.to_owned();
            number = rest.to_owned();
        }
    }
    // the cards of the funny sets are numbered without their F
    let funny = number.len() > 1
        && number.starts_with('F')
        && number[1..].trim_end_matches(|c: char| c.is_ascii_lowercase()).chars().all(|c| c.is_ascii_digit());
    if funny && !token {
        number.remove(0);
    }
    let mut face = match face {
        "back" => "&face=back",
        "front" => "&face=front",
        _ => "",
    };
    if let Some(n) = number.strip_suffix('☇') {
        number = n.to_owned();
        face = "&face=back";
    }
    format!(
        "{API}{set}/{}/{}?format=image&version={}{face}",
        encode(&number),
        edition.lang,
        if art { "art_crop" } else { "normal" }
    )
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A file name for a card name. Java: `ImageUtil.toMWSFilename`.
fn file_name(name: &str) -> String {
    name.chars().filter(|c| !matches!(c, '"' | '/' | ':' | '?' | '\\' | '*' | '<' | '>' | '|')).collect()
}

/// Where the pictures are kept: never in Forge's own folders.
pub fn cache_dir() -> PathBuf {
    let home = crate::savefile::home();
    let base = if cfg!(target_os = "macos") {
        home.join("Library/Caches")
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map_or_else(|| home.join("AppData/Local"), PathBuf::from)
    } else {
        std::env::var_os("XDG_CACHE_HOME").map_or_else(|| home.join(".cache"), PathBuf::from)
    };
    base.join("rustyforge").join("pics")
}

/// How many bytes the files under a folder take.
pub fn size_of(dir: &Path) -> u64 {
    let Ok(read) = std::fs::read_dir(dir) else { return 0 };
    read.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => size_of(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// Deletes the pictures kept in `dir`, which must be RustyForge's own picture folder (named `pics`, in a folder named
/// `rustyforge`): nothing else is ever touched. Returns how many bytes were freed.
pub fn clear_cache(dir: &Path) -> Result<u64, String> {
    let named = |p: Option<&Path>, n: &str| p.and_then(Path::file_name).is_some_and(|f| f.eq_ignore_ascii_case(n));
    if !named(Some(dir), "pics") || !named(dir.parent(), "rustyforge") {
        return Err(format!("{} is not RustyForge's picture folder", dir.display()));
    }
    let freed = size_of(dir);
    let Ok(read) = std::fs::read_dir(dir) else { return Ok(0) };
    for e in read.flatten() {
        let path = e.path();
        let gone = if e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()) {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        gone.map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(freed)
}

/// Keeps to Scryfall's pace, and backs off when it says so. Java: `ScryfallRateLimiter`.
#[derive(Default)]
struct Pace {
    last: Mutex<Option<Instant>>,
    until: Mutex<Option<Instant>>,
}

impl Pace {
    fn cooling(&self) -> bool {
        self.until.lock().ok().and_then(|u| *u).is_some_and(|u| u > Instant::now())
    }

    fn wait_turn(&self) {
        let Ok(mut last) = self.last.lock() else { return };
        if let Some(at) = *last {
            let next = at + PACE;
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            }
        }
        *last = Some(Instant::now());
    }

    fn back_off(&self, seconds: Option<u64>) {
        let wait = seconds.filter(|s| *s > 0).map_or(COOLDOWN, Duration::from_secs);
        eprintln!("Scryfall asked to wait: no pictures from it for {}s", wait.as_secs());
        if let Ok(mut until) = self.until.lock() {
            *until = Some(Instant::now() + wait);
        }
    }
}

/// How one attempt went.
enum Got {
    Picture(Vec<u8>),
    /// Not there: try another printing.
    Missing,
    /// Too many requests, or no network: try again later.
    Later,
}

pub struct Pics {
    res: PathBuf,
    dir: PathBuf,
    index: OnceLock<Index>,
    /// The edition and art index (or `[number]`) that the decks of this game name, by lower-case card name.
    wanted: RwLock<HashMap<String, (String, String)>>,
    /// Pictures that Scryfall does not have, so they are not asked for again while the program runs.
    missing: Mutex<HashSet<PathBuf>>,
    /// One download of a picture at a time.
    busy: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
    pace: Pace,
    agent: ureq::Agent,
    /// Whether pictures that are not on the disk yet are downloaded (the settings).
    downloads: std::sync::atomic::AtomicBool,
    /// Which printing a card gets when nobody chose one (the settings).
    rule: Mutex<crate::printings::Rule>,
    /// The language the pictures of cards are asked for in, as Scryfall writes it (`en`, `de`, ...).
    language: Mutex<String>,
}

/// Scryfall's code for a language of the settings (`de-DE`), `en` for any that it has no pictures in.
pub fn scryfall_language(setting: &str) -> &'static str {
    match setting {
        "de-DE" => "de",
        "fr-FR" => "fr",
        "it-IT" => "it",
        "es-ES" => "es",
        "pt-BR" => "pt",
        "ja-JP" => "ja",
        "ko-KR" => "ko",
        "zh-CN" => "zhs",
        _ => "en",
    }
}

impl Pics {
    pub fn new(res: PathBuf, dir: PathBuf) -> Self {
        let config = ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .build();
        Self {
            res,
            dir,
            index: OnceLock::new(),
            wanted: RwLock::default(),
            missing: Mutex::default(),
            busy: Mutex::default(),
            pace: Pace::default(),
            agent: config.into(),
            downloads: std::sync::atomic::AtomicBool::new(true),
            rule: Mutex::default(),
            language: Mutex::new("en".to_owned()),
        }
    }

    /// Changes the language that the pictures of cards are asked for in, a setting such as `de-DE`; a card that
    /// Scryfall has no picture of in it is shown in the language of its edition, as before.
    pub fn set_language(&self, setting: &str) {
        if let Ok(mut l) = self.language.lock() {
            *l = scryfall_language(setting).to_owned();
        }
    }

    /// Turns downloading pictures on or off; those on the disk are shown either way.
    pub fn set_downloads(&self, on: bool) {
        self.downloads.store(on, std::sync::atomic::Ordering::SeqCst);
    }

    /// Changes which printing a card gets when nobody chose one.
    pub fn set_rule(&self, rule: crate::printings::Rule) {
        if let Ok(mut r) = self.rule.lock() {
            *r = rule;
        }
    }

    /// The folder the pictures are kept in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn index(&self) -> &Index {
        self.index.get_or_init(|| Index::load(&self.res))
    }

    /// Notes the printings that a deck names, as `4 Name|SET|art` lines.
    pub fn note_deck(&self, text: &str) {
        let Ok(mut wanted) = self.wanted.write() else { return };
        for line in text.lines().map(str::trim) {
            let Some((count, card)) = line.split_once(' ') else { continue };
            if count.parse::<u32>().is_err() {
                continue;
            }
            let mut parts = card.split('|');
            let (Some(name), Some(set)) = (parts.next(), parts.next()) else { continue };
            let art = parts.next().unwrap_or("").trim().to_owned();
            wanted.entry(name.trim().to_lowercase()).or_insert_with(|| (set.trim().to_owned(), art));
        }
    }

    /// Where a picture is kept, and the addresses to get it from, the best first.
    fn plan(&self, want: &Want) -> Option<(PathBuf, Vec<String>)> {
        let index = self.index();
        let (mut file, prints) = if want.token {
            let prints: Vec<Print> = index.tokens.get(&want.name)?.iter().take(TRIES).cloned().collect();
            let first = prints.first()?;
            let edition = &index.editions[first.edition];
            let file = self.dir.join("tokens").join(file_name(&edition.code)).join(format!(
                "{}_{}{}.jpg",
                file_name(&first.number),
                file_name(&want.name),
                if want.face == "back" { "_back" } else { "" }
            ));
            (file, prints)
        } else {
            let wanted = want
                .set
                .clone()
                .or_else(|| self.wanted.read().ok().and_then(|w| w.get(&want.name.to_lowercase()).cloned()));
            let rule = self.rule.lock().map(|r| *r).unwrap_or_default();
            let prints = index.prints(&want.name, wanted.as_ref(), rule);
            let first = prints.first()?;
            let edition = &index.editions[first.edition];
            let back = if want.face == "back" { ".back" } else { "" };
            // a second art in the same edition is kept apart, as Forge names it (`Forest2`)
            let art = index.art_of(&want.name, first);
            let art = if art > 1 { art.to_string() } else { String::new() };
            let (folder, ending) = if want.art { ("art", "art_crop.jpg") } else { ("cards", "fullborder.jpg") };
            let name = format!("{}{art}{back}.{ending}", file_name(&want.name));
            (self.dir.join(folder).join(file_name(&edition.code)).join(name), prints)
        };
        let mut urls: Vec<String> = prints
            .iter()
            .map(|p| address(&index.editions[p.edition], &p.number, want.token, &want.face, want.art))
            .collect();
        // the requested print again without a language, in whatever language Scryfall has it (a print that exists
        // only in another one, such as the Japanese collector cards of SOA, answers 404 to `/en`). Java: the
        // `getScryfallDownloadUrl` with an empty language, after the first address
        if let (Some(first), Some(p)) = (urls.first(), prints.first()) {
            let any = first.replacen(&format!("/{}?", index.editions[p.edition].lang), "?", 1);
            if any != *first {
                urls.insert(1, any);
            }
        }
        // the chosen language first, the picture of the edition's own language after it, kept under the language
        // asked for so that a card without a print in it is not asked for again. The art of a card has no language.
        let lang = self.language.lock().map(|l| l.clone()).unwrap_or_default();
        if lang != "en"
            && !want.token
            && !want.art
            && let (Some(first), Some(p)) = (urls.first(), prints.first())
        {
            let own = &index.editions[p.edition].lang;
            let chosen = first.replacen(&format!("/{own}?"), &format!("/{lang}?"), 1);
            if chosen != *first {
                urls.insert(0, chosen);
                if let Some(folder) = file.parent().and_then(Path::parent).map(Path::to_path_buf)
                    && let (Some(set), Some(name)) = (file.parent().and_then(Path::file_name), file.file_name())
                {
                    file = folder.join(format!("cards-{lang}")).join(set).join(name);
                }
            }
        }
        Some((file, urls))
    }

    /// The picture, from the disk or else from Scryfall. `None` if there is none, or not now.
    pub fn get(&self, want: &Want) -> Option<Vec<u8>> {
        let (file, urls) = self.plan(want)?;
        if let Ok(bytes) = std::fs::read(&file) {
            return Some(bytes);
        }
        if !self.downloads.load(std::sync::atomic::Ordering::SeqCst) || self.missing.lock().ok()?.contains(&file) {
            return None;
        }
        let lock = Arc::clone(self.busy.lock().ok()?.entry(file.clone()).or_default());
        let _one = lock.lock().ok()?;
        // somebody else may have got it meanwhile
        if let Ok(bytes) = std::fs::read(&file) {
            return Some(bytes);
        }
        for url in &urls {
            match self.fetch(url) {
                Got::Picture(bytes) => {
                    self.keep(&file, &bytes);
                    return Some(bytes);
                }
                Got::Missing => {}
                Got::Later => return None,
            }
        }
        if let Ok(mut missing) = self.missing.lock() {
            missing.insert(file);
        }
        None
    }

    fn fetch(&self, url: &str) -> Got {
        if self.pace.cooling() {
            return Got::Later;
        }
        self.pace.wait_turn();
        let response = match self.agent.get(url).header("Accept", "*/*").call() {
            Ok(r) => r,
            Err(e) => {
                eprintln!("No picture from {url}: {e}");
                return Got::Later;
            }
        };
        let status = response.status().as_u16();
        if status == 429 {
            let after = response.headers().get("Retry-After").and_then(|v| v.to_str().ok()?.trim().parse().ok());
            self.pace.back_off(after);
            return Got::Later;
        }
        if status != 200 {
            return Got::Missing;
        }
        let mut body = response.into_body();
        let Ok(bytes) = body.with_config().limit(10 << 20).read_to_vec() else { return Got::Later };
        // only a picture is kept, never a page that says what went wrong
        let jpeg = bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
        let png = bytes.starts_with(b"\x89PNG");
        if jpeg || png { Got::Picture(bytes) } else { Got::Missing }
    }

    /// Writes it to a file of its own first, so that nothing reads half a picture.
    fn keep(&self, file: &Path, bytes: &[u8]) {
        let Some(dir) = file.parent() else { return };
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let part = file.with_extension("part");
        if std::fs::write(&part, bytes).is_ok() && std::fs::rename(&part, file).is_err() {
            let _ = std::fs::remove_file(&part);
        }
    }
}

/// `%20` and the like back to text.
pub fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
            if let Some(b) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const M10: &str = "[metadata]\nCode=M10\nCode2=MAGIC10\nDate=2009-07-17\nName=Magic 2010\nScryfallCode=M10\n\n[cards]\n\
        4 M Baneslayer Angel @Greg Staples\n16 R Honor of the Pure @Greg Staples\n246 L Forest @John Avon\n\
        247 L Forest @John Avon\n\n[tokens]\n2 w_1_1_soldier @Paolo Parente\n";
    const UNH: &str = "[metadata]\nCode=UNH\nDate=2004-11-19\nName=Unhinged\n\n[cards]\nF12 C Funny Card\n";
    const NEW: &str = "[metadata]\nCode=M20\nDate=2019-07-12\nName=Core Set 2020\nTokensCode=TM20X\n\n[cards]\n\
        280 L Forest @Someone\n\n[tokens]\n1☇ w_1_1_soldier @X\n";

    fn index() -> Index {
        let parsed: Vec<_> = [M10, UNH, NEW].iter().map(|t| parse_edition(t)).collect();
        let editions = parsed.iter().map(|(e, _, _)| e.clone()).collect();
        let lists = parsed.into_iter().map(|(_, c, t)| (c, t)).collect();
        Index::of(editions, lists)
    }

    #[test]
    fn editions_and_their_numbers() {
        let (edition, cards, tokens) = parse_edition(M10);
        assert_eq!((edition.code.as_str(), edition.scryfall.as_str(), edition.tokens.as_str()), ("M10", "m10", "tm10"));
        assert_eq!(cards[0], ("4".to_owned(), "Baneslayer Angel".to_owned()));
        assert_eq!(tokens, vec![("2".to_owned(), "w_1_1_soldier".to_owned())]);
        assert_eq!(numbered("Forest"), None);
    }

    #[test]
    fn the_newest_printing_unless_the_deck_names_one() {
        let index = index();
        let newest = index.prints("Forest", None, crate::printings::Rule::default());
        assert_eq!(index.editions[newest[0].edition].code, "M20");
        let named =
            index.prints("forest", Some(&("M10".to_owned(), "2".to_owned())), crate::printings::Rule::default());
        assert_eq!((index.editions[named[0].edition].code.as_str(), named[0].number.as_str()), ("M10", "247"));
        // each other edition once
        assert_eq!(named.len(), 2);
        // by its other code
        let other =
            index.prints("Forest", Some(&("magic10".to_owned(), "1".to_owned())), crate::printings::Rule::default());
        assert_eq!(other[0].number, "246");
        let numbered =
            index.prints("Forest", Some(&("M10".to_owned(), "[247]".to_owned())), crate::printings::Rule::default());
        assert_eq!(numbered[0].number, "247");
        assert_eq!(index.art_of("Forest", &numbered[0]), 2);
    }

    #[test]
    fn addresses_as_forge_writes_them() {
        let index = index();
        let at = |name: &str, face: &str| {
            let p = &index.prints(name, None, crate::printings::Rule::default())[0];
            address(&index.editions[p.edition], &p.number, false, face, false)
        };
        assert_eq!(at("Baneslayer Angel", ""), "https://api.scryfall.com/cards/m10/4/en?format=image&version=normal");
        assert_eq!(
            at("Funny Card", "front"),
            "https://api.scryfall.com/cards/unh/12/en?format=image&version=normal&face=front"
        );
        // the art of a card only, for the front of a pack
        let p = &index.prints("Baneslayer Angel", None, crate::printings::Rule::default())[0];
        assert_eq!(
            address(&index.editions[p.edition], &p.number, false, "", true),
            "https://api.scryfall.com/cards/m10/4/en?format=image&version=art_crop"
        );
        let soldier = &index.tokens["w_1_1_soldier"][0];
        assert_eq!(
            address(&index.editions[soldier.edition], &soldier.number, true, "", false),
            "https://api.scryfall.com/cards/tm20x/1/en?format=image&version=normal&face=back"
        );
    }

    #[test]
    fn what_the_window_asks_for() {
        assert_eq!(
            Want::parse(&decode("c%7CFire%20%2F%2F%20Ice%7Cfront")),
            Some(Want { token: false, art: false, name: "Fire // Ice".into(), face: "front".into(), set: None })
        );
        assert_eq!(Want::parse("a|Lightning Bolt||M11|[149]").map(|w| (w.art, w.token)), Some((true, false)));
        assert_eq!(
            Want::parse("t|w_1_1_soldier|"),
            Some(Want { token: true, art: false, name: "w_1_1_soldier".into(), face: String::new(), set: None })
        );
        assert_eq!(
            Want::parse("c|Lightning Bolt||M11|[149]").and_then(|w| w.set),
            Some(("M11".to_owned(), "[149]".to_owned()))
        );
        assert_eq!(Want::parse("x|y|"), None);
        assert_eq!(Want::parse("c|y|sideways"), None);
    }

    #[test]
    fn languages_as_scryfall_writes_them() {
        assert_eq!(scryfall_language("de-DE"), "de");
        assert_eq!(scryfall_language("zh-CN"), "zhs");
        assert_eq!(scryfall_language("en-US"), "en");
        assert_eq!(scryfall_language("xx"), "en");
    }

    #[test]
    fn the_original_printing_by_the_rule() {
        let index = index();
        let rule = crate::printings::Rule { original: true, any_set: true };
        let first = index.prints("Forest", None, rule);
        assert_eq!(index.editions[first[0].edition].code, "M10");
    }

    #[test]
    fn clearing_the_cache_touches_only_the_pictures() {
        let base = std::env::temp_dir().join(format!("rustyforge-clear-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("rustyforge");
        let pics = root.join("pics");
        std::fs::create_dir_all(pics.join("cards/M10")).expect("folders");
        std::fs::write(pics.join("cards/M10/Forest.fullborder.jpg"), [1u8; 100]).expect("file");
        std::fs::write(pics.join("top.jpg"), [1u8; 20]).expect("file");
        // what lies beside the pictures is not theirs to delete
        std::fs::create_dir_all(root.join("remote")).expect("folders");
        std::fs::write(root.join("remote/pc"), "keep").expect("file");
        std::fs::write(base.join("other.txt"), "keep").expect("file");
        assert_eq!(size_of(&pics), 120);
        // not the folder above, nor any other folder
        assert!(clear_cache(&root).is_err());
        assert!(clear_cache(&base).is_err());
        assert!(clear_cache(&root.join("remote")).is_err());
        assert!(root.join("remote/pc").exists());
        assert_eq!(clear_cache(&pics), Ok(120));
        assert!(pics.exists());
        assert_eq!(size_of(&pics), 0);
        assert!(root.join("remote/pc").exists());
        assert!(base.join("other.txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Asks Scryfall: `FORGE_RES=... cargo test -p forge-app --lib pics::tests::real_ -- --ignored --nocapture`.
    #[test]
    #[ignore = "asks Scryfall"]
    fn real_addresses_answer() {
        let res = PathBuf::from(std::env::var("FORGE_RES").expect("FORGE_RES"));
        let dir = std::env::temp_dir().join(format!("rustyforge-real-{}", std::process::id()));
        let pics = Pics::new(res, dir.clone());
        for key in [
            "c|Smallpox|",
            "c|Smallpox||SOA|2",
            "c|Smallpox||SOA|[98]",
            "c|Smallpox||SOA|3",
            "c|Thoughtseize|",
            "c|Lightning Bolt|",
        ] {
            let want = Want::parse(key).expect("key");
            let (file, urls) = pics.plan(&want).expect("plan");
            eprintln!("{key} -> {}", file.display());
            for u in &urls {
                eprintln!("   {u}: {}", pics.agent.get(u).call().map_or(0, |r| r.status().as_u16()));
            }
            eprintln!("   get: {}", pics.get(&want).map_or(0, |b| b.len()));
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
