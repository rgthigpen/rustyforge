//! What boosters and the AI's deck building ask of a card's rules: its types, colours, cost and keywords, and the
//! `DeckHints`, `DeckNeeds` and `DeckHas` of its script. Java: `CardRules`, `CardRulesPredicates`, `DeckHints`.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::Supertype;
use forge_cards::db::CardDb;
use forge_cards::mana::{Colors, ManaSymbol};
use forge_cards::script::Layout;

/// A kind of `DeckHints` filter. Java: `DeckHints.Type`, without the ones that nothing uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HintType {
    Ability,
    Color,
    Keyword,
    Name,
    Type,
}

/// `DeckHints`: what a card wants in the deck with it (`DeckHints`, `DeckNeeds`), or what it brings (`DeckHas`).
#[derive(Clone, Debug, Default)]
pub struct Hints {
    filters: Vec<(HintType, String)>,
}

impl Hints {
    /// `new DeckHints(text)`, which is `Type$Elf & Ability$Token`.
    fn parse(text: &str) -> Option<Self> {
        let mut filters = Vec::new();
        for piece in text.split('&') {
            let parts: Vec<&str> = piece.trim().split('$').collect();
            let [kind, what] = parts[..] else { continue };
            let kind = match kind.to_ascii_uppercase().as_str() {
                "ABILITY" => HintType::Ability,
                "COLOR" => HintType::Color,
                "KEYWORD" => HintType::Keyword,
                "NAME" => HintType::Name,
                "TYPE" => HintType::Type,
                // MODIFIER (`NoToken`) is about token generators, which are not followed here
                _ => continue,
            };
            filters.push((kind, what.to_owned()));
        }
        (!filters.is_empty()).then_some(Self { filters })
    }

    /// Java: `DeckHints.contains`.
    fn contains(&self, kind: HintType, hint: &str) -> bool {
        self.filters.iter().any(|(t, v)| *t == kind && v.contains(hint))
    }

    /// Java: `DeckHints.is`.
    fn is(&self, kind: HintType, hints: &[&str]) -> bool {
        let mut n = 0;
        for hint in hints {
            for (t, v) in &self.filters {
                if *t == kind && v == hint {
                    n += 1;
                    if n == hints.len() {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn filters(&self) -> &[(HintType, String)] {
        &self.filters
    }
}

/// One card as these predicates see it.
#[derive(Clone, Debug, Default)]
pub struct Rule {
    pub name: String,
    /// Transform, meld and modal cards. Java: `CardSplitType.DUAL_FACED_CARDS`.
    pub dfc: bool,
    pub core: Vec<CoreType>,
    pub basic: bool,
    pub colors: Colors,
    /// `CardRules.getDeckbuildingColors`.
    pub deckbuilding: Colors,
    /// `CardRules.getColorIdentity`.
    pub identity: Colors,
    /// The shards of the mana cost, which is both halves for a split card.
    pub shards: Vec<ManaSymbol>,
    /// `ManaCost.getCMC`.
    pub cmc: i32,
    /// The cost has no coloured or other symbol.
    pub pure_generic: bool,
    pub no_cost: bool,
    /// Every face's type line, as one text each.
    pub types: Vec<String>,
    /// The keywords of every face, as the script writes them.
    pub keywords: Vec<String>,
    pub hints: Option<Hints>,
    pub needs: Option<Hints>,
    pub has: Option<Hints>,
    /// `AI:RemoveDeck:All`.
    pub no_ai: bool,
    /// `AI:RemoveDeck:NonCommander`.
    pub only_commander: bool,
    /// `AI:RemoveDeck:Random`.
    pub no_random: bool,
    /// `CardRules.isVariant`: vanguards, schemes, planes, conspiracies and the like.
    pub variant: bool,
    pub conspiracy: bool,
    /// The functional variants that the script has (`Variant:B:...`), if it has any. An edition's printing of one that
    /// is not here is not in Forge's database.
    pub variants: Option<Vec<String>>,
}

impl Rule {
    pub fn is(&self, t: CoreType) -> bool {
        self.core.contains(&t)
    }

    /// `CardRulesPredicates.IS_NONBASIC_LAND`.
    pub fn nonbasic_land(&self) -> bool {
        self.is(CoreType::Land) && !self.basic
    }

    /// `CardRulesPredicates.hasKeyword`.
    pub fn has_keyword(&self, k: &str) -> bool {
        self.keywords.iter().any(|w| w.starts_with(k))
    }

    /// `DeckHints.getCardsForFilter` for a single card: how many times it matches.
    fn matches(&self, kind: HintType, param: &str, creature_types: &BTreeSet<String>) -> usize {
        let params: Vec<&str> = param.split('|').collect();
        let mut n = 0;
        let has = self.has.as_ref();
        for ability in &params {
            n += usize::from(has.is_some_and(|h| h.contains(kind, ability)));
        }
        if params.len() > 1 {
            n += usize::from(has.is_some_and(|h| h.is(kind, &params)));
        }
        for p in &params {
            n += match kind {
                HintType::Color => {
                    let c = Colors::from_name(p).unwrap_or(Colors::NONE);
                    if c == Colors::NONE {
                        usize::from(self.colors == Colors::NONE)
                    } else {
                        usize::from(self.colors.intersects(c))
                    }
                }
                HintType::Keyword => usize::from(self.has_keyword(p)),
                HintType::Name => usize::from(self.name == *p),
                HintType::Type => {
                    let lower = p.to_lowercase();
                    let hit = self.types.iter().any(|t| t.to_lowercase().contains(&lower))
                        || (creature_types.contains(*p) && self.has_keyword("Changeling"));
                    usize::from(hit)
                }
                HintType::Ability => 0,
            };
        }
        n
    }
}

/// Every card's rules, by lower-case name (and by the name of each face).
pub struct Rules {
    list: Vec<Rule>,
    by_name: HashMap<String, usize>,
    creature_types: Arc<BTreeSet<String>>,
}

impl Rules {
    pub fn new(db: &CardDb, cards: &crate::cards::Cards) -> Self {
        let mut list = Vec::new();
        let mut by_name = HashMap::new();
        for entry in &db.entries {
            let Some(rule) = rule_of(entry, cards) else { continue };
            let i = list.len();
            for (_, face) in &entry.card.faces {
                by_name.entry(face.name.to_lowercase()).or_insert(i);
                // a card printed under another name (`Variant:UniversesWithin:FlavorName:...`)
                for flavor in
                    face.flavor_name.iter().chain(face.variants.iter().filter_map(|(_, v)| v.flavor_name.as_ref()))
                {
                    by_name.entry(flavor.to_lowercase()).or_insert(i);
                }
            }
            by_name.insert(rule.name.to_lowercase(), i);
            list.push(rule);
        }
        Self { list, by_name, creature_types: Arc::clone(db.types.creatures()) }
    }

    pub fn get(&self, name: &str) -> Option<&Rule> {
        self.by_name.get(&name.to_lowercase()).map(|i| &self.list[*i])
    }

    /// The name a script gives a card that an edition lists by `name`.
    pub fn canonical(&self, name: &str) -> Option<String> {
        self.get(name).map(|r| r.name.clone())
    }

    pub fn creature_types(&self) -> &BTreeSet<String> {
        &self.creature_types
    }

    /// For each of the hints' filters, the cards of `cards` that match it, as `DeckHints.filterByType` makes them:
    /// the number of matches (a card can count more than once), with the filters of one type taken together.
    pub fn filter_by_type(&self, hints: &Hints, cards: &[&Rule]) -> Vec<(HintType, usize)> {
        let mut out: Vec<(HintType, Vec<usize>)> = Vec::new();
        for (kind, param) in hints.filters() {
            // a list of the cards that match, by their place in `cards`, as many times as they match
            let mut hit: Vec<usize> = Vec::new();
            for (i, card) in cards.iter().enumerate() {
                for _ in 0..card.matches(*kind, param, &self.creature_types) {
                    hit.push(i);
                }
            }
            match out.iter_mut().find(|(k, _)| k == kind) {
                // a type used twice keeps what both filters found
                Some((_, before)) => hit.retain(|i| before.contains(i)),
                None => out.push((*kind, Vec::new())),
            }
            if let Some(slot) = out.iter_mut().find(|(k, _)| k == kind) {
                slot.1 = hit;
            }
        }
        out.into_iter().map(|(k, v)| (k, v.len())).collect()
    }
}

fn rule_of(entry: &forge_cards::db::Entry, cards: &crate::cards::Cards) -> Option<Rule> {
    let front = entry.card.face(0)?;
    let other = entry.card.face(1);
    let split = entry.card.layout == Layout::Split;
    let mut shards: Vec<ManaSymbol> = Vec::new();
    let mut cmc = 0;
    let mut pure_generic = true;
    let mut no_cost = true;
    let faces: Vec<&forge_cards::compile::Face> =
        if split { entry.card.faces.iter().take(2).map(|(_, f)| f).collect() } else { vec![front] };
    for face in &faces {
        if let Some(cost) = &face.mana_cost {
            no_cost = false;
            shards.extend(cost.symbols.iter().copied());
            cmc += cost.mana_value();
            pure_generic &= cost.symbols.is_empty();
        }
    }
    if no_cost {
        pure_generic = false;
    }
    // `CardRules.getColor`: both halves of a split card
    let colors = faces.iter().fold(Colors::NONE, |c, f| c.union(f.colors));
    let identity = cards.get(&entry.card.name()).map_or(colors, |c| c.identity);
    let land = front.types.core.contains(&CoreType::Land);
    // `CardRules.getDeckbuildingColors`
    let deckbuilding = if land {
        let text = front.oracle.to_lowercase();
        [(1u8, "plains"), (2, "island"), (4, "swamp"), (8, "mountain"), (16, "forest")]
            .into_iter()
            .filter(|(_, basic)| text.contains(basic))
            .fold(identity, |c, (bit, _)| c.union(Colors(bit)))
    } else {
        colors.union(other.and_then(|o| o.mana_cost.as_ref()).map_or(Colors::NONE, forge_cards::mana::ManaCost::colors))
    };
    let types: Vec<String> = entry.card.faces.iter().map(|(_, f)| f.types.to_string()).collect();
    let ai = &entry.card.deck_ai;
    let mut keywords = Vec::new();
    for slot in 0..2 {
        if let Some(raw) = entry.raw.raw_face(slot) {
            keywords.extend(raw.keywords.iter().map(|l| l.text.clone()));
        }
    }
    let mut core = front.types.core.clone();
    if split && let Some(o) = other {
        core.extend(o.types.core.iter().copied());
    }
    Some(Rule {
        name: entry.card.name(),
        dfc: matches!(entry.card.layout, Layout::Transform | Layout::Meld | Layout::Modal),
        basic: front.types.supertypes.contains(&Supertype::Basic) && land,
        conspiracy: core.contains(&CoreType::Conspiracy),
        variant: core.iter().any(|t| {
            matches!(
                t,
                CoreType::Vanguard
                    | CoreType::Scheme
                    | CoreType::Plane
                    | CoreType::Phenomenon
                    | CoreType::Conspiracy
                    | CoreType::Dungeon
            )
        }) || front.types.subtypes.iter().any(|s| s == "Attraction" || s == "Contraption"),
        core,
        colors,
        deckbuilding,
        identity,
        shards,
        cmc,
        pure_generic,
        no_cost,
        types,
        keywords,
        hints: ai.hints.as_deref().and_then(Hints::parse),
        needs: ai.needs.as_deref().and_then(Hints::parse),
        has: ai.has.as_deref().and_then(Hints::parse),
        no_ai: ai.no_ai_decks,
        only_commander: ai.no_non_commander_decks,
        no_random: ai.no_random_decks,
        variants: entry
            .raw
            .raw_face(0)
            .filter(|f| !f.variants.is_empty())
            .map(|f| f.variants.iter().map(|(n, _)| n.clone()).collect()),
    })
}
