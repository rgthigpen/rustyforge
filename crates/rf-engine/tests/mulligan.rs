//! The five mulligan rules. What is right is whatever Forge's `forge.game.mulligan` does.

#[allow(dead_code, reason = "shared with the other tests")]
mod common;

use common::{ME, Position, YOU};
use rf_engine::rules::Zone;
use rf_engine::{Agent, Decision, Game, Mulligan, PlayerId, Question};

/// A game from the start in which `ME` answers the mulligan questions as `mine` and
/// everybody else keeps. Returns how many cards `ME` kept, and the log.
fn kept(rule: Mulligan, players: usize, mine: &[&str]) -> (usize, String) {
    let mut p = Position::with_players(players);
    p.game.mulligan = rule;
    p.moves(ME, mine);
    for q in 1..players {
        p.moves(rf_engine::PlayerId(q as u8), &["no"]);
    }
    p.from_start = true;
    p.run(1);
    // what the log says that `me` kept, as the first turn may have drawn, played or discarded
    let log = p.log();
    let said = log.lines().find_map(|l| l.strip_prefix("me keeps ")).expect("a hand was kept");
    (said.split(' ').next().and_then(|n| n.parse().ok()).expect("a number"), log)
}

fn takes(log: &str, who: &str) -> usize {
    log.matches(&format!("{who} takes a mulligan")).count()
}

#[test]
fn names_of_the_rules_are_the_settings() {
    for rule in Mulligan::ALL {
        assert_eq!(Mulligan::named(rule.name()), Some(rule));
    }
    assert_eq!(Mulligan::named("London"), Some(Mulligan::London));
    assert_eq!(Mulligan::named("x"), None);
}

#[test]
fn london_draws_seven_and_bottoms_one_each_time() {
    for (answers, hand) in [(&["no"][..], 7), (&["yes", "no"], 6), (&["yes", "yes", "no"], 5)] {
        assert_eq!(kept(Mulligan::London, 2, answers).0, hand, "{answers:?}");
    }
}

#[test]
fn paris_draws_one_card_fewer_each_time() {
    for (answers, hand) in [(&["no"][..], 7), (&["yes", "no"], 6), (&["yes", "yes", "no"], 5)] {
        let (size, log) = kept(Mulligan::Paris, 2, answers);
        assert_eq!(size, hand, "{answers:?}\n{log}");
        // nothing is scried
        assert!(!log.contains("scries"), "{log}");
    }
}

#[test]
fn paris_goes_down_to_nothing_and_is_not_asked_again() {
    // seven mulligans leave no card, and then there is nothing to ask
    let answers = ["yes"; 7];
    assert_eq!(kept(Mulligan::Paris, 2, &answers).0, 0);
}

#[test]
fn the_first_mulligan_is_free_with_three_players_in_paris_and_vancouver() {
    for rule in [Mulligan::Paris, Mulligan::Vancouver] {
        for (answers, hand) in [(&["no"][..], 7), (&["yes", "no"], 7), (&["yes", "yes", "no"], 6)] {
            let (size, log) = kept(rule, 3, answers);
            assert_eq!(size, hand, "{rule:?} {answers:?}\n{log}");
        }
    }
}

#[test]
fn vancouver_scries_one_after_a_mulligan_that_cost_a_card() {
    let (size, log) = kept(Mulligan::Vancouver, 2, &["no"]);
    assert_eq!(size, 7);
    assert!(!log.contains("scries"), "{log}");
    for (answers, hand) in [(&["yes", "no"][..], 6), (&["yes", "yes", "no"], 5)] {
        let (size, log) = kept(Mulligan::Vancouver, 2, answers);
        assert_eq!(size, hand, "{answers:?}\n{log}");
        assert_eq!(log.matches("me scries 1").count(), 1, "{log}");
    }
    // no scry for a free mulligan that leaves the hand whole
    let (size, log) = kept(Mulligan::Vancouver, 3, &["yes", "no"]);
    assert_eq!(size, 7);
    assert!(!log.contains("me scries"), "{log}");
}

#[test]
fn vancouver_puts_the_scried_card_where_the_player_says() {
    // the library is 4 cards of 2 kinds, in no order that is known: ask for what is on top to go to the bottom
    let mut p = Position::with_players(2);
    p.game.mulligan = Mulligan::Vancouver;
    p.moves(ME, &["yes", "no", "Forest"]);
    p.moves(YOU, &["no"]);
    p.from_start = true;
    p.run(1);
    assert!(p.log().contains("me scries 1: 1 on the bottom"), "{}", p.log());
    p.game.check().expect("consistent");
}

#[test]
fn original_asks_only_about_a_hand_of_all_lands_or_none_and_only_once() {
    // a deck of ten lands: every hand is nothing but lands
    let (size, log) = kept(Mulligan::Original, 2, &["yes"]);
    assert_eq!(size, 7, "{log}");
    assert_eq!(takes(&log, "me"), 1, "{log}");
    // and once is all: the answer "yes" is not asked for again
    assert!(!log.contains("me scries"), "{log}");
}

/// A game of `lands` Forests and `others` Grizzly Bears for each player.
fn deck_of(rule: Mulligan, lands: usize, others: usize) -> Position {
    let mut p = Position::new();
    let one: Vec<_> = std::iter::repeat_n(common::rules("Forest"), lands)
        .chain(std::iter::repeat_n(common::rules("Grizzly Bears"), others))
        .collect();
    let decks = vec![("me".to_owned(), one.clone()), ("you".to_owned(), one)];
    p.game = Game::new(common::library(&[]), decks, 1, true);
    p.game.mulligan = rule;
    p.from_start = true;
    p
}

#[test]
fn original_does_not_ask_about_a_hand_with_lands_and_spells() {
    // seven cards of both kinds: every hand is that
    let mut p = deck_of(Mulligan::Original, 3, 4);
    p.run(1);
    assert_eq!(takes(&p.log(), "me") + takes(&p.log(), "you"), 0, "{}", p.log());
    assert_eq!(p.game.player(ME).hand.len(), 7);
}

#[test]
fn original_asks_about_a_hand_of_no_lands() {
    let mut p = deck_of(Mulligan::Original, 0, 10);
    p.moves(ME, &["yes"]);
    p.moves(YOU, &["no"]);
    p.run(1);
    assert_eq!(takes(&p.log(), "me"), 1, "{}", p.log());
    assert_eq!(p.game.player(ME).hand.len(), 7);
}

#[test]
fn houston_draws_ten_and_puts_three_back_without_a_mulligan() {
    // three Bears are all that is not a land: the player puts them on the bottom
    let mut p = deck_of(Mulligan::Houston, 7, 3);
    p.moves(ME, &["Grizzly Bears", "Grizzly Bears", "Grizzly Bears"]);
    p.run(1);
    let log = p.log();
    assert!(!log.contains("takes a mulligan"), "{log}");
    let me = p.game.player(ME);
    assert_eq!(me.hand.len(), 7, "{log}");
    assert!(me.hand.iter().all(|id| p.game.name(*id) == "Forest"), "{log}");
    assert_eq!(me.library.len(), 3);
    assert!(me.library.iter().all(|id| p.game.card(*id).zone == Zone::Library && p.game.name(*id) == "Grizzly Bears"));
}

#[test]
fn the_cards_that_still_go_to_the_bottom() {
    use Mulligan::*;
    assert_eq!(London.bottom_if_kept(2, false), 2);
    assert_eq!(London.bottom_if_kept(2, true), 1);
    assert_eq!(Houston.bottom_if_kept(0, false), 3);
    assert_eq!(Paris.bottom_if_kept(3, false), 0);
    assert_eq!(Vancouver.bottom_if_kept(3, false), 0);
    assert_eq!(Original.bottom_if_kept(1, false), 0);
}

#[test]
fn a_serum_powder_exchanges_the_hand() {
    // every card is one, so it is asked about before each question about a mulligan
    for (answers, exiled) in [(&["no", "no"][..], 0), (&["yes", "no", "no"], 7), (&["yes", "yes", "no", "no"], 14)] {
        let mut p = Position::new();
        let one = vec![common::rules("Serum Powder"); 40];
        p.game =
            Game::new(common::library(&[]), vec![("me".to_owned(), one.clone()), ("you".to_owned(), one)], 1, true);
        p.game.mulligan = Mulligan::London;
        p.from_start = true;
        p.moves(ME, answers);
        p.moves(YOU, &["no", "no"]);
        p.run(1);
        let log = p.log();
        assert_eq!(p.game.player(ME).exile.len(), exiled, "{log}");
        assert_eq!(log.matches("me exiles their hand with Serum Powder").count() * 7, exiled, "{log}");
        assert!(log.contains("me keeps 7"), "{log}");
        assert_eq!(takes(&log, "me"), 0, "{log}");
    }
}

/// Writes down when it is asked, and takes `mulligans` before it keeps.
struct Together {
    p: PlayerId,
    mulligans: usize,
    said: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
}

impl Agent for Together {
    fn ahead(&mut self, _: &Game, d: &Decision, _: usize) {
        self.said.borrow_mut().push(format!("ask {} {:?}", self.p.0, d.question));
    }

    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        if matches!(d.question, Question::Mulligan | Question::Bottom) {
            self.said.borrow_mut().push(format!("answer {} {:?}", self.p.0, d.question));
            assert!(game.opening.is_some());
            let log: Vec<String> = game.log.iter().flatten().map(ToString::to_string).collect();
            assert!(!log.iter().any(|l| l.contains("keeps") || l.contains("mulligan")), "{log:?}");
        }
        if d.question == Question::Mulligan {
            let yes = self.mulligans > 0;
            self.mulligans = self.mulligans.saturating_sub(1);
            return vec![usize::from(!yes)];
        }
        (0..d.min).collect()
    }
}

#[test]
fn all_are_asked_before_anybody_answers_and_told_once_all_have_kept() {
    let mut p = deck_of(Mulligan::London, 20, 20);
    let said = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut agents: Vec<Box<dyn Agent>> = [(ME, 0), (YOU, 1)]
        .into_iter()
        .map(|(p, mulligans)| Box::new(Together { p, mulligans, said: said.clone() }) as Box<dyn Agent>)
        .collect();
    p.game.play(&mut agents, 1).expect("a turn");
    assert_eq!(
        *said.borrow(),
        [
            // (who goes first is asked first)
            "ask 1 Mulligan",
            "ask 0 Mulligan",
            "answer 1 Mulligan",
            "answer 0 Mulligan",
            "ask 1 Mulligan",
            "answer 1 Mulligan",
            "ask 1 Bottom",
            "answer 1 Bottom",
        ]
    );
    assert!(p.game.opening.is_none());
    let log = p.game.log.iter().flatten().map(|l| l.to_string()).collect::<Vec<_>>().join("\n");
    assert!(log.contains("me keeps 7 cards") && log.contains("you keeps 6 cards"), "{log}");
}
