//! Puzzles, made up for these tests: how a position is set up from a file, and when the goal wins or loses.

#[allow(dead_code, reason = "shared with the other tests")]
mod common;

use common::{ME, YOU, library};
use rf_engine::position::{GOAL, Puzzle, Quiet};
use rf_engine::rules::{Phase, Zone};
use rf_engine::{Agent, Choice, Decision, Game, Outcome, PlayerId, Question};

/// Casts these cards, or plays them, in this order as soon as it can, aiming at the given target.
struct Solver {
    casts: Vec<&'static str>,
    aim: Option<&'static str>,
}

impl Agent for Solver {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        let named = |id| game.card(id).rules.name.as_str();
        if d.question == Question::Priority {
            let wanted = self.casts.first().copied();
            let is = |c: &Choice| matches!(c, Choice::Cast(id) | Choice::PlayLand(id) if Some(named(*id)) == wanted);
            let found = d.choices.iter().position(is);
            if let Some(i) = found {
                self.casts.remove(0);
                return vec![i];
            }
            return vec![d.choices.iter().position(|c| *c == Choice::Pass).unwrap_or(0)];
        }
        let aimed = d.choices.iter().position(|c| match c {
            Choice::Player(p) => self.aim == Some("them") && *p == YOU,
            Choice::Card(id) => self.aim == Some(named(*id)),
            _ => false,
        });
        match aimed {
            Some(i) => vec![i],
            None => Quiet.decide(game, d),
        }
    }
}

fn file(goal: &str, turns: u32, state: &str) -> String {
    format!("[metadata]\nName:Test - One\nGoal:{goal}\nTurns:{turns}\nDifficulty:Rare\n[state]\n{state}")
}

/// Sets the puzzle up and plays at most `turns` turns of it.
fn play(text: &str, solver: Solver, turns: u32) -> (Game, Outcome) {
    let puzzle = Puzzle::parse(text).expect("read");
    let names = ["Shock", "Mountain", "Forest", "Grizzly Bears", "Test Mend", "Moraug, Fury of Akoum"];
    let players = ["p0", "p1"].map(|n| (n.to_owned(), Vec::new())).to_vec();
    let mut game = Game::new(library(&names), players, 1, false);
    let opening = puzzle.set_up(&mut game).expect("set up");
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(solver), Box::new(Quiet)];
    let who = puzzle.finish(&mut game, &mut agents, &opening).expect("set up");
    let mut outcome = game.finish_turn(&mut agents, who).expect("played");
    for _ in 1..turns {
        if outcome != Outcome::TurnLimit {
            break;
        }
        outcome = game.resume(&mut agents, game.turn + 1).expect("played");
    }
    (game, outcome)
}

fn nothing() -> Solver {
    Solver { casts: Vec::new(), aim: None }
}

fn won_by(p: PlayerId) -> Outcome {
    Outcome::Finished(Some(p))
}

const BOLT: &str = "turn=1\nactiveplayer=human\nactivephase=MAIN1\nhumanlife=20\nailife=2\nhumanhand=Shock\n\
    humanbattlefield=Mountain\nailibrary=Forest;Forest\nhumanlibrary=Forest;Forest\n";

#[test]
fn a_position_is_as_the_file_says() {
    let puzzle = Puzzle::parse(&file(
        "Win",
        1,
        "turn=3\nactiveplayer=ai\nactivephase=MAIN2\np0life=7\np1life=4\np0hand=Shock\np0library=Forest;Mountain\n\
         p0battlefield=Mountain|Tapped;Grizzly Bears|Counters:P1P1=2|SummonSick\np1graveyard=Shock\n\
         p1battlefield=t:Knight,P:2,T:2,Cost:no cost,Color:W,Types:Creature-Knight\n",
    ))
    .expect("read");
    let players = ["p0", "p1"].map(|n| (n.to_owned(), Vec::new())).to_vec();
    let mut game = Game::new(library(&["Shock", "Mountain", "Forest", "Grizzly Bears"]), players, 1, false);
    let opening = puzzle.set_up(&mut game).expect("set up");
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(Quiet), Box::new(Quiet)];
    let priority = puzzle.finish(&mut game, &mut agents, &opening).expect("set up");
    game.check().expect("sound");
    assert_eq!((game.turn, game.active, game.phase, priority), (3, YOU, Phase::Main2, YOU));
    assert_eq!((game.player(ME).life, game.player(YOU).life), (7, 4));
    let names = |zone: &[rf_engine::state::CardId]| {
        zone.iter().map(|id| game.card(*id).rules.name.as_str()).collect::<Vec<_>>()
    };
    assert_eq!(names(&game.player(ME).hand), ["Shock"]);
    assert_eq!(names(&game.player(ME).library), ["Forest", "Mountain"]);
    assert_eq!(names(&game.player(YOU).graveyard), ["Shock"]);
    assert_eq!(names(&game.player(ME).command), [GOAL]);
    let find = |name: &str| *game.battlefield.iter().find(|id| game.card(**id).rules.name == name).expect(name);
    assert!(game.card(find("Mountain")).tapped);
    let bears = game.card(find("Grizzly Bears"));
    assert_eq!((bears.now.power, bears.now.toughness, bears.tapped, bears.settled), (4, 4, false, false));
    assert_eq!(game.card(find("Knight")).zone, Zone::Battlefield);
}

/// A puzzle begins in the middle of a turn: a combat that is added to that phase comes with what it untaps.
#[test]
fn a_combat_added_in_the_first_phase_untaps() {
    let state = "turn=1\nactiveplayer=human\nactivephase=MAIN1\nhumanlife=20\nailife=20\nhumanhand=Forest\n\
        humanbattlefield=Moraug, Fury of Akoum|Tapped\nailibrary=Forest;Forest\nhumanlibrary=Forest;Forest\n";
    let (game, _) = play(&file("Win", 1, state), Solver { casts: vec!["Forest"], aim: None }, 1);
    let moraug = *game.battlefield.iter().find(|id| game.card(**id).rules.name.starts_with("Moraug")).expect("there");
    assert!(!game.card(moraug).tapped);
    assert_eq!(game.combats_over, 2);
}

#[test]
fn a_hidden_goal_is_nowhere() {
    let text = file("Win", 1, BOLT).replace("Difficulty:Rare", "HideGoal:true");
    let puzzle = Puzzle::parse(&text).expect("read");
    let players = ["p0", "p1"].map(|n| (n.to_owned(), Vec::new())).to_vec();
    let mut game = Game::new(library(&["Shock", "Mountain", "Forest"]), players, 1, false);
    let opening = puzzle.set_up(&mut game).expect("set up");
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(Quiet), Box::new(Quiet)];
    puzzle.finish(&mut game, &mut agents, &opening).expect("set up");
    assert!(game.player(ME).command.is_empty());
}

#[test]
fn winning_in_time_solves_it() {
    let solver = Solver { casts: vec!["Shock"], aim: Some("them") };
    assert_eq!(play(&file("Win", 1, BOLT), solver, 1).1, won_by(ME));
}

#[test]
fn it_is_lost_when_the_turns_are_over() {
    let (game, outcome) = play(&file("Win", 1, BOLT), nothing(), 3);
    assert_eq!((outcome, game.turn), (won_by(YOU), 1));
    // a position that begins in a later turn still has only its turns
    let late = BOLT.replace("turn=1", "turn=3");
    let (game, outcome) = play(&file("Win", 1, &late), nothing(), 3);
    assert_eq!((outcome, game.turn), (won_by(YOU), 3));
}

#[test]
fn surviving_the_turn_solves_it() {
    let (game, outcome) = play(&file("Survive", 1, BOLT), nothing(), 3);
    assert_eq!((outcome, game.turn), (won_by(ME), 2));
}

#[test]
fn the_first_turn_of_a_puzzle_has_its_draw_step() {
    let hand = |game: &Game| game.player(ME).hand.len();
    let upkeep = "turn=1\nactiveplayer=p0\nactivephase=UPKEEP\np0library=Forest;Forest\n";
    let (game, _) = play(&file("Win", 1, upkeep), nothing(), 1);
    assert_eq!((hand(&game), game.player(ME).library.len()), (1, 1));
    // from the cleanup step before turn 1
    let before = "turn=0\nactiveplayer=p1\nactivephase=CLEANUP\nactivephaseadvance=UPKEEP\np0library=Forest\n";
    let (game, _) = play(&file("Win", 0, before), nothing(), 1);
    assert_eq!((game.turn, hand(&game)), (1, 1));
}

#[test]
fn a_library_that_is_not_told_does_not_lose_the_first_draw() {
    // the turn goes on after the draw step
    let state = "turn=1\nactiveplayer=p1\nactivephase=CLEANUP\nactivephaseadvance=UPKEEP\np1life=2\n\
        p0hand=Grizzly Bears\np0battlefield=Forest;Forest\n";
    let text =
        file("Play the Specified Permanent", 1, state).replace("Turns:1", "Turns:1\nTargets:Card.namedGrizzly Bears");
    let bears = || Solver { casts: vec!["Grizzly Bears"], aim: None };
    assert_eq!(play(&text, bears(), 2).1, won_by(ME));
    // what was put there in the upkeep is drawn
    let mend = state.replace("p0hand=Grizzly Bears", "p0hand=Test Mend\np0graveyard=Grizzly Bears") + "p0library=\n";
    let text = text.replace(state, &mend.replace("Forest;Forest", "Forest;Forest;Forest"));
    let solver = Solver { casts: vec!["Test Mend", "Grizzly Bears"], aim: Some("Grizzly Bears") };
    let (game, outcome) = play(&text, solver, 2);
    assert_eq!((outcome, game.phase), (won_by(ME), Phase::Main1));
    // only the first draw: a puzzle that begins after it is lost in the next turn
    let main = "turn=1\nactiveplayer=p0\nactivephase=MAIN1\np1library=Forest;Forest;Forest\n";
    let (game, outcome) = play(&file("Win", 9, main), nothing(), 9);
    assert_eq!((outcome, game.turn), (won_by(YOU), 3));
}

#[test]
fn destroying_the_marked_creatures_solves_it() {
    let state = format!("{}aibattlefield=Grizzly Bears\n", BOLT.replace("ailife=2", "ailife=20"));
    let solver = Solver { casts: vec!["Shock"], aim: Some("Grizzly Bears") };
    assert_eq!(play(&file("Destroy Specified Creatures", 1, &state), solver, 1).1, won_by(ME));
}

#[test]
fn putting_the_marked_permanent_onto_the_battlefield_solves_it() {
    let state =
        "turn=1\nactiveplayer=human\nactivephase=MAIN1\nhumanhand=Grizzly Bears\nhumanbattlefield=Forest;Forest\n";
    let text =
        file("Play the Specified Permanent", 1, state).replace("Turns:1", "Turns:1\nTargets:Card.namedGrizzly Bears");
    let solver = Solver { casts: vec!["Grizzly Bears"], aim: None };
    assert_eq!(play(&text, solver, 1).1, won_by(ME));
}

#[test]
fn what_cannot_be_honoured_is_said() {
    let read = |state: &str| {
        let Err(why) = Puzzle::parse(&file("Win", 1, state)) else { panic!("{state} was read") };
        why
    };
    assert_eq!(read("activephase=MAIN1\nhumanmood=glum\n"), "state key humanmood");
    assert_eq!(read("activephase=MAIN1\nhumanhand=Shock|Shiny\n"), "card option Shiny");
}
