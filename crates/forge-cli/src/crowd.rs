//! How long a turn takes on a crowded table.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use forge_engine::decide::{Choice, Decision, Question};
use forge_engine::rules::Zone;
use forge_engine::{Agent, Game, Library, PlayerId};

/// Tokens that ask for different things: nothing at all, a rule about blocking, an ability for mana, and one that
/// uses the stack. All but the third are from token scripts.
const KINDS: [&str; 4] = ["g_2_2_bear", "w_1_1_tribble_noblock", "Llanowar Elves", "c_a_food_sac"];
const SIZES: [usize; 4] = [50, 100, 200, 500];
/// Destroys all creatures.
const WIPE: &str = "Damnation";
/// There is no need to wait for a larger table after one that took longer than this.
const PATIENCE: Duration = Duration::from_secs(60);

/// Attacks with everything, blocks with everything, and otherwise passes. Adds up what it was asked, so that two
/// versions of the engine can be compared.
struct Fighter {
    asked: DefaultHasher,
    questions: usize,
    /// Destroys everything before anybody attacks.
    wipes: bool,
}

impl Agent for Fighter {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        self.questions += 1;
        (g.turn, d.player, d.choices.len(), d.min, d.max, d.source).hash(&mut self.asked);
        match d.question {
            Question::Priority if self.wipes => {
                let wipe = |c: &Choice| matches!(c, Choice::Cast(id) if g.name(*id) == WIPE);
                vec![d.choices.iter().position(wipe).unwrap_or(0)]
            }
            Question::Attack => (0..d.choices.len().min(d.max)).collect(),
            // the next attacker each time
            Question::Block(id) if !d.choices.is_empty() => vec![id.0 as usize % d.choices.len()],
            _ => (0..d.min).collect(),
        }
    }

    fn has_priority(&mut self, _: &Game, p: PlayerId, choices: &[Choice]) -> bool {
        (p, choices.len()).hash(&mut self.asked);
        false
    }
}

/// A table with `n` of these for each of two players, who also have lands and a few cards in hand.
pub fn table(library: &Library, kind: &str, n: usize, wipes: bool) -> Result<Game, String> {
    let card = |name: &str| library.find(name).map_err(|e| format!("{e:?}"));
    let crowd = library.token(kind).or_else(|_| card(kind))?;
    let forest = card("Forest")?;
    let decks = ["one", "two"].map(|name| (name.to_owned(), vec![forest.clone(); 40]));
    let mut game = Game::new(library.clone(), decks.into(), 1, true);
    for p in [PlayerId(0), PlayerId(1)] {
        for _ in 0..8 {
            game.place(forest.clone(), p, Zone::Battlefield);
        }
        for name in ["Giant Growth", "Grizzly Bears", "Naturalize"] {
            game.place(card(name)?, p, Zone::Hand);
        }
        if wipes {
            game.place(card(WIPE)?, p, Zone::Hand);
            for _ in 0..4 {
                game.place(card("Swamp")?, p, Zone::Battlefield);
            }
        }
        for _ in 0..n {
            game.place(crowd.clone(), p, Zone::Battlefield);
        }
    }
    Ok(game)
}

/// One full turn on such a table. They fight, or everything is destroyed.
fn turn(library: &Library, kind: &str, n: usize, wipes: bool) -> Result<(Duration, usize, u64), String> {
    let mut game = table(library, kind, n, wipes)?;
    let fighter = || Box::new(Fighter { asked: DefaultHasher::new(), questions: 0, wipes });
    let (mut one, mut two) = (fighter(), fighter());
    let start = Instant::now();
    {
        let mut agents: [Box<dyn Agent + '_>; 2] = [Box::new(Borrowed(&mut one)), Box::new(Borrowed(&mut two))];
        game.resume(&mut agents, 1).map_err(|e| format!("{e:?}"))?;
    }
    let took = start.elapsed();
    let mut all = DefaultHasher::new();
    (one.asked.finish(), two.asked.finish(), &game.log).hash(&mut all);
    Ok((took, one.questions + two.questions, all.finish()))
}

/// Lets go of the player once the turn is over.
struct Borrowed<'a>(&'a mut Fighter);

impl Agent for Borrowed<'_> {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        self.0.decide(g, d)
    }

    fn concedes(&mut self, g: &Game, p: PlayerId) -> bool {
        self.0.concedes(g, p)
    }

    fn has_priority(&mut self, g: &Game, p: PlayerId, choices: &[Choice]) -> bool {
        self.0.has_priority(g, p, choices)
    }
}

pub fn run(res: &Path, kinds: &[&str]) -> io::Result<ExitCode> {
    let library = Library::load(res)?;
    println!(
        "{:<24} {:>6} {:>6} {:>10} {:>9}  what happened",
        "each player has", "of it", "and", "one turn", "questions"
    );
    let kinds = if kinds.is_empty() { &KINDS[..] } else { kinds };
    for (kind, wipes) in kinds.iter().flat_map(|kind| [(kind, false), (kind, true)]) {
        let how = if wipes { "dies" } else { "fights" };
        for n in SIZES {
            match turn(&library, kind, n, wipes) {
                Ok((took, questions, what)) => {
                    println!("{kind:<24} {n:>6} {how:>6} {:>8.2} s {questions:>9}  {what:016x}", took.as_secs_f64());
                    if took > PATIENCE {
                        break;
                    }
                }
                Err(problem) => {
                    println!("{kind:<24} {n:>6} {problem}");
                    return Ok(ExitCode::FAILURE);
                }
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
