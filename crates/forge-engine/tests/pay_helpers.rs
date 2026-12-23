//! Convoke, improvise and delve paid by hand ([`Question::Convoke`] and the others, Java's
//! `chooseCardsForConvokeOrImprovise` and `chooseCardsToDelve`): the player is asked which cards to tap or exile before
//! any mana is paid, and Cancel gives everything back.

#[allow(dead_code, reason = "shared with the other tests")]
mod common;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use common::{ME, Position};
use forge_engine::PlayerId;
use forge_engine::decide::{Agent, Choice, Decision, PAY_CANCEL, Question};
use forge_engine::rules::Zone;
use forge_engine::state::Game;

/// Casts one spell by name, once. Takes the first `helpers` cards that it is asked to tap or exile, then pays with the
/// lands (or "Cancel") that `pay` names.
struct Payer {
    spell: &'static str,
    cast: bool,
    helpers: usize,
    pay: VecDeque<&'static str>,
    /// The questions about helping, as they were asked.
    asked: Rc<RefCell<Vec<String>>>,
}

impl Agent for Payer {
    fn pays_by_hand(&mut self, _: &Game, _: PlayerId) -> bool {
        true
    }

    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        match d.question {
            Question::Priority => {
                let cast = d.choices.iter().position(|c| matches!(c, Choice::Cast(id) if g.name(*id) == self.spell));
                match cast {
                    Some(i) if !self.cast => {
                        self.cast = true;
                        vec![i]
                    }
                    _ => vec![d.choices.iter().position(|c| *c == Choice::Pass).unwrap_or(0)],
                }
            }
            Question::Convoke(_) | Question::Improvise(_) | Question::Delve(_) => {
                self.asked.borrow_mut().push(format!("{:?}", d.question).split('(').next().unwrap().to_owned());
                (0..self.helpers.min(d.max)).collect()
            }
            Question::PayMana(_) => {
                let next = self.pay.pop_front().expect("asked to pay more than was planned");
                let word = d.choices.iter().position(|c| *c == Choice::Text(next.to_owned()));
                let land = d.choices.iter().position(|c| matches!(c, Choice::MakeMana(id, _) if g.name(*id) == next));
                vec![word.or(land).unwrap_or_else(|| panic!("{next} is not offered: {:?}", d.choices))]
            }
            _ => (0..d.min).collect(),
        }
    }
}

struct Passer;

impl Agent for Passer {
    fn decide(&mut self, _: &Game, d: &Decision) -> Vec<usize> {
        if d.question == Question::Priority {
            return vec![d.choices.iter().position(|c| *c == Choice::Pass).unwrap_or(0)];
        }
        (0..d.min).collect()
    }
}

/// Plays my turn with `spell` in hand, `field` on the table and `grave` in the graveyard.
fn cast(
    spell: &'static str,
    field: &[&str],
    grave: &[&str],
    helpers: usize,
    pay: &[&'static str],
) -> (Position, Vec<String>) {
    let mut p = Position::new();
    p.field(ME, field);
    p.put(ME, Zone::Graveyard, grave);
    p.hand(ME, &[spell]);
    let asked = Rc::new(RefCell::new(Vec::new()));
    let payer = Payer { spell, cast: false, helpers, pay: pay.iter().copied().collect(), asked: asked.clone() };
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(payer), Box::new(Passer)];
    let until = p.game.turn + 1;
    p.game.resume(&mut agents, until).expect("the turn is played");
    let asked = asked.borrow().clone();
    (p, asked)
}

fn tapped(p: &Position, name: &str) -> usize {
    p.game.battlefield.iter().filter(|id| p.game.name(**id) == name && p.game.card(**id).tapped).count()
}

fn in_hand(p: &Position, name: &str) -> bool {
    p.game.player(ME).hand.iter().any(|id| p.game.name(*id) == name)
}

fn wurm_lands(forests: usize, mountains: usize) -> Vec<&'static str> {
    let mut out = vec!["Grizzly Bears", "Grizzly Bears"];
    out.extend(std::iter::repeat_n("Forest", forests));
    out.extend(std::iter::repeat_n("Mountain", mountains));
    out
}

#[test]
fn convoke_taps_the_creatures_chosen() {
    // {5}{G}{G}: two green creatures pay the two green symbols, five Mountains the rest
    let field = wurm_lands(0, 5);
    let (p, asked) = cast("Siege Wurm", &field, &[], 2, &["Mountain"; 5]);
    assert!(p.board(ME).contains(&"Siege Wurm"), "{}", p.log());
    assert_eq!((tapped(&p, "Grizzly Bears"), tapped(&p, "Mountain")), (2, 5), "{}", p.log());
    assert_eq!(asked, ["Convoke"]);
}

#[test]
fn convoke_partly_with_creatures_and_partly_with_lands() {
    // one Bears pays {G}, a Forest the other, and five Mountains the generic mana
    let field = wurm_lands(1, 5);
    let pay = ["Forest", "Mountain", "Mountain", "Mountain", "Mountain", "Mountain"];
    let (p, _) = cast("Siege Wurm", &field, &[], 1, &pay);
    assert!(p.board(ME).contains(&"Siege Wurm"), "{}", p.log());
    assert_eq!((tapped(&p, "Grizzly Bears"), tapped(&p, "Forest"), tapped(&p, "Mountain")), (1, 1, 5), "{}", p.log());
}

#[test]
fn convoke_with_none_chosen_taps_none() {
    let field = wurm_lands(2, 5);
    let pay = ["Forest", "Forest", "Mountain", "Mountain", "Mountain", "Mountain", "Mountain"];
    let (p, asked) = cast("Siege Wurm", &field, &[], 0, &pay);
    assert!(p.board(ME).contains(&"Siege Wurm"), "{}", p.log());
    assert_eq!((tapped(&p, "Grizzly Bears"), tapped(&p, "Forest")), (0, 2), "{}", p.log());
    assert_eq!(asked, ["Convoke"]);
}

#[test]
fn cancel_gives_the_creatures_back() {
    let field = wurm_lands(0, 5);
    let (p, _) = cast("Siege Wurm", &field, &[], 2, &[PAY_CANCEL]);
    assert!(in_hand(&p, "Siege Wurm"), "{}", p.log());
    assert_eq!(tapped(&p, "Grizzly Bears"), 0, "{}", p.log());
}

#[test]
fn improvise_taps_the_artifacts_chosen() {
    // {5}: one artifact and four Mountains
    let field = ["Sol Ring", "Mountain", "Mountain", "Mountain", "Mountain"];
    let (p, asked) = cast("Arc Reactor", &field, &[], 1, &["Mountain"; 4]);
    assert!(p.board(ME).contains(&"Arc Reactor"), "{}", p.log());
    assert_eq!((tapped(&p, "Sol Ring"), tapped(&p, "Mountain")), (1, 4), "{}", p.log());
    assert_eq!(asked, ["Improvise"]);
}

#[test]
fn delve_exiles_the_cards_chosen() {
    // {6}{B}: three cards from the graveyard, a Swamp and three Mountains
    let grave = ["Grizzly Bears", "Grizzly Bears", "Grizzly Bears"];
    let field = ["Swamp", "Mountain", "Mountain", "Mountain"];
    let (p, asked) = cast("Gurmag Angler", &field, &grave, 3, &["Swamp", "Mountain", "Mountain", "Mountain"]);
    assert!(p.board(ME).contains(&"Gurmag Angler"), "{}", p.log());
    assert_eq!(p.game.player(ME).graveyard.len(), 0, "{}", p.log());
    assert_eq!(p.game.player(ME).exile.len(), 3, "{}", p.log());
    assert_eq!(asked, ["Delve"]);
}
