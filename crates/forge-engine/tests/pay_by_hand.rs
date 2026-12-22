//! Paying mana by hand ([`Question::PayMana`], Java's `InputPayMana`): what is clicked is tapped, "Auto" pays the rest
//! as the engine finds, and "Cancel" takes the spell back with everything that was done to pay for it.

#[allow(dead_code, reason = "shared with the other tests")]
mod common;

use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;

use common::{ME, Position};
use forge_engine::PlayerId;
use forge_engine::decide::{Agent, Choice, Decision, PAY_AUTO, PAY_CANCEL, PAY_LIFE, Question};
use forge_engine::state::Game;

/// Casts one spell by name, once, and pays for it with `pay`: land names to tap one after the other, then perhaps
/// "Auto" or "Cancel". Passes otherwise.
struct Payer {
    spell: &'static str,
    cast: bool,
    pay: VecDeque<&'static str>,
    /// How often it was asked how to pay.
    asked: Rc<Cell<usize>>,
    /// Whether paying life was ever offered.
    life_offered: Rc<Cell<bool>>,
}

impl Agent for Payer {
    fn pays_by_hand(&mut self, _: &Game, _: PlayerId) -> bool {
        true
    }

    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let pass = || vec![d.choices.iter().position(|c| *c == Choice::Pass).unwrap_or(0)];
        match d.question {
            Question::Priority => {
                let cast = d.choices.iter().position(|c| matches!(c, Choice::Cast(id) if g.name(*id) == self.spell));
                match cast {
                    Some(i) if !self.cast => {
                        self.cast = true;
                        vec![i]
                    }
                    _ => pass(),
                }
            }
            Question::PayMana(_) => {
                self.asked.set(self.asked.get() + 1);
                let life = Choice::Text(PAY_LIFE.to_owned());
                self.life_offered.set(self.life_offered.get() || d.choices.contains(&life));
                let next = self.pay.pop_front().expect("asked to pay more than was planned");
                let word = |w: &str| d.choices.iter().position(|c| *c == Choice::Text(w.to_owned()));
                let land = d.choices.iter().position(|c| matches!(c, Choice::MakeMana(id, _) if g.name(*id) == next));
                vec![word(next).or(land).unwrap_or_else(|| panic!("{next} is not offered: {:?}", d.choices))]
            }
            _ => (0..d.min).collect(),
        }
    }
}

/// The other player, who only passes.
struct Passer;

impl Agent for Passer {
    fn decide(&mut self, _: &Game, d: &Decision) -> Vec<usize> {
        if d.question == Question::Priority {
            return vec![d.choices.iter().position(|c| *c == Choice::Pass).unwrap_or(0)];
        }
        (0..d.min).collect()
    }
}

/// Plays my turn with Grizzly Bears in hand and Forest, Forest and Mountain on the table, paying as `pay` says.
fn bears(pay: &[&'static str]) -> (Position, usize) {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Mountain"]);
    p.hand(ME, &["Grizzly Bears"]);
    let asked = Rc::new(Cell::new(0));
    let payer = Payer {
        spell: "Grizzly Bears",
        cast: false,
        pay: pay.iter().copied().collect(),
        asked: asked.clone(),
        life_offered: Default::default(),
    };
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(payer), Box::new(Passer)];
    let until = p.game.turn + 1;
    p.game.resume(&mut agents, until).expect("the turn is played");
    (p, asked.get())
}

fn tapped(p: &Position, name: &str) -> usize {
    p.game.battlefield.iter().filter(|id| p.game.name(**id) == name && p.game.card(**id).tapped).count()
}

fn bears_on_the_table(p: &Position) -> bool {
    p.board(ME).contains(&"Grizzly Bears")
}

#[test]
fn what_is_clicked_is_tapped() {
    // the Mountain for the generic mana, then a Forest for the green: one Forest stays untapped
    let (p, asked) = bears(&["Mountain", "Forest"]);
    assert!(bears_on_the_table(&p), "{}", p.log());
    assert_eq!((tapped(&p, "Mountain"), tapped(&p, "Forest")), (1, 1), "{}", p.log());
    // asked once for each land, and no more once it was paid
    assert_eq!(asked, 2);
}

#[test]
fn auto_pays_the_rest() {
    let (p, asked) = bears(&["Mountain", PAY_AUTO]);
    assert!(bears_on_the_table(&p), "{}", p.log());
    assert_eq!((tapped(&p, "Mountain"), tapped(&p, "Forest")), (1, 1), "{}", p.log());
    assert_eq!(asked, 2);
}

#[test]
fn cancel_takes_everything_back() {
    let (p, asked) = bears(&["Mountain", PAY_CANCEL]);
    assert!(!bears_on_the_table(&p), "{}", p.log());
    let bears = p.game.player(ME).hand.iter().any(|id| p.game.name(*id) == "Grizzly Bears");
    assert!(bears, "the spell is back in hand\n{}", p.log());
    // the Mountain that was tapped to pay is untapped again, and its mana is gone
    assert_eq!((tapped(&p, "Mountain"), tapped(&p, "Forest")), (0, 0), "{}", p.log());
    assert!(p.game.player(ME).pool.is_empty());
    assert_eq!(asked, 2);
}

/// Casts `spell` with `lands` on the table at `life`, paying as `pay` says. Gives the position and whether paying life
/// was offered.
fn phyrexian(spell: &'static str, lands: &[&str], life: i32, pay: &[&'static str]) -> (Position, bool) {
    let mut p = Position::new();
    p.field(ME, lands);
    p.field(ME, &["Grizzly Bears"]);
    p.hand(ME, &[spell]);
    p.game.player_mut(ME).life = life;
    let offered = Rc::new(Cell::new(false));
    let payer = Payer {
        spell,
        cast: false,
        pay: pay.iter().copied().collect(),
        asked: Rc::default(),
        life_offered: offered.clone(),
    };
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(payer), Box::new(Passer)];
    let until = p.game.turn + 1;
    p.game.resume(&mut agents, until).expect("the turn is played");
    (p, offered.get())
}

fn in_hand(p: &Position, name: &str) -> bool {
    p.game.player(ME).hand.iter().any(|id| p.game.name(*id) == name)
}

#[test]
fn life_pays_a_phyrexian_symbol() {
    let (p, _) = phyrexian("Gitaxian Probe", &["Island"], 20, &[PAY_LIFE]);
    assert!(!in_hand(&p, "Gitaxian Probe"), "{}", p.log());
    assert_eq!(p.life(ME), 18, "{}", p.log());
    assert_eq!(tapped(&p, "Island"), 0, "{}", p.log());
}

#[test]
fn life_and_mana_together() {
    // {1}{B/P}{B/P}: one symbol with life, the rest with two Swamps
    let (p, _) = phyrexian("Dismember", &["Swamp", "Swamp"], 20, &[PAY_LIFE, "Swamp", "Swamp"]);
    assert!(!in_hand(&p, "Dismember"), "{}", p.log());
    assert_eq!(p.life(ME), 18, "{}", p.log());
    assert_eq!(tapped(&p, "Swamp"), 2, "{}", p.log());
}

#[test]
fn life_twice_pays_both_symbols() {
    let (p, _) = phyrexian("Dismember", &["Swamp", "Swamp"], 20, &[PAY_LIFE, PAY_LIFE, "Swamp"]);
    assert!(!in_hand(&p, "Dismember"), "{}", p.log());
    assert_eq!(p.life(ME), 16, "{}", p.log());
    assert_eq!(tapped(&p, "Swamp"), 1, "{}", p.log());
}

#[test]
fn auto_keeps_the_life_chosen() {
    let (p, _) = phyrexian("Dismember", &["Swamp", "Swamp"], 20, &[PAY_LIFE, PAY_AUTO]);
    assert!(!in_hand(&p, "Dismember"), "{}", p.log());
    assert_eq!(p.life(ME), 18, "{}", p.log());
    assert_eq!(tapped(&p, "Swamp"), 2, "{}", p.log());
}

#[test]
fn cancel_after_life_loses_none() {
    let (p, _) = phyrexian("Dismember", &["Swamp"], 20, &[PAY_LIFE, PAY_CANCEL]);
    assert!(in_hand(&p, "Dismember"), "{}", p.log());
    assert_eq!(p.life(ME), 20, "{}", p.log());
}

#[test]
fn life_is_not_offered_when_it_is_too_low() {
    let (p, offered) = phyrexian("Gitaxian Probe", &["Island"], 1, &["Island"]);
    assert!(!offered, "{}", p.log());
    assert!(!in_hand(&p, "Gitaxian Probe"), "{}", p.log());
    assert_eq!(p.life(ME), 1, "{}", p.log());
    // and with 3 life it is offered for one symbol only: the second would leave -1
    let (p, offered) = phyrexian("Dismember", &["Swamp", "Swamp"], 3, &[PAY_LIFE, "Swamp", "Swamp"]);
    assert!(offered);
    assert_eq!(p.life(ME), 1, "{}", p.log());
}
