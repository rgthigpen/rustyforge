//! Building a 40 card deck from a pool the way Forge's computer players do: the colours it drafted (or the best of
//! the pool, for sealed), the cards in the order of their ranking along a mana curve, and basic lands for the rest.
//! Java: `DeckColors`, `LimitedDeckBuilder`, `BoosterDeckBuilder`, `SealedDeckBuilder`.
//!
//! Where Forge's code is plainly wrong, this does what it meant (docs/AI_BUGS.md): its `IS_NON_LAND` is the test for a
//! land, so its "one more card if the deck is cheap" took a land and its third colour looked at lands only; here they
//! take cards that are not lands, and the third colour is a splash of a few cards. A deck also keeps at least 14
//! creatures where the pool has them, and a deck of more than 40 cards loses basic lands first.

use forge_cards::CoreType;
use forge_cards::mana::Colors;
use forge_engine::rng::JavaRandom;
use serde::{Deserialize, Serialize};

use super::Limited;
use super::packs::Card;
use super::rank::Rankings;
use super::rules::Rule;

const WUBRG: [u8; 5] = [1, 2, 4, 8, 16];
const BASICS: [&str; 5] = ["Plains", "Island", "Swamp", "Mountain", "Forest"];
const SNOW: [&str; 5] = [
    "Snow-Covered Plains",
    "Snow-Covered Island",
    "Snow-Covered Swamp",
    "Snow-Covered Mountain",
    "Snow-Covered Forest",
];

/// A deck that was built: the 40 cards, and what is left in the pool.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Built {
    /// The colours as letters, `WU`.
    pub colors: String,
    pub main: Vec<Card>,
    pub sideboard: Vec<Card>,
    /// The commander or two of a Commander draft deck; they are not in `main`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commanders: Vec<Card>,
}

/// What the colours a drafter has chosen so far are, at most two. Java: `DeckColors`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckColors {
    pub mask: u8,
}

impl DeckColors {
    pub fn chosen(self) -> Colors {
        Colors(self.mask)
    }

    pub fn can_add_more(self) -> bool {
        self.mask.count_ones() < 2
    }

    /// `addColorsOf`: the colours of a card that can still be taken, as many as there is room for.
    pub fn add_colors_of(&mut self, card: &Rule) {
        let can_add = !self.mask & 31;
        let to_add = can_add & card.deckbuilding.0;
        let mut count = self.mask.count_ones();
        if count >= 2 || to_add == 0 {
            return;
        }
        for bit in WUBRG {
            if to_add & bit != 0 {
                self.mask |= bit;
                count += 1;
            }
            if count >= 2 {
                break;
            }
        }
    }
}

/// The colours as letters.
pub fn letters(c: Colors) -> String {
    ["W", "U", "B", "R", "G"].iter().enumerate().filter(|(i, _)| c.0 & WUBRG[*i] != 0).map(|(_, l)| *l).collect()
}

/// What a builder needs to be told.
pub struct Plan<'a> {
    /// The set that basic lands come from; with none, one of the sets in the pool that has them, by chance.
    pub land_set: Option<&'a str>,
    /// Leave out the cards the engine cannot play yet. Forge has no such thing, so it is off to compare with it.
    pub only_playable: bool,
    pub custom: Option<&'a Rankings>,
}

/// `removeAll(items)` of Java's lists: every card that equals one of the items goes.
fn remove_all(list: &mut Vec<Card>, items: &[Card]) {
    list.retain(|c| !items.contains(c));
}

/// `remove(item)`: the first one that equals it.
fn remove_one(list: &mut Vec<Card>, item: &Card) {
    if let Some(at) = list.iter().position(|c| c == item) {
        list.remove(at);
    }
}

/// How big a deck is, and what it is made of: 40 cards of 22 spells for a draft or sealed deck, 59 or 58 and the
/// commander(s) for a Commander draft deck. Java: the numbers of `LimitedDeckBuilder` and `CommanderDraftDeckBuilder`.
#[derive(Clone, Copy)]
struct Shape {
    size: usize,
    spells: i64,
    lands: i32,
    /// The creatures that the mana curve has room for, from mana value 1 to 6 and more.
    curve: [i64; 6],
}

impl Shape {
    const STANDARD: Self = Self { size: 40, spells: 22, lands: 18, curve: [2, 6, 7, 4, 3, 2] };

    /// `CommanderDraftDeckBuilder`: 24 lands and the rest spells, for one commander 59 cards and for two 58.
    fn commander(commanders: usize) -> Self {
        let size = if commanders > 1 { 58 } else { 59 };
        Self { size, spells: size as i64 - 24, lands: 24, curve: [3, 9, 10, 6, 4, 3] }
    }
}

struct Builder<'a> {
    l: &'a Limited,
    shape: Shape,
    plan: &'a Plan<'a>,
    rng: &'a JavaRandom,
    colors: Colors,
    /// What was not kept for the AI to play.
    available: Vec<Card>,
    ai: Vec<Card>,
    deck: Vec<Card>,
    ranked: Vec<Card>,
    conspiracies: Vec<Card>,
    /// A Commander draft deck: nothing outside the commanders' colour identity.
    commander: bool,
    lands_needed: i32,
    sets_with_basics: Vec<String>,
}

impl Limited {
    /// `BoosterDeckBuilder.buildDeck`: a deck for the colours a drafter chose. `pool` is in the order of Forge's pool
    /// of cards, that is `Pool::flat`.
    pub fn build_drafted(
        &self,
        pool: &[Card],
        colors: DeckColors,
        plan: &Plan<'_>,
        rng: &JavaRandom,
    ) -> Result<Built, String> {
        Builder::new(self, pool, colors.chosen(), plan, rng).build()
    }

    /// `SealedDeckBuilder.buildDeck`: the colours are those of the best third of the pool. Also what suggests a deck to
    /// a person.
    pub fn build_sealed(&self, pool: &[Card], plan: &Plan<'_>, rng: &JavaRandom) -> Result<Built, String> {
        let mut b = Builder::new(self, pool, Colors::NONE, plan, rng);
        b.colors = b.choose_colors()?;
        b.build()
    }
}

impl Limited {
    /// `IS_KEPT_IN_AI_LIMITED_DECKS`: whether a card may be in a deck that a computer builds (and, if the plan says so,
    /// can be played by the engine).
    pub(crate) fn kept(&self, c: &Card, plan: &Plan<'_>) -> bool {
        self.rule(c).is_some_and(|r| !r.no_ai && !r.only_commander)
            && (!plan.only_playable || self.world.can_play(&c.name))
    }

    /// `CommanderDraftDeckBuilder.buildDeck` for commanders that are chosen: the pool without them, built to their
    /// colour identity, 59 cards (58 with two commanders) of 24 lands and the rest spells.
    pub fn build_commander(
        &self,
        pool: &[Card],
        commanders: &[Card],
        plan: &Plan<'_>,
        rng: &JavaRandom,
    ) -> Result<Built, String> {
        let mut b = Builder::new(self, pool, Colors::NONE, plan, rng);
        b.build_commander(commanders)
    }
}

impl<'a> Builder<'a> {
    /// The colour identity of a card as the deck rules take it (`DeckFormat`), which is what a commander deck keeps.
    fn identity(&self, c: &Card) -> Colors {
        self.l.world.cards.get(&c.name).map_or_else(|| self.rule(c).identity, |card| card.identity)
    }

    /// Whether the card's identity is within the colours of the deck.
    fn fits(&self, c: &Card) -> bool {
        self.identity(c).0 & !self.colors.0 == 0
    }

    /// `CommanderDraftDeckBuilder.buildDeck`, after the commanders are chosen.
    fn build_commander(&mut self, commanders: &[Card]) -> Result<Built, String> {
        self.commander = true;
        self.shape = Shape::commander(commanders.len());
        self.lands_needed = self.shape.lands;
        self.colors = Colors(commanders.iter().fold(0, |m, c| m | self.identity(c).0));
        for c in commanders {
            remove_one(&mut self.ai, c);
            remove_one(&mut self.available, c);
        }
        let spells = self.shape.spells;
        let color_list: Vec<Card> =
            self.ai.iter().filter(|c| self.on_color(c, self.colors) && self.fits(c)).cloned().collect();
        self.ranked = self.l.rank_in_deck(&color_list, self.plan.custom).into_iter().cloned().collect();
        let walkers: Vec<Card> =
            color_list.iter().filter(|c| self.rule(c).is(CoreType::Planeswalker)).cloned().collect();
        self.deck.extend(walkers.iter().cloned());
        remove_all(&mut self.ai, &walkers);
        remove_all(&mut self.ranked, &walkers);
        // creatures along the curve, about 60 of 100 spells, then other spells, then more creatures
        let creatures = self.on_color_creatures();
        self.add_curve_creatures(&creatures, (spells as f64 * 0.6).round() as i64);
        let others = self.on_color_non_creatures();
        self.add_non_creatures(&others, spells - self.deck.len() as i64);
        let creatures = self.on_color_creatures();
        self.add_creatures(&creatures, spells - self.deck.len() as i64);
        // one more if the deck is cheap
        if self.deck.len() as i64 == spells && self.average_cmc() < 4.0 {
            let pick = self.ranked.iter().find(|c| !self.is_land(c)).cloned();
            if let Some(card) = pick {
                self.deck.push(card.clone());
                remove_one(&mut self.ai, &card);
                remove_one(&mut self.ranked, &card);
                self.lands_needed -= 1;
            }
        }
        self.add_nonbasic_lands();
        self.check_removed_from_random();
        let counts = self.land_needs();
        if self.lands_needed > 0 {
            self.add_lands(&counts);
        }
        self.fix_deck_size(&counts)?;
        let mut sideboard = self.ai.clone();
        sideboard.extend(self.available.iter().cloned());
        sideboard.extend(self.conspiracies.iter().cloned());
        Ok(Built { colors: letters(self.colors), main: self.deck.clone(), sideboard, commanders: commanders.to_vec() })
    }

    fn new(l: &'a Limited, pool: &[Card], colors: Colors, plan: &'a Plan<'a>, rng: &'a JavaRandom) -> Self {
        let mut available = pool.to_vec();
        let kept = |c: &Card| l.kept(c, plan);
        let mut ai: Vec<Card> = pool.iter().filter(|c| kept(c)).cloned().collect();
        available.retain(|c| !ai.contains(c));
        let conspiracies: Vec<Card> = ai.iter().filter(|c| l.rule(c).is_some_and(|r| r.conspiracy)).cloned().collect();
        remove_all(&mut ai, &conspiracies);
        let mut sets_with_basics: Vec<String> = Vec::new();
        for c in &ai {
            if !sets_with_basics.contains(&c.set) && l.has_basic_lands(&c.set) {
                sets_with_basics.push(c.set.clone());
            }
        }
        // a `HashSet<String>` of them
        let order = super::java::hash_map_order(&sets_with_basics);
        let mut sets_with_basics: Vec<String> = order.into_iter().map(|i| sets_with_basics[i].clone()).collect();
        if sets_with_basics.is_empty() {
            sets_with_basics.push("M13".to_owned());
        }
        Self {
            l,
            shape: Shape::STANDARD,
            plan,
            rng,
            colors,
            available,
            ai,
            deck: Vec::new(),
            ranked: Vec::new(),
            conspiracies,
            commander: false,
            lands_needed: Shape::STANDARD.lands,
            sets_with_basics,
        }
    }

    fn rule(&self, c: &Card) -> &'a Rule {
        // every card of a pool has one
        self.l.rule(c).expect("a card of a pool has rules")
    }

    fn is_creature(&self, c: &Card) -> bool {
        self.rule(c).is(CoreType::Creature)
    }

    fn is_land(&self, c: &Card) -> bool {
        self.rule(c).is(CoreType::Land)
    }

    /// `MatchColorIdentity(colors)`, or colourless cards.
    fn on_color(&self, c: &Card, colors: Colors) -> bool {
        let r = self.rule(c);
        (!r.pure_generic && r.identity.0 & !colors.0 == 0) || (r.identity == Colors::NONE && !r.no_cost)
    }

    /// `SealedDeckBuilder.chooseColors`: the two colours that most of the best third of the cards are.
    fn choose_colors(&mut self) -> Result<Colors, String> {
        let ranked: Vec<Card> = self.l.rank_in_deck(&self.ai, self.plan.custom).into_iter().cloned().collect();
        let limit = self.ai.len() as f64 * 0.33;
        let mut counts = [0usize; 5];
        let mut i = 0;
        while (i as f64) < limit {
            let rule = self.rule(ranked.get(i).ok_or("a pool without cards")?);
            for (k, bit) in WUBRG.iter().enumerate() {
                if rule.colors.0 & bit != 0 {
                    counts[k] += 1;
                }
            }
            i += 1;
        }
        let mut sorted = counts;
        sorted.sort_unstable();
        let (mut max, mut second): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
        for (k, n) in counts.iter().enumerate() {
            if sorted[4] == *n {
                max.push(k);
            } else if sorted[3] == *n {
                second.push(k);
            }
        }
        let (a, b);
        if max.len() > 1 {
            let n = self.rng.below(max.len());
            a = max.remove(n);
            b = max[self.rng.below(max.len())];
        } else {
            a = max[0];
            b = if second.len() > 1 {
                second[self.rng.below(second.len())]
            } else {
                *second.first().ok_or("no second colour")?
            };
        }
        Ok(Colors(WUBRG[a] | WUBRG[b]))
    }

    fn build(&mut self) -> Result<Built, String> {
        // 1. the cards in the colours, best first
        let color_list: Vec<Card> = self.ai.iter().filter(|c| self.on_color(c, self.colors)).cloned().collect();
        self.ranked = self.l.rank_in_deck(&color_list, self.plan.custom).into_iter().cloned().collect();
        // 2. planeswalkers
        let walkers: Vec<Card> =
            color_list.iter().filter(|c| self.rule(c).is(CoreType::Planeswalker)).cloned().collect();
        self.deck.extend(walkers.iter().cloned());
        remove_all(&mut self.ai, &walkers);
        remove_all(&mut self.ranked, &walkers);
        // 3. creatures along the curve, 4. other spells, 5. more creatures
        let creatures = self.on_color_creatures();
        self.add_curve_creatures(&creatures, 16);
        let others = self.on_color_non_creatures();
        // room is kept for creatures, up to 14 of them
        let have = self.deck.iter().filter(|c| self.is_creature(c)).count() as i64;
        let more = self.on_color_creatures().len() as i64;
        let reserve = (14 - have).clamp(0, more);
        self.add_non_creatures(&others, 22 - self.deck.len() as i64 - reserve);
        let creatures = self.on_color_creatures();
        self.add_creatures(&creatures, 22 - self.deck.len() as i64);
        // 6. another card, if the deck is cheap
        if self.deck.len() == 22 && self.average_cmc() < 4.0 {
            let pick = self.ranked.iter().find(|c| !self.is_land(c)).cloned();
            if let Some(card) = pick {
                self.deck.push(card.clone());
                remove_one(&mut self.ai, &card);
                remove_one(&mut self.ranked, &card);
                self.lands_needed -= 1;
            }
        }
        // 7. a third colour
        self.add_third_color(22 - self.deck.len() as i64);
        // 8. lands that were drafted
        self.add_nonbasic_lands();
        // 9. cards that need others to be in the deck
        self.check_removed_from_random();
        // 10. basic lands for the rest
        let counts = self.land_needs();
        if self.lands_needed > 0 {
            self.add_lands(&counts);
        }
        self.fix_deck_size(&counts)?;
        let mut sideboard = self.ai.clone();
        sideboard.extend(self.available.iter().cloned());
        sideboard.extend(self.conspiracies.iter().cloned());
        Ok(Built { colors: letters(self.colors), main: self.deck.clone(), sideboard, commanders: Vec::new() })
    }

    fn on_color_creatures(&self) -> Vec<Card> {
        self.ranked.iter().filter(|c| self.is_creature(c)).cloned().collect()
    }

    /// `IS_NON_CREATURE_SPELL`.
    fn on_color_non_creatures(&self) -> Vec<Card> {
        self.ranked
            .iter()
            .filter(|c| {
                let r = self.rule(c);
                !(r.is(CoreType::Creature) || r.is(CoreType::Land) || r.variant)
            })
            .cloned()
            .collect()
    }

    fn average_cmc(&self) -> f64 {
        self.deck.iter().map(|c| f64::from(self.rule(c).cmc)).sum::<f64>() / self.deck.len() as f64
    }

    fn take(&mut self, cards: &[Card]) {
        self.deck.extend(cards.iter().cloned());
        remove_all(&mut self.ai, cards);
        remove_all(&mut self.ranked, cards);
    }

    fn add_creatures(&mut self, from: &[Card], num: i64) {
        let add: Vec<Card> = from.iter().take(usize::try_from(num).unwrap_or(0)).cloned().collect();
        self.take(&add);
    }

    fn add_non_creatures(&mut self, from: &[Card], num: i64) {
        self.add_creatures(from, num);
    }

    /// `addManaCurveCreatures`: not more of a mana value than the curve has room for.
    fn add_curve_creatures(&mut self, from: &[Card], mut num: i64) {
        let target = self.shape.curve;
        let slot = |c: &Card| (self.rule(c).cmc.clamp(1, 6) - 1) as usize;
        let mut costs = [0i64; 6];
        for c in self.deck.iter().filter(|c| self.is_creature(c)) {
            costs[slot(c)] += 1;
        }
        let mut add = Vec::new();
        for card in from {
            let k = slot(card);
            if costs[k] < target[k] {
                add.push(card.clone());
                num -= 1;
                costs[k] += 1;
            }
            if num <= 0 {
                break;
            }
        }
        self.take(&add);
    }

    /// `addThirdColorCards`: a splash of the best cards of one more colour, as many as the deck lacks but at most four.
    fn add_third_color(&mut self, num: i64) {
        let mut num = num.min(4);
        if num <= 0 {
            return;
        }
        let others: Vec<Card> = self.ai.iter().filter(|c| !self.is_land(c)).cloned().collect();
        let ranked: Vec<Card> = self
            .l
            .rank_in_pack(&others, &self.deck, self.colors, true, self.plan.custom)
            .into_iter()
            .cloned()
            .collect();
        for card in &ranked {
            // a card with just one colour that is not one of ours
            let off = !self.colors.0 & self.rule(card).colors.0;
            if off.count_ones() == 1 {
                self.colors = Colors(self.colors.0 | off);
                break;
            }
        }
        let mut add = Vec::new();
        for card in ranked.iter().filter(|c| self.on_color(c, self.colors)) {
            if num > 0 {
                add.push(card.clone());
                num -= 1;
            } else {
                break;
            }
        }
        self.take(&add);
    }

    fn add_nonbasic_lands(&mut self) {
        let mut add = Vec::new();
        for card in &self.ai {
            let r = self.rule(card);
            if r.nonbasic_land()
                && self.lands_needed > 0
                && r.deckbuilding.0 & !self.colors.0 == 0
                && (!self.commander || self.fits(card))
            {
                add.push(card.clone());
                self.lands_needed -= 1;
            }
        }
        self.deck.extend(add.iter().cloned());
        remove_all(&mut self.ai, &add);
    }

    /// `checkRemRandomDeckCards`: cards that Forge leaves out of random decks stay only with cards they go with.
    fn check_removed_from_random(&mut self) {
        loop {
            let (mut creatures, mut others) = (0i64, 0i64);
            let mut at = 0;
            while at < self.deck.len() {
                let card = self.deck[at].clone();
                let r = self.rule(&card);
                if r.no_random {
                    let refs: Vec<&Rule> = self.deck.iter().map(|c| self.rule(c)).collect();
                    let mut combo = 0;
                    for h in [&r.needs, &r.hints].into_iter().flatten() {
                        combo += self.l.rules.filter_by_type(h, &refs).iter().map(|(_, n)| n).sum::<usize>();
                    }
                    if combo == 0 {
                        self.deck.remove(at);
                        self.available.push(card.clone());
                        if r.is(CoreType::Creature) {
                            creatures += 1;
                        } else if !r.is(CoreType::Land) {
                            others += 1;
                        }
                        continue;
                    }
                }
                at += 1;
            }
            if creatures > 0 {
                let from = self.on_color_creatures();
                self.add_creatures(&from, creatures);
            }
            if others > 0 {
                let from = self.on_color_non_creatures();
                self.add_non_creatures(&from, others);
            }
            if !((creatures > 0 || others > 0) && !self.ai.is_empty()) {
                return;
            }
        }
    }

    /// `calculateLandNeeds`: the mana symbols of the colours in the deck, by colour.
    fn land_needs(&self) -> [i64; 5] {
        let mut counts = [0i64; 5];
        for card in &self.deck {
            for shard in &self.rule(card).shards {
                for (i, bit) in WUBRG.iter().enumerate() {
                    // `ManaCostShard.canBePaidWithManaOfColor`: a symbol of no colour (X, snow) can be paid by any
                    let can = shard.mana_value() == 2 || shard.kinds() == 0 || shard.kinds() & bit != 0;
                    if can && self.colors.0 & bit != 0 {
                        counts[i] += 1;
                    }
                }
            }
        }
        counts
    }

    /// `getBasicLand`.
    fn basic_land(&mut self, i: usize) -> Card {
        let set = match self.plan.land_set {
            Some(s) => s.to_owned(),
            None if self.sets_with_basics.len() > 1 => {
                self.sets_with_basics[self.rng.below(self.sets_with_basics.len() - 1)].clone()
            }
            None => self.sets_with_basics[0].clone(),
        };
        self.l.basic_land(BASICS[i], &set)
    }

    /// `addLands`.
    fn add_lands(&mut self, counts: &[i64; 5]) {
        let mut counts = *counts;
        let mut total: i64 = counts.iter().sum();
        if total == 0 {
            // Forge stops with an error here; a pool without a coloured symbol gets the lands of its colours
            for (i, bit) in WUBRG.iter().enumerate() {
                if self.colors.0 & bit != 0 {
                    counts[i] = 1;
                }
            }
            if counts.iter().sum::<i64>() == 0 {
                counts[0] = 1;
            }
            total = counts.iter().sum();
        }
        let basics: Vec<Card> = self.ai.iter().filter(|c| self.rule(c).basic).cloned().collect();
        let mut snow: Vec<Card> = Vec::new();
        for (i, n) in counts.iter().enumerate() {
            if *n > 0 {
                for _ in 0..2 {
                    let land = self.basic_land(i);
                    self.deck.push(land);
                }
            }
        }
        for i in 0..5 {
            let remaining = self.shape.size as i32 - self.deck.len() as i32;
            if counts[i] > 0 {
                let p = counts[i] as f32 / total as f32;
                // `Math.round`
                let mut n = (f64::from(remaining as f32 * p) + 0.5).floor() as i64;
                total -= counts[i];
                for card in basics.iter().filter(|c| c.name == SNOW[i]) {
                    if !snow.contains(card) {
                        snow.push(card.clone());
                    }
                    n -= 1;
                }
                for _ in 0..n.max(0) {
                    let land = self.basic_land(i);
                    self.deck.push(land);
                }
            }
        }
        // the snow-covered lands are a `HashSet`
        let order = super::java::hash_order(&snow.iter().map(Card::hash).collect::<Vec<_>>());
        self.deck.extend(order.into_iter().map(|i| snow[i].clone()));
        remove_all(&mut self.ai, &snow);
    }

    /// `fixDeckSize`: if the deck is not 40 cards, at random. A commander deck is made up of the best cards that its
    /// commanders allow, where Forge's takes any at random (docs/AI_BUGS.md).
    fn fix_deck_size(&mut self, counts: &[i64; 5]) -> Result<(), String> {
        let size = self.shape.size;
        while self.deck.len() > size {
            // basic lands go first
            let basics: Vec<usize> = (0..self.deck.len()).filter(|i| self.rule(&self.deck[*i]).basic).collect();
            let at = if basics.is_empty() {
                self.rng.below(self.deck.len() - 1)
            } else {
                basics[self.rng.below(basics.len())]
            };
            let card = self.deck[at].clone();
            remove_one(&mut self.deck, &card);
            self.ai.push(card);
        }
        while self.deck.len() < size {
            if self.commander && !self.ranked.is_empty() {
                let card = self.ranked.remove(0);
                self.deck.push(card.clone());
                remove_one(&mut self.ai, &card);
            } else if self.commander {
                let i = counts
                    .iter()
                    .position(|n| *n > 0)
                    .or_else(|| WUBRG.iter().position(|b| self.colors.0 & b != 0))
                    .unwrap_or(0);
                let land = self.basic_land(i);
                self.deck.push(land);
            } else if self.ai.len() > 1 {
                let card = self.ai[self.rng.below(self.ai.len() - 1)].clone();
                self.deck.push(card.clone());
                remove_one(&mut self.ai, &card);
                remove_one(&mut self.ranked, &card);
            } else if self.ai.len() == 1 {
                let card = self.ai.remove(0);
                self.deck.push(card.clone());
                remove_one(&mut self.ranked, &card);
            } else {
                // nothing left to play: a basic land of the first colour that is in the deck
                let i = counts
                    .iter()
                    .position(|n| *n > 0)
                    .or_else(|| WUBRG.iter().position(|b| self.colors.0 & b != 0))
                    .unwrap_or(0);
                let land = self.basic_land(i);
                self.deck.push(land);
            }
        }
        Ok(())
    }
}

/// What a deck looks like, for checking one and for a screen that shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeckStats {
    pub cards: usize,
    pub lands: usize,
    pub creatures: usize,
    /// The average mana value of the cards that are not lands.
    pub average_mana_value: f64,
    /// For W, U, B, R, G: cards that are the colour (a card of two colours counts for both).
    pub colored_cards: [usize; 5],
    /// Mana symbols of each colour in the costs, and the basic lands of the colour.
    pub symbols: [usize; 5],
    pub basics: [usize; 5],
    /// Cards the engine cannot play yet.
    pub unplayable: usize,
}

impl Limited {
    pub fn deck_stats(&self, main: &[Card]) -> DeckStats {
        let mut s = DeckStats { cards: main.len(), ..DeckStats::default() };
        let mut value = 0.0;
        for c in main {
            let Some(r) = self.rule(c) else { continue };
            if !self.world.can_play(&c.name) {
                s.unplayable += 1;
            }
            if r.is(CoreType::Land) {
                s.lands += 1;
                if let Some(i) =
                    BASICS.iter().position(|b| *b == c.name).or_else(|| SNOW.iter().position(|b| *b == c.name))
                {
                    s.basics[i] += 1;
                }
                continue;
            }
            if r.is(CoreType::Creature) {
                s.creatures += 1;
            }
            value += f64::from(r.cmc);
            for (i, bit) in WUBRG.iter().enumerate() {
                if r.colors.0 & bit != 0 {
                    s.colored_cards[i] += 1;
                }
                s.symbols[i] += r.shards.iter().filter(|sym| sym.kinds() & bit != 0).count();
            }
        }
        let spells = main.len().saturating_sub(s.lands).max(1);
        s.average_mana_value = value / spells as f64;
        s
    }
}

impl Limited {
    /// Creatures in the sideboard that could have been played: of the deck's colours, and that the engine can play.
    pub fn spare_creatures(&self, deck: &Built) -> usize {
        let colors = deck.colors.chars().fold(0u8, |m, c| m | "WUBRG".find(c).map_or(0, |i| WUBRG[i]));
        deck.sideboard
            .iter()
            .filter(|c| {
                self.rule(c).is_some_and(|r| r.is(CoreType::Creature) && r.identity.0 & !colors == 0 && !r.no_ai)
            })
            .filter(|c| self.world.can_play(&c.name))
            .count()
    }
}
