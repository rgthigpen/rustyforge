//! Commands that play games.

use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_cards::CoreType;
use forge_cards::mana::Colors;
use forge_engine::agents::{Random, Simple};
use forge_engine::commander;
use forge_engine::decide::{Choice, Decision};
use forge_engine::rng::JavaRandom;
use forge_engine::rules::{COLORLESS_MANA, CardRules, Zone};
use forge_engine::{Agent, Game, Library, Outcome, PlayerId, Stop};

use crate::format::{Cards, Format};
use crate::terminal::Human;

pub type Deck = Vec<Arc<CardRules>>;

/// A deck to play with: its name, its cards, and those outside the game.
type Named = (String, Deck, Deck);

/// A game with these decks.
pub fn new_game(library: &Library, decks: Vec<Named>, seed: i64, keep_log: bool) -> Game {
    let outside: Vec<_> = decks.iter().map(|(_, _, outside)| outside.clone()).collect();
    let decks = decks.into_iter().map(|(name, deck, _)| (name, deck)).collect();
    let mut game = Game::new(library.clone(), decks, seed, keep_log);
    game.mulligan = MULLIGAN.get().copied().unwrap_or_default();
    for (p, cards) in game.player_ids().zip(outside) {
        game.add_sideboard(p, cards);
    }
    game
}

/// The mulligan rule of the games that are played here, from `--mulligan RULE`.
static MULLIGAN: std::sync::OnceLock<forge_engine::Mulligan> = std::sync::OnceLock::new();

/// Takes `--mulligan london|vancouver|paris|original|houston` out of `args`. `Err` if it is wrong.
pub fn take_mulligan(args: &mut Vec<String>) -> Result<(), String> {
    if let Some(i) = args.iter().position(|a| a == "--mulligan") {
        let rule = args.get(i + 1).and_then(|v| forge_engine::Mulligan::named(v));
        let rule = rule.ok_or("--mulligan needs london, vancouver, paris, original or houston")?;
        let _ = MULLIGAN.set(rule);
        args.drain(i..=i + 1);
    }
    Ok(())
}

/// Cards to put decks together from.
pub struct Pool {
    pub all: Deck,
    /// Half of each deck comes from these, if there are any.
    pub focus: Deck,
    pub basics: Deck,
    /// Cards that can be a companion in Commander, each with the names of what a deck with it can have.
    pub companions: Vec<(Arc<CardRules>, HashSet<String>)>,
    /// For effects that make any card that there is.
    pub library: Library,
}

fn read_decks(library: &Library, files: [&str; 2]) -> io::Result<Option<Vec<Named>>> {
    let mut decks = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(file).map_err(|e| io::Error::new(e.kind(), format!("{file}: {e}")))?;
        match library.deck(&text) {
            Ok(deck) => {
                let name = Path::new(file).file_stem().map_or_else(|| file.into(), |s| s.to_string_lossy());
                let (outside, left_out) = library.sideboard(&text);
                left_out.iter().for_each(|e| eprintln!("{file}: not in the sideboard: {e}"));
                decks.push((name.into_owned(), deck, outside));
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
    let mut game = new_game(&library, decks, seed, true);
    let mut agents: [Box<dyn Agent>; 2] = [Box::new(Human::default()), Box::new(Simple::default())];
    // a person decides when it is enough
    let result = game.play(&mut agents, u32::MAX);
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
        let mut game = new_game(&library, decks.clone(), seed + i, false);
        let mut agents: [Box<dyn Agent>; 2] = [Box::new(Simple::default()), Box::new(Simple::default())];
        game.guarded = true;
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
pub fn playable(library: &Library) -> (Deck, Deck) {
    let pool = library.cards.entries.iter().filter_map(|e| library.rules(e).ok()).map(Arc::new).collect();
    let basics = ["Plains", "Island", "Swamp", "Mountain", "Forest"];
    (pool, basics.iter().filter_map(|b| library.find(b).ok()).collect())
}

/// What each companion lets a deck have.
pub fn companions(library: &Library, all: &Deck) -> Vec<(Arc<CardRules>, HashSet<String>)> {
    let nobody = (0..2).map(|i| (format!("p{i}"), Vec::new())).collect();
    let mut game = Game::new(library.clone(), nobody, 0, false);
    let new = |game: &mut Game, c: &Arc<CardRules>| game.create(Arc::clone(c), PlayerId(0), Zone::Library, false);
    let cards: Vec<_> = all.iter().map(|c| new(&mut game, c)).collect();
    let able = |c: &&Arc<CardRules>| c.companion.is_some();
    let able = all.iter().zip(&cards).filter(|(c, _)| able(c));
    let allowed = able.filter_map(|(c, id)| {
        let rule = c.companion.as_ref()?;
        let fits = all.iter().zip(&cards).filter(|(_, card)| rule.allows(&game, *id, **card));
        Some((Arc::clone(c), fits.map(|(c, _)| c.name.clone()).collect::<HashSet<_>>()))
    });
    allowed.filter(|(_, names)| !names.is_empty()).collect()
}

/// Writes the decks `tools/lockstep.sh` gives to Java, as `GAME-PLAYER.dck`.
/// `known` is a file made by `playable --names` before some change. With it, half of each deck is cards
/// that have become playable since.
pub fn write_decks(
    res: &Path,
    dir: &str,
    (games, seed): (i64, i64),
    known: Option<&str>,
    mut format: Format,
) -> io::Result<ExitCode> {
    let library = Library::load(res)?;
    let (all, basics) = playable(&library);
    let mut focus: Deck = match known {
        None => Vec::new(),
        Some(file) => {
            let names = std::fs::read_to_string(file)?;
            let names: HashSet<&str> = names.lines().collect();
            // a line of its own makes these games ones of Planechase, which a list of names cannot say otherwise
            format.planechase |= names.contains("# planechase");
            all.iter().filter(|c| !names.contains(c.name.as_str())).cloned().collect()
        }
    };
    if known.is_some() {
        println!("{} cards are new", focus.len());
    }
    // with fewer decks than cards it is not always the same ones that get a deck about them
    JavaRandom::new(seed).shuffle(&mut focus);
    std::fs::create_dir_all(dir)?;
    let companions = if format.commander { companions(&library, &all) } else { Vec::new() };
    let pool = Pool { all, focus, basics, companions, library };
    for game in 0..games {
        let mut rng = JavaRandom::new(seed + game);
        for player in 0..format.players {
            let aim = usize::try_from(game).map_or(0, |g| g * format.players + player);
            let cards = format.random_cards(&pool, Some(aim), &mut rng);
            let lines = |cards: &Deck, own: Option<Zone>| {
                let cards = cards.iter().filter(|c| c.own_deck() == own);
                cards.map(|c| format!("1 {}\n", c.name)).collect::<String>()
            };
            let mut text = format!("[Main]\n{}", lines(&cards.main, None));
            let own = [
                ("Attractions", Zone::AttractionDeck),
                ("Contraptions", Zone::ContraptionDeck),
                ("Stickers", Zone::StickerSheets),
                ("Planes", Zone::PlanarDeck),
            ];
            for (name, own) in own.map(|(name, own)| (name, lines(&cards.main, Some(own)))) {
                if !own.is_empty() {
                    text += &format!("[{name}]\n{own}");
                }
            }
            if !cards.sideboard.is_empty() {
                text += &format!("[Sideboard]\n{}", lines(&cards.sideboard, None));
            }
            if format.commander {
                text += &format!("[Commander]\n{}", lines(&cards.commanders, None));
            }
            std::fs::write(Path::new(dir).join(format!("{game}-{player}.dck")), text)?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Plays random decks against each other, checking the state all the time.
pub fn stress(res: &Path, n: i64, seed: i64, format: Format, verbose: bool) -> io::Result<ExitCode> {
    let library = Library::load(res)?;
    let (all, basics) = playable(&library);
    println!("{} playable cards", all.len());
    let start = Instant::now();
    let threads = std::thread::available_parallelism().map_or(1, Into::into) as i64;
    // every game shares the translated cards
    let companions = if format.commander { companions(&library, &all) } else { Vec::new() };
    let pool = &Pool { all, focus: Deck::new(), basics, companions, library: library.clone() };
    if verbose && n == 1 {
        match one_stress_game(pool, seed, format, true).1 {
            None => println!("too slow, not over after {} s", too_long().as_secs()),
            Some(result) => println!("{result:?}"),
        }
        return Ok(ExitCode::SUCCESS);
    }
    let results: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..threads)
            .map(|t| {
                scope.spawn(move || {
                    (t..n)
                        .step_by(threads as usize)
                        .map(|i| {
                            // a game that ends the whole program can be read there
                            let _ = std::fs::write(
                                std::env::temp_dir().join(format!("forge-stress-{t}.txt")),
                                (seed + i).to_string(),
                            );
                            one_stress_game(pool, seed + i, format, false)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().expect("games report their own panics")).collect()
    });
    let (mut finished, mut unfinished, mut slow, mut bad) = (0, 0, 0, 0);
    for (game_seed, result) in results {
        match result {
            None => {
                slow += 1;
                println!("seed {game_seed}: too slow, not over after {} s", too_long().as_secs());
            }
            Some(Ok(Outcome::Finished(_))) => finished += 1,
            Some(Ok(outcome)) => {
                unfinished += 1;
                if verbose {
                    println!("seed {game_seed}: {outcome:?}");
                }
            }
            Some(Err(problem)) => {
                bad += 1;
                if bad <= 20 {
                    println!("seed {game_seed}: {problem}");
                }
            }
        }
    }
    println!(
        "{finished} finished, {unfinished} went on too long, {slow} were too slow, {bad} broke, in {:.1} s",
        start.elapsed().as_secs_f64()
    );
    Ok(if bad == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// A game that takes longer than this is ended: it is meant to catch games that never end, not an AI that is slow.
pub const TOO_LONG: Duration = Duration::from_secs(60);

/// [`TOO_LONG`] for a game in which the AI plays options out: the limit grows with the time one decision may take,
/// `TOO_LONG` times the budget in milliseconds over 50 (at least once), so 6 times as long, 6 minutes, at 300 ms.
/// Without play-outs it is `TOO_LONG`.
pub fn too_long() -> Duration {
    let c = crate::aivs::PLAYOUTS.get().copied().unwrap_or_default();
    if !c.on {
        return TOO_LONG;
    }
    TOO_LONG.mul_f64((c.budget.as_secs_f64() * 1000.0 / 50.0).max(1.0))
}

/// What ends a game that takes too long.
pub struct TooSlow;

/// A player of a game that has to be over by some time.
///
/// Whoever has priority is told so even if passing is all they can do, so a game does not get past this.
pub struct Timed(pub Box<dyn Agent>, pub Instant);

impl Timed {
    fn look_at_the_clock(&self) {
        if self.1.elapsed() > too_long() {
            // a panic without the message of one
            std::panic::resume_unwind(Box::new(TooSlow));
        }
    }
}

impl Agent for Timed {
    fn decide(&mut self, game: &Game, decision: &Decision) -> Vec<usize> {
        self.look_at_the_clock();
        self.0.decide(game, decision)
    }

    fn concedes(&mut self, game: &Game, player: PlayerId) -> bool {
        self.0.concedes(game, player)
    }

    fn has_priority(&mut self, game: &Game, player: PlayerId, choices: &[Choice]) -> bool {
        self.look_at_the_clock();
        self.0.has_priority(game, player, choices)
    }
}

/// How a game ended, or `None` if it took too long.
type Played = Option<Result<Outcome, String>>;

fn one_stress_game(pool: &Pool, seed: i64, format: Format, show: bool) -> (i64, Played) {
    let run = || {
        let mut rng = JavaRandom::new(seed);
        let cards: Vec<_> = (0..format.players).map(|_| format.random_cards(pool, None, &mut rng)).collect();
        let named = |(i, c): (usize, &Cards)| (format!("Player {}", i + 1), c.main.clone(), c.sideboard.clone());
        let mut game = new_game(&pool.library, cards.iter().enumerate().map(named).collect(), seed, show);
        for (p, c) in game.player_ids().zip(cards) {
            game.add_commanders(p, c.commanders);
        }
        // decks run out long before 600 turns, so a game that gets there has found some loop
        // random play reaches odd states, simple play reaches long games
        let agent = |i: i64| -> Box<dyn Agent> {
            match (seed.rem_euclid(3), i % 2) {
                (0, _) => Box::new(Random::new(seed + i)),
                (1, 1) => Box::new(Random::new(seed)),
                _ => Box::new(Simple::default()),
            }
        };
        game.guarded = true;
        let start = Instant::now();
        let timed = |i| Box::new(Timed(agent(i), start)) as Box<dyn Agent>;
        let mut agents: Vec<_> = (0..format.players as i64).map(timed).collect();
        let play = std::panic::AssertUnwindSafe(|| game.play(&mut agents, 600));
        let result = std::panic::catch_unwind(play);
        game.log.iter().flatten().for_each(|l| println!("{}", l.line()));
        result.unwrap_or_else(|why| std::panic::resume_unwind(why))
    };
    let result = match std::panic::catch_unwind(run) {
        Err(why) if why.is::<TooSlow>() => return (seed, None),
        Ok(Ok(outcome)) => Ok(outcome),
        Ok(Err(Stop::IllegalAnswer(m))) => Err(format!("illegal answer to {m}")),
        Ok(Err(stop)) => Err(format!("{stop:?}")),
        Err(_) => Err("panicked".to_owned()),
    };
    (seed, Some(result))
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

/// For decks that are about something expensive.
const MANA_ARTIFACTS: [&str; 6] =
    ["Sol Ring", "Mind Stone", "Worn Powerstone", "Thran Dynamo", "Hedron Archive", "Gilded Lotus"];

/// How many copies of the card that a deck is about it has.
const COPIES: usize = 4;

/// Cards other than lands that have a subtype which this one mentions.
fn kin(card: &CardRules, pool: &[Arc<CardRules>]) -> Deck {
    let words: HashSet<&str> = card.oracle.split(|c: char| !c.is_alphabetic()).collect();
    let mentioned = |t: &String| words.contains(t.as_str()) || words.contains(format!("{t}s").as_str());
    let fits =
        |c: &&Arc<CardRules>| c.name != card.name && !c.is(CoreType::Land) && c.types.subtypes.iter().any(mentioned);
    pool.iter().filter(fits).cloned().collect()
}

/// Two colours, 24 lands of which up to 4 are not basic, and 36 spells that they can pay for.
/// With a `focus`, half of the deck comes from its cards. `aim` counts through them, and the deck is about the one
/// that it comes to: it has several copies of it, its colours, and cards of the kinds that it mentions.
pub fn random_deck(Pool { all: pool, focus, basics, .. }: &Pool, aim: Option<usize>, rng: &mut JavaRandom) -> Deck {
    let aimed = aim.and_then(|i| focus.get(i % focus.len().max(1)));
    let wanted = match aimed {
        Some(card) => identity(card),
        None if focus.is_empty() => Colors::NONE,
        None => identity(&focus[rng.below(focus.len())]),
    };
    let mut colors: Vec<usize> = (0..5).filter(|c| wanted.0 & (1 << c) != 0).collect();
    while colors.len() < 2 {
        let c = rng.below(5);
        if !colors.contains(&c) {
            colors.push(c);
        }
    }
    let allowed = Colors(colors.iter().fold(0, |all, c| all | 1 << c));
    let fits = |c: &Arc<CardRules>| c.is(CoreType::Land) || c.own_deck().is_none() && identity(c).0 & !allowed.0 == 0;
    let all_focus = focus;
    let focus: Deck = focus.iter().filter(|c| fits(c)).cloned().collect();
    let (mut lands, mut spells) = (Deck::new(), Deck::new());
    // what opens Attractions and the like has to be there for one of them to be used
    let kin: Deck = match aimed.map(|c| (c, c.own_deck())) {
        Some((_, Some(own))) => pool.iter().filter(|c| c.needs_decks.contains(&own) && fits(c)).cloned().collect(),
        Some((card, None)) => kin(card, pool).into_iter().filter(|c| fits(c)).collect(),
        None => Deck::new(),
    };
    if let Some(card) = aimed.filter(|c| c.own_deck().is_none()) {
        let list = if card.is(CoreType::Land) { &mut lands } else { &mut spells };
        list.extend((0..COPIES).map(|_| Arc::clone(card)));
        if card.mana_cost.as_ref().is_some_and(|m| m.mana_value() >= 6) {
            spells.extend(pool.iter().filter(|c| MANA_ARTIFACTS.contains(&c.name.as_str())).cloned());
        }
    }
    // few cards fit some colours, so stop looking at some point
    for tries in 0..100_000 {
        let from = match tries % 4 {
            0 | 2 if !focus.is_empty() => &focus,
            1 if !kin.is_empty() => &kin,
            _ => pool,
        };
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
    let symbols = || deck.iter().filter_map(|c| c.mana_cost.as_ref()).flat_map(|m| &m.symbols);
    // some spells can only be paid for with mana that the usual basic lands do not make
    let colorless = symbols().any(|s| s.kinds() == COLORLESS_MANA);
    let snow = symbols().any(|s| s.is_snow()) || deck.iter().any(|c| c.oracle.to_lowercase().contains("snow land"));
    let named = |name: &str| pool.iter().find(|c| c.name == name);
    let wastes = named("Wastes").filter(|_| colorless);
    let land = |color: usize| {
        let basic = &basics[color];
        let covered = named(&format!("Snow-Covered {}", basic.name)).filter(|_| snow);
        Arc::clone(covered.unwrap_or(basic))
    };
    let basic = 60 - deck.len() - lands.len();
    deck.extend(lands);
    // more than two colours are hard to get from basic lands alone
    let any: Vec<_> = pool.iter().filter(|c| colors.len() > 2 && ANY_COLOR.contains(&c.name.as_str())).collect();
    let basic: Deck = (0..basic)
        .map(|i| match (any.len(), wastes) {
            // all of them if the deck is about a card with that many colours, so that it can be cast in time
            (n, _) if n > 0 && (i % 2 == 0 || aimed.is_some()) => Arc::clone(any[rng.below(n)]),
            (_, Some(wastes)) if i % 4 == 1 => Arc::clone(wastes),
            _ => land(colors[i / 2 % colors.len()]),
        })
        .collect();
    deck.extend(basic);
    add_own_decks(&mut deck, pool, all_focus, rng);
    // a deck that is about a sticker sheet has that one among its three, which are otherwise picked at random
    if let Some(card) = aimed.filter(|c| c.own_deck() == Some(Zone::StickerSheets))
        && !deck.iter().any(|c| c.name == card.name)
        && let Some(first) = deck.iter().position(|c| c.own_deck() == Some(Zone::StickerSheets))
    {
        deck[first] = Arc::clone(card);
    }
    if let Some(card) = aimed.filter(|c| c.own_deck().is_some() && c.own_deck() != Some(Zone::StickerSheets)) {
        deck.extend((0..COPIES).map(|_| Arc::clone(card)));
    }
    deck
}

/// What opens Attractions, assembles Contraptions or puts stickers on cards needs some.
pub fn add_own_decks<'a>(
    deck: &mut Deck,
    pool: &'a [Arc<CardRules>],
    focus: &'a [Arc<CardRules>],
    rng: &mut JavaRandom,
) {
    for own in [Zone::AttractionDeck, Zone::ContraptionDeck, Zone::StickerSheets] {
        if deck.iter().any(|c| c.needs_decks.contains(&own)) {
            let of =
                |cards: &'a [Arc<CardRules>]| cards.iter().filter(|c| c.own_deck() == Some(own)).collect::<Vec<_>>();
            let (from, wanted) = (of(pool), of(focus));
            // three different sheets
            if own == Zone::StickerSheets && !from.is_empty() {
                let first = rng.below(from.len());
                deck.extend((0..from.len().min(3)).map(|i| Arc::clone(from[(first + i) % from.len()])));
                continue;
            }
            let many = if from.is_empty() { 0 } else { 12 };
            deck.extend((0..many).map(|i| {
                let from = if i % 2 == 0 && !wanted.is_empty() { &wanted } else { &from };
                Arc::clone(from[rng.below(from.len())])
            }));
        }
    }
}

/// Cards outside the game for a deck that can get some from there: what is looked for by its name, and others.
pub fn sideboard(deck: &Deck, pool: &[Arc<CardRules>], rng: &mut JavaRandom) -> Deck {
    let wishes = |c: &&Arc<CardRules>| c.needs_decks.contains(&Zone::Sideboard);
    let own: Vec<_> = deck.iter().filter(wishes).cloned().collect();
    if own.is_empty() {
        return Deck::new();
    }
    // the deck would hardly ever allow a companion that comes from here
    let fits = |c: &&Arc<CardRules>| c.own_deck().is_none() && !c.oracle.contains("Companion \u{2014}");
    let from: Vec<_> = pool.iter().filter(fits).collect();
    let named = own.into_iter().filter(|c| c.oracle.contains(&format!("named {}", c.name)));
    let mut cards: Deck = named.take(5).collect();
    while cards.len() < 15 && !from.is_empty() {
        cards.push(Arc::clone(from[rng.below(from.len())]));
    }
    cards
}

fn identity(card: &CardRules) -> Colors {
    // without a mana cost there has to be another way to cast it, such as suspend
    card.mana_cost.as_ref().map_or_else(|| commander::identity(card), |m| m.colors())
}

/// The other player, in a two-player game.
pub fn opponent(p: PlayerId) -> PlayerId {
    PlayerId(1 - p.0)
}
