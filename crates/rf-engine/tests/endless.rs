//! Games that would go on for ever, and how to get out of them.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use common::{ME, Position, YOU, library, rules};
use rf_engine::decide::{Choice, Decision, Question};
use rf_engine::rules::{CounterKind, Zone};
use rf_engine::state::CardId;
use rf_engine::{Agent, Game, Outcome, PlayerId, Stop};

/// More often than anything may happen in a game that is guarded.
const OFTEN: u32 = 2500;

/// Does the same again and again, and somebody leaves the game after `OFTEN` times.
struct Stubborn {
    times: u32,
    leave: Arc<AtomicBool>,
}

impl Agent for Stubborn {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let again = |c: &Choice| matches!(c, Choice::Cast(_) | Choice::Activate(..) | Choice::Yes);
        // one after the other has resolved
        let wanted = d.question == Question::Priority && g.stack.is_empty() || matches!(d.question, Question::May(_));
        let Some(i) = d.choices.iter().position(again).filter(|_| wanted) else { return (0..d.min).collect() };
        self.times += 1;
        if self.times == OFTEN {
            self.leave.store(true, Ordering::Relaxed);
        }
        vec![i]
    }
}

fn play(mut game: Game, guarded: bool) -> Result<Outcome, Stop> {
    game.guarded = guarded;
    let leave = Arc::clone(&game.leave);
    let agent = || Box::new(Stubborn { times: 0, leave: Arc::clone(&leave) }) as Box<dyn Agent>;
    game.resume(&mut [agent(), agent()], 1)
}

/// One with an ability that costs nothing, or one with a spell that can be repeated as often as its player likes.
fn loops() -> [Game; 2] {
    let mut boots = Position::new();
    boots.field(ME, &["Lightning Greaves", "Grizzly Bears", "Grizzly Bears"]);
    let mut nauseam = Position::new();
    nauseam.field(ME, &["Swamp"; 5]);
    nauseam.hand(ME, &["Ad Nauseam"]);
    [boots.game, nauseam.game]
}

#[test]
fn somebody_can_leave_a_game_that_goes_on_for_ever() {
    for game in loops() {
        assert_eq!(play(game, false), Err(Stop::Left));
    }
}

#[test]
fn a_game_that_nobody_watches_ends_by_itself() {
    for game in loops() {
        assert_eq!(play(game, true), Ok(Outcome::EndlessTurn));
    }
}

/// What an AI plays on a copy ends sooner than a real game would.
#[test]
fn a_guarded_game_can_have_a_lower_limit() {
    for mut game in loops() {
        game.longest_turn = 50;
        assert_eq!(play(game.clone(), true), Ok(Outcome::EndlessTurn));
        game.guarded = true;
        let leave = Arc::clone(&game.leave);
        let agent = || Box::new(Stubborn { times: 0, leave: Arc::clone(&leave) }) as Box<dyn Agent>;
        let _ = game.resume(&mut [agent(), agent()], 1);
        assert!(game.resolved <= 51, "{}", game.resolved);
    }
}

/// The rules know no limit, so only a guarded game has one.
#[test]
fn there_can_be_more_than_a_thousand_permanents() {
    for guarded in [true, false] {
        let deck = || vec![rules("Forest"); 10];
        let mut game = Game::new(library(&[]), vec![("a".to_owned(), deck()), ("b".to_owned(), deck())], 1, false);
        for i in 0..1010 {
            game.place(rules("Forest"), PlayerId(u8::from(i % 2 == 0)), Zone::Battlefield);
        }
        let end = if guarded { Outcome::EndlessTurn } else { Outcome::TurnLimit };
        assert_eq!(play(game, guarded), Ok(end));
    }
}

/// Solarion doubles its counters every turn, so a long game ends up with millions of them. A position where it has
/// `n`, and where nobody waits for each of them, though some cards wait for counters of other kinds: a Saga for its lore
/// counters, and what is suspended for its time counters.
fn solarion(n: i32) -> (Position, CardId) {
    let mut p = Position::new();
    let solarion = p.field(ME, &["Solarion"])[0];
    p.game.card_mut(solarion).counters = vec![(CounterKind::P1P1, n)];
    p.hand(YOU, &["History of Benalia", "Fungal Behemoth"]);
    (p, solarion)
}

#[test]
fn millions_of_counters_are_put_on_at_once() {
    let (mut p, solarion) = solarion(1 << 25);
    p.moves(ME, &["use Solarion"]);
    p.run(1);
    assert_eq!(p.game.card(solarion).counters(&CounterKind::P1P1), 1 << 26);
}

#[test]
fn millions_of_counters_are_taken_off_at_once() {
    let (mut p, solarion) = solarion(1 << 26);
    p.field(ME, &["Vampire Hexmage"]);
    p.moves(ME, &["use Vampire Hexmage", "Solarion"]);
    p.run(1);
    assert_eq!(p.zone(solarion), Zone::Graveyard, "{}", p.log());
}

/// It looks for each counter that is put on, but only once each turn.
#[test]
fn the_first_of_millions_of_counters_triggers() {
    let (mut p, solarion) = solarion(1 << 25);
    p.field(ME, &["Mikey & Leo, Chaos & Order"]);
    let hand = p.game.player(ME).hand.len();
    p.moves(ME, &["use Solarion"]);
    p.run(1);
    assert_eq!(p.game.card(solarion).counters(&CounterKind::P1P1), 1 << 26);
    // it is the first turn after the position, so nothing else is drawn
    assert_eq!(p.game.player(ME).hand.len(), hand + 1, "{}", p.log());
}

/// "When the tenth counter is put on": also if it comes together with others.
#[test]
fn the_tenth_counter_triggers_among_others() {
    for (before, life) in [(4, 20), (5, 25), (9, 25), (10, 20)] {
        let mut p = Position::new();
        p.field(ME, &["Forest", "Island", "Vorel of the Hull Clade"]);
        let hero = p.field(ME, &["Shang-Chi and the Ten Rings"])[0];
        p.game.card_mut(hero).counters = vec![(CounterKind::P1P1, before)];
        p.moves(ME, &["use Vorel of the Hull Clade", "Shang-Chi and the Ten Rings"]);
        p.run(1);
        assert_eq!(p.life(ME), life, "from {before}: {}", p.log());
    }
}

/// In Java the number becomes negative in the end, and every counter is gone.
#[test]
fn counters_can_be_doubled_for_ever() {
    let (mut p, solarion) = solarion(1 << 29);
    for _ in 0..3 {
        p.moves(ME, &["use Solarion"]);
        p.run(2);
        assert!(p.game.card(solarion).counters(&CounterKind::P1P1) >= 1_000_000_000, "{}", p.log());
    }
    assert!(p.game.java_bug.get().is_some_and(|what| what.contains("negative")));
}
