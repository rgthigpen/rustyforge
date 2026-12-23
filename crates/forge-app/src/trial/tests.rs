//! Trying an action shows what it will do, and nothing that its player may not know.

use std::sync::Arc;

use forge_cards::compile::compile;
use forge_cards::db::{CardDb, Entry};
use forge_cards::script::RawCard;
use forge_cards::types::TypeLists;
use forge_engine::decide::Choice;
use forge_engine::library::Library;
use forge_engine::rules::{CardRules, Phase, Zone};
use forge_engine::state::CardId;
use forge_engine::{Agent, Decision, Game, PlayerId, Question};
use serde_json::json;

use super::{is_tried, same, try_choice};
use crate::view::{ask, preview, trying};

const TYPES: &str = "[BasicTypes]\nMountain\n[CreatureTypes]\nBeast\n";

const SCRIPTS: &str = "\
Name:Mountain
ManaCost:no cost
Types:Basic Land Mountain
Oracle:

Name:Bolt Of Test
ManaCost:R
Types:Instant
A:SP$ DealDamage | ValidTgts$ Any | NumDmg$ 3 | SpellDescription$ CARDNAME deals 3 damage to any target.
Oracle:

Name:Spell Watcher
ManaCost:1 R
Types:Creature Beast
PT:2/1
T:Mode$ SpellCast | ValidCard$ Instant,Sorcery | ValidActivatingPlayer$ You | TriggerZones$ Battlefield | Execute$ TrigGain | TriggerDescription$ Whenever you cast an instant or sorcery spell, you gain 1 life.
SVar:TrigGain:DB$ GainLife | Defined$ You | LifeAmount$ 1
Oracle:

Name:Hidden Watcher
ManaCost:1 R
Types:Creature Beast
PT:2/1
T:Mode$ SpellCast | ValidCard$ Card | ValidActivatingPlayer$ Opponent | TriggerZones$ Hand | Execute$ TrigGain | TriggerDescription$ Whenever an opponent casts a spell, you gain 1 life.
SVar:TrigGain:DB$ GainLife | Defined$ You | LifeAmount$ 1
Oracle:

Name:Altar Of Test
ManaCost:1
Types:Artifact
A:AB$ GainLife | Cost$ Sac<1/Creature> | Defined$ You | LifeAmount$ 2 | SpellDescription$ You gain 2 life.
Oracle:

Name:Beast Of Test
ManaCost:1 R
Types:Creature Beast
PT:2/2
Oracle:
";

const ME: PlayerId = PlayerId(0);
const THEM: PlayerId = PlayerId(1);

fn library() -> Library {
    let types = TypeLists::parse(TYPES);
    let entries = SCRIPTS
        .split("\n\n")
        .map(|script| {
            let (raw, problems) = RawCard::parse(script);
            assert!(problems.is_empty(), "{problems:?}");
            let (card, problems) = compile(&raw, &types, |_| None);
            assert!(problems.is_empty(), "{problems:?}");
            Entry { path: std::path::PathBuf::new(), raw, card, problems, printed: Default::default() }
        })
        .collect();
    Library::of(CardDb::of(entries, types), Default::default())
}

fn rules(library: &Library, name: &str) -> Arc<CardRules> {
    library.find(name).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

/// My first main phase, with nothing anywhere yet.
fn game() -> Game {
    let library = library();
    let deck = vec![rules(&library, "Mountain"); 8];
    let mut game = Game::new(library, vec![("Me".into(), deck.clone()), ("Them".into(), deck)], 7, true);
    (game.turn, game.phase, game.active) = (3, Phase::Main1, ME);
    game
}

fn place(game: &mut Game, who: PlayerId, name: &str, zone: Zone) -> CardId {
    let rules = rules(&game.library, name);
    game.place(rules, who, zone)
}

/// Aims at the other player, and otherwise picks what it has to.
struct AtThem;

impl Agent for AtThem {
    fn decide(&mut self, _: &Game, d: &Decision) -> Vec<usize> {
        let them = d.choices.iter().position(|c| *c == Choice::Player(THEM));
        match (&d.question, them) {
            (Question::Target { .. }, Some(i)) => vec![i],
            _ => (0..d.min).collect(),
        }
    }
}

fn names(v: &serde_json::Value) -> String {
    v.to_string()
}

#[test]
fn a_spell_shows_the_lands_it_taps_its_target_and_what_it_triggers() {
    let mut game = game();
    let mountain = place(&mut game, ME, "Mountain", Zone::Battlefield);
    let other = place(&mut game, ME, "Mountain", Zone::Battlefield);
    let watcher = place(&mut game, ME, "Spell Watcher", Zone::Battlefield);
    let bolt = place(&mut game, ME, "Bolt Of Test", Zone::Hand);
    let cast = Choice::Cast(bolt);
    assert!(is_tried(&cast));
    assert!(!is_tried(&Choice::MakeMana(mountain, 0)));
    let (copy, done) = try_choice(&game, ME, &cast, Box::new(AtThem), 1).expect("tried");
    assert!(done);
    let seen = preview(&game, &copy, ME, &cast);
    assert_eq!(seen["kind"], "cast");
    assert_eq!(seen["card"], bolt.0);
    // one of the two Mountains
    let tapped = seen["tapped"].as_array().expect("a list");
    assert_eq!(tapped.len(), 1, "{seen}");
    assert!(tapped[0] == mountain.0 || tapped[0] == other.0);
    assert_eq!(seen["item"]["card"]["name"], "Bolt Of Test");
    assert_eq!(seen["item"]["targets"], json!([{ "player": 1 }]));
    assert_eq!(seen["triggers"][0]["card"], watcher.0);
    assert_eq!(seen["triggers"][0]["n"], 1);
    // on the stack of the copy too, what it targets is drawn
    let stack = &crate::view::board(&copy, ME, None)["stack"];
    assert_eq!(stack[0]["targets"], json!([{ "player": 1 }]), "{stack}");
    // nothing resolved, and the game itself is as it was
    assert_eq!(seen["life"], json!([]));
    assert!(game.stack.is_empty() && !game.card(mountain).tapped && game.card(bolt).zone == Zone::Hand);
}

#[test]
fn what_triggers_unseen_stays_unseen() {
    let mut game = game();
    place(&mut game, ME, "Mountain", Zone::Battlefield);
    let hidden = place(&mut game, THEM, "Hidden Watcher", Zone::Hand);
    let bolt = place(&mut game, ME, "Bolt Of Test", Zone::Hand);
    let cast = Choice::Cast(bolt);
    let (copy, _) = try_choice(&game, ME, &cast, Box::new(AtThem), 1).expect("tried");
    let triggered = copy.stack.iter().any(|i| i.trigger.is_some() && i.ctx.source.obj.id == hidden);
    assert!(triggered, "the card in their hand triggers, so this test means something");
    let mine = names(&preview(&game, &copy, ME, &cast));
    assert!(!mine.contains("Hidden Watcher"), "{mine}");
    assert!(!mine.contains(&format!("\"card\":{}", hidden.0)), "{mine}");
}

#[test]
fn a_cost_shows_what_it_uses_up() {
    let mut game = game();
    let altar = place(&mut game, ME, "Altar Of Test", Zone::Battlefield);
    let beast = place(&mut game, ME, "Beast Of Test", Zone::Battlefield);
    let use_it = Choice::Activate(altar, 0);
    let (copy, done) = try_choice(&game, ME, &use_it, Box::new(AtThem), 1).expect("tried");
    assert!(done);
    let seen = preview(&game, &copy, ME, &use_it);
    assert_eq!(seen["used"], json!([beast.0]), "{seen}");
    assert_eq!(seen["item"]["spell"], false);
    assert_eq!(seen["item"]["card"]["name"], "Altar Of Test");
}

#[test]
fn what_cannot_be_paid_is_not_done() {
    let mut game = game();
    let bolt = place(&mut game, ME, "Bolt Of Test", Zone::Hand);
    let (_, done) = try_choice(&game, ME, &Choice::Cast(bolt), Box::new(AtThem), 1).expect("tried");
    assert!(!done);
}

#[test]
fn every_card_is_a_choice_of_its_own_with_its_way() {
    let mut game = game();
    place(&mut game, ME, "Mountain", Zone::Battlefield);
    let one = place(&mut game, ME, "Bolt Of Test", Zone::Hand);
    let two = place(&mut game, ME, "Bolt Of Test", Zone::Hand);
    let choices = game.priority_choices(ME, true);
    let d = Decision { player: ME, question: Question::Priority, source: None, choices, min: 1, max: 1, about: None };
    let asked = ask(&game, &d, None);
    let list = asked["choices"].as_array().expect("a list");
    let of = |id: CardId| list.iter().find(|c| c["card"] == id.0 && c["kind"] == "cast").cloned().expect("offered");
    assert_eq!(of(one)["way"], "Cast {R}");
    // the panel shows one word for both
    assert!(of(one).get("same").is_none() && of(two)["same"] == true, "{asked}");
    let mana = list.iter().find(|c| c["kind"] == "mana").expect("mana is offered");
    assert_eq!(mana["way"], "Add {R}", "{mana}");
    assert!(same(&d, &d.clone()));
}

#[test]
fn what_is_tried_names_its_card_and_aims() {
    let mut game = game();
    let bolt = place(&mut game, ME, "Bolt Of Test", Zone::Hand);
    let them = trying(&game, ME, &Choice::Cast(bolt), &[Choice::Player(THEM)]);
    assert_eq!(them["card"]["name"], "Bolt Of Test");
    assert_eq!(them["aims"], json!([{ "player": 1 }]));
    // what the other player sees of it while it is chosen: not the card in my hand
    let hidden = names(&trying(&game, THEM, &Choice::Cast(bolt), &[]));
    assert!(!hidden.contains("Bolt Of Test"), "{hidden}");
}

#[test]
fn a_mode_says_the_name_of_its_card_and_not_cardname() {
    let mut game = game();
    let beast = place(&mut game, ME, "Beast Of Test", Zone::Battlefield);
    let modes = ["Put two +1/+1 counters on CARDNAME.", "NICKNAME gains flying."];
    let choices = modes.iter().map(|t| Choice::Mode((*t).to_owned())).collect();
    let d =
        Decision { player: ME, question: Question::Mode, source: Some(beast), choices, min: 1, max: 1, about: None };
    let seen = ask(&game, &d, None);
    assert_eq!(seen["choices"][0]["text"], "Put two +1/+1 counters on Beast Of Test.", "{seen}");
    assert_eq!(seen["choices"][1]["text"], "Beast gains flying.", "{seen}");
}

#[test]
fn what_resolves_is_sent_with_the_question() {
    let mut game = game();
    place(&mut game, ME, "Mountain", Zone::Battlefield);
    let bolt = place(&mut game, ME, "Bolt Of Test", Zone::Hand);
    let (mut copy, _) = try_choice(&game, ME, &Choice::Cast(bolt), Box::new(AtThem), 1).expect("tried");
    assert!(crate::view::board(&copy, ME, None).get("resolving").is_none());
    // it has left the stack, and is being resolved
    let item = copy.stack.pop().expect("on the stack");
    copy.resolving_item = Some(Arc::new(item));
    let board = crate::view::board(&copy, ME, None);
    assert_eq!(board["stack"], json!([]));
    assert_eq!(board["resolving"]["card"]["name"], "Bolt Of Test", "{board}");
    assert_eq!(board["resolving"]["targets"], json!([{ "player": 1 }]), "{board}");
}
