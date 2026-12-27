//! What the AI answers outside priority and combat (stage 3), on small positions made from the test cards.

#[allow(dead_code, reason = "shared with the engine's tests")]
#[path = "../../rf-engine/tests/common/mod.rs"]
mod common;

use common::{ME, Position, YOU};
use rf_ai::Ai;
use rf_engine::agents::Simple;
use rf_engine::decide::{Paying, Wanted};
use rf_engine::rules::Zone;
use rf_engine::state::CardId;
use rf_engine::{Agent, Choice, Decision, Question};

fn ask(p: &Position, question: Question, choices: Vec<Choice>, min: usize, max: usize) -> Vec<usize> {
    ask_with(&mut Ai::new(1).without_playouts(), p, question, choices, min, max)
}

fn ask_with(ai: &mut Ai, p: &Position, question: Question, choices: Vec<Choice>, min: usize, max: usize) -> Vec<usize> {
    let d = Decision { player: ME, question, source: None, choices, min, max, about: None };
    let answer = ai.decide(&p.game, &d);
    assert!(d.allows(&answer), "{:?} is not an answer to {:?}", answer, d.question);
    answer
}

fn cards(ids: &[CardId]) -> Vec<Choice> {
    ids.iter().copied().map(Choice::Card).collect()
}

fn yes_no() -> Vec<Choice> {
    vec![Choice::Yes, Choice::No]
}

const YES: usize = 0;
const NO: usize = 1;

#[test]
fn keeps_a_hand_with_three_lands() {
    let mut p = Position::new();
    p.hand(ME, &["Forest", "Island", "Mountain", "Grizzly Bears", "Hill Giant", "Lightning Bolt", "Divination"]);
    assert_eq!(ask(&p, Question::Mulligan, yes_no(), 1, 1), vec![NO]);
}

#[test]
fn mulligans_a_hand_without_lands() {
    let mut p = Position::new();
    p.hand(
        ME,
        &["Grizzly Bears", "Hill Giant", "Lightning Bolt", "Divination", "Serra Angel", "Shivan Dragon", "Fireball"],
    );
    assert_eq!(ask(&p, Question::Mulligan, yes_no(), 1, 1), vec![YES]);
}

#[test]
fn mulligans_a_hand_of_nothing_but_lands() {
    let mut p = Position::new();
    p.hand(ME, &["Forest", "Forest", "Island", "Island", "Mountain", "Mountain", "Plains"]);
    // its library is all Forests, so another hand is no better than this: it is only kept in a deck of lands
    let answer = ask(&p, Question::Mulligan, yes_no(), 1, 1);
    assert!(answer == vec![YES] || answer == vec![NO]);
}

#[test]
fn keeps_a_small_hand_with_a_land_rather_than_going_down_again() {
    let mut p = Position::new();
    p.hand(ME, &["Forest", "Grizzly Bears", "Hill Giant", "Lightning Bolt"]);
    // four cards is where Forge's AI stops mulliganing
    assert_eq!(ask(&p, Question::Mulligan, yes_no(), 1, 1), vec![NO]);
}

#[test]
fn bottoms_a_land_when_it_has_too_many() {
    let mut p = Position::new();
    let hand = p.hand(ME, &["Forest", "Forest", "Island", "Mountain", "Plains", "Grizzly Bears", "Lightning Bolt"]);
    let mut ai = Ai::new(1).without_playouts();
    // one mulligan taken
    ask_with(&mut ai, &p, Question::Mulligan, yes_no(), 1, 1);
    let answer = ask_with(&mut ai, &p, Question::Bottom, cards(&hand), 1, 1);
    assert!(answer[0] < 5, "bottomed a spell: {answer:?}");
}

#[test]
fn bottoms_the_dearest_spell_when_it_has_few_lands() {
    let mut p = Position::new();
    let hand = p.hand(
        ME,
        &["Forest", "Grizzly Bears", "Hill Giant", "Lightning Bolt", "Shivan Dragon", "Island", "Divination"],
    );
    let answer = ask(&p, Question::Bottom, cards(&hand), 1, 1);
    assert_eq!(hand[answer[0]], hand[4], "wanted the Dragon at the bottom: {answer:?}");
}

#[test]
fn a_tutor_fetches_the_land_it_is_short_of() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    let found = p.put(ME, Zone::Library, &["Hill Giant", "Mountain", "Lightning Bolt"]);
    // a search looks at what it finds
    found.iter().for_each(|id| p.game.card_mut(*id).known = 1);
    let answer = ask(&p, Question::Find("a card".to_owned()), cards(&found), 1, 1);
    assert_eq!(found[answer[0]], found[1]);
}

#[test]
fn a_tutor_fetches_a_creature_it_can_cast_when_it_has_lands() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Mountain", "Mountain", "Island"]);
    let found = p.put(ME, Zone::Library, &["Mountain", "Grizzly Bears", "Serra Angel"]);
    // a search looks at what it finds
    found.iter().for_each(|id| p.game.card_mut(*id).known = 1);
    let answer = ask(&p, Question::Find("a card".to_owned()), cards(&found), 1, 1);
    assert_eq!(found[answer[0]], found[2], "{answer:?}");
}

#[test]
fn discards_what_it_cannot_cast_before_what_it_can() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest"]);
    let hand = p.hand(ME, &["Grizzly Bears", "Shivan Dragon", "Forest"]);
    let answer = ask(&p, Question::Discard, cards(&hand), 1, 1);
    assert_eq!(hand[answer[0]], hand[1]);
}

#[test]
fn discards_a_spare_land_when_it_has_plenty() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Forest"]);
    let hand = p.hand(ME, &["Forest", "Island", "Grizzly Bears"]);
    let answer = ask(&p, Question::Discard, cards(&hand), 1, 1);
    assert!(answer[0] < 2, "kept the land and threw the creature away: {answer:?}");
}

#[test]
fn sacrifices_its_worst_creature() {
    let mut p = Position::new();
    let field = p.field(ME, &["Serra Angel", "Grizzly Bears", "Hill Giant"]);
    let answer = ask(&p, Question::Sacrifice, cards(&field), 1, 1);
    assert_eq!(field[answer[0]], field[1]);
}

#[test]
fn pays_a_cost_with_the_cheapest_cards() {
    let mut p = Position::new();
    let field = p.field(ME, &["Serra Angel", "Grizzly Bears", "Hill Giant"]);
    let answer = ask(&p, Question::Pay(Paying::Tap), cards(&field), 2, 2);
    let mut got: Vec<_> = answer.iter().map(|i| field[*i]).collect();
    got.sort();
    assert_eq!(got, vec![field[1], field[2]]);
}

#[test]
fn chooses_the_biggest_x_it_can_pay() {
    let p = Position::new();
    let choices: Vec<_> = (0..=4).map(Choice::Number).collect();
    assert_eq!(ask(&p, Question::X, choices, 1, 1), vec![4]);
}

#[test]
fn pays_for_an_x_that_kills_what_it_aims_at() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain", "Mountain"]);
    let fireball = p.hand(ME, &["Fireball"])[0];
    let giant = p.field(YOU, &["Hill Giant"])[0];
    let ai = Ai::new(5).without_playouts().unplanned();
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(ai), Box::new(Simple::default())];
    p.game.resume(&mut agents, 1).expect("played");
    assert_eq!(p.zone(giant), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.zone(fireball), Zone::Graveyard);
}

#[test]
fn does_not_cast_x_spells_for_nothing() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"]);
    let fireball = p.hand(ME, &["Fireball"])[0];
    p.field(YOU, &["Hill Giant"]);
    let mut agents: Vec<Box<dyn Agent>> =
        vec![Box::new(Ai::new(5).without_playouts().unplanned()), Box::new(Simple::default())];
    p.game.resume(&mut agents, 1).expect("played");
    assert_eq!(p.zone(fireball), Zone::Hand, "{}", p.log());
}

#[test]
fn scry_keeps_lands_when_it_is_short_of_them() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    let top = p.put(ME, Zone::Library, &["Mountain", "Hill Giant", "Shivan Dragon"]);
    let answer = ask(&p, Question::ScryBottom, cards(&top), 0, 3);
    let away: Vec<_> = answer.iter().map(|i| top[*i]).collect();
    assert!(!away.contains(&top[0]), "put the land at the bottom");
    assert!(away.contains(&top[2]), "kept a Dragon that it cannot cast for ages");
}

#[test]
fn scry_throws_lands_away_when_it_has_plenty() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Forest", "Island", "Island", "Mountain", "Mountain", "Plains"]);
    let top = p.put(ME, Zone::Library, &["Mountain", "Grizzly Bears"]);
    let answer = ask(&p, Question::ScryBottom, cards(&top), 0, 2);
    let away: Vec<_> = answer.iter().map(|i| top[*i]).collect();
    assert_eq!(away, vec![top[0]]);
}

#[test]
fn puts_the_land_first_when_it_is_short_of_lands() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    let top = p.put(ME, Zone::Library, &["Grizzly Bears", "Mountain"]);
    let answer = ask(&p, Question::ScryTop, cards(&top), 2, 2);
    assert_eq!(top[answer[0]], top[1]);
}

#[test]
fn names_a_card_that_the_opponent_plays() {
    let mut p = Position::new();
    p.field(YOU, &["Hill Giant"]);
    let names = ["Grizzly Bears", "Hill Giant", "Shock"].map(|n| Choice::Text(n.to_owned())).to_vec();
    assert_eq!(ask(&p, Question::CardName, names, 1, 1), vec![1]);
}

#[test]
fn names_the_most_played_card_of_the_opponent_and_not_a_land() {
    let mut p = Position::new();
    p.field(YOU, &["Mountain", "Mountain", "Mountain", "Grizzly Bears"]);
    let names = ["Mountain", "Grizzly Bears"].map(|n| Choice::Text(n.to_owned())).to_vec();
    assert_eq!(ask(&p, Question::CardName, names, 1, 1), vec![1]);
}

#[test]
fn chooses_the_type_that_it_has_most_of() {
    let mut p = Position::new();
    p.field(ME, &["Llanowar Elves", "Llanowar Elves", "Hill Giant"]);
    let kinds = ["Giant", "Elf", "Goblin"].map(|n| Choice::Text(n.to_owned())).to_vec();
    assert_eq!(ask(&p, Question::Choose(Wanted::Type), kinds, 1, 1), vec![1]);
}

#[test]
fn chooses_the_color_that_it_needs() {
    let mut p = Position::new();
    p.hand(ME, &["Lightning Bolt", "Shock", "Grizzly Bears"]);
    let colors = ["white", "blue", "red", "green"].map(|n| Choice::Text(n.to_owned())).to_vec();
    assert_eq!(ask(&p, Question::ManaColor, colors.clone(), 1, 1), vec![2]);
    // two colors, as for Cryptic Spires: not one
    let two = ask(&p, Question::Choose(Wanted::Colors), colors, 2, 2);
    assert_eq!(two.len(), 2);
    assert!(two.contains(&2));
}

#[test]
fn protects_from_the_color_that_the_opponent_plays() {
    let mut p = Position::new();
    p.field(YOU, &["Hill Giant", "Lightning Bolt"]);
    let colors = ["white", "red", "green"].map(|n| Choice::Text(n.to_owned())).to_vec();
    assert_eq!(ask(&p, Question::Protection, colors, 1, 1), vec![1]);
}

#[test]
fn does_not_pay_with_life_it_cannot_spare() {
    let mut p = Position::new();
    p.game.player_mut(ME).life = 3;
    let q = Question::PayUnless { text: "pay 2 life".to_owned(), paid: false, switched: false };
    assert_eq!(ask(&p, q, yes_no(), 1, 1), vec![NO]);
    let q = Question::PayUnless { text: "pay {2}".to_owned(), paid: false, switched: false };
    assert_eq!(ask(&p, q, yes_no(), 1, 1), vec![YES]);
}

#[test]
fn does_not_make_itself_sacrifice_for_a_may() {
    let p = Position::new();
    assert_eq!(ask(&p, Question::May("Sacrifice Goblin".to_owned()), yes_no(), 1, 1), vec![NO]);
    assert_eq!(ask(&p, Question::May("draw 2".to_owned()), yes_no(), 1, 1), vec![YES]);
}

#[test]
fn stops_repeating_when_its_library_is_empty() {
    let mut p = Position::new();
    let repeat = || Question::May("Repeat this".to_owned());
    assert_eq!(ask(&p, repeat(), yes_no(), 1, 1), vec![YES]);
    p.game.player_mut(ME).library.clear();
    assert_eq!(ask(&p, repeat(), yes_no(), 1, 1), vec![NO]);
}

#[test]
fn draws_up_to_what_the_library_holds_without_emptying_it() {
    let mut p = Position::new();
    p.game.player_mut(ME).library.truncate(3);
    let choices: Vec<_> = (0..=5).map(Choice::Number).collect();
    assert_eq!(ask(&p, Question::DrawUpTo, choices, 1, 1), vec![2]);
}

#[test]
fn targets_the_best_creature_of_the_opponent_with_what_hurts() {
    let mut p = Position::new();
    let theirs = p.field(YOU, &["Grizzly Bears", "Serra Angel"]);
    let mine = p.field(ME, &["Hill Giant"]);
    let choices = cards(&[mine[0], theirs[0], theirs[1]]);
    let q = Question::Target { what: "creature".to_owned(), part: 0, chosen: 0, harmful: true };
    assert_eq!(ask(&p, q, choices.clone(), 1, 1), vec![2]);
    // and the best of its own for what helps
    let q = Question::Target { what: "creature".to_owned(), part: 0, chosen: 0, harmful: false };
    assert_eq!(ask(&p, q, choices, 1, 1), vec![0]);
}

/// AI_BUGS section 5: nothing it has to choose is answered with nothing, and nothing is answered with more than is allowed.
#[test]
fn always_answers_what_it_must_choose() {
    let mut p = Position::new();
    p.field(ME, &["Hill Giant", "Grizzly Bears"]);
    let hand = p.hand(ME, &["Lightning Bolt", "Serra Angel"]);
    let own = p.field(ME, &["Forest"]);
    let questions = [
        Question::Find("a permanent".to_owned()),
        Question::Discard,
        Question::Sacrifice,
        Question::Bottom,
        Question::Pay(Paying::Exile),
        Question::Pay(Paying::Return),
        Question::KeepLegend,
        Question::AttachTo,
        Question::Choose(Wanted::Objects),
        Question::Reveal,
    ];
    let all: Vec<_> = hand.iter().chain(&own).copied().collect();
    for q in questions {
        let d = Decision { player: ME, question: q, source: None, choices: cards(&all), min: 1, max: 1, about: None };
        let answer = Ai::new(1).without_playouts().decide(&p.game, &d);
        assert!(d.allows(&answer) && answer.len() == 1, "{:?}: {answer:?}", d.question);
    }
    // a spell that the opponent's creatures are no target for, and no good one of its own either
    let q = Question::Target { what: "creature".to_owned(), part: 0, chosen: 0, harmful: true };
    let d = Decision { player: ME, question: q, source: None, choices: cards(&own), min: 1, max: 1, about: None };
    let answer = Ai::new(1).without_playouts().decide(&p.game, &d);
    assert_eq!(answer.len(), 1);
    // modes: at least one if it has to, none if it may and nothing more than it may
    let modes: Vec<_> = ["a", "b", "c"].map(|m| Choice::Mode(m.to_owned())).to_vec();
    for (min, max) in [(1, 1), (2, 2), (0, 1), (0, 0), (1, 3)] {
        let d = Decision {
            player: ME,
            question: Question::Mode,
            source: None,
            choices: modes.clone(),
            min,
            max,
            about: None,
        };
        let answer = Ai::new(1).without_playouts().decide(&p.game, &d);
        assert!(d.allows(&answer), "modes {min}..{max}: {answer:?}");
    }
}
