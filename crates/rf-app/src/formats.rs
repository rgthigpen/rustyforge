//! Which decks may be played in which game: Forge's formats (`res/formats`, Java `GameFormat`) and the deck rules of
//! its game types (Java `DeckFormat`), checked the way Forge's lobby checks them (`GameLobby.startGame`) and the way
//! its deck lists leave out decks with cards a Commander variant does not allow (`DeckProxy.getAllBrawlDecks` and the
//! like).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rf_cards::mana::Colors;

use crate::cards::{Card, Cards};
use crate::decks::{Deck, Line};

/// Java: `GameFormat.FormatType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FormatType {
    Sanctioned,
    Casual,
    Commander,
    Digital,
    Archived,
    Custom,
}

/// One of Forge's formats.
#[derive(Clone, Debug, Default)]
pub struct Format {
    pub name: String,
    pub kind: Option<FormatType>,
    pub commander: bool,
    pub arena: bool,
    pub order: i32,
    pub sets: Vec<String>,
    pub banned: HashSet<String>,
    pub restricted: HashSet<String>,
    pub restricted_legendary: bool,
    pub additional: HashSet<String>,
    pub rarities: Vec<char>,
    pub singleton: bool,
    pub min_main: usize,
    pub max_points: i32,
    pub points: HashMap<String, i32>,
    pub banned_as_commander: HashSet<String>,
    pub banned_as_companion: HashSet<String>,
    card_pool: Option<String>,
}

/// The files Forge reads when archived formats are off, its default. Java: `GameFormat.Reader.coreFormats`.
const CORE: [&str; 15] = [
    "Standard.txt",
    "Pioneer.txt",
    "Historic.txt",
    "Modern.txt",
    "Legacy.txt",
    "Vintage.txt",
    "Commander.txt",
    "Extended.txt",
    "Brawl.txt",
    "Oathbreaker.txt",
    "DuelCommander.txt",
    "Premodern.txt",
    "Pauper.txt",
    "PreDH.txt",
    "Canadian Highlander.txt",
];

fn list(value: &str, sep: &str) -> Vec<String> {
    value.split(sep).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect()
}

impl Format {
    /// Java: `GameFormat.Reader.read`.
    fn parse(text: &str) -> Option<Self> {
        let mut f = Self::default();
        let mut in_format = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                in_format = line.eq_ignore_ascii_case("[format]");
                continue;
            }
            let Some((key, value)) = line.split_once(':').filter(|_| in_format) else { continue };
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "name" => f.name = value.to_owned(),
                "type" => {
                    f.kind = Some(match value.to_ascii_lowercase().as_str() {
                        "sanctioned" => FormatType::Sanctioned,
                        "casual" => FormatType::Casual,
                        "commander" => FormatType::Commander,
                        "digital" => FormatType::Digital,
                        "archived" | "historic" => FormatType::Archived,
                        _ => FormatType::Custom,
                    });
                }
                "subtype" => {
                    f.commander = value.eq_ignore_ascii_case("commander");
                    f.arena = value.eq_ignore_ascii_case("arena");
                }
                "order" => f.order = value.parse().unwrap_or(0),
                "sets" => f.sets = list(value, ", "),
                "banned" => f.banned = list(value, "; ").into_iter().collect(),
                "restricted" => f.restricted = list(value, "; ").into_iter().collect(),
                "restrictedlegendary" => f.restricted_legendary = value.eq_ignore_ascii_case("true"),
                "additional" => f.additional = list(value, "; ").into_iter().collect(),
                "rarities" => f.rarities = list(value, ", ").iter().filter_map(|r| rarity(r)).collect(),
                "singleton" => f.singleton = value.eq_ignore_ascii_case("true"),
                "mindecksize" => f.min_main = value.parse().unwrap_or(0),
                "maxpoints" => f.max_points = value.parse().unwrap_or(0),
                "points" => {
                    for entry in value.split("; ") {
                        if let Some((name, n)) = entry.rsplit_once('=')
                            && let Ok(n) = n.trim().parse()
                        {
                            f.points.insert(name.trim().to_owned(), n);
                        }
                    }
                }
                "bannedascommander" => f.banned_as_commander = list(value, "; ").into_iter().collect(),
                "bannedascompanion" => f.banned_as_companion = list(value, "; ").into_iter().collect(),
                "cardpool" => f.card_pool = Some(value.to_owned()),
                _ => {}
            }
        }
        (!f.name.is_empty()).then_some(f)
    }

    /// Whether a card may be in a deck of this format. Java: `GameFormat.buildFilter`, with `wasPrintedInSets` and
    /// `wasPrintedAtRarity`, which look at every printing. Unlike there, joke cards are never allowed, and cards made
    /// for Arena only where the format is Arena's or names its sets.
    pub fn allows(&self, cards: &Cards, name: &str) -> bool {
        if self.additional.contains(name) {
            return true;
        }
        if self.banned.contains(name) {
            return false;
        }
        // Arena formats take the rebalanced cards and leave out their originals; the others the other way round
        if self.arena {
            if cards.rebalanced(&format!("A-{name}")) {
                return false;
            }
        } else if cards.rebalanced(name) {
            return false;
        }
        if !cards.real(name) || self.sets.is_empty() && !self.arena && !cards.on_paper(name) {
            return false;
        }
        let prints = cards.prints(name);
        if !self.sets.is_empty() && !prints.iter().any(|p| self.sets.iter().any(|s| **s == *p.set)) {
            return false;
        }
        self.rarities.is_empty() || prints.iter().any(|p| self.rarities.contains(&p.rarity))
    }

    /// Java: `GameFormat.getDeckConformanceProblem`.
    pub fn problem(&self, deck: &Deck, cards: &Cards) -> Option<String> {
        let main = deck.main_count();
        if main < self.min_main {
            return Some(format!("has {main} cards, fewer than {}", self.min_main));
        }
        let pool = pool(deck.all());
        let illegal: Vec<&str> = pool.iter().filter(|(n, _)| !self.allows(cards, n)).map(|(n, _)| n.as_str()).collect();
        if !illegal.is_empty() {
            return Some(format!("has cards that are not allowed: {}", illegal.join(", ")));
        }
        if !self.restricted.is_empty() || self.restricted_legendary {
            let over: Vec<&str> = pool
                .iter()
                .filter(|(n, count)| {
                    let legend = cards.get(n).is_some_and(|c| {
                        c.legendary() && !c.is(rf_cards::CoreType::Planeswalker) && self.restricted_legendary
                    });
                    *count > 1 && (self.restricted.contains(n.as_str()) || legend)
                })
                .map(|(n, _)| n.as_str())
                .collect();
            if !over.is_empty() {
                return Some(format!("has more than one of the restricted {}", over.join(", ")));
            }
        }
        if self.singleton {
            let extra: Vec<&str> = pool
                .iter()
                .filter(|(n, count)| {
                    let most = cards
                        .get(n)
                        .map_or(1, |c| if c.any_number() { usize::MAX } else { c.deck_limit().unwrap_or(1) });
                    *count > most
                })
                .map(|(n, _)| n.as_str())
                .collect();
            if !extra.is_empty() {
                return Some(format!("has more than one {}", extra.join(", ")));
            }
        }
        if self.max_points > 0 {
            let total: i32 = pool.iter().map(|(n, c)| self.points.get(n).copied().unwrap_or(0) * *c as i32).sum();
            if total > self.max_points {
                return Some(format!("has {total} points, more than {}", self.max_points));
            }
        }
        None
    }
}

/// Java: `CardRarity.smartValueOf` for the short names formats use.
fn rarity(name: &str) -> Option<char> {
    let r = match name.to_ascii_lowercase().as_str() {
        "l" | "basic land" => 'L',
        "c" | "common" => 'C',
        "u" | "uncommon" => 'U',
        "r" | "rare" => 'R',
        "m" | "mythic rare" => 'M',
        "s" | "special" => 'S',
        _ => return None,
    };
    Some(r)
}

/// Cards by name with how many of each, every printing counted together.
fn pool<'a>(lines: impl Iterator<Item = &'a Line>) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for l in lines {
        match out.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(&l.name)) {
            Some((_, c)) => *c += l.count,
            None => out.push((l.name.clone(), l.count)),
        }
    }
    out
}

/// Forge's formats that its lobby offers.
#[derive(Clone, Debug, Default)]
pub struct Formats {
    pub all: Vec<Format>,
}

impl Formats {
    /// Java: `GameFormat.Reader` without archived formats, `readAll` and `withCardPool`.
    pub fn load(res: &Path) -> Self {
        let mut all = Vec::new();
        let mut files = Vec::new();
        collect(&res.join("formats"), &mut files);
        files.sort();
        for file in files {
            let core = file.file_name().and_then(|n| n.to_str()).is_some_and(|n| CORE.contains(&n));
            let Some(f) = core.then(|| std::fs::read_to_string(&file).ok()).flatten().and_then(|t| Format::parse(&t))
            else {
                continue;
            };
            all.retain(|o: &Format| o.name != f.name);
            all.push(f);
        }
        let mut pending: Vec<Format> = Vec::new();
        all.retain(|f| {
            if f.card_pool.is_some() {
                pending.push(f.clone());
            }
            f.card_pool.is_none()
        });
        let mut built = true;
        while built {
            built = false;
            pending.retain(|f| {
                let Some(base) = all.iter().find(|b| Some(&b.name) == f.card_pool.as_ref()).cloned() else {
                    return true;
                };
                let mut new = f.clone();
                new.sets = base.sets;
                new.rarities = base.rarities;
                new.banned.extend(base.banned);
                new.additional.extend(base.additional);
                new.card_pool = None;
                all.push(new);
                built = true;
                false
            });
        }
        Self { all }
    }

    pub fn get(&self, name: &str) -> Option<&Format> {
        self.all.iter().find(|f| f.name == name)
    }

    /// The formats a constructed game can be played in, in Forge's order: those that are not about commanders and
    /// not archived. Java: `FormatChoices.get`.
    pub fn constructed(&self) -> Vec<&Format> {
        let mut out: Vec<&Format> =
            self.all.iter().filter(|f| !f.commander && !matches!(f.kind, Some(FormatType::Archived) | None)).collect();
        out.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
        out
    }
}

fn collect(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "txt") {
            out.push(path);
        }
    }
}

/// The kinds of game the setup table offers. Java: `GameType` and the lobby's variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Duel,
    FreeForAll,
    Commander,
    Brawl,
    Oathbreaker,
    TinyLeaders,
    DuelCommander,
}

impl Kind {
    pub const ALL: [Self; 7] = [
        Self::Duel,
        Self::FreeForAll,
        Self::Commander,
        Self::Brawl,
        Self::Oathbreaker,
        Self::TinyLeaders,
        Self::DuelCommander,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Duel => "duel",
            Self::FreeForAll => "ffa",
            Self::Commander => "commander",
            Self::Brawl => "brawl",
            Self::Oathbreaker => "oathbreaker",
            Self::TinyLeaders => "tiny",
            Self::DuelCommander => "duelcmd",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == key)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Duel => "One on one",
            Self::FreeForAll => "Free-for-all",
            Self::Commander => "Commander",
            Self::Brawl => "Brawl",
            Self::Oathbreaker => "Oathbreaker",
            Self::TinyLeaders => "Tiny Leaders",
            Self::DuelCommander => "Duel Commander",
        }
    }

    pub fn commander(self) -> bool {
        !matches!(self, Self::Duel | Self::FreeForAll)
    }

    /// How many opponents may sit at the table.
    pub fn opponents(self) -> (usize, usize) {
        match self {
            Self::Duel | Self::DuelCommander => (1, 1),
            _ => (1, 3),
        }
    }

    /// The deck rules. Java: `GameType.getDeckFormat`.
    pub fn rules(self) -> DeckRules {
        let (main, side, copies, format) = match self {
            Self::Duel | Self::FreeForAll => ((60, usize::MAX), Some((0, 15)), 4, None),
            Self::Commander => ((99, 99), Some((0, 10)), 1, Some("Commander")),
            Self::Oathbreaker => ((58, 58), Some((0, 10)), 1, Some("Oathbreaker")),
            Self::Brawl => ((99, 99), Some((0, 15)), 1, Some("Brawl")),
            Self::TinyLeaders => ((49, 49), Some((0, 10)), 1, None),
            Self::DuelCommander => ((99, 99), Some((0, 1)), 1, Some("Duel Commander")),
        };
        DeckRules { kind: self, main, side, copies, format, implied: false, draft: false }
    }
}

/// Java: `DeckFormat`, for the game types that the setup offers.
#[derive(Clone, Copy, Debug)]
pub struct DeckRules {
    pub kind: Kind,
    pub main: (usize, usize),
    pub side: Option<(usize, usize)>,
    pub copies: usize,
    /// The format whose cards it allows, as a paper-card filter. Java: `StaticData.getCommanderPredicate` and the
    /// like; `DeckFormat.getDeckConformanceProblem` never looks at it, the deck lists and generators do.
    pub format: Option<&'static str>,
    /// Commander Masters' implied partnership: any two commanders that are not Backgrounds and have Partner or one
    /// colour at most may lead the deck together. Java: `DeckFormat.canPartner`.
    pub implied: bool,
    /// Java: `DeckFormat.CommanderDraft`.
    pub draft: bool,
}

/// Tiny Leaders' own banned list. Java: `DeckFormat.TinyLeaders`.
const TINY_BANNED: [&str; 51] = [
    "Ancestral Recall",
    "Balance",
    "Black Lotus",
    "Black Vise",
    "Channel",
    "Chaos Orb",
    "Contract From Below",
    "Counterbalance",
    "Darkpact",
    "Demonic Attorney",
    "Demonic Tutor",
    "Earthcraft",
    "Edric, Spymaster of Trest",
    "Falling Star",
    "Fastbond",
    "Flash",
    "Goblin Recruiter",
    "Grindstone",
    "Hermit Druid",
    "Imperial Seal",
    "Jeweled Bird",
    "Karakas",
    "Library of Alexandria",
    "Mana Crypt",
    "Mana Drain",
    "Mana Vault",
    "Metalworker",
    "Mind Twist",
    "Mishra's Workshop",
    "Mox Emerald",
    "Mox Jet",
    "Mox Pearl",
    "Mox Ruby",
    "Mox Sapphire",
    "Najeela, the Blade Blossom",
    "Necropotence",
    "Shahrazad",
    "Skullclamp",
    "Sol Ring",
    "Strip Mine",
    "Survival of the Fittest",
    "Sword of Body and Mind",
    "Time Vault",
    "Time Walk",
    "Timetwister",
    "Timmerian Fiends",
    "Tolarian Academy",
    "Umezawa's Jitte",
    "Vampiric Tutor",
    "Wheel of Fortune",
    "Yawgmoth's Will",
];
const TINY_BANNED_COMMANDERS: [&str; 3] =
    ["Derevi, Empyrial Tactician", "Erayo, Soratami Ascendant", "Rofellos, Llanowar Emissary"];

impl DeckRules {
    /// Java: `DeckFormat.CommanderDraft`: 59 to 99 cards and the commander(s), any number of copies, and the colour
    /// identity of the commanders counts for the main deck only. `implied` if the drafted sets imply partnership
    /// (`DeckFormat.hasImpliedPartnership`).
    pub fn commander_draft(implied: bool) -> Self {
        Self {
            main: (59, 99),
            side: None,
            copies: usize::MAX,
            format: None,
            implied,
            draft: true,
            ..Kind::Commander.rules()
        }
    }

    /// Java: the `cardPoolFilter` of `DeckFormat`, which only Tiny Leaders has.
    fn pool_filter(&self, card: &Card) -> bool {
        self.kind != Kind::TinyLeaders
            || card.mana_value <= 3 && card.other_mana_value <= 3 && !TINY_BANNED.contains(&card.name.as_str())
    }

    /// Java: `DeckFormat.isLegalCommander`.
    pub fn legal_commander(&self, card: &Card, formats: &Formats) -> bool {
        if !self.pool_filter(card) {
            return false;
        }
        match self.kind {
            Kind::Oathbreaker => card.can_be_oathbreaker(),
            Kind::Brawl => card.can_be_brawl_commander(),
            Kind::TinyLeaders => card.can_be_brawl_commander() && !TINY_BANNED_COMMANDERS.contains(&card.name.as_str()),
            Kind::DuelCommander => {
                let dc = formats.get("Duel Commander");
                card.can_be_commander()
                    && dc.is_none_or(|f| !f.banned.contains(&card.name) && !f.banned_as_commander.contains(&card.name))
            }
            _ => card.can_be_commander(),
        }
    }

    /// Whether a card may be in such a deck. Java: `DeckFormat.isLegalCard`. Without a format: any real paper card.
    pub fn legal_card(&self, card: &Card, cards: &Cards, formats: &Formats) -> bool {
        self.pool_filter(card)
            && match self.format.and_then(|f| formats.get(f)) {
                Some(f) => f.allows(cards, &card.name),
                None => cards.on_paper(&card.name),
            }
    }

    /// What is wrong with a deck for this kind of game, if anything. Java: `DeckFormat.getDeckConformanceProblem`;
    /// for Brawl, Tiny Leaders and Duel Commander also `hasLegalCardsPredicate`, which leaves such decks out of
    /// Forge's lists.
    pub fn problem(&self, deck: &Deck, cards: &Cards, formats: &Formats) -> Option<String> {
        let (mut min, mut max) = self.main;
        let commanders: Vec<&Line> = deck.commander.iter().collect();
        if self.kind.commander() {
            if let Some(p) = self.commander_problem(deck, cards, formats) {
                return Some(p);
            }
            if self.kind != Kind::Oathbreaker && commanders.len() == 2 {
                min -= 1;
                max -= 1;
            }
        }
        let size = deck.main_count();
        if size < min {
            return Some(format!("should have at least {min} cards"));
        }
        if size > max {
            return Some(format!("should have no more than {max} cards"));
        }
        let all: Vec<&Line> = deck.all().collect();
        if self.kind == Kind::TinyLeaders {
            let bad: Vec<&str> = all
                .iter()
                .filter(|l| cards.get(&l.name).is_some_and(|c| !self.pool_filter(c)))
                .map(|l| l.name.as_str())
                .collect();
            if !bad.is_empty() {
                return Some(format!("contains the following illegal cards: {}", bad.join(", ")));
            }
        }
        let counted = pool(deck.main.iter().chain(&deck.sideboard).chain(if self.kind.commander() {
            &deck.commander[..]
        } else {
            &[]
        }));
        for (name, count) in &counted {
            let Some(card) = cards.get(name) else { return Some(format!("contains the nonexisting card {name}")) };
            if card.any_number() {
                continue;
            }
            if let Some(limit) = card.deck_limit() {
                let in_main: usize =
                    deck.main.iter().filter(|l| l.name.eq_ignore_ascii_case(name)).map(|l| l.count).sum();
                if in_main > limit {
                    return Some(format!("must not contain more than {limit} copies of the card {name}"));
                }
                continue;
            }
            if *count > self.copies {
                return Some(format!("must not contain more than {} copies of the card {name}", self.copies));
            }
        }
        let side: usize = deck.sideboard.iter().map(|l| l.count).sum();
        if let Some((lo, hi)) = self.side
            && side > 0
            && !(lo..=hi).contains(&side)
        {
            return Some(format!("must have a sideboard of {lo} to {hi} cards or no sideboard at all"));
        }
        if self.kind == Kind::DuelCommander {
            let dc = formats.get("Duel Commander");
            for l in &deck.sideboard {
                let card = cards.get(&l.name);
                if !card.is_some_and(|c| c.keywords.iter().any(|k| k.starts_with("Companion"))) {
                    return Some(format!("{} is in the sideboard, which holds only a companion", l.name));
                }
                if dc.is_some_and(|f| f.banned_as_companion.contains(&l.name)) {
                    return Some(format!("{} is banned as a companion", l.name));
                }
            }
        }
        if matches!(self.kind, Kind::Brawl | Kind::TinyLeaders | Kind::DuelCommander)
            && let Some(f) = self.format.and_then(|f| formats.get(f))
        {
            let bad: Vec<&str> = all.iter().filter(|l| !f.allows(cards, &l.name)).map(|l| l.name.as_str()).collect();
            if !bad.is_empty() {
                return Some(format!("has cards that are not allowed: {}", bad.join(", ")));
            }
        }
        None
    }

    /// Java: `DeckFormat.getCommanderConformanceProblem`, without the colour rules that some commanders bring
    /// (`DeckRule:ColorIdentity`).
    fn commander_problem(&self, deck: &Deck, cards: &Cards, formats: &Formats) -> Option<String> {
        let found: Vec<&Card> = deck.commander.iter().filter_map(|l| cards.get(&l.name).map(AsRef::as_ref)).collect();
        if found.len() < deck.commander.len() {
            let missing = deck.commander.iter().find(|l| cards.get(&l.name).is_none()).map(|l| l.name.clone());
            return Some(format!("contains the nonexisting card {}", missing.unwrap_or_default()));
        }
        let mut identity;
        let mut wild = 0;
        if self.kind == Kind::Oathbreaker {
            let Some(oathbreaker) = found.iter().find(|c| c.can_be_oathbreaker()) else {
                return Some("is missing an oathbreaker".into());
            };
            if !found.iter().any(|c| c.can_be_signature_spell()) {
                return Some("is missing a signature spell".into());
            }
            if found.len() > 2 {
                return Some("has too many commanders".into());
            }
            identity = oathbreaker.identity;
        } else {
            if found.is_empty() {
                return Some("has no commander".into());
            }
            if found.len() > 2 {
                return Some("has too many commanders".into());
            }
            identity = Colors::NONE;
            for c in &found {
                if !self.legal_commander(c, formats) {
                    return Some("has an illegal commander".into());
                }
                identity = identity.union(c.identity);
                wild += usize::from(c.adds_wild_color());
            }
            if found.len() == 2 && !found[0].can_partner_implied(found[1], self.implied) {
                return Some("has an illegal commander partnership".into());
            }
        }
        let mut wrong = Vec::new();
        let mut basics: HashSet<&str> = HashSet::new();
        for l in &deck.main {
            let Some(card) = cards.get(&l.name) else { continue };
            // a colourless commander allows one kind of basic land
            if identity == Colors::NONE && card.basic_land() {
                basics.insert(&l.name);
                if basics.len() < 2 {
                    continue;
                }
            }
            let missing = Colors(card.identity.0 & !identity.0);
            if missing.count() > 0 {
                if missing.count() as usize <= wild {
                    wild -= missing.count() as usize;
                    identity = identity.union(missing);
                } else {
                    wrong.push(l.name.as_str());
                }
            }
        }
        // a commander draft's sideboard holds the rest of the drafted pool
        for l in deck.sideboard.iter().filter(|_| !self.draft) {
            if cards.get(&l.name).is_some_and(|c| c.identity.0 & !identity.0 != 0) {
                wrong.push(l.name.as_str());
            }
        }
        (!wrong.is_empty()).then(|| {
            format!("contains one or more cards that do not match the commanders color identity: {}", wrong.join(", "))
        })
    }
}

/// What is wrong with a deck for a game, short for the table and whole for a closer look. `None` if nothing.
pub fn check(
    kind: Kind,
    format: Option<&Format>,
    deck: &Deck,
    cards: &Cards,
    formats: &Formats,
) -> Option<(String, String)> {
    if let Some(p) = kind.rules().problem(deck, cards, formats) {
        let short = if kind.commander() {
            format!(
                "Not {} {} deck",
                if kind.name().starts_with(['A', 'E', 'I', 'O', 'U']) { "an" } else { "a" },
                kind.name()
            )
        } else {
            "Not a constructed deck".into()
        };
        return Some((short, p));
    }
    if !kind.commander()
        && let Some(f) = format
        && let Some(p) = f.problem(deck, cards)
    {
        return Some((format!("Not legal in {}", f.name), p));
    }
    None
}
