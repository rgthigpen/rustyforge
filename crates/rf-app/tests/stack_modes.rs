//! What is on the stack says which of its modes were chosen, to everybody at the table.

#[path = "support/mod.rs"]
mod support;

use std::sync::{Arc, Mutex};

use rf_app::view;
use rf_app::world::World;
use rf_engine::agents::Simple;
use rf_engine::decide::{Choice, Decision, Question};
use rf_engine::rules::{Phase, Zone};
use rf_engine::{Agent, Game, PlayerId};
use serde_json::Value;

/// Casts what it can, takes these modes, and writes down the stack as each player sees it.
struct Chooser {
    modes: &'static [&'static str],
    plain: Simple,
    seen: Arc<Mutex<Vec<(u8, Value)>>>,
}

impl Agent for Chooser {
    // also called when there is nothing to do but pass, which nobody is asked about
    fn has_priority(&mut self, game: &Game, _: PlayerId, _: &[Choice]) -> bool {
        if !game.stack.is_empty() {
            let mut seen = self.seen.lock().unwrap();
            seen.extend((0..2).map(|p| (p, view::board(game, PlayerId(p), None)["stack"][0].clone())));
        }
        false
    }

    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        match d.question {
            Question::Priority if game.stack.is_empty() => {
                let cast = d.choices.iter().position(|c| matches!(c, Choice::Cast(_)));
                cast.map_or_else(|| self.plain.decide(game, d), |i| vec![i])
            }
            Question::Mode => {
                let wanted = |c: &Choice| matches!(c, Choice::Mode(m) if self.modes.iter().any(|w| m.contains(w)));
                let picked: Vec<usize> = (0..d.choices.len()).filter(|i| wanted(&d.choices[*i])).take(d.max).collect();
                if d.allows(&picked) { picked } else { self.plain.decide(game, d) }
            }
            _ => self.plain.decide(game, d),
        }
    }
}

/// The modes that the stack says while this card, or the ability of it, is on it, which has to be the same for both.
fn modes(world: &World, card: &str, spell: bool, wanted: &'static [&'static str]) -> Vec<String> {
    let rules = |name: &str| world.library.find(name).expect(name);
    let decks = ["Ann", "Ben"].map(|n| (n.to_owned(), vec![rules("Forest"); 20])).to_vec();
    let mut game = Game::new(world.library.clone(), decks, 3, true);
    (game.turn, game.phase, game.active) = (4, Phase::Upkeep, PlayerId(0));
    for land in ["Plains", "Island", "Swamp", "Mountain", "Forest", "Plains", "Island"] {
        game.place(rules(land), PlayerId(0), Zone::Battlefield);
    }
    for creature in ["Hill Giant", "Grizzly Bears"] {
        game.place(rules(creature), PlayerId(1), Zone::Battlefield);
    }
    game.place(rules(card), PlayerId(0), Zone::Hand);
    let seen: Arc<Mutex<Vec<(u8, Value)>>> = Arc::default();
    let mut agents: Vec<Box<dyn Agent>> = vec![
        Box::new(Chooser { modes: wanted, plain: Simple::default(), seen: Arc::clone(&seen) }),
        Box::new(Simple::default()),
    ];
    game.resume(&mut agents, 5).expect("played");
    let seen = seen.lock().unwrap();
    let of = |p: u8| {
        let mut items = seen.iter().filter(|(who, it)| *who == p && it["card"]["name"] == card && it["spell"] == spell);
        let modes = &items.next().unwrap_or_else(|| panic!("{card} was never on the stack: {seen:?}")).1["modes"];
        modes.as_array().unwrap().iter().map(|m| m.as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(of(0), of(1));
    of(0)
}

#[test]
fn the_stack_says_which_modes_were_chosen() {
    let Some(w) = support::world() else { return eprintln!("no cards here") };
    // one of three, and it names the card itself
    assert_eq!(modes(&w, "Izzet Charm", true, &["2 damage"]), ["Izzet Charm deals 2 damage to target creature."]);
    // the trigger of a permanent, and the permanent itself has none as a spell
    assert_eq!(modes(&w, "Knight of Autumn", false, &["gain 4 life"]), ["You gain 4 life."]);
    assert!(modes(&w, "Knight of Autumn", true, &["gain 4 life"]).is_empty());
    // several
    assert_eq!(
        modes(&w, "Cryptic Command", true, &["Tap all", "Draw a card"]),
        ["Tap all creatures your opponents control.", "Draw a card."]
    );
    // and a spell without modes has none
    assert!(modes(&w, "Divination", true, &[]).is_empty());
}
