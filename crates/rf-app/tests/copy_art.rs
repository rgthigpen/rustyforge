//! Copies of one card in different printings: each copy shows its own, to those who may see the card, and nothing of
//! a printing comes with a card that is hidden.

mod support;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use rf_app::decks::Deck;
use rf_app::formats::Kind;
use rf_app::online::table::Spy;
use rf_app::setup;
use rf_app::view::{self, Viewer};
use rf_app::world::World;
use rf_engine::rules::{Face, Zone};
use rf_engine::state::CardId;
use rf_engine::{Game, PlayerId};
use serde_json::Value;
use support::*;

const BOLT: &str = "Lightning Bolt";
const ANN: &str =
    "[metadata]\nName=Ann\n[Main]\n1 Lightning Bolt|TLE\n1 Lightning Bolt|FCA\n2 Lightning Bolt|MSC\n56 Mountain\n";
const BO: &str = "[metadata]\nName=Bo\n[Main]\n4 Lightning Bolt|M10\n56 Mountain\n";

fn pics(codes: &[&str]) -> Vec<String> {
    codes.iter().map(|set| format!("c|{BOLT}||{set}|")).collect()
}

fn sorted(mut list: Vec<String>) -> Vec<String> {
    list.sort();
    list
}

fn game(world: &World) -> (Game, view::Arts) {
    let decks = [Deck::parse(ANN, "Ann"), Deck::parse(BO, "Bo")];
    let players = vec![("Ann".to_owned(), decks[0].clone()), ("Bo".to_owned(), decks[1].clone())];
    let game = setup::keyed_game(&world.library, Kind::Duel, players, &world.cards, false, false, [3; 32]);
    let game = game.expect("a game");
    let arts = view::arts(&game, &decks);
    (game, arts)
}

fn bolts(game: &Game, owner: u8) -> Vec<CardId> {
    let is = |id: &CardId| game.card(*id).owner == PlayerId(owner) && game.card(*id).whole.name == BOLT;
    (0..game.cards.len() as u32).map(CardId).filter(is).collect()
}

fn put(game: &mut Game, id: CardId, zone: Zone) {
    let owner = game.card(id).owner;
    let player = game.player_mut(owner);
    player.library.retain(|c| *c != id);
    player.hand.retain(|c| *c != id);
    player.graveyard.retain(|c| *c != id);
    match zone {
        Zone::Hand => player.hand.push(id),
        Zone::Graveyard => player.graveyard.push(id),
        Zone::Battlefield => game.battlefield.push(id),
        _ => panic!("not here"),
    }
    game.card_mut(id).zone = zone;
}

/// The pictures of the cards in a list of the board of this player.
fn images(board: &Value, player: usize, list: &str) -> Vec<String> {
    let cards = board["players"][player][list].as_array().expect("cards");
    sorted(cards.iter().filter_map(|c| c["img"].as_str().map(str::to_owned)).collect())
}

#[test]
fn every_copy_shows_its_own_printing_to_both_players() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let (mut game, arts) = game(&world);
    for id in bolts(&game, 0).into_iter().chain(bolts(&game, 1)) {
        put(&mut game, id, Zone::Graveyard);
    }
    for me in [0, 1] {
        for viewer in [Viewer::local(PlayerId(me), arts.clone()), Viewer::online(PlayerId(me), arts.clone())] {
            let mut viewer = viewer;
            viewer.observe(&game);
            let board = viewer.board(&game, None);
            assert_eq!(images(&board, 0, "graveyard"), sorted(pics(&["TLE", "FCA", "MSC", "MSC"])));
            assert_eq!(images(&board, 1, "graveyard"), pics(&["M10"; 4]));
        }
    }
}

/// A game that is begun anew, as to take an answer back, gives every card the printing it had.
#[test]
fn the_same_card_keeps_its_printing_when_the_game_is_played_again() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let (first, second) = (game(&world), game(&world));
    let shown = |(mut game, arts): (Game, view::Arts)| {
        for id in bolts(&game, 0) {
            put(&mut game, id, Zone::Graveyard);
        }
        Viewer::local(PlayerId(0), arts).board(&game, None)["players"][0]["graveyard"].clone()
    };
    assert_eq!(shown(first), shown(second));
}

#[test]
fn a_hidden_card_shows_nothing_of_its_printing() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let (mut game, arts) = game(&world);
    let mine = bolts(&game, 0);
    put(&mut game, mine[0], Zone::Hand);
    put(&mut game, mine[1], Zone::Battlefield);
    game.card_mut(mine[1]).face = Face::FaceDown;
    let theirs = Viewer::online(PlayerId(1), arts.clone()).board(&game, None).to_string();
    // the rest of them are in the library
    for set in ["TLE", "FCA", "MSC"] {
        assert!(!theirs.contains(&format!("|{set}|")), "{set} in {theirs}");
    }
    let own = Viewer::online(PlayerId(0), arts).board(&game, None);
    assert_eq!(images(&own, 0, "hand_cards").len(), 1);
    assert!(images(&own, 0, "battlefield")[0].matches('|').count() == 4);
}

/// Looks at the pictures of the graveyards in every message: a card keeps one picture for the whole game.
#[derive(Default)]
struct Graves {
    seen: Mutex<HashMap<(u8, u32), String>>,
    bad: Mutex<Vec<String>>,
}

impl Spy for Graves {
    fn sent(&self, _seat: usize, game: &Game, message: &Value, _kind: &str) {
        let board = if message["board"].is_object() { &message["board"] } else { &message["view"] };
        for p in game.player_ids() {
            let Some(list) = board["players"][usize::from(p.0)]["graveyard"].as_array() else { continue };
            for (card, id) in list.iter().zip(&game.player(p).graveyard) {
                if game.card(*id).whole.name != BOLT {
                    continue;
                }
                let img = card["img"].as_str().unwrap_or_default().to_owned();
                let was = self.seen.lock().unwrap().insert((p.0, id.0), img.clone());
                if was.is_some_and(|was| was != img) {
                    self.bad.lock().unwrap().push(format!("card {} changed to {img}", id.0));
                }
            }
        }
    }
}

#[test]
fn online_each_copy_keeps_its_printing_through_a_game_with_answers_taken_back() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let graves = Arc::new(Graves::default());
    let mut cfg = config(Kind::Duel, 2, &[], 1, Some(graves.clone()));
    cfg.key = Some([5; 32]);
    let (reports, _server) = play(
        &world,
        cfg,
        &["Ann", "Bo"],
        5,
        |i, o| {
            o.deck = [ANN, BO][i].to_owned();
            o.undo_every = (i == 0).then_some(7);
        },
        |_, _| {},
    );
    let ended: Vec<&str> = reports.iter().map(|r| r.ended.as_str()).collect();
    assert_eq!(ended, ["the match is over"; 2]);
    assert!(reports[0].undos > 0);
    assert_eq!(*graves.bad.lock().unwrap(), Vec::<String>::new());
    // of each player, no printing on more cards than the deck has of it
    let seen = graves.seen.lock().unwrap();
    assert!(!seen.is_empty());
    let mut counts: BTreeMap<(u8, &str), usize> = BTreeMap::new();
    for ((p, _), img) in seen.iter() {
        *counts.entry((*p, img)).or_default() += 1;
    }
    for ((p, img), n) in counts {
        let most = match (p, img.split('|').nth(3)) {
            (0, Some("TLE" | "FCA")) => 1,
            (0, Some("MSC")) => 2,
            (1, Some("M10")) => 4,
            _ => 0,
        };
        assert!(n <= most, "player {p}: {n} of {img}");
    }
}
