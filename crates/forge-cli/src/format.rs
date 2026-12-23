//! What kind of game is played: how many players there are, and whether they have commanders.

use std::sync::Arc;

use forge_cards::mana::Colors;
use forge_cards::{CoreType, Supertype};
use forge_engine::commander::identity;
use forge_engine::rng::JavaRandom;
use forge_engine::rules::{CardRules, Zone};

use crate::games::{Deck, Pool, add_own_decks, random_deck, sideboard};

#[derive(Clone, Copy, Debug)]
pub struct Format {
    pub players: usize,
    pub commander: bool,
    /// Everybody has a planar deck and the game is one of Planechase.
    pub planechase: bool,
}

/// Cards for one player.
#[derive(Clone, Debug, Default)]
pub struct Cards {
    pub commanders: Deck,
    pub main: Deck,
    /// Outside the game.
    pub sideboard: Deck,
}

impl Format {
    /// Takes `--players N` and `--commander` out of the arguments.
    pub fn take(args: &mut Vec<String>) -> Option<Self> {
        let mut format = Self { players: 2, commander: false, planechase: false };
        if let Some(i) = args.iter().position(|a| a == "--planechase") {
            args.remove(i);
            format.planechase = true;
        }
        if let Some(i) = args.iter().position(|a| a == "--commander") {
            args.remove(i);
            format.commander = true;
        }
        if let Some(i) = args.iter().position(|a| a == "--players") {
            args.remove(i);
            format.players = (i < args.len()).then(|| args.remove(i))?.parse().ok().filter(|n| (2..=8).contains(n))?;
        }
        Some(format)
    }

    /// `aim` counts through the cards in the focus. The deck is about the one that it comes to.
    pub fn random_cards(self, pool: &Pool, aim: Option<usize>, rng: &mut JavaRandom) -> Cards {
        let mut cards = if self.commander {
            commander_deck(pool, aim, rng)
        } else {
            let main = random_deck(pool, aim, rng);
            Cards { commanders: Deck::new(), sideboard: sideboard(&main, &pool.all, rng), main }
        };
        if self.planechase {
            cards.main.extend(planar_deck(pool, aim, rng));
        }
        cards
    }
}

/// Java: `CardRules.canBeCommander`, without what only becomes a creature.
fn can_lead(c: &CardRules) -> bool {
    let legend = c.types.supertypes.contains(&Supertype::Legendary);
    legend && c.is(CoreType::Creature) || c.oracle.contains("can be your commander")
}

fn is_background(c: &CardRules) -> bool {
    c.types.has_subtype("Background")
}

fn is_doctor(c: &CardRules) -> bool {
    c.types.subtypes.len() == 2 && c.types.has_subtype("Time Lord") && c.types.has_subtype("Doctor")
}

/// Java: `CardRules.canBePartnerCommanders`.
fn can_lead_together(a: &CardRules, b: &CardRules) -> bool {
    let line = |c: &CardRules, text: &str| c.oracle.lines().any(|l| l == text || l.starts_with(&format!("{text} (")));
    let both = |text: &str| line(a, text) && line(b, text);
    let one = |text: &str, fits: fn(&CardRules) -> bool| line(a, text) && fits(b) || line(b, text) && fits(a);
    a.name != b.name
        && (both("Partner")
            || line(a, &format!("Partner with {}", b.name)) && line(b, &format!("Partner with {}", a.name))
            || one("Choose a Background", is_background)
            || one("Doctor's companion", is_doctor))
}

/// A hundred different cards, with one or two commanders that decide the colours. Those in the focus get a deck one
/// after the other, as `aim` counts.
fn commander_deck(pool: &Pool, aim: Option<usize>, rng: &mut JavaRandom) -> Cards {
    let one = |from: &Deck, rng: &mut JavaRandom, fits: &dyn Fn(&CardRules) -> bool| {
        let fit: Vec<_> = from.iter().filter(|c| fits(c)).collect();
        (!fit.is_empty()).then(|| Arc::clone(fit[rng.below(fit.len())]))
    };
    let leaders: Deck = pool.focus.iter().filter(|c| can_lead(c)).cloned().collect();
    let new = aim.and_then(|i| leaders.get(i % leaders.len().max(1))).cloned();
    let Some(first) = new.or_else(|| one(&pool.all, rng, &can_lead)) else { return Cards::default() };
    let mut commanders = vec![Arc::clone(&first)];
    let with_it = |c: &CardRules| (can_lead(c) || is_background(c)) && can_lead_together(&first, c);
    let second = one(&pool.focus, rng, &with_it).or_else(|| one(&pool.all, rng, &with_it));
    commanders.extend(second);
    let mut allowed = commanders.iter().fold(Colors::NONE, |all, c| all.union(identity(c)));
    // Forge does not check the deck, and with only one colour few cards fit
    while allowed.count() < 2 {
        allowed = allowed.union(Colors(1 << rng.below(5)));
    }
    let outside = Colors(!allowed.0);
    // one in four has a companion, if there is one of its colours
    let companion = (rng.below(4) == 0).then(|| {
        let fits: Vec<_> = pool.companions.iter().filter(|(c, _)| !identity(c).intersects(outside)).collect();
        (!fits.is_empty()).then(|| fits[rng.below(fits.len())])
    });
    let companion = companion.flatten();
    let may_have = |c: &CardRules| companion.is_none_or(|(_, names)| names.contains(&c.name));
    let mut main = Deck::new();
    let mut lands = 0;
    let focus: Deck = pool.focus.iter().filter(|c| !identity(c).intersects(outside)).cloned().collect();
    for tries in 0..100_000 {
        let from = if !focus.is_empty() && tries % 2 == 0 { &focus } else { &pool.all };
        let card = &from[rng.below(from.len())];
        let land = card.is(CoreType::Land);
        let known = |c: &Arc<CardRules>| c.name == card.name;
        let fits = (land || card.mana_cost.is_some()) && !identity(card).intersects(outside) && may_have(card);
        let room = if land { lands < 8 } else { main.len() - lands < 62 };
        if fits && room && !main.iter().chain(&commanders).chain(&pool.basics).any(known) {
            lands += usize::from(land);
            main.push(Arc::clone(card));
        }
        if main.len() - lands == 62 {
            break;
        }
    }
    let colors: Vec<_> = (0..5).filter(|c| allowed.0 & (1 << c) != 0).collect();
    let basics = 100 - commanders.len() - main.len();
    main.extend((0..basics).map(|i| Arc::clone(&pool.basics[colors[i % colors.len()]])));
    add_own_decks(&mut main, &pool.all, &pool.focus, rng);
    let mut outside = sideboard(&main, &pool.all, rng);
    outside.extend(companion.map(|(c, _)| Arc::clone(c)));
    Cards { commanders, sideboard: outside, main }
}

/// A planar deck, of the planes and phenomena that there are. Java: `DeckgenUtil.generatePlanarPool`, which makes
/// decks much bigger than any game here goes through, with at most two phenomena. Those in the focus get a deck one
/// after the other, as `aim` counts, and the rest is half of them and half any.
fn planar_deck(pool: &Pool, aim: Option<usize>, rng: &mut JavaRandom) -> Deck {
    let planar = |c: &&Arc<CardRules>| c.own_deck() == Some(Zone::PlanarDeck);
    let all: Vec<_> = pool.all.iter().filter(planar).collect();
    let focus: Vec<_> = pool.focus.iter().filter(planar).collect();
    if all.is_empty() {
        return Deck::new();
    }
    let size = 10 + rng.below(11);
    let mut deck = Deck::new();
    deck.extend(aim.and_then(|i| focus.get(i % focus.len().max(1))).map(|c| Arc::clone(c)));
    let mut phenomena = deck.iter().filter(|c| c.is(CoreType::Phenomenon)).count();
    for tries in 0..10_000 {
        if deck.len() >= size {
            break;
        }
        let from = if tries % 2 == 0 && !focus.is_empty() { &focus } else { &all };
        let card = from[rng.below(from.len())];
        let phenomenon = card.is(CoreType::Phenomenon);
        if deck.iter().all(|c| c.name != card.name) && (!phenomenon || phenomena < 2) {
            phenomena += usize::from(phenomenon);
            deck.push(Arc::clone(card));
        }
    }
    deck
}
