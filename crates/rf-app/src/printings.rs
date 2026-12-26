//! Every printing of every card, as Forge's editions list them: the edition with its date and kind, and per card the
//! collector number, rarity and artist. A deck names a printing as Forge's `.dck` does, `Name|SET|[number]` or
//! `Name|SET|art`, where the art index counts the card's entries in that edition by collector number. Java:
//! `CardEdition.Reader`, `CardDb.CardRequest`.

use std::collections::HashMap;
use std::path::Path;

/// One edition: its codes, name, release date (`yyyy-mm-dd`) and kind (`Core`, `Expansion`, `Promo`, ...).
#[derive(Clone, Debug, Default)]
pub struct Edition {
    pub code: String,
    /// Other codes that decks use for it. Java: `CardEdition.getCode2` and `getAlias`.
    pub also: Vec<String>,
    pub name: String,
    pub date: String,
    pub kind: String,
}

impl Edition {
    pub fn year(&self) -> i32 {
        self.date.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0)
    }
}

/// One printing of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Printing {
    /// Its edition, in `Printings::editions`.
    pub edition: usize,
    pub number: String,
    pub rarity: char,
    pub artist: String,
    /// 1 for the card's first entry in its edition, by collector number; 2 for the next, and so on.
    pub art: usize,
    /// Listed among the edition's own cards (`[cards]`), not as a showcase, borderless or other special version.
    pub main: bool,
    /// The name printed on it, if that is not the card's own: `Zuko, Redeemed` on a Rhys the Redeemed.
    pub flavor: Option<String>,
    /// The version of the card's script it is (`UniversesWithin`), which can have a name of its own too.
    pub variant: Option<String>,
}

/// The sections of an edition whose cards can be had. Java: `CardEdition.EditionSectionWithCollectorNumbers`,
/// without `conjured` (`isCardObtainable`).
const SECTIONS: [&str; 20] = [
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
    "scheme",
    "printsheets",
];

/// The kinds of edition sold in boxes, where the printing a new deck line gets comes from.
pub const REGULAR: [&str; 8] =
    ["Core", "Expansion", "Reprint", "Draft", "Commander", "Starter", "Duel_Deck", "Multiplayer"];
/// Regular by kind, but lists of cards from everywhere.
pub const NOT_REGULAR: [&str; 3] = ["PLST", "MDD", "SLX"];

/// How the printing of a card that nobody chose is picked: the newest or the original one, from the sets sold in boxes
/// or from any set (the settings).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rule {
    pub original: bool,
    pub any_set: bool,
}

#[derive(Default)]
pub struct Printings {
    /// The rule for the default printing; changed while the program runs.
    rule: std::sync::Mutex<Rule>,
    /// The newest first. Java: `CardEdition.compareTo`, by date and then by name.
    pub editions: Vec<Edition>,
    /// By lower-case card name: the newest edition first, and in one edition by collector number.
    by_name: HashMap<String, Vec<Printing>>,
    /// The day the editions are judged by: those released later are not chosen by default.
    today: String,
}

impl Printings {
    pub fn load(res: &Path) -> Self {
        let mut files = Vec::new();
        if let Ok(dir) = std::fs::read_dir(res.join("editions")) {
            for entry in dir.flatten() {
                if let Ok(text) = std::fs::read_to_string(entry.path()) {
                    files.push(text);
                }
            }
        }
        Self::of(files.iter().map(String::as_str), &today())
    }

    /// From the texts of edition files, judged on the day given.
    pub fn of<'a>(texts: impl Iterator<Item = &'a str>, today: &str) -> Self {
        let mut parsed: Vec<(Edition, Vec<Entry>)> = texts.map(parse).filter(|(e, _)| !e.code.is_empty()).collect();
        parsed.sort_by(|(a, _), (b, _)| (&b.date, &b.name).cmp(&(&a.date, &a.name)));
        let mut out = Self { today: today.to_owned(), ..Self::default() };
        for (i, (edition, entries)) in parsed.into_iter().enumerate() {
            let mut mine: HashMap<String, Vec<Entry>> = HashMap::new();
            for e in entries {
                mine.entry(e.name.to_lowercase()).or_default().push(e);
            }
            for (name, mut list) in mine {
                list.sort_by_key(|e| natural(&e.number));
                let all = out.by_name.entry(name).or_default();
                for (k, e) in list.into_iter().enumerate() {
                    all.push(Printing {
                        edition: i,
                        number: e.number,
                        rarity: e.rarity,
                        artist: e.artist,
                        art: k + 1,
                        main: e.main,
                        flavor: e.flavor,
                        variant: e.variant,
                    });
                }
            }
            out.editions.push(edition);
        }
        out
    }

    /// Every printing of a card, by its whole name or by its front.
    pub fn of_card(&self, name: &str) -> &[Printing] {
        let key = name.to_lowercase();
        let found = self.by_name.get(&key).or_else(|| self.by_name.get(key.split(" // ").next()?));
        found.map_or(&[], Vec::as_slice)
    }

    pub fn edition(&self, p: &Printing) -> &Edition {
        &self.editions[p.edition]
    }

    /// An edition by any of its codes.
    pub fn find_edition(&self, code: &str) -> Option<usize> {
        self.editions
            .iter()
            .position(|e| e.code.eq_ignore_ascii_case(code) || e.also.iter().any(|a| a.eq_ignore_ascii_case(code)))
    }

    /// Changes how the default printing is picked.
    pub fn set_rule(&self, rule: Rule) {
        if let Ok(mut r) = self.rule.lock() {
            *r = rule;
        }
    }

    /// The printing a card gets when nobody chose one, by the rule of the settings.
    pub fn default_of(&self, name: &str) -> Option<&Printing> {
        let rule = self.rule.lock().map(|r| *r).unwrap_or_default();
        self.default_by(name, rule)
    }

    /// The printing a card gets when nobody chose one: by default the newest from an edition sold in boxes, as the
    /// design chose; else the newest of all. `original` starts from the oldest instead, and `any_set` does not
    /// leave out the sets that are not sold in boxes.
    pub fn default_by(&self, name: &str, rule: Rule) -> Option<&Printing> {
        let all = self.of_card(name);
        let released = |p: &&Printing| self.editions[p.edition].date.as_str() <= self.today.as_str();
        let regular = |p: &&Printing| {
            let e = &self.editions[p.edition];
            // one with another name on it is not what the card's name brings to mind
            p.flavor.is_none()
                && (rule.any_set
                    || p.main && REGULAR.contains(&e.kind.as_str()) && !NOT_REGULAR.contains(&e.code.as_str()))
        };
        let ordered: Vec<&Printing> = if rule.original { all.iter().rev().collect() } else { all.iter().collect() };
        ordered
            .iter()
            .copied()
            .filter(released)
            .find(regular)
            .or_else(|| ordered.iter().copied().filter(released).find(|p| self.editions[p.edition].kind != "Funny"))
            .or_else(|| ordered.first().copied())
    }

    /// The printing that a deck line names: an edition, and an art index (`2`) or a collector number (`[123]`, or a
    /// bare number when it is not an art index of the card there).
    pub fn find(&self, name: &str, set: &str, which: Option<&str>) -> Option<&Printing> {
        let e = self.find_edition(set)?;
        let here: Vec<&Printing> = self.of_card(name).iter().filter(|p| p.edition == e).collect();
        let which = which.map(str::trim).filter(|w| !w.is_empty());
        let Some(which) = which else { return here.first().copied() };
        if let Some(number) = which.strip_prefix('[').and_then(|w| w.strip_suffix(']')) {
            return here.iter().find(|p| p.number.eq_ignore_ascii_case(number)).copied();
        }
        if let Ok(art) = which.parse::<usize>()
            && let Some(p) = here.iter().find(|p| p.art == art)
        {
            return Some(p);
        }
        here.iter().find(|p| p.number.eq_ignore_ascii_case(which)).copied()
    }

    /// Whether this is the card's default printing.
    pub fn is_default(&self, name: &str, p: &Printing) -> bool {
        self.default_of(name) == Some(p)
    }
}

struct Entry {
    number: String,
    rarity: char,
    name: String,
    artist: String,
    main: bool,
    flavor: Option<String>,
    variant: Option<String>,
}

fn parse(text: &str) -> (Edition, Vec<Entry>) {
    let mut edition = Edition::default();
    let mut entries = Vec::new();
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
                    "type" => edition.kind = value,
                    _ => {}
                }
            }
        } else if SECTIONS.contains(&section.as_str())
            && let Some(mut e) = entry(line)
        {
            e.main = section == "cards";
            entries.push(e);
        }
    }
    (edition, entries)
}

/// `123 R Name @Artist ${...}`, or `R Name` without a number. Java: `CardEdition.CARD_PATTERN`.
fn entry(line: &str) -> Option<Entry> {
    let (line, more) = line.split_once(" $").map_or((line, None), |(l, m)| (l, serde_json::from_str(m).ok()));
    let more: serde_json::Value = more.unwrap_or_default();
    let word = |key: &str| more[key].as_str().map(str::to_owned);
    let (flavor, variant) = (word("flavorName"), word("variant"));
    let (line, artist) = match line.split_once(" @") {
        Some((l, a)) => (l.trim(), a.trim().to_owned()),
        None => (line.trim(), String::new()),
    };
    let rarity_of = |w: &str| (w.len() == 1 && "SCURMLT".contains(w)).then(|| w.chars().next()).flatten();
    let mut words = line.splitn(3, ' ');
    let first = words.next()?;
    if let Some(r) = rarity_of(first) {
        let name = line.get(2..)?.trim().to_owned();
        return Some(Entry { number: String::new(), rarity: r, name, artist, main: false, flavor, variant });
    }
    let second = words.next()?;
    let rest = words.next()?;
    let rarity = rarity_of(second)?;
    Some(Entry { number: first.to_owned(), rarity, name: rest.trim().to_owned(), artist, main: false, flavor, variant })
}

/// Sorts collector numbers as numbers where they are.
pub fn natural(number: &str) -> (u64, String) {
    let digits: String = number.chars().skip_while(|c| !c.is_ascii_digit()).take_while(char::is_ascii_digit).collect();
    (digits.parse().unwrap_or(u64::MAX), number.to_owned())
}

/// Today as `yyyy-mm-dd`, in UTC.
pub fn today() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    // days to a civil date (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const M11: &str = "[metadata]\nCode=M11\nDate=2010-07-16\nName=Magic 2011\nType=Core\n[cards]\n\
                       149 C Lightning Bolt @Christopher Moeller\n230 L Mountain @Rob Alexander\n\
                       229 L Mountain @Nils Hamm\n";
    const SLD: &str = "[metadata]\nCode=SLD\nDate=2021-01-01\nName=Secret Lair Drop\nType=Collector_Edition\n\
                       [cards]\n63 R Lightning Bolt @Ink\n";
    const FUT: &str =
        "[metadata]\nCode=ZZZ\nDate=2099-01-01\nName=Later\nType=Expansion\n[cards]\n1 C Lightning Bolt\n";

    #[test]
    fn printings_newest_first_and_the_default() {
        let p = Printings::of([M11, SLD, FUT].into_iter(), "2026-12-17");
        let bolts = p.of_card("Lightning Bolt");
        let codes: Vec<&str> = bolts.iter().map(|x| p.edition(x).code.as_str()).collect();
        assert_eq!(codes, ["ZZZ", "SLD", "M11"]);
        // not released yet, and not a regular set: the core set's
        let d = p.default_of("lightning bolt").expect("a printing");
        assert_eq!(
            (p.edition(d).code.as_str(), d.number.as_str(), d.artist.as_str()),
            ("M11", "149", "Christopher Moeller")
        );
        // art index by collector number in the edition
        let m = p.find("Mountain", "m11", Some("2")).expect("second Mountain");
        assert_eq!(m.number, "230");
        assert_eq!(p.find("Mountain", "M11", Some("[229]")).map(|x| x.art), Some(1));
        assert_eq!(p.find("Mountain", "M11", None).map(|x| x.number.as_str()), Some("229"));
        assert!(p.find("Mountain", "SLD", None).is_none());
    }

    #[test]
    fn the_rule_picks_the_default_printing() {
        let p = Printings::of([M11, SLD, FUT].into_iter(), "2026-12-17");
        let code = |rule| p.default_by("lightning bolt", rule).map(|d| p.edition(d).code.clone());
        assert_eq!(code(Rule::default()).as_deref(), Some("M11"));
        // any set: the newest that is out
        assert_eq!(code(Rule { original: false, any_set: true }).as_deref(), Some("SLD"));
        // the original one
        assert_eq!(code(Rule { original: true, any_set: false }).as_deref(), Some("M11"));
        assert_eq!(code(Rule { original: true, any_set: true }).as_deref(), Some("M11"));
        p.set_rule(Rule { original: false, any_set: true });
        assert_eq!(p.default_of("lightning bolt").map(|d| p.edition(d).code.as_str()), Some("SLD"));
    }

    #[test]
    fn a_date() {
        assert_eq!(today().len(), 10);
        assert!(today().as_str() > "2024-01-01");
    }
}
