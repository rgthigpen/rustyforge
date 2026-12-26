//! What deck building needs to know about a card, by name: its types, costs, colour identity, what it may lead, and
//! where and how rarely it was printed. Java: what `CardRules`, `CardDb` and `CardEdition` answer for `DeckFormat`,
//! `GameFormat` and the deck generators.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use rf_cards::compile::Face;
use rf_cards::db::{CardDb, Entry};
use rf_cards::mana::Colors;
use rf_cards::{CoreType, Supertype};

/// One card, as deck building sees it.
#[derive(Clone, Debug, Default)]
pub struct Card {
    pub name: String,
    /// The front, and the other half of a card with two (Java: `mainPart` and `otherPart`).
    pub types: String,
    pub supertypes: Vec<Supertype>,
    pub core: Vec<CoreType>,
    pub subtypes: Vec<String>,
    pub other_core: Vec<CoreType>,
    /// `None` for a card without a mana cost.
    pub cost: Option<String>,
    pub mana_value: i32,
    pub other_mana_value: i32,
    /// Its cost is nothing but generic mana. Java: `ManaCost.isPureGeneric`.
    pub pure_generic: bool,
    pub colors: Colors,
    /// The colours of its cost alone. Java: `ManaCost.getColorProfile`.
    pub cost_colors: Colors,
    pub identity: Colors,
    pub oracle: String,
    /// The front's keyword lines as the script writes them.
    pub keywords: Vec<String>,
    pub statics: Vec<String>,
    pub power: Option<i32>,
    /// `RemAIDeck`, `RemRandomDeck`, `RemNonCommanderDecks`.
    pub no_ai: bool,
    pub no_random: bool,
    pub only_commander: bool,
    /// Whether it planeswalks or rolls the planar die, which only a game of Planechase lets it do (CR 701.31a).
    pub walks: bool,
}

/// Whether the text of a card has a player planeswalk, or roll the planar die, or has chaos ensue.
pub fn walks(oracle: &str) -> bool {
    let text = oracle.to_ascii_lowercase();
    let planeswalks = text.match_indices("planeswalk").any(|(i, w)| !text[i + w.len()..].starts_with("er"));
    planeswalks || text.contains("planar die") || text.contains("chaos ensues")
}

impl Card {
    fn of(entry: &Entry) -> Option<Self> {
        let front = entry.card.face(0)?;
        let other = entry.card.face(1);
        let raw = entry.raw.raw_face(0);
        let statics: Vec<String> = raw.map(|r| r.statics.iter().map(|l| l.text.clone()).collect()).unwrap_or_default();
        let mut identity = face_identity(front, &statics);
        if let Some(other) = other {
            let more = entry.raw.raw_face(1).map(|r| r.statics.iter().map(|l| l.text.clone()).collect::<Vec<_>>());
            identity = identity.union(face_identity(other, &more.unwrap_or_default()));
        }
        if let Some(over) = entry.card.color_identity_override {
            identity = Colors(u8::try_from(over & 31).unwrap_or(0));
        }
        let ai = &entry.card.deck_ai;
        Some(Self {
            name: entry.card.name(),
            types: front.types.to_string(),
            supertypes: front.types.supertypes.clone(),
            core: front.types.core.clone(),
            subtypes: front.types.subtypes.clone(),
            other_core: other.map(|o| o.types.core.clone()).unwrap_or_default(),
            cost: front.mana_cost.as_ref().map(ToString::to_string),
            mana_value: front.mana_cost.as_ref().map_or(0, |c| c.mana_value()),
            other_mana_value: other.and_then(|o| o.mana_cost.as_ref()).map_or(0, |c| c.mana_value()),
            pure_generic: front.mana_cost.as_ref().is_none_or(|c| c.symbols.is_empty()),
            colors: front.colors,
            cost_colors: front.mana_cost.as_ref().map_or(Colors::NONE, |c| c.colors()),
            identity,
            oracle: front.oracle.clone(),
            keywords: raw.map(|r| r.keywords.iter().map(|l| l.text.clone()).collect()).unwrap_or_default(),
            statics,
            power: front.power.as_ref().map(|p| p.base),
            no_ai: ai.no_ai_decks,
            no_random: ai.no_random_decks,
            only_commander: ai.no_non_commander_decks,
            walks: walks(&front.oracle),
        })
    }

    pub fn is(&self, t: CoreType) -> bool {
        self.core.contains(&t)
    }

    pub fn legendary(&self) -> bool {
        self.supertypes.contains(&Supertype::Legendary)
    }

    pub fn basic_land(&self) -> bool {
        self.supertypes.contains(&Supertype::Basic) && self.is(CoreType::Land)
    }

    pub fn has_keyword(&self, k: &str) -> bool {
        self.keywords.iter().any(|w| w == k)
    }

    /// Java: `CardRules.canBeCreature`, which counts Grist.
    pub fn can_be_creature(&self) -> bool {
        self.is(CoreType::Creature)
            || self
                .statics
                .iter()
                .any(|s| s.contains("CharacteristicDefining$ True") && s.contains("AddType$ Creature"))
    }

    pub fn can_be_background(&self) -> bool {
        self.subtypes.iter().any(|s| s == "Background")
    }

    /// Java: `CardRules.canBeCommander`.
    pub fn can_be_commander(&self) -> bool {
        if self.oracle.contains("can be your commander") || self.can_be_background() {
            return true;
        }
        if !self.legendary() {
            return false;
        }
        if self.can_be_creature() || self.subtypes.iter().any(|s| s == "Vehicle") {
            return true;
        }
        self.subtypes.iter().any(|s| s == "Spacecraft")
            && self.statics.iter().any(|s| s.contains("Station$ ") && s.contains("SetPower$ "))
    }

    /// Java: `CardRules.canBeOathbreaker`.
    pub fn can_be_oathbreaker(&self) -> bool {
        self.oracle.contains("can be your commander") || self.is(CoreType::Planeswalker)
    }

    /// Java: `CardRules.canBeSignatureSpell`.
    pub fn can_be_signature_spell(&self) -> bool {
        self.is(CoreType::Instant) || self.is(CoreType::Sorcery)
    }

    /// Java: `CardRules.canBeBrawlCommander`, and `canBeTinyLeadersCommander`, which is the same.
    pub fn can_be_brawl_commander(&self) -> bool {
        self.legendary() && (self.can_be_creature() || self.is(CoreType::Planeswalker))
    }

    fn partner_with(&self) -> Option<&str> {
        self.keywords.iter().find_map(|k| k.strip_prefix("Partner with:")?.split(':').next())
    }

    fn partner_type(&self) -> Option<&str> {
        self.keywords.iter().find_map(|k| k.strip_prefix("Partner:")?.split(':').next())
    }

    fn doctor(&self) -> bool {
        self.subtypes.len() == 2
            && self.subtypes.iter().any(|s| s == "Time Lord")
            && self.subtypes.iter().any(|s| s == "Doctor")
    }

    /// Java: `CardRules.canBePartnerCommanders`, without Commander Draft's implied partners.
    pub fn can_partner(&self, b: &Self) -> bool {
        self.partnership(b, false).is_some()
    }

    /// Java: `CardRules.canBePartnerCommanders(b, impliedPartnership)`.
    pub fn can_partner_implied(&self, b: &Self, implied: bool) -> bool {
        self.partnership(b, implied).is_some()
    }

    /// How two cards may lead a deck together, if they may: `partner`, `partner with`, `friends` (the same
    /// `Partner:` type), `background`, `doctor`, or with `implied` (Commander Masters: every commander that is not a
    /// Background and has Partner or at most one colour in its identity) `implied`.
    pub fn partnership(&self, b: &Self, implied: bool) -> Option<&'static str> {
        let implies = |c: &Self| {
            c.can_be_commander() && !c.can_be_background() && (c.has_keyword("Partner") || c.identity.count() <= 1)
        };
        if self.has_keyword("Partner") && b.has_keyword("Partner") {
            Some("partner")
        } else if b.partner_with() == Some(self.name.as_str()) && self.partner_with() == Some(b.name.as_str()) {
            Some("partner with")
        } else if self.partner_type().is_some_and(|t| b.partner_type() == Some(t)) {
            Some("friends")
        } else if (self.has_keyword("Choose a Background") && b.can_be_background())
            || (b.has_keyword("Choose a Background") && self.can_be_background())
        {
            Some("background")
        } else if (self.doctor() && b.has_keyword("Doctor's companion"))
            || (self.has_keyword("Doctor's companion") && b.doctor())
        {
            Some("doctor")
        } else if implied && implies(self) && implies(b) {
            Some("implied")
        } else {
            None
        }
    }

    /// Java: `CardRules.canBePartnerCommander`.
    pub fn can_be_partner(&self) -> bool {
        if self.can_be_background() {
            return true;
        }
        self.can_be_commander()
            && (self.has_keyword("Partner")
                || self.partner_with().is_some()
                || self.partner_type().is_some()
                || self.has_keyword("Choose a Background")
                || self.has_keyword("Doctor's companion")
                || self.doctor())
    }

    /// Java: `CardRules.getAddsWildCardColor`.
    pub fn adds_wild_color(&self) -> bool {
        self.oracle.contains(" is your commander, choose a color before the game begins.")
    }

    /// Java: `DeckFormat.canHaveAnyNumberOf`.
    pub fn any_number(&self) -> bool {
        self.basic_land() || self.has_keyword("A deck can have any number of cards named CARDNAME.")
    }

    /// Java: `DeckFormat.canHaveSpecificNumberInDeck`, the magnitude of `DeckLimit`.
    pub fn deck_limit(&self) -> Option<usize> {
        self.keywords.iter().find_map(|k| k.strip_prefix("DeckLimit:")?.split(':').next()?.trim().parse().ok())
    }

    pub fn is_spell(&self) -> bool {
        !self.is(CoreType::Land)
    }
}

/// CR 903.4. Java: `CardRules.calculateColorIdentity` for one face.
fn face_identity(face: &Face, statics: &[String]) -> Colors {
    if statics.iter().any(|s| s.contains("CharacteristicDefining$ True") && s.contains("SetColor$ All")) {
        return Colors::ALL;
    }
    let mut all = face.colors;
    if all == Colors::ALL {
        return all;
    }
    let (mut reminder, mut symbol) = (false, false);
    for (i, c) in face.oracle.char_indices() {
        match c {
            '(' => reminder = i > 0,
            ')' => reminder = false,
            '{' => symbol = true,
            '}' => symbol = false,
            'W' | 'U' | 'B' | 'R' | 'G' if symbol && !reminder => {
                all = all.union(Colors::from_name(&c.to_string()).unwrap_or(Colors::NONE));
            }
            _ => {}
        }
    }
    all
}

/// Where a card was printed: the edition's code and the rarity letter there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Print {
    pub set: Arc<str>,
    pub rarity: char,
}

/// Every card, and where each was printed.
pub struct Cards {
    by_name: HashMap<String, Arc<Card>>,
    /// In the order of Forge's card folder.
    pub all: Vec<Arc<Card>>,
    prints: HashMap<String, Vec<Print>>,
    /// Names that an edition lists as rebalanced (`A-` cards of Alchemy).
    rebalanced: HashSet<String>,
    /// What each card was printed as, by lower-case name: see `Cards::real` and `Cards::on_paper`.
    printed: HashMap<String, Printed>,
}

/// Whether a card has a printing that tournaments know, and whether it has one on paper.
#[derive(Clone, Copy, Default)]
struct Printed {
    real: bool,
    paper: bool,
}

impl Cards {
    pub fn new(db: &CardDb, res: &Path) -> Self {
        let mut by_name = HashMap::new();
        let mut all = Vec::new();
        for entry in &db.entries {
            let Some(card) = Card::of(entry) else { continue };
            let card = Arc::new(card);
            for (_, face) in &entry.card.faces {
                by_name.entry(face.name.to_lowercase()).or_insert_with(|| Arc::clone(&card));
            }
            by_name.insert(card.name.to_lowercase(), Arc::clone(&card));
            all.push(card);
        }
        let (prints, rebalanced, printed) = editions(res);
        Self { by_name, all, prints, rebalanced, printed }
    }

    pub fn get(&self, name: &str) -> Option<&Arc<Card>> {
        self.by_name.get(&name.to_lowercase())
    }

    /// All printings of a card, which editions list by its whole name or by its front.
    pub fn prints(&self, name: &str) -> &[Print] {
        let key = name.to_lowercase();
        let found = self.prints.get(&key).or_else(|| self.prints.get(key.split(" // ").next()?));
        found.map_or(&[], Vec::as_slice)
    }

    fn printed(&self, name: &str) -> Printed {
        let key = name.to_lowercase();
        let found = self.printed.get(&key).or_else(|| self.printed.get(key.split(" // ").next()?));
        found.copied().unwrap_or_default()
    }

    /// Whether it is a card of the game proper: no joke, playtest or gift card, which no format allows although no
    /// list of banned cards names them. The cards of Unfinity that are legal are listed apart (`[eternal]`).
    pub fn real(&self, name: &str) -> bool {
        self.printed(name).real
    }

    /// A real card that was printed on paper, not only made for Arena.
    pub fn on_paper(&self, name: &str) -> bool {
        self.printed(name).paper
    }

    /// Java: `StaticData.isRebalanced`.
    pub fn rebalanced(&self, name: &str) -> bool {
        name.starts_with("A-") && self.rebalanced.contains(&name.to_lowercase())
    }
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

type Editions = (HashMap<String, Vec<Print>>, HashSet<String>, HashMap<String, Printed>);

/// Every printing listed by the editions, by lower-case name. Java: `CardEdition.Reader`.
fn editions(res: &Path) -> Editions {
    let mut prints: HashMap<String, Vec<Print>> = HashMap::new();
    let mut rebalanced = HashSet::new();
    let mut printed: HashMap<String, Printed> = HashMap::new();
    let Ok(dir) = std::fs::read_dir(res.join("editions")) else { return (prints, rebalanced, printed) };
    for entry in dir.flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
        let (mut code, mut section, mut cards) = (String::new(), String::new(), Vec::new());
        let mut kind = String::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            if let Some(name) = line.strip_prefix('[') {
                section = name.trim_end_matches(']').to_ascii_lowercase();
                continue;
            }
            if section == "metadata" {
                if let Some(value) = line.strip_prefix("Code=") {
                    code = value.trim().to_owned();
                } else if let Some(value) = line.strip_prefix("Type=") {
                    kind = value.trim().to_owned();
                }
            } else if SECTIONS.contains(&section.as_str())
                && let Some((rarity, name)) = card_line(line)
            {
                if section == "rebalanced" {
                    rebalanced.insert(name.to_lowercase());
                }
                cards.push((rarity, name.to_lowercase(), section == "eternal"));
            }
        }
        if code.is_empty() {
            continue;
        }
        // Forge files the paper promos of Gatherer with the online sets
        let paper = kind != "Online" || code == "MBP";
        let set: Arc<str> = code.into();
        for (rarity, name, eternal) in cards {
            let real = kind != "Funny" || eternal;
            let p = printed.entry(name.clone()).or_default();
            p.real |= real;
            p.paper |= real && paper;
            let list = prints.entry(name).or_default();
            if !list.iter().any(|p| p.set == set && p.rarity == rarity) {
                list.push(Print { set: Arc::clone(&set), rarity });
            }
        }
    }
    (prints, rebalanced, printed)
}

/// The rarity and name in a line such as `123 C Name @Artist $...`. Java: `CardEdition.CARD_PATTERN`.
fn card_line(line: &str) -> Option<(char, &str)> {
    let line = line.split(" $").next()?.split(" @").next()?.trim();
    let mut words = line.splitn(3, ' ');
    let first = words.next()?;
    let rarity_of = |w: &str| (w.len() == 1 && "SCURML".contains(w)).then(|| w.chars().next()).flatten();
    // `C Camel`: no number
    if let Some(r) = rarity_of(first) {
        return Some((r, line[2..].trim()));
    }
    let second = words.next()?;
    let rest = words.next();
    match (rarity_of(second), rest) {
        (Some(r), Some(rest)) => Some((r, rest.trim())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::card_line;

    #[test]
    fn edition_lines() {
        assert_eq!(card_line("2† C Army of Allah @Brian Snõddy"), Some(('C', "Army of Allah")));
        assert_eq!(card_line("C Camel"), Some(('C', "Camel")));
        assert_eq!(card_line("12a R Everythingamajig @X ${\"variant\": \"A\"}"), Some(('R', "Everythingamajig")));
        assert_eq!(card_line("WS6 M Liliana, Dreadhorde General"), Some(('M', "Liliana, Dreadhorde General")));
        assert_eq!(card_line("262 L Plains @Rob Alexander"), Some(('L', "Plains")));
    }
}

#[cfg(test)]
mod walks_tests {
    use super::walks;

    #[test]
    fn what_needs_planechase_is_found_in_the_text() {
        assert!(walks("When you do, planeswalk."));
        assert!(walks("Roll the planar die."));
        assert!(walks("Whenever chaos ensues, draw a card."));
        assert!(!walks("Loyalty abilities of each planeswalker you control cost less."));
        assert!(!walks("Draw a card."));
    }
}
