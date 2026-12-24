//! What the editions say about cards: where each was printed first, and with which border now.

use std::collections::HashMap;
use std::sync::Arc;

/// Java: `CardEdition.BorderColor`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Border {
    #[default]
    Black,
    White,
    Silver,
    Gold,
}

impl Border {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "black" => Self::Black,
            "white" => Self::White,
            "silver" => Self::Silver,
            "gold" => Self::Gold,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Printed {
    /// The code of the oldest edition with this card. None if it is in no edition.
    pub first: Option<Arc<str>>,
    /// The border in the newest edition, which is the printing that Forge takes if nobody asks for another one.
    /// Java: `CardArtPreference.LATEST_ART_ALL_EDITIONS`.
    pub border: Border,
}

/// The sections of an edition that list cards. Java: `CardEdition.EditionSectionWithCollectorNumbers`.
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

#[derive(Clone, Debug, Default)]
pub struct Edition {
    /// Editions are ordered by date and then by name.
    pub date: String,
    pub name: String,
    pub code: Arc<str>,
    pub border: Border,
    pub cards: Vec<String>,
    /// Types that only this edition has, as it lists them.
    pub types: String,
}

impl Edition {
    /// Java: `CardEdition.Reader`.
    pub fn parse(text: &str) -> Self {
        let (mut edition, mut section) = (Self::default(), String::new());
        for line in text.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[') {
                section = name.trim_end_matches(']').to_owned();
            }
            if section.ends_with("Types") {
                edition.types.push_str(line);
                edition.types.push('\n');
            } else if section.eq_ignore_ascii_case("metadata")
                && let Some((key, value)) = line.split_once('=')
            {
                let value = value.trim();
                match key.trim().to_ascii_lowercase().as_str() {
                    // without a day it is the first one
                    "date" if value.len() <= 7 => edition.date = format!("{value}-01"),
                    "date" => edition.date = value.to_owned(),
                    "name" => edition.name = value.to_owned(),
                    "code" => edition.code = value.into(),
                    "border" => edition.border = Border::parse(value).unwrap_or_default(),
                    _ => {}
                }
            } else if !line.starts_with('[') && SECTIONS.contains(&section.to_ascii_lowercase().as_str()) {
                edition.cards.extend(card_name(line).map(str::to_owned));
            }
        }
        edition
    }
}

/// The name in a line such as `2† C Army of Allah @Brian Snõddy ${"variant": "A"}`. Java: `CardEdition.CARD_PATTERN`.
fn card_name(line: &str) -> Option<&str> {
    let name = line.split(" $").next()?.split(" @").next()?;
    let mut words = name.splitn(2, ' ');
    let (first, rest) = (words.next()?, words.next());
    // the number is there in all editions of today, and no card has a name that looks like one and the rarity
    let name = match rest {
        Some(rest) if first.chars().any(|c| c.is_ascii_digit()) || is_rarity(rest) => rest,
        _ => name,
    };
    let name = match name.split_once(' ') {
        Some((rarity, rest)) if rarity.len() == 1 && "SCURML".contains(rarity) => rest,
        _ => name,
    };
    Some(name.trim()).filter(|n| !n.is_empty())
}

fn is_rarity(rest: &str) -> bool {
    let mut letters = rest.chars();
    letters.next().is_some_and(|c| "SCURML".contains(c)) && letters.next() == Some(' ')
}

/// What all of them say about each name that they list.
pub fn printed(mut editions: Vec<Edition>) -> HashMap<String, Printed> {
    editions.sort_by(|a, b| (&a.date, &a.name).cmp(&(&b.date, &b.name)));
    let mut all: HashMap<String, Printed> = HashMap::new();
    for edition in &editions {
        for name in &edition.cards {
            let printed = all.entry(name.to_lowercase()).or_default();
            printed.first.get_or_insert_with(|| Arc::clone(&edition.code));
            printed.border = edition.border;
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_editions() {
        assert_eq!(card_name("2† C Army of Allah @Brian Snõddy"), Some("Army of Allah"));
        assert_eq!(card_name("C Camel"), Some("Camel"));
        assert_eq!(card_name("12a R Everythingamajig @X ${\"variant\": \"A\"}"), Some("Everythingamajig"));
        assert_eq!(card_name("WS6 M Liliana, Dreadhorde General"), Some("Liliana, Dreadhorde General"));
        let old =
            "[metadata]\nCode=ARN\nDate=1993-12-17\nName=Arabian Nights\n[cards]\n3 C Camel @S\n[tokens]\n1 djinn\n";
        let new =
            "[metadata]\nCode=TSB\nDate=2006-10\nName=Time\nBorder=Silver\n[cards]\n3 S Camel\n[CreatureTypes]\nOx\n";
        let editions = vec![Edition::parse(new), Edition::parse(old)];
        assert_eq!(editions[0].types, "[CreatureTypes]\nOx\n");
        let all = printed(editions);
        assert_eq!(all.len(), 1);
        assert_eq!(all["camel"], Printed { first: Some("ARN".into()), border: Border::Silver });
    }
}
