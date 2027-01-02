//! Card search in Scryfall's syntax (scryfall.com/docs/syntax), over Forge's cards: one result per card name,
//! whatever its printings. The index is built once; a query is parsed into a tree of terms and every card is tested
//! against it, which takes a few milliseconds.
//!
//! Bare words search names only, and all of them must match. Keywords Scryfall has but Forge's data cannot answer
//! (prices, flavor text, watermarks, ...) and keywords nobody has are left out of the query and named, so the window
//! can say so.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use regex::{Regex, RegexBuilder};
use rf_cards::db::CardDb;
use rf_cards::script::Layout;
use rf_cards::{CoreType, Supertype};
use serde_json::{Value, json};

use crate::cards::Cards;
use crate::decks::letters;
use crate::formats::{Formats, Kind};
use crate::printings::{Printing, Printings, natural};

// ---- the index ---------------------------------------------------------------------------------------------------

/// What `is:` can ask, one bit each.
const IS: [&str; 34] = [
    "spell",
    "permanent",
    "historic",
    "party",
    "outlaw",
    "modal",
    "vanilla",
    "frenchvanilla",
    "bear",
    "manland",
    "split",
    "flip",
    "transform",
    "meld",
    "leveler",
    "dfc",
    "mdfc",
    "adventure",
    "commander",
    "brawler",
    "companion",
    "duelcommander",
    "oathbreaker",
    "partner",
    "gamechanger",
    "reprint",
    "unique",
    "funny",
    "digital",
    "hybrid",
    "phyrexian",
    "legendary",
    "creatureland",
    "tdfc",
];

fn is_bit(word: &str) -> Option<u64> {
    let word = match word {
        "creatureland" => "manland",
        "tdfc" => "transform",
        "legend" => "legendary",
        "arena" | "alchemy" | "rebalanced" => "digital",
        w => w,
    };
    IS.iter().position(|w| *w == word).map(|i| 1 << i)
}

/// Legality of a card in a format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Legal {
    No,
    Yes,
    Restricted,
    Banned,
}

impl Legal {
    pub fn word(self) -> &'static str {
        match self {
            Self::No => "not legal",
            Self::Yes => "legal",
            Self::Restricted => "restricted",
            Self::Banned => "banned",
        }
    }
}

/// One card, everything a query may ask of it.
pub struct Item {
    pub name: String,
    /// Every face's name, lower case; the first is the whole name.
    names: Vec<String>,
    /// The names that only some printings have, each also as `plain`, with the newest of those printings.
    others: Vec<(String, String, Option<usize>)>,
    /// Without punctuation, for bare words.
    plain: String,
    pub types: String,
    ltypes: String,
    /// Without reminder text, lower case; and with the card's own names as `~`.
    oracle: String,
    tilde: String,
    full: String,
    /// The rules text as printed, every face.
    pub text: String,
    pub cost: Option<String>,
    generic: i32,
    symbols: Vec<String>,
    pub mv: i32,
    pub colors: u8,
    pub identity: u8,
    pow: Option<f64>,
    tou: Option<f64>,
    loy: Option<f64>,
    pub pt: Option<String>,
    pub loyalty: Option<String>,
    keywords: Vec<String>,
    is: u64,
    /// By `Index::formats`.
    legal: Vec<Legal>,
    pub printings: Vec<Printing>,
    /// Which printing a new deck line gets.
    pub default: usize,
    /// The editions it was printed in, each once.
    editions: Vec<usize>,
    years: Vec<i32>,
    rarities: u8,
    artists: String,
    pub playable: bool,
    /// Planes, schemes, vanguards and the like: only shown when asked for.
    extra: bool,
    /// The group the deck shows it in by type.
    pub kind: &'static str,
    pub legendary: bool,
    pub basic: bool,
    /// How many a deck may have whatever its format says: any number (basic lands and the like), or a card's own
    /// limit (`DeckLimit`).
    pub most: Option<usize>,
}

/// A format `f:` can name.
struct Fmt {
    keys: Vec<&'static str>,
    name: String,
}

pub struct Index {
    pub items: Vec<Item>,
    by_name: HashMap<String, usize>,
    /// The other names that cards were printed under, by lower-case name.
    other_names: HashMap<String, OtherName>,
    formats: Vec<Fmt>,
    pub printings: Arc<Printings>,
    /// The last search, so that turning pages does not search again.
    last: Mutex<Option<(String, Arc<Found>)>>,
}

/// A name that some printings of a card have instead of its own, such as `Zuko, Redeemed` for Rhys the Redeemed.
#[derive(Clone, Debug)]
struct OtherName {
    name: String,
    item: usize,
    /// The newest printing with that name, in `Item::printings`.
    printing: Option<usize>,
}

/// What a search found: the cards in their order, the words that could not be read, how it was sorted.
#[derive(Debug, Default)]
pub struct Found {
    pub cards: Vec<usize>,
    /// The cards found only by a name that some printings have: the printing, in `Item::printings`.
    pub named: HashMap<usize, usize>,
    pub bad: Vec<String>,
    pub order: String,
}

/// The formats `f:`, `banned:` and `restricted:` know, by Forge's format names, and their Scryfall keys.
const FORMAT_KEYS: [(&str, &[&str]); 16] = [
    ("Standard", &["standard"]),
    ("Pioneer", &["pioneer"]),
    ("Historic", &["historic"]),
    ("Modern", &["modern"]),
    ("Legacy", &["legacy"]),
    ("Vintage", &["vintage"]),
    ("Pauper", &["pauper"]),
    ("Commander", &["commander", "edh"]),
    ("Brawl", &["brawl", "standardbrawl"]),
    ("Oathbreaker", &["oathbreaker"]),
    ("Duel Commander", &["duel", "duelcommander"]),
    ("Premodern", &["premodern"]),
    ("PreDH", &["predh"]),
    ("Extended", &["extended"]),
    ("Canadian Highlander", &["canadianhighlander", "highlander"]),
    ("Tiny Leaders", &["tinyleaders", "tlr"]),
];

/// The formats the close look names, in this order.
pub const SHOWN_FORMATS: [&str; 10] =
    ["Standard", "Pioneer", "Modern", "Legacy", "Vintage", "Pauper", "Commander", "Brawl", "Oathbreaker", "Historic"];

fn lower_text(s: &str) -> String {
    s.replace("\\n", "\n").to_lowercase()
}

fn without_reminders(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

fn plain(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '\'' | ',' | '.' | ':' | '!' | '?' | '"')).collect::<String>().replace('-', " ")
}

/// The groups of the deck by type, in the order Forge's deck editor uses.
fn kind_of(core: &[CoreType]) -> &'static str {
    for (t, k) in [
        (CoreType::Creature, "creature"),
        (CoreType::Planeswalker, "planeswalker"),
        (CoreType::Battle, "battle"),
        (CoreType::Instant, "instant"),
        (CoreType::Sorcery, "sorcery"),
        (CoreType::Artifact, "artifact"),
        (CoreType::Enchantment, "enchantment"),
        (CoreType::Land, "land"),
    ] {
        if core.contains(&t) {
            return k;
        }
    }
    "other"
}

/// The symbols of a cost as text: generic mana, and the rest upper case (`W`, `W/U`, `R/P`, `X`).
fn cost_symbols(cost: &str) -> (i32, Vec<String>) {
    let mut generic = 0;
    let mut out = Vec::new();
    for s in cost.split('{').filter_map(|s| s.split('}').next()).filter(|s| !s.is_empty()) {
        match s.parse::<i32>() {
            Ok(n) => generic += n,
            Err(_) => out.push(s.to_uppercase()),
        }
    }
    (generic, out)
}

impl Index {
    /// Builds the index of every card Forge has. `playable` says whether the engine can play a card, and
    /// `gamechanger` whether it is on Forge's list of Game Changers.
    pub fn build(
        db: &CardDb,
        cards: &Cards,
        printings: Arc<Printings>,
        formats: &Formats,
        playable: &dyn Fn(&str) -> bool,
        gamechanger: &dyn Fn(&str) -> bool,
    ) -> Self {
        let fmts: Vec<Fmt> = FORMAT_KEYS
            .iter()
            .filter(|(name, _)| *name == "Tiny Leaders" || formats.get(name).is_some())
            .map(|(name, keys)| Fmt { keys: keys.to_vec(), name: (*name).to_owned() })
            .collect();
        let duel = formats.get("Duel Commander");
        let tiny = Kind::TinyLeaders.rules();
        let mut items = Vec::new();
        let mut by_name = HashMap::new();
        let mut scripted: Vec<(String, String, Option<String>)> = Vec::new();
        for entry in &db.entries {
            let card = &entry.card;
            let name = card.name();
            if name.is_empty() || by_name.contains_key(&name.to_lowercase()) {
                continue;
            }
            let Some(rules) = cards.get(&name) else { continue };
            let faces: Vec<&rf_cards::compile::Face> = card.faces.iter().map(|(_, f)| f).collect();
            let Some(front) = faces.first() else { continue };
            let mut names = vec![faces.iter().map(|f| f.name.to_lowercase()).collect::<Vec<_>>().join(" // ")];
            names.extend(faces.iter().map(|f| f.name.to_lowercase()));
            names.dedup();
            let text: Vec<String> = faces.iter().map(|f| f.oracle.replace("\\n", "\n")).collect();
            let full = lower_text(&text.join("\n"));
            let oracle = without_reminders(&full);
            let mut tilde = oracle.clone();
            for n in &names {
                tilde = tilde.replace(n.as_str(), "~");
            }
            let ltypes = faces.iter().map(|f| f.types.to_string().to_lowercase()).collect::<Vec<_>>().join(" // ");
            let cost = rules.cost.clone();
            let (generic, symbols) = cost_symbols(cost.as_deref().unwrap_or(""));
            let stat = |s: &Option<rf_cards::compile::Stat>| s.as_ref().map(|s| f64::from(s.base));
            let first_with = |f: &dyn Fn(&rf_cards::compile::Face) -> bool| faces.iter().find(|x| f(x)).copied();
            let creature = first_with(&|f| f.power.is_some());
            let (pow, tou) = creature.map_or((None, None), |f| (stat(&f.power), stat(&f.toughness)));
            let pt = creature.map(|f| {
                let t = |s: &Option<rf_cards::compile::Stat>| s.as_ref().map(|s| s.text.clone()).unwrap_or_default();
                format!("{}/{}", t(&f.power), t(&f.toughness))
            });
            let loyalty = faces.iter().find_map(|f| f.loyalty.clone());
            let loy = loyalty.as_deref().and_then(|l| l.parse::<f64>().ok());
            let keywords: Vec<String> = faces
                .iter()
                .flat_map(|f| f.keywords.iter())
                .map(|k| k.raw.split(':').next().unwrap_or("").trim().to_lowercase())
                .filter(|k| !k.is_empty())
                .collect();
            let all = printings.of_card(&name).to_vec();
            let mut editions: Vec<usize> = all.iter().map(|p| p.edition).collect();
            editions.sort_unstable();
            editions.dedup();
            let mut years: Vec<i32> = editions.iter().map(|e| printings.editions[*e].year()).collect();
            years.sort_unstable();
            years.dedup();
            let rarities = all.iter().fold(0u8, |r, p| r | (1 << rarity_rank(p.rarity)));
            let mut artists: Vec<String> = all.iter().map(|p| p.artist.to_lowercase()).collect();
            artists.sort();
            artists.dedup();
            let default = printings.default_of(&name).and_then(|d| all.iter().position(|p| p == d)).unwrap_or_default();
            let funny = !editions.is_empty() && editions.iter().all(|e| printings.editions[*e].kind == "Funny");
            // never on paper: Arena's own cards, and its changed versions of others (`A-...`). Forge files the paper
            // promos of Gatherer with the online sets
            let online = |e: &usize| printings.editions[*e].kind == "Online" && printings.editions[*e].code != "MBP";
            let digital = name.starts_with("A-") || !editions.is_empty() && editions.iter().all(online);
            let core = &front.types.core;
            let subs = &front.types.subtypes;
            let has_sub = |list: &[&str]| subs.iter().any(|s| list.contains(&s.as_str()));
            let creature_front = core.contains(&CoreType::Creature);
            let legendary = front.types.supertypes.contains(&Supertype::Legendary);
            let land = core.contains(&CoreType::Land);
            let permanent = [
                CoreType::Artifact,
                CoreType::Creature,
                CoreType::Enchantment,
                CoreType::Land,
                CoreType::Planeswalker,
                CoreType::Battle,
            ]
            .iter()
            .any(|t| core.contains(t));
            let extra = ["plane", "phenomenon", "scheme", "vanguard", "dungeon", "emblem"]
                .iter()
                .any(|w| ltypes.split(|c: char| !c.is_alphanumeric()).any(|x| x == *w));
            let lines_are_keywords = !oracle.trim().is_empty()
                && oracle.lines().filter(|l| !l.trim().is_empty()).all(|l| {
                    l.split(',').all(|part| {
                        let part = part.trim();
                        keywords.iter().any(|k| !k.is_empty() && part.starts_with(k.as_str()))
                    })
                });
            let mut is = 0u64;
            let mut set = |word: &str, yes: bool| {
                if yes && let Some(b) = is_bit(word) {
                    is |= b;
                }
            };
            set("spell", !land && !extra);
            set("permanent", permanent);
            set("historic", legendary || core.contains(&CoreType::Artifact) || has_sub(&["Saga"]));
            set("party", creature_front && has_sub(&["Cleric", "Rogue", "Warrior", "Wizard"]));
            set("outlaw", creature_front && has_sub(&["Assassin", "Mercenary", "Pirate", "Rogue", "Warlock"]));
            set("modal", oracle.contains('•'));
            set("vanilla", creature_front && oracle.trim().is_empty());
            set("frenchvanilla", creature_front && lines_are_keywords);
            set("bear", creature_front && rules.mana_value == 2 && pow == Some(2.0) && tou == Some(2.0));
            set("manland", land && oracle.contains("becomes a") && oracle.contains("creature"));
            set("split", card.layout == Layout::Split);
            set("flip", card.layout == Layout::Flip);
            set("transform", card.layout == Layout::Transform);
            set("meld", card.layout == Layout::Meld);
            set("leveler", keywords.iter().any(|k| k.starts_with("level up")));
            set("dfc", matches!(card.layout, Layout::Transform | Layout::Modal | Layout::Meld));
            set("mdfc", card.layout == Layout::Modal);
            set("adventure", card.layout == Layout::Adventure);
            set("commander", rules.can_be_commander());
            set("brawler", rules.can_be_brawl_commander());
            set("companion", keywords.iter().any(|k| k.starts_with("companion")));
            set(
                "duelcommander",
                rules.can_be_commander()
                    && duel.is_none_or(|f| !f.banned.contains(&name) && !f.banned_as_commander.contains(&name)),
            );
            set("oathbreaker", rules.can_be_oathbreaker());
            set("partner", rules.can_be_partner() && !rules.can_be_background());
            set("gamechanger", gamechanger(&name));
            set("reprint", editions.len() > 1);
            set("unique", editions.len() == 1);
            set("funny", funny);
            set("digital", digital);
            set("hybrid", symbols.iter().any(|s| s.contains('/') && !s.ends_with("/P")));
            set("phyrexian", symbols.iter().any(|s| s.ends_with("/P") || s == "P"));
            set("legendary", legendary);
            let legal = fmts
                .iter()
                .map(|f| {
                    if f.name == "Tiny Leaders" {
                        return if tiny.legal_card(rules, cards, formats) { Legal::Yes } else { Legal::No };
                    }
                    let Some(format) = formats.get(&f.name) else { return Legal::No };
                    if format.banned.contains(&name) {
                        Legal::Banned
                    } else if format.allows(cards, &name) {
                        if format.restricted.contains(&name) { Legal::Restricted } else { Legal::Yes }
                    } else {
                        Legal::No
                    }
                })
                .collect();
            let item = Item {
                plain: plain(&names[0]),
                names,
                others: Vec::new(),
                types: rules.types.clone(),
                ltypes,
                oracle,
                tilde,
                full,
                text: text.join("\n//\n"),
                mv: rules.mana_value,
                cost,
                generic,
                symbols,
                colors: rules.colors.0,
                identity: rules.identity.0,
                pow,
                tou,
                loy,
                pt,
                loyalty,
                keywords,
                is,
                legal,
                printings: all,
                default,
                editions,
                years,
                rarities,
                artists: artists.join("\n"),
                playable: playable(&name),
                extra,
                kind: kind_of(core),
                legendary,
                basic: rules.basic_land(),
                most: if rules.any_number() { Some(999) } else { rules.deck_limit() },
                name,
            };
            for f in &faces {
                scripted.extend(f.flavor_name.iter().map(|n| (n.clone(), item.name.to_lowercase(), None)));
                scripted.extend(f.variants.iter().filter_map(|(version, x)| {
                    Some((x.flavor_name.clone()?, item.name.to_lowercase(), Some(version.clone())))
                }));
            }
            by_name.insert(item.name.to_lowercase(), items.len());
            items.push(item);
        }
        items.sort_by_key(|a| a.name.to_lowercase());
        let by_name = items.iter().enumerate().map(|(i, it)| (it.name.to_lowercase(), i)).collect();
        let other_names = other_names(&items, &by_name, scripted);
        for (key, o) in &other_names {
            items[o.item].others.push((key.clone(), plain(key), o.printing));
        }
        items.iter_mut().for_each(|it| it.others.sort());
        Self { items, by_name, other_names, formats: fmts, printings, last: Mutex::new(None) }
    }

    pub fn get(&self, name: &str) -> Option<&Item> {
        self.find(name).map(|i| &self.items[i])
    }

    /// A card by its name, or by the name of one of its faces.
    pub fn find(&self, name: &str) -> Option<usize> {
        let key = name.trim().to_lowercase();
        self.by_name.get(&key).copied().or_else(|| {
            let front = key.split(" // ").next()?;
            self.by_name.get(front).copied()
        })
    }

    /// A card by the name of any of its faces, also one that [`Index::find`] does not know it by.
    pub fn find_face(&self, name: &str) -> Option<usize> {
        let key = name.trim().to_lowercase();
        self.items.iter().position(|it| it.names.contains(&key))
    }

    /// A card by a name that only some of its printings have, and the newest of those.
    pub fn find_other(&self, name: &str) -> Option<(usize, Option<&Printing>)> {
        let o = self.other_names.get(&name.trim().to_lowercase())?;
        Some((o.item, o.printing.and_then(|p| self.items[o.item].printings.get(p))))
    }

    /// Every name a card can be asked for by, in lower case and as it is written: for finding the nearest name.
    fn names(&self) -> impl Iterator<Item = (&str, &str)> {
        let own = self.items.iter().map(|it| (it.names[0].as_str(), it.name.as_str()));
        own.chain(self.other_names.iter().map(|(k, o)| (k.as_str(), o.name.as_str())))
    }

    /// The newest editions of a kind (`Expansion`, `Core`), released by now: what the panel's set word steps through.
    pub fn recent_sets(&self, most: usize) -> Vec<String> {
        let today = crate::printings::today();
        self.printings
            .editions
            .iter()
            .filter(|e| matches!(e.kind.as_str(), "Expansion" | "Core") && e.date <= today)
            .take(most)
            .map(|e| e.code.clone())
            .collect()
    }

    /// How a card stands in a format, by the format's name.
    pub fn legality(&self, item: &Item, format: &str) -> Option<Legal> {
        let i = self.formats.iter().position(|f| f.name.eq_ignore_ascii_case(format))?;
        item.legal.get(i).copied()
    }

    /// The formats the close look names: each with how the card stands in it.
    pub fn shown_formats(&self, item: &Item) -> Vec<(String, Legal)> {
        SHOWN_FORMATS.iter().filter_map(|f| Some(((*f).to_owned(), self.legality(item, f)?))).collect()
    }

    /// Searches, or answers from the last search when the query is the same.
    pub fn search(&self, query: &str) -> Arc<Found> {
        if let Ok(last) = self.last.lock()
            && let Some((q, found)) = last.as_ref()
            && q == query
        {
            return Arc::clone(found);
        }
        let found = Arc::new(self.run(query));
        if let Ok(mut last) = self.last.lock() {
            *last = Some((query.to_owned(), Arc::clone(&found)));
        }
        found
    }

    fn run(&self, query: &str) -> Found {
        let parsed = parse(query, self);
        let wants_extras = parsed.extras || parsed.tree.mentions_extras();
        let wants_funny = parsed.extras || parsed.tree.mentions_funny();
        let found = |digital: bool| -> Vec<usize> {
            (0..self.items.len())
                .filter(|i| {
                    let it = &self.items[*i];
                    (wants_extras || !it.extra)
                        && (wants_funny || it.is & is_bit("funny").unwrap_or(0) == 0)
                        && (digital || it.is & is_bit("digital").unwrap_or(0) == 0)
                        && parsed.tree.test(it, self)
                })
                .collect()
        };
        // cards that are only on Arena are left out, unless they are asked for or nothing else is like that
        let mut cards = found(parsed.tree.mentions_digital(self));
        if cards.is_empty() {
            cards = found(true);
        }
        let (order, dir) = parsed.order;
        let rank_color = |it: &Item| match it.colors.count_ones() {
            0 => 7,
            1 => it.colors.trailing_zeros(),
            _ => 6,
        };
        let newest = |it: &Item| it.printings.first().map_or(usize::MAX, |p| p.edition);
        let rarest = |it: &Item| u8::BITS - it.rarities.leading_zeros();
        let by: Box<Compare> = match order {
            Order::Name => Box::new(|_, _| std::cmp::Ordering::Equal),
            Order::Cmc => Box::new(|a, b| a.mv.cmp(&b.mv)),
            Order::Color => Box::new(move |a, b| rank_color(a).cmp(&rank_color(b))),
            Order::Rarity => Box::new(move |a, b| rarest(b).cmp(&rarest(a))),
            Order::Set => Box::new(move |a, b| newest(a).cmp(&newest(b))),
            Order::Power => Box::new(|a, b| b.pow.unwrap_or(-1.0).total_cmp(&a.pow.unwrap_or(-1.0))),
            Order::Toughness => Box::new(|a, b| b.tou.unwrap_or(-1.0).total_cmp(&a.tou.unwrap_or(-1.0))),
            Order::Artist => Box::new(|a, b| a.artists.cmp(&b.artists)),
        };
        let flip = dir.is_some_and(|desc| desc != order.descending());
        // the items are in name order, so among equals the index is the name
        cards.sort_by(|a, b| {
            let o = by(&self.items[*a], &self.items[*b]);
            if flip { o.reverse() } else { o }.then(a.cmp(b))
        });
        let named = cards.iter().filter_map(|i| Some((*i, parsed.tree.other_name(&self.items[*i])?))).collect();
        Found { cards, named, bad: parsed.bad, order: order.word().to_owned() }
    }

    /// Which of a card's printings a new deck line gets, by the rule of the settings.
    pub fn default_of(&self, item: &Item) -> usize {
        self.printings
            .default_of(&item.name)
            .and_then(|d| item.printings.iter().position(|p| p == d))
            .unwrap_or(item.default)
    }

    /// A card that a search found, as the window shows it: one found by the name of a printing in that printing.
    pub fn found_json(&self, found: &Found, i: usize) -> Value {
        let item = &self.items[i];
        self.card_json(item, found.named.get(&i).and_then(|p| item.printings.get(*p)))
    }

    /// What the window shows of a card in a list: `print` is the printing to show, else the default one.
    pub fn card_json(&self, item: &Item, print: Option<&Printing>) -> Value {
        let p = print.or_else(|| item.printings.get(self.default_of(item)));
        let (set, number, img) = match p {
            Some(p) => {
                let code = self.printings.edition(p).code.clone();
                let img = format!("c|{}||{}|[{}]", item.name, code, p.number);
                (code, p.number.clone(), img)
            }
            None => (String::new(), String::new(), format!("c|{}|", item.name)),
        };
        json!({
            "name": item.name,
            "cost": item.cost,
            "types": item.types,
            "colors": letters(rf_cards::mana::Colors(item.colors)),
            "identity": letters(rf_cards::mana::Colors(item.identity)),
            "mv": item.mv,
            "pt": item.pt.as_ref().map(|pt| pt.split('/').map(str::to_owned).collect::<Vec<_>>()),
            "loyalty": item.loyalty,
            "kind": item.kind,
            "img": img,
            "set": set,
            "number": number,
            "playable": item.playable,
            "basic": item.basic,
            "most": item.most,
            "legendary": item.legendary,
        })
    }
}

fn rarity_rank(r: char) -> u8 {
    match r {
        'U' => 1,
        'R' => 2,
        'S' => 3,
        'M' => 4,
        _ => 0,
    }
}

/// How two cards are sorted.
type Compare = dyn Fn(&Item, &Item) -> std::cmp::Ordering;

// ---- the query ---------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cmp {
    Colon,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Cmp {
    fn parse(op: &str) -> Option<Self> {
        Some(match op {
            ":" => Self::Colon,
            "=" => Self::Eq,
            "!=" => Self::Ne,
            "<" => Self::Lt,
            "<=" => Self::Le,
            ">" => Self::Gt,
            ">=" => Self::Ge,
            _ => return None,
        })
    }

    fn num(self, a: f64, b: f64) -> bool {
        match self {
            Self::Colon | Self::Eq => (a - b).abs() < 1e-9,
            Self::Ne => (a - b).abs() >= 1e-9,
            Self::Lt => a < b,
            Self::Le => a <= b,
            Self::Gt => a > b,
            Self::Ge => a >= b,
        }
    }

    fn ord<T: Ord>(self, a: &T, b: &T) -> bool {
        match self {
            Self::Colon | Self::Eq => a == b,
            Self::Ne => a != b,
            Self::Lt => a < b,
            Self::Le => a <= b,
            Self::Gt => a > b,
            Self::Ge => a >= b,
        }
    }

    /// For sets of things: `sub` the card's within the query's, `sup` the other way round.
    fn sets(self, sub: bool, sup: bool) -> bool {
        let eq = sub && sup;
        match self {
            Self::Eq => eq,
            Self::Ne => !eq,
            Self::Colon | Self::Ge => sup,
            Self::Gt => sup && !eq,
            Self::Le => sub,
            Self::Lt => sub && !eq,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    Name,
    Cmc,
    Color,
    Rarity,
    Set,
    Power,
    Toughness,
    Artist,
}

impl Order {
    fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "name" => Self::Name,
            "cmc" | "mv" | "manavalue" => Self::Cmc,
            "color" | "colour" => Self::Color,
            "rarity" => Self::Rarity,
            "set" | "released" => Self::Set,
            "power" | "pow" => Self::Power,
            "toughness" | "tou" => Self::Toughness,
            "artist" => Self::Artist,
            _ => return None,
        })
    }

    fn word(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Cmc => "cmc",
            Self::Color => "color",
            Self::Rarity => "rarity",
            Self::Set => "set",
            Self::Power => "power",
            Self::Toughness => "toughness",
            Self::Artist => "artist",
        }
    }

    /// Whether the order goes from most to least by itself (rarest, newest, strongest first), as Scryfall's does.
    fn descending(self) -> bool {
        matches!(self, Self::Rarity | Self::Set | Self::Power | Self::Toughness)
    }
}

#[derive(Debug)]
enum Pat {
    Sub(String),
    Re(Regex),
}

impl Pat {
    fn is_match(&self, text: &str) -> bool {
        match self {
            Self::Sub(s) => text.contains(s.as_str()),
            Self::Re(r) => r.is_match(text),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Name,
    Type,
    Oracle,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stat {
    Mv,
    Pow,
    Tou,
    Pt,
    Loy,
}

#[derive(Debug)]
enum NumVal {
    Lit(f64),
    Stat(Stat),
    Even,
    Odd,
}

#[derive(Debug)]
enum ColorVal {
    Set(u8),
    Count(u32),
    Multi,
}

#[derive(Debug)]
enum Term {
    /// A bare word: part of the name.
    Word(String, String),
    Exact(String),
    Text(Field, Pat),
    Color {
        identity: bool,
        cmp: Cmp,
        val: ColorVal,
    },
    Num(Stat, Cmp, NumVal),
    Mana {
        cmp: Cmp,
        generic: i32,
        symbols: Vec<String>,
    },
    Is(u64),
    Rarity(Cmp, u8),
    EverRarity(u8),
    Set(usize),
    SetKind(&'static str),
    Number(Cmp, String),
    Legal(usize, Legal),
    Keyword(String),
    Artist(String),
    Year(Cmp, i32),
    Date(Cmp, String),
    Prints(Cmp, f64),
    Sets(Cmp, f64),
}

#[derive(Debug)]
enum Node {
    All(Vec<Node>),
    Any(Vec<Node>),
    Not(Box<Node>),
    Term(Term),
}

impl Node {
    fn test(&self, it: &Item, ix: &Index) -> bool {
        match self {
            Self::All(list) => list.iter().all(|n| n.test(it, ix)),
            Self::Any(list) => list.iter().any(|n| n.test(it, ix)),
            Self::Not(n) => !n.test(it, ix),
            Self::Term(t) => t.test(it, ix),
        }
    }

    fn terms<'a>(&'a self, out: &mut Vec<&'a Term>) {
        match self {
            Self::All(list) | Self::Any(list) => list.iter().for_each(|n| n.terms(out)),
            Self::Not(n) => n.terms(out),
            Self::Term(t) => out.push(t),
        }
    }

    /// The words that have to be there, without those that must not.
    fn wanted<'a>(&'a self, out: &mut Vec<&'a Term>) {
        match self {
            Self::All(list) | Self::Any(list) => list.iter().for_each(|n| n.wanted(out)),
            Self::Not(_) => {}
            Self::Term(t) => out.push(t),
        }
    }

    /// The printing whose name was asked for, if the card's own name is not what was.
    fn other_name(&self, it: &Item) -> Option<usize> {
        if it.others.is_empty() {
            return None;
        }
        let mut terms = Vec::new();
        self.wanted(&mut terms);
        terms.retain(|t| t.own_name(it) == Some(false));
        let all = |name: &str, plain: &str| terms.iter().all(|t| t.is_name(name, plain) == Some(true));
        let found = it.others.iter().find(|(name, plain, _)| !terms.is_empty() && all(name, plain));
        found.and_then(|(_, _, printing)| *printing)
    }

    /// A query that names a type of extra card, or a set, shows such cards. Scryfall: "Extra Cards".
    fn mentions_extras(&self) -> bool {
        let mut terms = Vec::new();
        self.terms(&mut terms);
        terms.iter().any(|t| match t {
            Term::Text(Field::Type, Pat::Sub(s)) => {
                ["plane", "phenomenon", "scheme", "vanguard", "dungeon", "emblem"].iter().any(|w| s.contains(w))
            }
            Term::Set(_) => true,
            _ => false,
        })
    }

    fn mentions_funny(&self) -> bool {
        let mut terms = Vec::new();
        self.terms(&mut terms);
        let funny = is_bit("funny").unwrap_or(0);
        terms.iter().any(|t| matches!(t, Term::Set(_)) || matches!(t, Term::Is(b) if *b == funny))
    }

    /// Whether cards that are only online are asked for: by `is:digital`, a set, the whole name, or Arena's format.
    fn mentions_digital(&self, ix: &Index) -> bool {
        let mut terms = Vec::new();
        self.terms(&mut terms);
        let digital = is_bit("digital").unwrap_or(0);
        terms.iter().any(|t| match t {
            Term::Set(_) | Term::Exact(_) | Term::SetKind("Online") => true,
            Term::Is(b) => *b == digital,
            Term::Legal(f, _) => ix.formats[*f].keys.contains(&"historic"),
            _ => false,
        })
    }
}

fn colors_match(have: u8, identity: bool, cmp: Cmp, val: &ColorVal) -> bool {
    match val {
        ColorVal::Count(n) => {
            let cmp = if cmp == Cmp::Colon { Cmp::Eq } else { cmp };
            cmp.ord(&have.count_ones(), n)
        }
        ColorVal::Multi => {
            let multi = have.count_ones() >= 2;
            if cmp == Cmp::Ne { !multi } else { multi }
        }
        ColorVal::Set(q) => {
            let sub = have & !q == 0;
            let sup = q & !have == 0;
            if cmp == Cmp::Colon {
                // colour: at least these; identity: within these. `c` alone: no colour at all
                if identity {
                    sub
                } else if *q == 0 {
                    have == 0
                } else {
                    sup
                }
            } else {
                cmp.sets(sub, sup)
            }
        }
    }
}

impl Term {
    /// Whether a name is what the term asks for; `None` if it does not ask for a name.
    fn is_name(&self, name: &str, plain: &str) -> Option<bool> {
        match self {
            Self::Word(w, p) => Some(name.contains(w.as_str()) || plain.contains(p.as_str())),
            Self::Exact(n) => Some(name == n),
            Self::Text(Field::Name, pat) => Some(pat.is_match(name)),
            _ => None,
        }
    }

    /// The same for the names a card has on every printing.
    fn own_name(&self, it: &Item) -> Option<bool> {
        match self {
            Self::Word(..) => self.is_name(&it.names[0], &it.plain),
            _ => it.names.iter().map(|n| self.is_name(n, "")).reduce(|a, b| a.max(b))?,
        }
    }

    fn test(&self, it: &Item, ix: &Index) -> bool {
        if let Some(own) = self.own_name(it) {
            return own || it.others.iter().any(|(name, plain, _)| self.is_name(name, plain) == Some(true));
        }
        match self {
            // answered above
            Self::Word(..) | Self::Exact(_) => false,
            Self::Text(field, pat) => match field {
                Field::Name => false,
                Field::Type => pat.is_match(&it.ltypes),
                Field::Oracle => {
                    let named = match pat {
                        Pat::Sub(s) => s.contains('~'),
                        Pat::Re(r) => r.as_str().contains('~'),
                    };
                    pat.is_match(if named { &it.tilde } else { &it.oracle })
                }
                Field::Full => pat.is_match(&it.full),
            },
            Self::Color { identity, cmp, val } => {
                colors_match(if *identity { it.identity } else { it.colors }, *identity, *cmp, val)
            }
            Self::Num(stat, cmp, val) => {
                let get = |s: Stat| match s {
                    Stat::Mv => Some(f64::from(it.mv)),
                    Stat::Pow => it.pow,
                    Stat::Tou => it.tou,
                    Stat::Pt => it.pow.zip(it.tou).map(|(p, t)| p + t),
                    Stat::Loy => it.loy,
                };
                let Some(a) = get(*stat) else { return false };
                match val {
                    NumVal::Lit(b) => cmp.num(a, *b),
                    NumVal::Stat(s) => get(*s).is_some_and(|b| cmp.num(a, b)),
                    NumVal::Even => (a as i64) % 2 == 0,
                    NumVal::Odd => (a as i64) % 2 != 0,
                }
            }
            Self::Mana { cmp, generic, symbols } => {
                if it.cost.is_none() {
                    return false;
                }
                let within = |a: &[String], b: &[String]| {
                    let mut rest: Vec<&String> = b.iter().collect();
                    a.iter().all(|s| match rest.iter().position(|x| *x == s) {
                        Some(i) => {
                            rest.swap_remove(i);
                            true
                        }
                        None => false,
                    })
                };
                // the card's cost within the query's, and the other way round
                let sub = it.generic <= *generic && within(&it.symbols, symbols);
                let sup = *generic <= it.generic && within(symbols, &it.symbols);
                cmp.sets(sub, sup)
            }
            Self::Is(bit) => it.is & bit != 0,
            Self::Rarity(cmp, r) => (0..6u8).any(|k| it.rarities & (1 << k) != 0 && cmp.ord(&k, r)),
            Self::EverRarity(r) => it.rarities & (1 << r) != 0,
            Self::Set(e) => it.editions.binary_search(e).is_ok(),
            Self::SetKind(kind) => it.editions.iter().any(|e| ix.printings.editions[*e].kind == *kind),
            Self::Number(cmp, n) => it.printings.iter().any(|p| match cmp {
                Cmp::Colon | Cmp::Eq => p.number.eq_ignore_ascii_case(n),
                Cmp::Ne => !p.number.eq_ignore_ascii_case(n),
                _ => cmp.ord(&natural(&p.number).0, &natural(n).0),
            }),
            Self::Legal(f, want) => {
                it.legal.get(*f) == Some(want) || (*want == Legal::Yes && it.legal.get(*f) == Some(&Legal::Restricted))
            }
            Self::Keyword(k) => it.keywords.iter().any(|x| x == k || x.starts_with(&format!("{k} "))),
            Self::Artist(a) => it.artists.contains(a.as_str()),
            Self::Year(cmp, y) => it.years.iter().any(|x| cmp.ord(x, y)),
            Self::Date(cmp, d) => {
                it.editions.iter().any(|e| cmp.ord(&ix.printings.editions[*e].date.as_str(), &d.as_str()))
            }
            Self::Prints(cmp, n) => cmp.num(it.printings.len() as f64, *n),
            Self::Sets(cmp, n) => cmp.num(it.editions.len() as f64, *n),
        }
    }
}

/// A query read: the tree, the words left out, how to sort, and whether extra cards are asked for.
struct Parsed {
    tree: Node,
    bad: Vec<String>,
    order: (Order, Option<bool>),
    extras: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Open,
    Close,
    Or,
    /// A `-` before brackets.
    Not,
    Word(String),
}

/// The query split where Scryfall splits it: spaces and brackets, keeping quoted text and `/regex/` values whole.
fn tokens(q: &str) -> Vec<Token> {
    let chars: Vec<char> = q.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '(' {
            out.push(Token::Open);
            i += 1;
            continue;
        }
        if c == ')' {
            out.push(Token::Close);
            i += 1;
            continue;
        }
        if c == '-' && chars.get(i + 1) == Some(&'(') {
            out.push(Token::Not);
            i += 1;
            continue;
        }
        let start = i;
        let mut quoted = false;
        while i < chars.len() {
            let c = chars[i];
            if c == '"' {
                quoted = !quoted;
            } else if !quoted && c == '/' && i > start && matches!(chars[i - 1], ':' | '=' | '<' | '>') {
                // a regular expression runs to the next unescaped slash
                i += 1;
                while i < chars.len() && chars[i] != '/' {
                    if chars[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
            } else if !quoted && (c.is_whitespace() || c == '(' || c == ')') {
                break;
            }
            i += 1;
        }
        let word: String = chars[start..i.min(chars.len())].iter().collect();
        match word.to_lowercase().as_str() {
            "or" => out.push(Token::Or),
            "and" => {}
            _ => out.push(Token::Word(word)),
        }
    }
    out
}

fn unquote(v: &str) -> &str {
    let v = v.strip_prefix('"').unwrap_or(v);
    v.strip_suffix('"').unwrap_or(v)
}

/// Scryfall's shorthands in regular expressions: `\sm` a mana symbol, `\spt` a power/toughness, `\spp` and `\smm`
/// a bonus and a penalty; and `~` the card's name.
fn regex(body: &str) -> Option<Regex> {
    let body = body
        .replace(r"\spt", r"[+-]?[\dX*]+/[+-]?[\dX*]+")
        .replace(r"\spp", r"\+[\dX*]+/\+[\dX*]+")
        .replace(r"\smm", r"-[\dX*]+/-[\dX*]+")
        .replace(r"\sm", r"\{[^}]+\}")
        .replace(r"\ss", r"\{[^}]+\}")
        .replace(r"\/", "/");
    RegexBuilder::new(&body).case_insensitive(true).multi_line(true).size_limit(1 << 22).build().ok()
}

fn pattern(v: &str) -> Option<Pat> {
    if v.len() >= 2 && v.starts_with('/') && v.ends_with('/') {
        return regex(&v[1..v.len() - 1]).map(Pat::Re);
    }
    Some(Pat::Sub(unquote(v).to_lowercase()))
}

const COLOR_NAMES: [(&str, &str); 34] = [
    ("white", "w"),
    ("blue", "u"),
    ("black", "b"),
    ("red", "r"),
    ("green", "g"),
    ("azorius", "wu"),
    ("dimir", "ub"),
    ("rakdos", "br"),
    ("gruul", "rg"),
    ("selesnya", "gw"),
    ("orzhov", "wb"),
    ("izzet", "ur"),
    ("golgari", "bg"),
    ("boros", "rw"),
    ("simic", "gu"),
    ("bant", "gwu"),
    ("esper", "wub"),
    ("grixis", "ubr"),
    ("jund", "brg"),
    ("naya", "rgw"),
    ("abzan", "wbg"),
    ("jeskai", "urw"),
    ("sultai", "bgu"),
    ("mardu", "rwb"),
    ("temur", "gur"),
    ("silverquill", "wb"),
    ("prismari", "ur"),
    ("witherbloom", "bg"),
    ("lorehold", "rw"),
    ("quandrix", "gu"),
    ("chaos", "ubrg"),
    ("aggression", "wbrg"),
    ("altruism", "wurg"),
    ("growth", "wubg"),
];

fn color_value(v: &str) -> Option<ColorVal> {
    let v = v.to_lowercase();
    if let Ok(n) = v.parse() {
        return Some(ColorVal::Count(n));
    }
    match v.as_str() {
        "c" | "colorless" | "colourless" => return Some(ColorVal::Set(0)),
        "m" | "multicolor" | "multicolour" => return Some(ColorVal::Multi),
        "artifice" => return Some(ColorVal::Set(0b01111)),
        "wubrg" | "rainbow" | "fivecolor" => return Some(ColorVal::Set(0b11111)),
        _ => {}
    }
    let letters = COLOR_NAMES.iter().find(|(n, _)| *n == v).map_or(v.as_str(), |(_, l)| l);
    let mut bits = 0u8;
    for c in letters.chars() {
        bits |= match c {
            'w' => 1,
            'u' => 2,
            'b' => 4,
            'r' => 8,
            'g' => 16,
            _ => return None,
        };
    }
    Some(ColorVal::Set(bits))
}

fn rarity_value(v: &str) -> Option<u8> {
    Some(match v.to_lowercase().as_str() {
        "c" | "common" => 0,
        "u" | "uncommon" => 1,
        "r" | "rare" => 2,
        "s" | "special" => 3,
        "m" | "mythic" => 4,
        "b" | "bonus" => 5,
        _ => return None,
    })
}

/// `2WW`, `{2}{W}{W}`, `{R/P}`: generic mana and the other symbols.
fn mana_value(v: &str) -> Option<(i32, Vec<String>)> {
    let v = v.to_uppercase();
    let mut generic = 0;
    let mut out = Vec::new();
    let chars: Vec<char> = v.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '{' {
            let end = chars[i..].iter().position(|x| *x == '}')? + i;
            let s: String = chars[i + 1..end].iter().collect();
            match s.parse::<i32>() {
                Ok(n) => generic += n,
                Err(_) => out.push(s),
            }
            i = end + 1;
        } else if c.is_ascii_digit() {
            let digits: String = chars[i..].iter().take_while(|x| x.is_ascii_digit()).collect();
            generic += digits.parse::<i32>().ok()?;
            i += digits.len();
        } else if "WUBRGCSX".contains(c) {
            out.push(c.to_string());
            i += 1;
        } else {
            return None;
        }
    }
    Some((generic, out))
}

fn parse(q: &str, ix: &Index) -> Parsed {
    let toks = tokens(q);
    let mut p = Parser { toks, at: 0, depth: 0, bad: Vec::new(), order: (Order::Name, None), extras: false, ix };
    let tree = p.any();
    Parsed { tree, bad: p.bad, order: p.order, extras: p.extras }
}

struct Parser<'a> {
    toks: Vec<Token>,
    at: usize,
    depth: usize,
    bad: Vec<String>,
    order: (Order, Option<bool>),
    extras: bool,
    ix: &'a Index,
}

impl Parser<'_> {
    fn any(&mut self) -> Node {
        let mut list = vec![self.all()];
        while self.toks.get(self.at) == Some(&Token::Or) {
            self.at += 1;
            list.push(self.all());
        }
        if list.len() == 1 { list.pop().unwrap_or(Node::All(Vec::new())) } else { Node::Any(list) }
    }

    fn all(&mut self) -> Node {
        let mut list = Vec::new();
        while let Some(t) = self.toks.get(self.at) {
            match t {
                Token::Or => break,
                // a bracket that closes nothing is left out
                Token::Close if self.depth == 0 => self.at += 1,
                Token::Close => break,
                _ => {
                    if let Some(n) = self.one() {
                        list.push(n);
                    }
                }
            }
        }
        if list.len() == 1 { list.pop().unwrap_or(Node::All(Vec::new())) } else { Node::All(list) }
    }

    fn one(&mut self) -> Option<Node> {
        let t = self.toks.get(self.at)?;
        self.at += 1;
        match t {
            Token::Not => {
                let n = self.one()?;
                Some(Node::Not(Box::new(n)))
            }
            Token::Open => {
                self.depth += 1;
                let n = self.any();
                // an unclosed bracket ends with the query
                if self.toks.get(self.at) == Some(&Token::Close) {
                    self.at += 1;
                }
                self.depth -= 1;
                Some(n)
            }
            Token::Word(w) => {
                let w = w.clone();
                self.word(&w)
            }
            Token::Or | Token::Close => None,
        }
    }

    fn word(&mut self, raw: &str) -> Option<Node> {
        let (neg, w) = match raw.strip_prefix('-') {
            Some(rest) if !rest.is_empty() => (true, rest),
            _ => (false, raw),
        };
        let node = self.term(w, raw)?;
        Some(if neg { Node::Not(Box::new(node)) } else { node })
    }

    fn term(&mut self, w: &str, raw: &str) -> Option<Node> {
        if let Some(exact) = w.strip_prefix('!') {
            return Some(Node::Term(Term::Exact(unquote(exact).to_lowercase())));
        }
        let Some((key, op, value)) = split_term(w) else {
            let word = unquote(w).to_lowercase();
            let p = plain(&word);
            return (!word.is_empty()).then(|| Node::Term(Term::Word(word, p)));
        };
        let key = key.to_lowercase();
        let Some(cmp) = Cmp::parse(op) else { return self.left_out(raw) };
        let v = unquote(value);
        let lv = v.to_lowercase();
        let term = match key.as_str() {
            "name" => match pattern(value) {
                Some(pat) => Term::Text(Field::Name, pat),
                None => return self.left_out(raw),
            },
            "t" | "type" => match pattern(value) {
                Some(pat) => Term::Text(Field::Type, pat),
                None => return self.left_out(raw),
            },
            "o" | "oracle" => match pattern(value) {
                Some(pat) => Term::Text(Field::Oracle, pat),
                None => return self.left_out(raw),
            },
            "fo" | "fulloracle" => match pattern(value) {
                Some(pat) => Term::Text(Field::Full, pat),
                None => return self.left_out(raw),
            },
            "c" | "color" | "colors" | "colour" => match color_value(v) {
                Some(val) => Term::Color { identity: false, cmp, val },
                None => return self.left_out(raw),
            },
            "id" | "identity" | "ci" => match color_value(v) {
                Some(val) => Term::Color { identity: true, cmp, val },
                None => return self.left_out(raw),
            },
            "mv" | "cmc" | "manavalue" | "pow" | "power" | "tou" | "toughness" | "pt" | "powtou" | "loy"
            | "loyalty" => {
                let stat = stat_of(&key)?;
                let val = match lv.as_str() {
                    "even" if stat == Stat::Mv => NumVal::Even,
                    "odd" if stat == Stat::Mv => NumVal::Odd,
                    _ => match (lv.parse::<f64>(), stat_of(&lv)) {
                        (Ok(n), _) => NumVal::Lit(n),
                        (_, Some(s)) => NumVal::Stat(s),
                        _ => return self.left_out(raw),
                    },
                };
                Term::Num(stat, cmp, val)
            }
            "m" | "mana" => match mana_value(v) {
                Some((generic, symbols)) => Term::Mana { cmp, generic, symbols },
                None => return self.left_out(raw),
            },
            "is" | "not" => match is_bit(&lv) {
                Some(bit) => {
                    let t = Node::Term(Term::Is(bit));
                    return Some(if key == "not" { Node::Not(Box::new(t)) } else { t });
                }
                None => return self.left_out(raw),
            },
            "r" | "rarity" => match rarity_value(v) {
                Some(r) => Term::Rarity(cmp, r),
                None => return self.left_out(raw),
            },
            "s" | "set" | "e" | "edition" => match self.ix.printings.find_edition(v) {
                Some(e) => Term::Set(e),
                None => return self.left_out(raw),
            },
            "in" => match (rarity_value(v), self.ix.printings.find_edition(v)) {
                (Some(r), _) if v.len() > 1 => Term::EverRarity(r),
                (_, Some(e)) => Term::Set(e),
                _ => return self.left_out(raw),
            },
            "st" => match set_kind(&lv) {
                Some(k) => Term::SetKind(k),
                None => return self.left_out(raw),
            },
            "cn" | "number" => Term::Number(cmp, v.to_owned()),
            "f" | "format" | "legal" | "banned" | "restricted" => {
                let want = match key.as_str() {
                    "banned" => Legal::Banned,
                    "restricted" => Legal::Restricted,
                    _ => Legal::Yes,
                };
                let key = lv.replace([' ', '_', '-'], "");
                match self.ix.formats.iter().position(|f| f.keys.contains(&key.as_str())) {
                    Some(f) => Term::Legal(f, want),
                    None => return self.left_out(raw),
                }
            }
            "k" | "kw" | "keyword" => Term::Keyword(lv),
            "a" | "artist" => Term::Artist(lv),
            "year" => match lv.parse() {
                Ok(y) => Term::Year(cmp, y),
                Err(_) => return self.left_out(raw),
            },
            "date" => {
                let date = if lv == "now" || lv == "today" {
                    crate::printings::today()
                } else if lv.len() == 10 && lv.as_bytes()[4] == b'-' {
                    lv.clone()
                } else {
                    match self.ix.printings.find_edition(v) {
                        Some(e) => self.ix.printings.editions[e].date.clone(),
                        None => return self.left_out(raw),
                    }
                };
                Term::Date(cmp, date)
            }
            "prints" => match lv.parse() {
                Ok(n) => Term::Prints(cmp, n),
                Err(_) => return self.left_out(raw),
            },
            "sets" => match lv.parse() {
                Ok(n) => Term::Sets(cmp, n),
                Err(_) => return self.left_out(raw),
            },
            "include" if lv == "extras" => {
                self.extras = true;
                return None;
            }
            "order" | "sort" => {
                match Order::parse(&lv) {
                    Some(o) => self.order.0 = o,
                    None => {
                        self.bad.push(raw.to_owned());
                    }
                }
                return None;
            }
            "direction" | "dir" => {
                match lv.as_str() {
                    "asc" => self.order.1 = Some(false),
                    "desc" => self.order.1 = Some(true),
                    _ => self.bad.push(raw.to_owned()),
                }
                return None;
            }
            _ => return self.left_out(raw),
        };
        Some(Node::Term(term))
    }

    fn left_out(&mut self, raw: &str) -> Option<Node> {
        self.bad.push(raw.to_owned());
        None
    }
}

/// `key`, comparison and value; `None` for a bare word.
fn split_term(w: &str) -> Option<(&str, &str, &str)> {
    let key_end = w.find(|c: char| !c.is_ascii_alphabetic())?;
    if key_end == 0 {
        return None;
    }
    let (key, rest) = w.split_at(key_end);
    for op in ["!=", "<=", ">=", ":", "=", "<", ">"] {
        if let Some(value) = rest.strip_prefix(op) {
            return Some((key, op, value));
        }
    }
    None
}

fn stat_of(key: &str) -> Option<Stat> {
    Some(match key {
        "mv" | "cmc" | "manavalue" => Stat::Mv,
        "pow" | "power" => Stat::Pow,
        "tou" | "toughness" => Stat::Tou,
        "pt" | "powtou" => Stat::Pt,
        "loy" | "loyalty" => Stat::Loy,
        _ => return None,
    })
}

/// Scryfall's set types, as Forge's editions name their kinds.
fn set_kind(v: &str) -> Option<&'static str> {
    Some(match v {
        "core" => "Core",
        "expansion" => "Expansion",
        "masters" => "Reprint",
        "draftinnovation" => "Draft",
        "commander" => "Commander",
        "duel_deck" => "Duel_Deck",
        "funny" => "Funny",
        "alchemy" => "Online",
        "promo" => "Promo",
        "starter" => "Starter",
        _ => return None,
    })
}

/// Words that are not terms and not names: the query's top-level pieces, as the panel rewrites them.
pub fn split_pieces(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut cur = String::new();
    for t in tokens(q) {
        let text = match &t {
            Token::Open => "(".to_owned(),
            Token::Close => ")".to_owned(),
            Token::Or => "or".to_owned(),
            Token::Not => "-".to_owned(),
            Token::Word(w) => w.clone(),
        };
        match t {
            Token::Open => depth += 1,
            Token::Close => depth = depth.saturating_sub(1),
            _ => {}
        }
        if !cur.is_empty() && !cur.ends_with('(') && !cur.ends_with('-') && text != ")" {
            cur.push(' ');
        }
        cur += &text;
        if depth == 0 && text != "-" {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The other names of all cards: those the editions list with a printing, and those of the scripts' versions, each
/// with its name, its card's name in lower case, and its version.
fn other_names(
    items: &[Item],
    by_name: &HashMap<String, usize>,
    scripted: Vec<(String, String, Option<String>)>,
) -> HashMap<String, OtherName> {
    let mut out: HashMap<String, OtherName> = HashMap::new();
    let mut put = |name: &str, item: usize, printing: Option<usize>| {
        let key = name.to_lowercase();
        // a card's own name goes first, and a card before its Arena version
        if by_name.contains_key(&key) || out.get(&key).is_some_and(|o| !items[o.item].name.starts_with("A-")) {
            return;
        }
        out.insert(key, OtherName { name: name.to_owned(), item, printing });
    };
    for (i, it) in items.iter().enumerate() {
        for (p, printing) in it.printings.iter().enumerate() {
            let Some(flavor) = &printing.flavor else { continue };
            put(flavor, i, Some(p));
            for face in flavor.split(" // ").filter(|f| f.len() < flavor.len()) {
                put(face, i, Some(p));
            }
        }
    }
    for (name, card, variant) in scripted {
        let Some(&i) = by_name.get(&card) else { continue };
        let printing = variant.and_then(|v| items[i].printings.iter().position(|p| p.variant.as_ref() == Some(&v)));
        put(&name, i, printing);
    }
    out
}

/// The name nearest to one that is not a card, by edit distance; at most `most` edits.
pub fn nearest(ix: &Index, name: &str, most: usize) -> Option<String> {
    let want: Vec<char> = name.trim().to_lowercase().chars().collect();
    let mut best: Option<(usize, &str)> = None;
    let mut row = Vec::new();
    for (n, written) in ix.names() {
        let len = n.chars().count();
        if len.abs_diff(want.len()) > most {
            continue;
        }
        let d = distance(&want, n, &mut row);
        if d <= most && best.is_none_or(|(b, w)| (d, written) < (b, w)) {
            best = Some((d, written));
        }
    }
    best.map(|(_, written)| written.to_owned())
}

fn distance(a: &[char], b: &str, row: &mut Vec<usize>) -> usize {
    row.clear();
    row.extend(0..=a.len());
    for (j, cb) in b.chars().enumerate() {
        let mut prev = row[0];
        row[0] = j + 1;
        for i in 1..=a.len() {
            let here = row[i];
            row[i] = (row[i] + 1).min(row[i - 1] + 1).min(prev + usize::from(a[i - 1] != cb));
            prev = here;
        }
    }
    row[a.len()]
}

/// Names of the cards in a list, for tests and the window.
pub fn names_of(ix: &Index, found: &Found) -> Vec<String> {
    found.cards.iter().map(|i| ix.items[*i].name.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_query_as_scryfall_does() {
        let t = tokens(r#"t:legendary (t:goblin or t:elf) -o:"draw a card" o:/^{T}: add/ -(c:r)"#);
        assert_eq!(
            t,
            vec![
                Token::Word("t:legendary".into()),
                Token::Open,
                Token::Word("t:goblin".into()),
                Token::Or,
                Token::Word("t:elf".into()),
                Token::Close,
                Token::Word("-o:\"draw a card\"".into()),
                Token::Word("o:/^{T}: add/".into()),
                Token::Not,
                Token::Open,
                Token::Word("c:r".into()),
                Token::Close,
            ]
        );
        assert_eq!(split_term("mv<=3"), Some(("mv", "<=", "3")));
        assert_eq!(split_term("c!=rg"), Some(("c", "!=", "rg")));
        assert_eq!(split_term("bolt"), None);
        assert_eq!(split_term("!fire"), None);
        assert_eq!(
            split_pieces("f:modern (t:elf or t:goblin) -c:r bolt"),
            ["f:modern", "(t:elf or t:goblin)", "-c:r", "bolt"]
        );
    }

    #[test]
    fn values() {
        assert!(matches!(color_value("Boros"), Some(ColorVal::Set(9))));
        assert!(matches!(color_value("2"), Some(ColorVal::Count(2))));
        assert!(matches!(color_value("m"), Some(ColorVal::Multi)));
        assert!(color_value("xyz").is_none());
        assert_eq!(mana_value("2WW"), Some((2, vec!["W".into(), "W".into()])));
        assert_eq!(mana_value("{R/P}{1}"), Some((1, vec!["R/P".into()])));
        assert_eq!(cost_symbols("{X}{2}{W/U}"), (2, vec!["X".into(), "W/U".into()]));
        // colour: at least; identity: at most
        assert!(colors_match(0b01001, false, Cmp::Colon, &ColorVal::Set(0b01000)));
        assert!(!colors_match(0b01001, true, Cmp::Colon, &ColorVal::Set(0b01000)));
        assert!(colors_match(0, true, Cmp::Colon, &ColorVal::Set(0b01000)));
        assert!(colors_match(0b01000, false, Cmp::Le, &ColorVal::Set(0b01001)));
        assert!(!colors_match(0b01001, false, Cmp::Lt, &ColorVal::Set(0b01001)));
        assert!(colors_match(0, false, Cmp::Colon, &ColorVal::Set(0)));
    }

    #[test]
    fn nearest_names() {
        let mut row = Vec::new();
        assert_eq!(distance(&"lightening bolt".chars().collect::<Vec<_>>(), "lightning bolt", &mut row), 1);
    }
}
