//! Looks for playable cards that the engine never lets anyone play.
//!
//! Every playable card is put into the hand of a player who has plenty of mana, with permanents, cards in
//! graveyards and spells of all kinds around, and so is every permanent with activated abilities onto the
//! battlefield. Both players then do anything allowed for a few turns, except with that card. If it is never
//! offered, something in its script is probably read but not understood. Some cards really need something that
//! is not there, so this is a list to go through and not a test.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{io, thread};

use forge_cards::CoreType;
use forge_cards::script::Layout;
use forge_engine::Library;
use forge_engine::agents::Random;
use forge_engine::decide::{Agent, Choice, Decision, Question};
use forge_engine::rules::{CardRules, CounterKind, Face, Pay, Phase, Zone};
use forge_engine::state::{CardId, Game, PlayerId};

/// How many games a card gets to be offered in, and how many turns each lasts.
const GAMES: i64 = 8;
const TURNS: u32 = 4;

const FIELD: &[&str] = &[
    "Grizzly Bears",
    "Serra Angel",
    "Ornithopter",
    "Isamaru, Hound of Konda",
    "Watchwolf",
    "Elite Vanguard",
    "Storm Crow",
    "Vampire Nighthawk",
    "Shivan Dragon",
    "Hill Giant",
    "Steam Vents",
    "Goblin Piker",
    "Wall of Wood",
    "Merfolk of the Pearl Trident",
    "Llanowar Elves",
    "Scathe Zombies",
    "Bonesplitter",
    "Glorious Anthem",
    "Jace Beleren",
    "Smuggler's Copter",
    "Sol Ring",
];
const HAND: &[&str] = &[
    "Lightning Bolt",
    "Giant Growth",
    "Grizzly Bears",
    "Divination",
    "Counterspell",
    "Ornithopter",
    "Pacifism",
    "Forest",
    "Lightning Helix",
    "Llanowar Elves",
    "Craw Wurm",
    "Hill Giant",
    "Scathe Zombies",
    "Glacial Ray",
    "Serra Angel",
];
const GRAVEYARD: &[&str] = &[
    "Grizzly Bears",
    "Ornithopter",
    "Lightning Bolt",
    "Divination",
    "Forest",
    "Glorious Anthem",
    "Jace Beleren",
    "Serra Angel",
    "Think Twice",
    "Goblin Piker",
    "Watchwolf",
];
/// Enough for what costs six of one color.
const EACH_LAND: usize = 6;
/// Of every kind that the costs of a permanent ask for, and of loyalty.
const COUNTERS: i32 = 20;
const LANDS: &[&str] = &["Plains", "Island", "Swamp", "Mountain", "Forest", "Wastes", "Snow-Covered Forest"];

/// A way to play a card: as what, and which of the ways that this face lists instead of its mana cost.
type How = (Face, Option<usize>);

/// What was offered: ways to play the card, and which of its abilities.
#[derive(Default)]
struct Offered {
    played: Vec<How>,
    abilities: BTreeSet<usize>,
}

/// Does anything allowed, but leaves one card alone and writes down what it could do with it.
struct Watcher {
    watched: CardId,
    offered: Rc<RefCell<Offered>>,
    random: Random,
}

impl Agent for Watcher {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        if d.question != Question::Priority {
            return self.random.decide(g, d);
        }
        let mut offered = self.offered.borrow_mut();
        let mut others = Vec::new();
        for (i, c) in d.choices.iter().enumerate() {
            match c {
                Choice::Cast(id) | Choice::PlayLand(id) if *id == self.watched => {
                    offered.played.push((Face::Original, None));
                }
                Choice::CastAs(id, way) | Choice::PlayLandAs(id, way) if *id == self.watched => {
                    offered.played.push((way.face, way.alt));
                }
                Choice::Special(id, _) if *id == self.watched => {}
                Choice::Activate(id, n) if *id == self.watched => drop(offered.abilities.insert(*n)),
                Choice::MakeMana(id, _) if *id == self.watched => {}
                _ => others.push(i),
            }
        }
        // the hands stay full until sorceries can be cast, which need something to pay with or to aim at too
        if g.turn == 1 && matches!(g.phase, Phase::Upkeep | Phase::Draw) {
            return d.choices.iter().position(|c| *c == Choice::Pass).into_iter().collect();
        }
        let choices = others.iter().map(|i| d.choices[*i].clone()).collect();
        let rest = Decision { choices, max: d.max.min(others.len()), ..d.clone() };
        self.random.decide(g, &rest).into_iter().map(|i| others[i]).collect()
    }
}

/// The cards around the one that is looked at.
struct Around {
    field: Vec<Arc<CardRules>>,
    hand: Vec<Arc<CardRules>>,
    graveyard: Vec<Arc<CardRules>>,
    lands: Vec<Arc<CardRules>>,
    all: Library,
}

impl Around {
    fn new(library: &Library) -> io::Result<Self> {
        let find = |names: &[&str]| -> io::Result<Vec<_>> {
            names.iter().map(|n| library.find(n).map_err(|e| io::Error::other(format!("{n}: {e:?}")))).collect()
        };
        Ok(Self {
            all: library.clone(),
            field: find(FIELD)?,
            hand: find(HAND)?,
            graveyard: find(GRAVEYARD)?,
            lands: find(LANDS)?,
        })
    }

    /// Plays one game with the card in this zone and adds what was offered.
    fn look(&self, rules: &Arc<CardRules>, zone: Zone, seed: i64, offered: &Rc<RefCell<Offered>>) {
        let library = || self.lands.iter().chain(&self.hand).cloned().cycle().take(40).collect::<Vec<_>>();
        let mut game =
            Game::new(self.all.clone(), vec![("a".to_owned(), library()), ("b".to_owned(), library())], seed, false);
        game.guarded = true;
        for p in [PlayerId(0), PlayerId(1)] {
            for (cards, to) in
                [(&self.field, Zone::Battlefield), (&self.hand, Zone::Hand), (&self.graveyard, Zone::Graveyard)]
            {
                for c in cards {
                    game.place(Arc::clone(c), p, to);
                }
            }
            game.player_mut(p).counters.push((CounterKind::Named("ENERGY".into()), COUNTERS));
            for land in self.lands.iter().flat_map(|l| [l; EACH_LAND]) {
                game.place(Arc::clone(land), p, Zone::Battlefield);
            }
        }
        for id in game.battlefield.clone() {
            if game.card(id).rules.is(CoreType::Planeswalker) {
                game.card_mut(id).counters.push((CounterKind::Loyalty, COUNTERS));
            }
        }
        let watched = game.place(Arc::clone(rules), PlayerId(0), zone);
        if zone == Zone::Battlefield {
            let parts = rules.activated.iter().flat_map(|a| &a.cost.parts);
            let mut kinds: Vec<_> = parts
                .filter_map(|p| match &p.pay {
                    Pay::Counters(kind, _) | Pay::AnyCounters(kind, _) => Some(kind.clone()?),
                    _ => None,
                })
                .collect();
            kinds.extend(rules.is(CoreType::Planeswalker).then_some(CounterKind::Loyalty));
            for kind in kinds {
                let counters = &mut game.card_mut(watched).counters;
                if counters.iter().all(|(k, _)| *k != kind) {
                    counters.push((kind, COUNTERS));
                }
            }
            game.attach_somewhere(watched);
        }
        let agent = |seed| -> Box<dyn Agent> {
            Box::new(Watcher { watched, offered: Rc::clone(offered), random: Random::new(seed) })
        };
        // what breaks is for `stress` to find
        let _ = game.resume(&mut [agent(seed), agent(seed + 1)], TURNS);
    }
}

/// What nobody could do with this card, if anything.
fn never(around: &Around, rules: &Arc<CardRules>) -> Vec<String> {
    let mut out = Vec::new();
    // what an effect has to prepare first, and what can only be played from exile, is not looked at
    let faces: &[Face] = match rules.layout {
        Layout::Split => &[Face::LeftSplit, Face::RightSplit],
        Layout::Adventure | Layout::Omen | Layout::Vengeance => &[Face::Original, Face::Secondary],
        Layout::Modal => &[Face::Original, Face::Backside],
        _ => &[Face::Original],
    };
    let mut ways: Vec<(Zone, How)> = Vec::new();
    for face in faces.iter().filter_map(|f| rules.face(*f)) {
        if face.mana_cost.is_some() || face.is(CoreType::Land) {
            ways.push((if face.aftermath { Zone::Graveyard } else { Zone::Hand }, (face.face, None)));
        }
        let others = face.ways.iter().enumerate().filter(|(_, w)| matches!(w.from, Zone::Hand | Zone::Graveyard));
        ways.extend(others.map(|(i, w)| (w.from, (face.face, Some(i)))));
    }
    let offered: Rc<RefCell<Offered>> = Rc::default();
    let missing = |zone: Zone| {
        let here = ways.iter().filter(|(from, how)| *from == zone && !offered.borrow().played.contains(how));
        here.map(|(_, how)| *how).collect::<Vec<_>>()
    };
    for zone in [Zone::Hand, Zone::Graveyard] {
        for seed in (0..GAMES).take_while(|_| !missing(zone).is_empty()) {
            around.look(rules, zone, seed, &offered);
        }
        out.extend(missing(zone).into_iter().map(|(face, alt)| match (rules.face(face), alt) {
            (Some(rules), Some(i)) => format!("cannot be cast with {:?} from {zone:?}", rules.ways[i].alt),
            _ if face == Face::Original => "cannot be played".to_owned(),
            _ => format!("cannot be played as {face:?}"),
        }));
    }
    let spell = rules.is(CoreType::Instant) || rules.is(CoreType::Sorcery);
    let wanted: BTreeSet<_> = (0..rules.activated.len()).filter(|i| !rules.activated[*i].is_mana).collect();
    if !spell && !wanted.is_empty() {
        let offered: Rc<RefCell<Offered>> = Rc::default();
        for zone in [Zone::Battlefield, Zone::Hand, Zone::Graveyard, Zone::Exile] {
            let here: BTreeSet<_> = wanted.iter().copied().filter(|i| rules.activated[*i].zone == zone).collect();
            for seed in 0..GAMES {
                if offered.borrow().abilities.is_superset(&here) {
                    break;
                }
                around.look(rules, zone, seed, &offered);
            }
        }
        for i in wanted.difference(&offered.borrow().abilities) {
            out.push(format!("ability {i}: {}", rules.activated[*i].text));
        }
    }
    out
}

pub fn run(res: &Path, only: Option<&str>) -> io::Result<ExitCode> {
    let library = Library::load(res)?;
    let around = Around::new(&library)?;
    // the name of a card, or a file with one on each line
    let names = only.map(|o| std::fs::read_to_string(o).unwrap_or_else(|_| o.to_owned()));
    let names: Option<BTreeSet<_>> = names.as_ref().map(|n| n.lines().collect());
    let wanted = |name: &str| names.as_ref().is_none_or(|n| n.contains(name));
    let cards = library.cards.entries.iter().filter(|e| wanted(&e.card.name()));
    let pool: Vec<_> = cards.filter_map(|e| library.rules(e).ok()).map(Arc::new).collect();
    let next = AtomicUsize::new(0);
    let threads = thread::available_parallelism().map_or(1, Into::into);
    let found = AtomicUsize::new(0);
    // it takes a while, so each one is told as soon as it is known
    let work = || {
        while let Some(rules) = pool.get(next.fetch_add(1, Ordering::Relaxed)) {
            let never = never(&around, rules);
            found.fetch_add(usize::from(!never.is_empty()), Ordering::Relaxed);
            never.iter().for_each(|n| println!("{}: {n}", rules.name));
        }
    };
    thread::scope(|scope| (0..threads).for_each(|_| drop(scope.spawn(work))));
    println!("{} of {} cards have something that was never offered", found.into_inner(), pool.len());
    Ok(ExitCode::SUCCESS)
}
