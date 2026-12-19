//! What Forge's editions say about boosters: for each edition its metadata, its sections, and every printing in it,
//! numbered as Forge's `CardDb` numbers them. Java: `CardEdition.Reader`, `CardDb.initialize`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

use super::java::{bool_hash, combine, sortable_number, str_hash};

/// Sections that list cards with a collector number. Java: `CardEdition.EditionSectionWithCollectorNumbers`.
const NUMBERED: [&str; 21] = [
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

/// What `CardEdition.Reader` does not take as cards, or as the sheets of a booster.
pub(crate) const RESERVED_SECTIONS: [&str; 3] = ["metadata", "tokens", "other"];

/// The rarity letters, in the order of `CardRarity`, for sorting.
const RARITIES: &str = "LCURMST?";

/// Whether a section lists cards with collector numbers.
pub(crate) fn is_numbered(section: &str) -> bool {
    NUMBERED.contains(&section)
}

/// One edition file.
#[derive(Clone, Debug, Default)]
pub struct Edition {
    pub code: String,
    pub name: String,
    /// `yyyy-mm-dd`.
    pub date: String,
    pub kind: String,
    /// The metadata by lower-case key; Forge's `FileSection` ignores case there.
    meta: HashMap<String, String>,
    /// Every section but the reserved ones, in file order, without blank lines and comments.
    pub sections: Vec<(String, Vec<String>)>,
}

impl Edition {
    pub fn meta(&self, key: &str) -> Option<&str> {
        self.meta.get(&key.to_ascii_lowercase()).map(String::as_str)
    }

    /// The lines of a section, which Forge looks up by its exact name.
    pub fn section(&self, name: &str) -> Option<&[String]> {
        self.sections.iter().find(|(n, _)| n == name).map(|(_, l)| l.as_slice())
    }

    /// Whether it has a `Booster=` line, which makes it a set that can be drafted. Java: `hasBoosterTemplate`.
    pub fn has_booster(&self) -> bool {
        self.meta("booster").is_some()
    }
}

/// One printing of a card. Java: `PaperCard` made from a `CardEdition.EditionEntry`.
#[derive(Clone, Debug)]
pub struct Rec {
    /// The card's name as its script has it.
    pub name: String,
    pub edition: usize,
    pub number: String,
    /// `L`, `C`, `U`, `R`, `M`, `S`, `T` or `?`.
    pub rarity: char,
    /// 1 for the first printing of the card in the edition, by collector number.
    pub art: usize,
    /// In the edition's `[conjured]` section: digital only cards. Java keeps them in its card database.
    pub section: String,
    /// A card of the kinds that Forge keeps in a card database of its own (conspiracies, planes, schemes, ...), which
    /// boosters made from every card do not draw from.
    pub variant: bool,
}

/// A printing, and whether it is the foil one. Java: a `PaperCard`, whose `getFoiled()` is the same card with `foil`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct Pc {
    pub rec: u32,
    pub foil: bool,
}

/// What the card scripts say about a card name that an edition lists.
#[derive(Clone, Debug)]
pub struct Known {
    /// The name the script has.
    pub name: String,
    pub variant: bool,
    pub variants: Option<Vec<String>>,
}

pub struct Data {
    /// Newest first, as Java's `getOrderedEditions`.
    pub editions: Vec<Edition>,
    by_code: HashMap<String, usize>,
    /// The other codes (`Code2=`, `Alias=`), which `find_edition` tries second.
    by_alias: HashMap<String, usize>,
    pub recs: Vec<Rec>,
    /// Every printing in the order of Java's `CardDb.getAllCards`: by name without case, then newest edition first.
    pub all: Vec<u32>,
    by_edition: Vec<Vec<u32>>,
    by_name: HashMap<(usize, String), Vec<u32>>,
}

/// `CardEdition.Reader.CARD_PATTERN`. `\s` and `\S` are Java's, which are ASCII.
fn card_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let (s, n) = (r"[ \t\n\x0B\f\r]", r"[^ \t\n\x0B\f\r]");
        Regex::new(&format!(
            r"^(?:(.?[0-9A-Z-]+{n}*[A-Z]*){s})?(?:([SCURML]){s})?([^@$]+)(?: @([^$]*))?(?: \$\{{(.+)\}})?$"
        ))
        .expect("the pattern is fine")
    })
}

/// A line of a numbered section: number, rarity, name. Java: `CardEdition.Reader` with `CARD_PATTERN`.
pub(crate) fn entry(line: &str) -> Option<(String, char, String)> {
    full_entry(line).map(|e| (e.number, e.rarity, e.name))
}

pub(crate) struct Entry {
    pub number: String,
    pub rarity: char,
    pub name: String,
    /// The `$` parameters of the line, by lower-case key. Java: `EditionEntry.extraParams`.
    pub params: HashMap<String, String>,
}

pub(crate) fn full_entry(line: &str) -> Option<Entry> {
    let m = card_pattern().captures(line)?;
    let number = m.get(1).map_or(String::new(), |g| g.as_str().to_owned());
    let rarity = m.get(2).and_then(|g| g.as_str().chars().next()).unwrap_or('?');
    let name = m.get(3)?.as_str().to_owned();
    let mut params = HashMap::new();
    if let Some(text) = m.get(5) {
        // `EXTRA_PARAMS_PATTERN`: "key": "value", ...
        static PARAM: OnceLock<Regex> = OnceLock::new();
        let re = PARAM.get_or_init(|| Regex::new(r#""([^"]+)"\s*:\s*"([^"]+)",?"#).expect("the pattern is fine"));
        for p in re.captures_iter(text.as_str()) {
            params.insert(p[1].trim().to_lowercase(), p[2].trim().to_owned());
        }
    }
    Some(Entry { number, rarity, name, params })
}

/// `FileSection.parseSections`: `[name]` headings, with the lines under them.
fn sections(text: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut at: Option<usize> = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let name = &line[1..line.len() - 1];
            at = Some(out.iter().position(|(n, _)| n == name).unwrap_or_else(|| {
                out.push((name.to_owned(), Vec::new()));
                out.len() - 1
            }));
        } else if let Some(i) = at
            && !line.is_empty()
        {
            out[i].1.push(line.to_owned());
        }
    }
    out
}

fn edition_of(text: &str) -> Option<Edition> {
    let mut all = sections(text);
    let meta_lines = all.iter().position(|(n, _)| n == "metadata").map(|i| all.remove(i).1)?;
    let mut meta = HashMap::new();
    for line in meta_lines {
        let (k, v) = line.split_once('=').unwrap_or((&line, ""));
        // the last one wins, as in the map Forge makes
        meta.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
    }
    let get = |k: &str| meta.get(k).cloned().unwrap_or_default();
    let edition = Edition {
        code: get("code"),
        name: get("name"),
        date: get("date"),
        kind: get("type"),
        meta,
        sections: all.into_iter().filter(|(n, _)| !RESERVED_SECTIONS.contains(&n.as_str())).collect(),
    };
    (!edition.code.is_empty()).then_some(edition)
}

impl Data {
    /// Reads `res/editions`. `known` gives the name Forge's script has for a card name an edition lists, or `None` if
    /// there is no script for it, where Forge leaves the printing out.
    pub fn load(res: &Path, known: &dyn Fn(&str) -> Option<Known>) -> Self {
        let mut files = Vec::new();
        if let Ok(dir) = std::fs::read_dir(res.join("editions")) {
            for e in dir.flatten() {
                if e.path().extension().is_some_and(|x| x == "txt")
                    && let Ok(text) = std::fs::read_to_string(e.path())
                {
                    files.push(text);
                }
            }
        }
        Self::of(files.iter().map(String::as_str), known)
    }

    pub fn of<'a>(texts: impl Iterator<Item = &'a str>, known: &dyn Fn(&str) -> Option<Known>) -> Self {
        let mut editions: Vec<Edition> = texts.filter_map(edition_of).collect();
        // `CardEdition.compareTo`: by date, then by name; the newest first
        editions.sort_by(|a, b| (&b.date, &b.name).cmp(&(&a.date, &a.name)));
        let mut by_code = HashMap::new();
        for (i, e) in editions.iter().enumerate() {
            by_code.insert(e.code.to_ascii_lowercase(), i);
        }
        // `CardEdition.Collection.initAliases`, going through the editions by code: the alias, then the second code
        let mut by_alias = HashMap::new();
        let mut by_name_of_code: Vec<usize> = (0..editions.len()).collect();
        by_name_of_code.sort_by_key(|&i| editions[i].code.to_lowercase());
        for i in by_name_of_code {
            if let Some(alias) = editions[i].meta("alias") {
                by_alias.insert(alias.to_ascii_lowercase(), i);
            }
            let code2 = editions[i].meta("code2").unwrap_or(&editions[i].code).to_ascii_lowercase();
            by_alias.insert(code2, i);
        }
        let mut data = Self {
            editions,
            by_code,
            by_alias,
            recs: Vec::new(),
            all: Vec::new(),
            by_edition: Vec::new(),
            by_name: HashMap::new(),
        };
        let mut canon: HashMap<String, Option<Known>> = HashMap::new();
        for i in 0..data.editions.len() {
            let mut entries: Vec<(String, String, char, String, Option<String>)> = Vec::new();
            for (section, lines) in &data.editions[i].sections {
                if !NUMBERED.contains(&section.as_str()) {
                    continue;
                }
                for line in lines {
                    if let Some(e) = full_entry(line) {
                        entries.push((e.name, e.number, e.rarity, section.clone(), e.params.get("variant").cloned()));
                    }
                }
            }
            // `EditionEntry.compareTo`: name, collector number as five digits, rarity
            entries.sort_by(|a, b| {
                let key = |e: &(String, String, char, String, Option<String>)| {
                    (e.0.to_lowercase(), sortable_number(&e.1), RARITIES.find(e.2).unwrap_or(9))
                };
                key(a).cmp(&key(b))
            });
            let mut arts: HashMap<String, usize> = HashMap::new();
            let mut mine = Vec::new();
            for (name, number, rarity, section, functional) in entries {
                let Some(Known { name: card, variant, variants }) =
                    canon.entry(name.clone()).or_insert_with(|| known(&name)).clone()
                else {
                    continue;
                };
                // a printing of a variant that the script does not have is left out
                if let (Some(have), Some(want)) = (&variants, functional.as_deref().filter(|v| !v.is_empty()))
                    && !have.iter().any(|h| h == want)
                {
                    continue;
                }
                // counted by the name the edition lists, which can be another one than the card's
                let art = arts.entry(name.clone()).and_modify(|n| *n += 1).or_insert(1);
                let id = u32::try_from(data.recs.len()).expect("fewer than 4 billion printings");
                data.by_name.entry((i, card.to_lowercase())).or_default().push(id);
                data.recs.push(Rec { name: card, edition: i, number, rarity, art: *art, section, variant });
                mine.push(id);
            }
            data.by_edition.push(mine);
        }
        // the order of `getAllCards`: name without case, then the editions newest first, then as numbered
        let mut all: Vec<u32> = (0..u32::try_from(data.recs.len()).expect("fewer than 4 billion printings"))
            .filter(|r| !data.recs[*r as usize].variant)
            .collect();
        let lower: Vec<String> = data.recs.iter().map(|r| r.name.to_lowercase()).collect();
        all.sort_by(|a, b| {
            lower[*a as usize]
                .cmp(&lower[*b as usize])
                .then(data.recs[*a as usize].edition.cmp(&data.recs[*b as usize].edition))
                .then(a.cmp(b))
        });
        data.all = all;
        data
    }

    pub fn find_edition(&self, code: &str) -> Option<usize> {
        let lower = code.to_ascii_lowercase();
        self.by_code.get(&lower).or_else(|| self.by_alias.get(&lower)).copied()
    }

    pub fn rec(&self, pc: Pc) -> &Rec {
        &self.recs[pc.rec as usize]
    }

    /// The printings of an edition, as numbered.
    pub fn of_edition(&self, edition: usize) -> &[u32] {
        &self.by_edition[edition]
    }

    /// Every printing of a card in an edition, by collector number.
    pub fn of_card(&self, edition: usize, name: &str) -> &[u32] {
        self.by_name.get(&(edition, name.to_lowercase())).map_or(&[], Vec::as_slice)
    }

    /// The printing a request such as `Name|SET|[12]` or `Name|SET|2` names. Java: `CardDb.getCard`.
    pub fn request(&self, name: &str, set: &str, which: Option<&str>) -> Option<u32> {
        let e = self.find_edition(set)?;
        let here = self.of_card(e, name);
        let which = which.map(str::trim).filter(|w| !w.is_empty());
        let Some(which) = which else { return here.first().copied() };
        if let Some(number) = which.strip_prefix('[').and_then(|w| w.strip_suffix(']')) {
            return here.iter().copied().find(|r| self.recs[*r as usize].number.eq_ignore_ascii_case(number));
        }
        if let Ok(art) = which.parse::<usize>() {
            return here.iter().copied().find(|r| self.recs[*r as usize].art == art);
        }
        here.iter().copied().find(|r| self.recs[*r as usize].number.eq_ignore_ascii_case(which))
    }

    /// The printing with the lowest art index of a card in the newest edition that has it. Java: `getCard(name)`.
    pub fn newest(&self, name: &str) -> Option<u32> {
        let lower = name.to_lowercase();
        (0..self.editions.len()).find_map(|e| self.by_name.get(&(e, lower.clone())).and_then(|v| v.first().copied()))
    }

    /// `PaperCard.hashCode`, which orders the cards of a sheet. A foil card hashes differently.
    pub fn hash(&self, pc: Pc) -> i32 {
        let r = self.rec(pc);
        card_hash(&r.name, &self.editions[r.edition].code, &r.number, r.art, pc.foil)
    }
}

/// `PaperCard.hashCode`: `Objects.hash(name, edition, collectorNumber, artIndex, foil, flags)`, where nothing sets the
/// flags.
pub fn card_hash(name: &str, set: &str, number: &str, art: usize, foil: bool) -> i32 {
    let number = if number.is_empty() { "N.A." } else { number };
    combine(&[
        str_hash(name),
        str_hash(set),
        str_hash(number),
        i32::try_from(art).unwrap_or(0),
        bool_hash(foil),
        // `PaperCardFlags.hashCode`
        combine(&[0, bool_hash(false)]),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_a_section() {
        assert_eq!(
            entry("12a R Everythingamajig @X ${\"variant\": \"A\"}"),
            Some(("12a".into(), 'R', "Everythingamajig".into()))
        );
        assert_eq!(entry("262 L Plains @Rob Alexander"), Some(("262".into(), 'L', "Plains".into())));
        assert_eq!(
            entry("WS6 M Liliana, Dreadhorde General"),
            Some(("WS6".into(), 'M', "Liliana, Dreadhorde General".into()))
        );
        // no rarity: the letter is taken as the number, as Java's pattern does
        assert_eq!(entry("C Camel"), Some(("C".into(), '?', "Camel".into())));
    }

    #[test]
    fn printings_are_numbered_by_name_and_collector_number() {
        let m11 = "[metadata]\nCode=M11\nDate=2010-07-16\nName=Magic 2011\nType=Core\nBooster=1 Common\n[cards]\n\
                   149 C Lightning Bolt @A\n230 L Mountain\n229 L Mountain\n10 L Mountain\n";
        let d = Data::of([m11].into_iter(), &|n| Some(Known { name: n.to_owned(), variant: false, variants: None }));
        let e = d.find_edition("m11").expect("edition");
        let numbers: Vec<(&str, usize)> = d
            .of_card(e, "Mountain")
            .iter()
            .map(|r| (d.recs[*r as usize].number.as_str(), d.recs[*r as usize].art))
            .collect();
        assert_eq!(numbers, [("10", 1), ("229", 2), ("230", 3)]);
        assert!(d.editions[e].has_booster());
        assert_eq!(d.request("Mountain", "M11", Some("[229]")), d.of_card(e, "Mountain").get(1).copied());
    }
}
