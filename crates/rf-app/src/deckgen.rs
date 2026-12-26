//! Random decks, made the way Forge makes them for its lobby's random choices.
//!
//! - A random deck of one, two or three colours (`DeckgenUtil.getRandomColorDeck` with `DeckGeneratorMonoColor`,
//!   `DeckGenerator2Color`, `DeckGenerator3Color` and `DeckGenerator5Color` on `DeckGeneratorBase`).
//! - A random commander deck (`DeckgenUtil.generateCommanderDeck` / `generateRandomCommanderDeck` without card
//!   relations), limited to a highest Commander bracket (`limitCardsToCommanderBracket`,
//!   `CommanderBracketCalculator`), built by a shorter version of `CardThemedCommanderDeckBuilder`.
//! - A card-based commander deck (the same with `isCardGen`), whose card relations Forge reads from a matrix it
//!   ships (`res/deckgendecks/Commander.dat`, Java's own serialised objects). Here the matrix is counted the way
//!   `CardRelationMatrixGenerator.initializeCommanderFormat` counts it, from the Commander decks there are: Forge's
//!   Commander precons and the player's own.
//!
//! Only cards that the engine can play are used, which Forge does not need to ask.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use rf_cards::CoreType;
use rf_cards::mana::Colors;
use rf_engine::rng::JavaRandom;

use crate::cards::{Card, Cards};
use crate::decks::{Deck, Line};
use crate::formats::{Format, Formats, Kind};

const BASICS: [&str; 5] = ["Plains", "Island", "Swamp", "Mountain", "Forest"];

/// What a generator may use.
pub struct Pool<'a> {
    pub cards: &'a Cards,
    pub formats: &'a Formats,
    /// Whether the engine can play a card.
    pub playable: &'a (dyn Fn(&str) -> bool + Sync),
    /// For a computer player: leaves out what Forge keeps out of AI decks.
    pub for_ai: bool,
}

impl Pool<'_> {
    /// Java: `AI_CAN_PLAY` or `IS_KEPT_IN_RANDOM_DECKS`.
    fn can_play(&self, c: &Card) -> bool {
        !c.no_random && !(self.for_ai && c.no_ai)
    }

    fn usable(&self, c: &Card) -> bool {
        self.can_play(c) && (self.playable)(&c.name)
    }
}

/// Java: `DeckGeneratorBase.MatchColorIdentity`.
fn matches_identity(c: &Card, colors: Colors) -> bool {
    !c.pure_generic && c.identity.0 & !colors.0 == 0
}

/// Java: `DeckGeneratorBase.COLORLESS_CARDS`.
fn colorless(c: &Card) -> bool {
    c.identity == Colors::NONE && c.cost.is_some()
}

fn random_double(rng: &JavaRandom) -> f64 {
    rng.below(1 << 30) as f64 / f64::from(1u32 << 30)
}

/// `n` different ones picked at random. Java: `Aggregates.random(iterable, n)`.
fn sample<T: Clone>(list: &[T], n: usize, rng: &JavaRandom) -> Vec<T> {
    let mut all = list.to_vec();
    rng.shuffle(&mut all);
    all.truncate(n);
    all
}

/// A random deck of 60 cards in one, two or three colours (and five without a format). Java:
/// `DeckgenUtil.getRandomColorDeck`.
pub fn color_deck(pool: &Pool<'_>, format: Option<&Format>, rng: &JavaRandom) -> Deck {
    let counts: &[usize] = if format.is_some() { &[1, 2, 3] } else { &[1, 2, 3, 5] };
    let n = counts[rng.below(counts.len())];
    let mut g = Generator::new(pool, format, n, rng);
    g.build(format.map_or(60, |f| f.min_main.max(60)));
    let name = format!("Random deck: {}", crate::decks::letters(g.colors));
    Deck { name, main: g.lines(), ..Deck::default() }
}

/// Land, creature and spell shares, and how many of each range of mana values.
type Shape = (f32, f32, f32, Vec<((i32, i32), usize)>);

/// Lands per mana value, as `CardThemedDeckBuilder.buildDeck` writes it (not pi).
#[allow(clippy::approx_constant)]
const LANDS_PER_MANA_VALUE: f64 = 3.14;

/// Java: `DeckGeneratorBase` and the generator for each number of colours.
struct Generator<'p, 'a> {
    pool: &'p Pool<'a>,
    rng: &'p JavaRandom,
    /// The cards of the format that fit, one of each name.
    cards: Vec<Arc<Card>>,
    colors: Colors,
    n: usize,
    deck: Vec<Arc<Card>>,
    counts: HashMap<String, usize>,
    max: usize,
    format: Option<&'p Format>,
}

impl<'p, 'a> Generator<'p, 'a> {
    fn new(pool: &'p Pool<'a>, format: Option<&'p Format>, n: usize, rng: &'p JavaRandom) -> Self {
        let allowed = |c: &Card| format.map_or_else(|| pool.cards.on_paper(&c.name), |f| f.allows(pool.cards, &c.name));
        let cards = pool.cards.all.iter().filter(|c| allowed(c)).cloned().collect();
        let colors = match n {
            1 => Colors(1 << rng.below(5)),
            2 => {
                let a = rng.below(5);
                let b = (a + 1 + rng.below(4)) % 5;
                Colors(1 << a | 1 << b)
            }
            3 => {
                let a = rng.below(5);
                let b = (a + 1 + rng.below(4)) % 5;
                Colors(!(1u8 << a | 1 << b) & 31)
            }
            _ => Colors::ALL,
        };
        let max = if format.is_some_and(|f| f.singleton) { 1 } else { 4 };
        Self { pool, rng, cards, colors, n, deck: Vec::new(), counts: HashMap::new(), max, format }
    }

    /// How many of a card the deck may have.
    fn most(&self, c: &Card) -> usize {
        let one = |f: &Format| f.restricted.contains(&c.name) || f.restricted_legendary && c.legendary();
        if self.format.is_some_and(one) { 1 } else { self.max.min(c.deck_limit().unwrap_or(self.max)) }
    }

    /// Land, creature and spell shares and the mana curve. Java: each generator's percentages and `cmcLevels`.
    fn shape(&self) -> Shape {
        match self.n {
            1 => (0.4, 0.35, 0.25, vec![((0, 2), 10), ((3, 4), 8), ((5, 6), 5), ((7, 20), 3)]),
            2 => (0.42, 0.34, 0.24, vec![((0, 2), 6), ((3, 4), 4), ((5, 6), 2), ((7, 20), 1)]),
            3 => (0.44, 0.33, 0.23, vec![((0, 2), 12), ((3, 5), 9), ((6, 20), 3)]),
            _ => (0.44, 0.33, 0.23, vec![((0, 2), 3), ((3, 5), 2), ((6, 20), 1)]),
        }
    }

    /// Java: `selectCardsOfMatchingColorForPlayer` with artifacts allowed.
    fn on_color(&self) -> Vec<Arc<Card>> {
        let fits =
            |c: &Card| self.pool.can_play(c) && (matches_identity(c, self.colors) || colorless(c)) && !c.only_commander;
        self.cards.iter().filter(|c| fits(c)).cloned().collect()
    }

    /// Java: `DeckGeneratorBase.addSome`.
    fn add_some(&mut self, n: usize, source: &mut Vec<Arc<Card>>) -> usize {
        let mut added = 0;
        while added < n && !source.is_empty() {
            let i = self.rng.below(source.len());
            let c = Arc::clone(&source[i]);
            let count = self.counts.get(&c.name).copied().unwrap_or(0) + 1;
            let most = self.most(&c);
            if count <= most {
                self.deck.push(Arc::clone(&c));
                self.counts.insert(c.name.clone(), count);
                added += 1;
            }
            if count >= most {
                source.remove(i);
            }
        }
        added
    }

    /// Java: `DeckGeneratorBase.addCmcAdjusted`.
    fn add_cmc_adjusted(&mut self, source: &[Arc<Card>], n: usize, levels: &[((i32, i32), usize)]) {
        let total: usize = levels.iter().map(|(_, w)| w).sum();
        let desired = n as f32 / (self.max as f32 * 0.6);
        let desired_over_total = desired / total as f32;
        let requested_over_total = n as f32 / total as f32;
        for ((lo, hi), weight) in levels {
            let matching: Vec<Arc<Card>> = source
                .iter()
                .filter(|c| c.cost.is_some() && (*lo..=*hi).contains(&c.mana_value) && (self.pool.playable)(&c.name))
                .cloned()
                .collect();
            let for_pool = (*weight as f32 * desired_over_total).ceil() as usize;
            let add = (*weight as f32 * requested_over_total).round() as usize;
            let mut curved = sample(&matching, for_pool, self.rng);
            for c in &curved {
                self.counts.insert(c.name.clone(), 0);
            }
            self.add_some(add, &mut curved);
        }
    }

    /// Java: `DeckGeneratorBase.adjustDeckSize`.
    fn adjust(&mut self, target: usize) {
        if self.deck.len() < target {
            let mut again = self.deck.clone();
            self.add_some(target - self.deck.len(), &mut again);
        } else {
            for _ in 0..3 {
                if self.deck.len() <= target {
                    break;
                }
                let spells: Vec<usize> = (0..self.deck.len()).filter(|i| !self.deck[*i].basic_land()).collect();
                let mut drop = sample(&spells, self.deck.len() - target, self.rng);
                drop.sort_unstable_by(|a, b| b.cmp(a));
                for i in drop {
                    self.deck.remove(i);
                }
            }
        }
    }

    /// Java: `DeckGeneratorBase.getDualLandList` with its patterns, and `regexFetchLandSearch`.
    fn duals(&self) -> Vec<Arc<Card>> {
        let mut out: Vec<Arc<Card>> = Vec::new();
        let named = |name: &str| self.cards.iter().find(|c| c.name == name).cloned();
        if self.colors.count() > 3 {
            out.extend(["Rupture Spire", "Undiscovered Paradise"].into_iter().filter_map(named));
        }
        if self.colors.count() > 2 {
            out.extend(["Evolving Wilds", "Terramorphic Expanse"].into_iter().filter_map(named));
        }
        let lands = self.cards.iter().filter(|c| c.is(CoreType::Land) && !c.basic_land() && self.pool.can_play(c));
        for land in lands {
            for colors in land_colors(&land.oracle) {
                if colors.0 & !self.colors.0 == 0 {
                    out.push(Arc::clone(land));
                }
            }
        }
        out.retain(|c| (self.pool.playable)(&c.name));
        out
    }

    /// Java: `DeckGeneratorBase.addBasicLand`: by the first colour of each card's cost.
    fn add_basics(&mut self, n: usize) {
        let mut counts: Vec<(usize, usize)> = Vec::new();
        for c in &self.deck {
            if let Some(i) = (0..5).find(|i| c.cost_colors.0 & (1 << i) != 0) {
                match counts.iter_mut().find(|(k, _)| *k == i) {
                    Some((_, v)) => *v += 1,
                    None => counts.push((i, 1)),
                }
            }
        }
        counts.sort_by_key(|(i, _)| BASICS[*i]);
        if n > 0 && counts.is_empty() {
            counts.push((0, n));
        }
        let total: usize = counts.iter().map(|(_, v)| v).sum();
        let mut left = n;
        for (i, v) in counts {
            let k = left.min(((n * v) as f32 / total as f32).round() as usize);
            if let Some(basic) = self.pool.cards.get(BASICS[i]) {
                self.deck.extend(std::iter::repeat_n(Arc::clone(basic), k));
            }
            self.counts.insert(BASICS[i].to_owned(), k);
            left -= k;
        }
    }

    /// Java: each generator's `getDeck`.
    fn build(&mut self, size: usize) {
        let (land, creature, spell, levels) = self.shape();
        let cards = self.on_color();
        let creatures: Vec<_> = cards.iter().filter(|c| c.is(CoreType::Creature)).cloned().collect();
        self.add_cmc_adjusted(&creatures, (creature * size as f32).ceil() as usize, &levels);
        let spells: Vec<_> =
            cards.iter().filter(|c| !c.is(CoreType::Creature) && !c.is(CoreType::Land)).cloned().collect();
        self.add_cmc_adjusted(&spells, (spell * size as f32).ceil() as usize, &levels);
        let mut lands = (size as f32 * land).round() as usize;
        if self.n > 1 {
            self.adjust(size - lands);
            let mut duals = self.duals();
            for d in &duals {
                self.counts.insert(d.name.clone(), 0);
            }
            let share = if self.n == 2 { lands / 6 } else { lands / 4 };
            lands -= self.add_some(share, &mut duals);
        }
        self.add_basics(lands);
        self.adjust(size);
        // where no card may be there twice, there may be too few of them
        let first = (0..5).find(|i| self.colors.0 & (1 << i) != 0).unwrap_or(0);
        if let Some(basic) = self.pool.cards.get(BASICS[first]) {
            let short = size.saturating_sub(self.deck.len());
            self.deck.extend(std::iter::repeat_n(Arc::clone(basic), short));
        }
    }

    fn lines(&self) -> Vec<Line> {
        to_lines(&self.deck)
    }
}

/// The colours a land says it makes: `Add {R} or {G}` and the like, and fetching `Forest or Plains`. Java:
/// `regexLandSearch` and `regexFetchLandSearch`.
fn land_colors(oracle: &str) -> Vec<Colors> {
    let mut out = Vec::new();
    for line in oracle.split(['\n', '.']) {
        if let Some(rest) = line.split("Add ").nth(1) {
            let syms: Vec<Colors> = rest
                .split('{')
                .skip(1)
                .filter_map(|s| s.split('}').next())
                .filter(|s| s.len() == 1)
                .filter_map(Colors::from_name)
                .filter(|c| c.count() == 1)
                .collect();
            if syms.len() >= 2 {
                out.push(syms.iter().fold(Colors::NONE, |a, b| a.union(*b)));
            }
        }
        if let Some(rest) = line.split("Search your library for a").nth(1) {
            let lookup = |w: &str| match w {
                "Plains" => Some(Colors::WHITE),
                "Island" => Some(Colors::BLUE),
                "Swamp" => Some(Colors::BLACK),
                "Mountain" => Some(Colors::RED),
                "Forest" => Some(Colors::GREEN),
                _ => None,
            };
            let words: Vec<&str> = rest.trim_start_matches('n').split_whitespace().collect();
            if words.len() >= 4 && words[1] == "or" && words[3] == "card" {
                out.push(lookup(words[0]).unwrap_or(Colors::NONE).union(lookup(words[2]).unwrap_or(Colors::NONE)));
            }
        }
    }
    out
}

fn to_lines(cards: &[Arc<Card>]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    for c in cards {
        match out.iter_mut().find(|l| l.name == c.name) {
            Some(l) => l.count += 1,
            None => out.push(Line::new(1, &c.name)),
        }
    }
    out
}

/// Forge's lists of what puts a Commander deck in a bracket. Java: `CommanderBracketCalculator`.
pub struct Brackets {
    gamechangers: HashSet<String>,
    land_denial: HashSet<String>,
    extra_turns: HashSet<String>,
    chained: HashSet<String>,
    late: Vec<(String, String)>,
    early: Vec<(String, String)>,
}

impl Brackets {
    pub fn load(res: &Path) -> Self {
        let read = |file: &str| -> Vec<String> {
            let text = std::fs::read_to_string(res.join("lists").join(file)).unwrap_or_default();
            text.lines()
                .map(|l| l.split('#').next().unwrap_or("").trim().to_lowercase())
                .filter(|l| !l.is_empty())
                .collect()
        };
        let mut late = Vec::new();
        let mut early = Vec::new();
        for line in read("commander-bracket-combos.txt") {
            let parts: Vec<&str> = line.split('|').map(str::trim).collect();
            if parts.len() >= 3 {
                let pair = (parts[1].to_owned(), parts[2].to_owned());
                match parts[0] {
                    "late_game" => late.push(pair),
                    "early_game" => early.push(pair),
                    _ => {}
                }
            }
        }
        let set = |f: &str| read(f).into_iter().collect();
        Self {
            gamechangers: set("gamechangers.txt"),
            land_denial: set("mass-land-denial.txt"),
            extra_turns: set("extra-turns.txt"),
            chained: set("chained-extra-turns.txt"),
            late,
            early,
        }
    }

    /// The lowest bracket a deck with these lower-case names can be in. Java: `CommanderBracketCalculator.calculate`.
    pub fn bracket(&self, names: &HashSet<String>) -> u8 {
        let count = |list: &HashSet<String>| names.iter().filter(|n| list.contains(*n)).count();
        let combo = |list: &[(String, String)]| list.iter().any(|(a, b)| names.contains(a) && names.contains(b));
        let mut b = 1;
        if count(&self.land_denial) > 0 || count(&self.chained) > 0 {
            b = b.max(4);
        }
        let turns = count(&self.extra_turns);
        b = b.max(match turns {
            0 | 1 => 1,
            2 => 2,
            3 => 3,
            _ => 4,
        });
        let changers = count(&self.gamechangers);
        if changers >= 4 {
            b = b.max(4);
        } else if changers > 0 {
            b = b.max(3);
        }
        if combo(&self.late) {
            b = b.max(3);
        }
        if combo(&self.early) {
            b = b.max(4);
        }
        b
    }

    /// What puts a deck in its bracket, lower case: Game Changers, mass land denial, extra turns and the two cards
    /// of each combo. The same lists `bracket` counts.
    pub fn reasons(&self, names: &HashSet<String>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for list in [&self.gamechangers, &self.land_denial, &self.chained, &self.extra_turns] {
            let mut found: Vec<&String> = names.iter().filter(|n| list.contains(*n)).collect();
            found.sort();
            out.extend(found.into_iter().cloned());
        }
        for (a, b) in self.early.iter().chain(&self.late) {
            if names.contains(a) && names.contains(b) {
                out.push(format!("{a} + {b}"));
            }
        }
        out
    }

    /// Whether a card, by lower-case name, is a Game Changer.
    pub fn gamechanger(&self, name: &str) -> bool {
        self.gamechangers.contains(name)
    }

    /// Java: `DeckgenUtil.limitCardsToCommanderBracket`: keeps cards in order while the deck stays in the bracket.
    fn limit(&self, cards: Vec<Arc<Card>>, leaders: &[&Card], max: u8) -> Vec<Arc<Card>> {
        if !(1..4).contains(&max) {
            return cards;
        }
        let names_of = |c: &Card| -> Vec<String> {
            let mut all = vec![c.name.to_lowercase()];
            all.extend(c.name.split(" // ").map(str::to_lowercase));
            all
        };
        let mut deck: HashSet<String> = leaders.iter().flat_map(|c| names_of(c)).collect();
        let mut out = Vec::new();
        for c in cards {
            let mut with = deck.clone();
            with.extend(names_of(&c));
            if self.bracket(&with) <= max {
                deck = with;
                out.push(c);
            }
        }
        out
    }
}

/// The relations between commanders and the cards in their decks. Java: `CardRelationMatrixGenerator`.
pub type Matrix = HashMap<String, Vec<(String, usize)>>;

/// Counts which cards are played with which commander, over these decks. Java:
/// `CardRelationMatrixGenerator.initializeCommanderFormat` and `updateLegendMatrix`.
pub fn matrix<'d>(decks: impl Iterator<Item = &'d Deck>, cards: &Cards, formats: &Formats, kind: Kind) -> Matrix {
    let rules = kind.rules();
    let mut counts: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for deck in decks {
        for leader in &deck.commander {
            let Some(card) = cards.get(&leader.name) else { continue };
            if !rules.legal_commander(card, formats) {
                continue;
            }
            let row = counts.entry(card.name.clone()).or_default();
            for l in &deck.main {
                if cards.get(&l.name).is_some_and(|c| !(c.basic_land() && BASICS.contains(&c.name.as_str())))
                    && l.name != card.name
                {
                    *row.entry(l.name.clone()).or_default() += l.count;
                }
            }
            for other in deck.commander.iter().filter(|o| o.name != leader.name) {
                *row.entry(other.name.clone()).or_default() += 1;
            }
        }
    }
    counts.into_iter().map(|(k, row)| (k, row.into_iter().collect())).collect()
}

/// How a commander deck is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leading {
    /// Cards that fit the commander's colours, at random.
    Random,
    /// Cards that the decks with this commander play.
    CardBased,
}

/// A random commander deck for this kind of game, up to a bracket. Java: `DeckgenUtil.generateCommanderDeck` and
/// `generateRandomCommanderDeck`. `None` if no commander can be found.
pub fn commander_deck(
    pool: &Pool<'_>,
    kind: Kind,
    how: Leading,
    matrix: &Matrix,
    brackets: &Brackets,
    max_bracket: u8,
    rng: &JavaRandom,
) -> Option<Deck> {
    let rules = kind.rules();
    let legal = |c: &Card| rules.legal_card(c, pool.cards, pool.formats);
    // the matrix of Tiny Leaders and Duel Commander is Commander's
    let leaders: Vec<&Arc<Card>> = match how {
        Leading::CardBased => {
            let mut names: Vec<&String> = matrix.keys().collect();
            names.sort();
            names.into_iter().filter_map(|n| pool.cards.get(n)).collect()
        }
        Leading::Random => pool.cards.all.iter().collect(),
    };
    let fits = |c: &&Arc<Card>| {
        legal(c)
            && rules.legal_commander(c, pool.formats)
            && pool.usable(c)
            && (kind != Kind::Brawl || c.can_be_brawl_commander())
    };
    let leaders: Vec<&Arc<Card>> = leaders.into_iter().filter(fits).collect();
    if leaders.is_empty() {
        return None;
    }
    let leader = Arc::clone(leaders[rng.below(leaders.len())]);
    let identity = leader.identity;
    let mut chosen: Vec<Arc<Card>> = match how {
        Leading::CardBased => {
            let mut weighted: Vec<(f64, Arc<Card>)> = matrix
                .get(&leader.name)
                .into_iter()
                .flatten()
                .filter_map(|(name, n)| {
                    let c = pool.cards.get(name)?;
                    let w = (*n).max(1) as f64;
                    Some((random_double(rng).max(f64::MIN_POSITIVE).ln() / w, Arc::clone(c)))
                })
                .collect();
            weighted.sort_by(|a, b| b.0.total_cmp(&a.0));
            weighted.into_iter().map(|(_, c)| c).filter(|c| legal(c)).collect()
        }
        Leading::Random => {
            let mut list: Vec<Arc<Card>> = pool
                .cards
                .all
                .iter()
                .filter(|c| legal(c) && (matches_identity(c, identity) || colorless(c)))
                .cloned()
                .collect();
            rng.shuffle(&mut list);
            list.truncate(400);
            list
        }
    };
    chosen.retain(|c| pool.usable(c) && c.name != leader.name);
    chosen = brackets.limit(chosen, &[&leader], max_bracket);
    let partner = if kind == Kind::Oathbreaker {
        let spells: Vec<&Arc<Card>> = chosen.iter().filter(|c| c.can_be_signature_spell()).collect();
        (!spells.is_empty()).then(|| Arc::clone(spells[rng.below(spells.len())]))
    } else if leader.can_be_partner() {
        let partners: Vec<&Arc<Card>> = chosen
            .iter()
            .filter(|c| c.name != leader.name && leader.can_partner(c) && rules.legal_commander(c, pool.formats))
            .collect();
        (!partners.is_empty()).then(|| Arc::clone(partners[rng.below(partners.len())]))
    } else {
        None
    };
    if let Some(p) = &partner {
        chosen.retain(|c| c.name != p.name);
        if how == Leading::Random {
            chosen = brackets.limit(chosen, &[&leader, p], max_bracket);
        }
    }
    if how == Leading::CardBased {
        // some cards are left out at random, more likely further down the list
        let mut removed = 0;
        let len = chosen.len();
        let mut keep = Vec::new();
        for (i, c) in chosen.into_iter().enumerate() {
            let far = 60 + (15 - (i / len.max(1)) * len);
            if len >= 75
                && removed < 4
                && rng.below(100) > far
                && !c.name.contains("Urza")
                && !c.name.contains("Wastes")
            {
                removed += 1;
                continue;
            }
            keep.push(c);
        }
        chosen = brackets.limit(keep, &[&leader], max_bracket);
        if let Some(p) = &partner {
            chosen = brackets.limit(chosen, &[&leader, p], max_bracket);
        }
    }
    let colors = match &partner {
        Some(p) if kind != Kind::Oathbreaker => identity.union(p.identity),
        _ => identity,
    };
    let size = rules.main.0 - usize::from(partner.is_some() && kind != Kind::Oathbreaker);
    let main = commander_build(pool, kind, &leader, colors, chosen, size, rng);
    let mut commander = vec![Line::new(1, &leader.name)];
    commander.extend(partner.iter().map(|p| Line::new(1, &p.name)));
    let name = match &partner {
        Some(p) => format!("{} and {}", leader.name, p.name),
        None => leader.name.clone(),
    };
    Some(Deck { name, main: to_lines(&main), commander, ..Deck::default() })
}

/// A shorter `CardThemedCommanderDeckBuilder.buildDeck`: a random mana curve (`generateTargetCMCs`), creatures and
/// spells in the order given (`addManaCurveCards`, `addCards`), lands by the average mana value, cheap cards to fill
/// up (`addLowCMCCard`), other cards of the colours if still short (`addRandomCards`), and basic lands by the colours
/// of the costs (`calculateLandNeeds`, `addLands`).
fn commander_build(
    pool: &Pool<'_>,
    kind: Kind,
    leader: &Card,
    colors: Colors,
    ranked: Vec<Arc<Card>>,
    target: usize,
    rng: &JavaRandom,
) -> Vec<Arc<Card>> {
    let mut ranked: Vec<Arc<Card>> = ranked
        .into_iter()
        .filter(|c| !(pool.for_ai && c.no_ai))
        .filter(|c| matches_identity(c, colors) || colorless(c))
        .collect();
    let mut spells_needed = (target as f64 * (0.34 + 0.25)).floor() as usize;
    let scale = |base: usize| ((base * target) as f64 / 60.0).round() as usize;
    let mut want: HashMap<i32, usize> = HashMap::new();
    for (cmc, (spread, low)) in [(1, (16, 2)), (2, (20, 6)), (3, (10, 8)), (4, (8, 6)), (5, (8, 6)), (6, (8, 6))] {
        want.insert(cmc, scale(rng.below(spread) + low));
    }
    while want.values().sum::<usize>() < spells_needed {
        *want.entry(rng.below(6) as i32 + 1).or_default() += 1;
    }
    let mut deck: Vec<Arc<Card>> = Vec::new();
    let mut have: HashMap<i32, usize> = HashMap::new();
    let mut left = spells_needed;
    ranked.retain(|c| {
        if left == 0 || c.is(CoreType::Land) || !(c.is(CoreType::Creature) || c.is_spell()) {
            return true;
        }
        let cmc = c.mana_value.clamp(1, 6);
        let room = have.get(&cmc).copied().unwrap_or(0) < want[&cmc];
        if room {
            *have.entry(cmc).or_default() += 1;
            deck.push(Arc::clone(c));
            left -= 1;
        }
        !room
    });
    let more = spells_needed.saturating_sub(deck.len());
    let extra: Vec<Arc<Card>> = ranked.iter().filter(|c| !c.is(CoreType::Land)).take(more).cloned().collect();
    ranked.retain(|c| !extra.iter().any(|e| e.name == c.name));
    deck.extend(extra);
    let average = deck.iter().map(|c| f64::from(c.mana_value)).sum::<f64>() / deck.len().max(1) as f64;
    let lands = (((16.0 + LANDS_PER_MANA_VALUE * average) * target as f64) / 60.0) as usize;
    spells_needed = target.saturating_sub(lands);
    while deck.len() < spells_needed {
        let Some(i) = ranked.iter().position(|c| !c.is(CoreType::Land)) else { break };
        deck.push(ranked.remove(i));
    }
    if deck.len() < spells_needed {
        let names: HashSet<String> = deck.iter().map(|c| c.name.clone()).collect();
        let rules = kind.rules();
        let mut others: Vec<Arc<Card>> = pool
            .cards
            .all
            .iter()
            .filter(|c| {
                !c.is(CoreType::Land)
                    && c.identity.0 & !colors.0 == 0
                    && !names.contains(&c.name)
                    && c.name != leader.name
                    && rules.legal_card(c, pool.cards, pool.formats)
                    && pool.usable(c)
            })
            .cloned()
            .collect();
        rng.shuffle(&mut others);
        deck.extend(others.into_iter().take(spells_needed - deck.len()));
    }
    deck.truncate(spells_needed);
    let mut colors_of = [0usize; 5];
    if kind == Kind::Brawl && leader.identity == Colors::NONE {
        colors_of[rng.below(5)] = 1;
    } else {
        for c in &deck {
            for (i, n) in colors_of.iter_mut().enumerate() {
                if c.cost_colors.0 & colors.0 & (1 << i) != 0 {
                    *n += 1;
                }
            }
        }
        for (i, n) in colors_of.iter_mut().enumerate() {
            if colors.0 & (1 << i) != 0 && *n == 0 {
                *n = 1;
            }
        }
    }
    let mut need = target.saturating_sub(deck.len());
    let total: usize = colors_of.iter().sum();
    if total == 0 {
        if let Some(wastes) = pool.cards.get("Wastes") {
            deck.extend(std::iter::repeat_n(Arc::clone(wastes), need));
        }
        return deck;
    }
    let basic = |i: usize| pool.cards.get(BASICS[i]).cloned();
    for (i, n) in colors_of.iter().enumerate() {
        if *n > 0
            && (need as f32 * *n as f32 / total as f32).round() as usize > 0
            && let Some(b) = basic(i)
        {
            deck.push(b);
            need -= 1;
        }
    }
    let weight = need;
    for (i, n) in colors_of.iter().enumerate() {
        if *n > 0 {
            let k = (weight as f32 * *n as f32 / total as f32).round() as usize;
            if let Some(b) = basic(i) {
                deck.extend(std::iter::repeat_n(b, k));
            }
        }
    }
    deck.truncate(target);
    // Java: `fixDeckSize`
    while deck.len() < target {
        let Some(i) = (0..5).max_by_key(|i| colors_of[*i]) else { break };
        match basic(i) {
            Some(b) => deck.push(b),
            None => break,
        }
    }
    deck
}

#[cfg(test)]
mod tests {
    use super::land_colors;
    use rf_cards::mana::Colors;

    #[test]
    fn lands_by_what_they_make() {
        assert_eq!(land_colors("{T}: Add {R} or {G}."), vec![Colors(8 | 16)]);
        assert_eq!(land_colors("({T}: Add {W} or {U}.)"), vec![Colors(1 | 2)]);
        assert_eq!(
            land_colors("{T}, Pay 1 life, Sacrifice CARDNAME: Search your library for a Forest or Plains card"),
            vec![Colors(1 | 16)]
        );
        assert!(land_colors("{T}: Add {C}.").is_empty());
    }
}
