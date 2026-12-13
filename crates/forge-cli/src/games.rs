//! Commands that play games.

use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use forge_cards::CoreType;
use forge_cards::mana::Colors;
use forge_engine::agents::{Random, Simple};
use forge_engine::rng::JavaRandom;
use forge_engine::rules::{CardRules, Zone};
use forge_engine::{Agent, Game, Library, Outcome, PlayerId, Stop};

use crate::terminal::Human;

type Deck = Vec<Arc<CardRules>>;

fn read_decks(library: &Library, files: [&str; 2]) -> io::Result<Option<Vec<(String, Deck)>>> {
    let mut decks = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(file).map_err(|e| io::Error::new(e.kind(), format!("{file}: {e}")))?;
        match library.deck(&text) {
            Ok(deck) => {
                let name = Path::new(file).file_stem().map_or_else(|| file.into(), |s| s.to_string_lossy());
                decks.push((name.into_owned(), deck));
            }
            Err(errors) => {
                eprintln!("{file}:");
                errors.iter().for_each(|e| eprintln!("  {e}"));
                return Ok(None);
            }
        }
    }
    if decks[0].0 == decks[1].0 {
        decks[1].0 += " (2)";
    }
    Ok(Some(decks))
}

pub fn play(res: &Path, a: &str, b: &str, seed: i64) -> io::Result<ExitCode> {
    let library = Library::load(res)?;
    let Some(mut decks) = read_decks(&library, [a, b])? else { return Ok(ExitCode::FAILURE) };
    decks[0].0 += " (you)";
    println!("Seed {seed}. Type ? for help.\n");
    let mut game = Game::new(decks, seed, true);
    let mut agents: [Box<dyn Agent>; 2] = [Box::new(Human::default()), Box::new(Simple::default())];
    let result = game.play(&mut agents, 1000);
    Human::show_log(&game, &mut 0);
    match result {
        Ok(Outcome::Finished(Some(p))) => println!("\n{} won on turn {}.", game.player(p).name, game.turn),
        Ok(_) => println!("\nThe game is a draw."),
        Err(stop) => {
            eprintln!("\nThe game cannot go on: {stop:?}");
            return Ok(ExitCode::FAILURE);
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub fn simulate(res: &Path, a: &str, b: &str, n: i64, seed: i64) -> io::Result<ExitCode> {
    let library = Library::load(res)?;
    let Some(decks) = read_decks(&library, [a, b])? else { return Ok(ExitCode::FAILURE) };
    let start = Instant::now();
    let (mut wins, mut draws, mut turns) = ([0u32; 2], 0, 0);
    for i in 0..n {
        let mut game = Game::new(decks.clone(), seed + i, false);
        let mut agents: [Box<dyn Agent>; 2] = [Box::new(Simple::default()), Box::new(Simple::default())];
        match game.play(&mut agents, 200) {
            Ok(Outcome::Finished(Some(p))) => wins[usize::from(p.0)] += 1,
            Ok(_) => draws += 1,
            Err(stop) => {
                eprintln!("seed {}: {stop:?}", seed + i);
                return Ok(ExitCode::FAILURE);
            }
        }
        turns += game.turn;
    }
    let seconds = start.elapsed().as_secs_f64();
    println!("{}: {} wins\n{}: {} wins\ndraws or unfinished: {draws}", decks[0].0, wins[0], decks[1].0, wins[1]);
    println!(
        "{n} games in {seconds:.2} s ({:.0} per second), {:.1} turns on average",
        n as f64 / seconds,
        f64::from(turns) / n as f64
    );
    Ok(ExitCode::SUCCESS)
}

/// Every card the engine can play, and the basic lands.
fn playable(library: &Library) -> (Deck, Deck) {
    let pool = library.cards.entries.iter().filter_map(|e| library.rules(e).ok()).map(Arc::new).collect();
    let basics = ["Plains", "Island", "Swamp", "Mountain", "Forest"];
    (pool, basics.iter().filter_map(|b| library.find(b).ok()).collect())
}

/// Writes the decks `tools/lockstep.sh` gives to Java, as `GAME-PLAYER.dck`.
/// `known` is a file made by `playable --names` before some change. With it, half of each deck is cards
/// that have become playable since.
pub fn write_decks(res: &Path, dir: &str, games: i64, seed: i64, known: Option<&str>) -> io::Result<ExitCode> {
    let (pool, basics) = playable(&Library::load(res)?);
    let focus: Deck = match known {
        None => Vec::new(),
        Some(file) => {
            let names = std::fs::read_to_string(file)?;
            let names: HashSet<&str> = names.lines().collect();
            pool.iter().filter(|c| !names.contains(c.name.as_str())).cloned().collect()
        }
    };
    if known.is_some() {
        println!("{} cards are new", focus.len());
    }
    std::fs::create_dir_all(dir)?;
    for game in 0..games {
        let mut rng = JavaRandom::new(seed + game);
        for player in 0..2 {
            let deck = random_deck(&pool, &focus, &basics, &mut rng);
            let sections = [
                ("Main", None),
                ("Attractions", Some(Zone::AttractionDeck)),
                ("Contraptions", Some(Zone::ContraptionDeck)),
                ("Stickers", Some(Zone::StickerSheets)),
            ];
            let mut text = String::new();
            for (name, own) in sections {
                let cards: Vec<_> = deck.iter().filter(|c| c.own_deck() == own).collect();
                if own.is_none() || !cards.is_empty() {
                    text += &format!("[{name}]\n");
                }
                cards.iter().for_each(|c| text += &format!("1 {}\n", c.name));
            }
            std::fs::write(Path::new(dir).join(format!("{game}-{player}.dck")), text)?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Plays random decks against each other, checking the state all the time.
pub fn stress(res: &Path, n: i64, seed: i64, verbose: bool) -> io::Result<ExitCode> {
    let library = Library::load(res)?;
    let pool: Vec<_> = library.cards.entries.iter().filter_map(|e| library.rules(e).ok()).map(Arc::new).collect();
    println!("{} playable cards", pool.len());
    let start = Instant::now();
    let threads = std::thread::available_parallelism().map_or(1, Into::into) as i64;
    let basics: Vec<_> =
        ["Plains", "Island", "Swamp", "Mountain", "Forest"].iter().filter_map(|b| library.find(b).ok()).collect();
    // Library caches with a RefCell, so threads only share the translated cards
    let (pool, basics) = (&pool, &basics);
    if verbose && n == 1 {
        println!("{:?}", one_stress_game(pool, basics, seed, true).1);
        return Ok(ExitCode::SUCCESS);
    }
    let results: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..threads)
            .map(|t| {
                scope.spawn(move || {
                    (t..n)
                        .step_by(threads as usize)
                        .map(|i| one_stress_game(pool, basics, seed + i, false))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().expect("games report their own panics")).collect()
    });
    let (mut finished, mut unfinished, mut bad) = (0, 0, 0);
    for (game_seed, result) in results {
        match result {
            Ok(Outcome::Finished(_)) => finished += 1,
            Ok(outcome) => {
                unfinished += 1;
                if verbose {
                    println!("seed {game_seed}: {outcome:?}");
                }
            }
            Err(problem) => {
                bad += 1;
                if bad <= 20 {
                    println!("seed {game_seed}: {problem}");
                }
            }
        }
    }
    println!(
        "{finished} finished, {unfinished} went on too long, {bad} broke, in {:.1} s",
        start.elapsed().as_secs_f64()
    );
    Ok(if bad == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn one_stress_game(
    pool: &[Arc<CardRules>],
    basics: &[Arc<CardRules>],
    seed: i64,
    show: bool,
) -> (i64, Result<Outcome, String>) {
    let run = || {
        let mut rng = JavaRandom::new(seed);
        let decks = (0..2).map(|i| (format!("Player {}", i + 1), random_deck(pool, &[], basics, &mut rng))).collect();
        let mut game = Game::new(decks, seed, show);
        // decks run out long before 600 turns, so a game that gets there has found some loop
        // random play reaches odd states, simple play reaches long games
        let mut agents: [Box<dyn Agent>; 2] = match seed.rem_euclid(3) {
            0 => [Box::new(Random::new(seed)), Box::new(Random::new(seed + 1))],
            1 => [Box::new(Simple::default()), Box::new(Random::new(seed))],
            _ => [Box::new(Simple::default()), Box::new(Simple::default())],
        };
        let result = game.play(&mut agents, 600);
        game.log.iter().flatten().for_each(|l| println!("{l}"));
        result
    };
    let result = std::panic::catch_unwind(run);
    let result = match result {
        Ok(Ok(outcome)) => Ok(outcome),
        Ok(Err(Stop::IllegalAnswer(m))) => Err(format!("illegal answer to {m}")),
        Ok(Err(stop)) => Err(format!("{stop:?}")),
        Err(_) => Err("panicked".to_owned()),
    };
    (seed, result)
}

/// Lands that can make mana of any color.
const ANY_COLOR: [&str; 7] = [
    "City of Brass",
    "Forbidden Orchard",
    "Gateway Plaza",
    "Mana Confluence",
    "Rupture Spire",
    "Transguild Promenade",
    "Vivid Meadow",
];

/// Two colours, 24 lands of which up to 4 are not basic, and 36 spells that they can pay for.
/// What opens Attractions or assembles Contraptions comes with a deck of twelve of them.
/// With a `focus`, its cards decide the colours and half of the deck comes from them.
fn random_deck(
    pool: &[Arc<CardRules>],
    focus: &[Arc<CardRules>],
    basics: &[Arc<CardRules>],
    rng: &mut JavaRandom,
) -> Deck {
    let wanted = if focus.is_empty() { Colors::NONE } else { identity(&focus[rng.below(focus.len())]) };
    let mut colors: Vec<usize> = (0..5).filter(|c| wanted.0 & (1 << c) != 0).collect();
    while colors.len() < 2 {
        let c = rng.below(5);
        if !colors.contains(&c) {
            colors.push(c);
        }
    }
    let allowed = Colors(colors.iter().fold(0, |all, c| all | 1 << c));
    let fits = |c: &Arc<CardRules>| c.is(CoreType::Land) || c.mana_cost.is_some() && identity(c).0 & !allowed.0 == 0;
    let focus: Deck = focus.iter().filter(|c| fits(c)).cloned().collect();
    let (mut lands, mut spells) = (Deck::new(), Deck::new());
    // few cards fit some colours, so stop looking at some point
    for tries in 0..100_000 {
        let from = if !focus.is_empty() && tries % 2 == 0 { &focus } else { pool };
        let card = &from[rng.below(from.len())];
        let (list, most) = if card.is(CoreType::Land) { (&mut lands, 4) } else { (&mut spells, 36) };
        if list.len() < most && fits(card) && !basics.iter().any(|b| b.name == card.name) {
            list.push(Arc::clone(card));
        }
        if spells.len() == 36 {
            break;
        }
    }
    let mut deck = spells;
    let basic = 60 - deck.len() - lands.len();
    deck.extend(lands);
    // more than two colours are hard to get from basic lands alone
    let any: Vec<_> = pool.iter().filter(|c| colors.len() > 2 && ANY_COLOR.contains(&c.name.as_str())).collect();
    deck.extend((0..basic).map(|i| match any.len() {
        n if n > 0 && i % 2 == 0 => Arc::clone(any[rng.below(n)]),
        _ => Arc::clone(&basics[colors[i / 2 % colors.len()]]),
    }));
    for own in [Zone::AttractionDeck, Zone::ContraptionDeck, Zone::StickerSheets] {
        if deck.iter().any(|c| c.needs_decks.contains(&own)) {
            let from: Vec<_> = pool.iter().filter(|c| c.own_deck() == Some(own)).collect();
            // three different sheets
            if own == Zone::StickerSheets && !from.is_empty() {
                let first = rng.below(from.len());
                deck.extend((0..from.len().min(3)).map(|i| Arc::clone(from[(first + i) % from.len()])));
                continue;
            }
            let wanted = if from.is_empty() { 0 } else { 12 };
            deck.extend((0..wanted).map(|_| Arc::clone(from[rng.below(from.len())])));
        }
    }
    deck
}

fn identity(card: &CardRules) -> Colors {
    card.mana_cost.as_ref().map_or(Colors::NONE, |m| m.colors())
}

/// The other player, in a two-player game.
pub fn opponent(p: PlayerId) -> PlayerId {
    PlayerId(1 - p.0)
}
