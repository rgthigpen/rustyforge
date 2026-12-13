//! Cards that their owner has outside the game.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::Zone;
use forge_engine::state::Reign;

/// I have these lands.
fn with(lands: &[&str]) -> Position {
    let mut p = Position::new();
    p.field(ME, lands);
    p
}

const RED: [&str; 2] = ["Mountain"; 2];

#[test]
fn a_wish_finds_a_card_of_its_kind_outside_the_game() {
    let mut p = with(&RED);
    let outside = p.put(ME, Zone::Sideboard, &["Grizzly Bears", "Divination"]);
    let theirs = p.put(YOU, Zone::Sideboard, &["Divination"]);
    let wish = p.hand(ME, &["Burning Wish"])[0];
    p.moves(ME, &["cast Burning Wish", "Divination"]);
    p.run(1);
    assert_eq!(p.zone(outside[1]), Zone::Hand, "{}", p.log());
    assert_eq!((p.zone(outside[0]), p.zone(theirs[0])), (Zone::Sideboard, Zone::Sideboard));
    assert_eq!(p.zone(wish), Zone::Exile);
}

/// Java: `ChangeZoneEffect` takes the sideboard away from the places to search if the player is controlled.
#[test]
fn who_is_controlled_finds_nothing_outside_the_game() {
    let mut p = with(&RED);
    let outside = p.put(ME, Zone::Sideboard, &["Divination"])[0];
    p.hand(ME, &["Burning Wish"]);
    p.game.player_mut(ME).reigns.push(Reign { by: YOU, begun: false, combat: false });
    p.moves(YOU, &["cast Burning Wish"]);
    p.run(1);
    assert_eq!(p.zone(outside), Zone::Sideboard, "{}", p.log());
}

#[test]
fn some_look_in_exile_as_well() {
    for zone in [Zone::Sideboard, Zone::Exile] {
        let mut p = with(&["Island", "Island", "Island"]);
        let eldrazi = p.put(ME, zone, &["Eldrazi Devastator"])[0];
        p.hand(ME, &["Coax from the Blind Eternities"]);
        p.moves(ME, &["cast Coax from the Blind Eternities", "Eldrazi Devastator"]);
        p.run(1);
        assert_eq!(p.zone(eldrazi), Zone::Hand, "{}", p.log());
    }
}

#[test]
fn it_finds_a_card_by_its_name() {
    let mut p = with(&["Plains", "Plains", "Plains", "Plains"]);
    let outside = p.put(ME, Zone::Sideboard, &["Grizzly Bears", "Legion Angel"]);
    p.hand(ME, &["Legion Angel"]);
    p.moves(ME, &["cast Legion Angel", "yes", "Legion Angel"]);
    p.run(1);
    assert_eq!(p.zone(outside[1]), Zone::Hand, "{}", p.log());
}

#[test]
fn cards_outside_the_game_can_be_counted() {
    let mut p = with(&[]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let carapace = p.field(ME, &["Cardboard Carapace"])[0];
    p.put(ME, Zone::Sideboard, &["Cardboard Carapace", "Cardboard Carapace", "Divination"]);
    p.game.card_mut(carapace).attached_to = Some(bears);
    p.game.refresh();
    assert_eq!(p.game.card(bears).now.power, 4);
}

#[test]
fn a_card_can_be_exchanged_with_one_outside_the_game() {
    let mut p = with(&[]);
    let angel = p.put(ME, Zone::Sideboard, &["Serra Angel"])[0];
    let shock = p.hand(ME, &["Shock"])[0];
    p.field(ME, &["Plains", "Plains", "Plains", "Plains", "Plains", "Plains"]);
    p.hand(ME, &["Wizened Arbiter"]);
    p.moves(ME, &["cast Wizened Arbiter", "Serra Angel", "Shock"]);
    p.run(1);
    assert_eq!((p.zone(angel), p.zone(shock)), (Zone::Hand, Zone::Sideboard), "{}", p.log());
}

#[test]
fn a_card_can_be_played_from_outside_the_game() {
    let mut p = with(&["Forest", "Forest", "Forest"]);
    let plains = p.put(ME, Zone::Sideboard, &["Plains", "Plains"]);
    p.field(ME, &["Frontier Explorer"]);
    p.moves(ME, &["use Frontier Explorer", "play Plains"]);
    p.run(1);
    let there = plains.iter().filter(|id| p.zone(**id) == Zone::Battlefield).count();
    assert_eq!(there, 1, "{}", p.log());
}

#[test]
fn their_cards_outside_the_game_can_be_cast() {
    let mut p = with(&["Island"; 6]);
    let bears = p.put(YOU, Zone::Sideboard, &["Grizzly Bears"])[0];
    p.hand(ME, &["Command the Chaff"]);
    p.moves(ME, &["cast Command the Chaff", "then cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.game.card(bears).controller, ME);
}

/// Java: `Player.learnLesson`.
#[test]
fn learning_can_bring_a_lesson_from_outside_the_game() {
    let mut p = with(&["Mountain"]);
    let outside = p.put(ME, Zone::Sideboard, &["Divination", "Environmental Sciences"]);
    let shock = p.hand(ME, &["Shock", "Shock"])[1];
    p.field(ME, &["Eyetwitch"]);
    p.moves(ME, &["cast Shock", "Eyetwitch", "Environmental Sciences"]);
    p.run(1);
    assert_eq!(p.zone(outside[1]), Zone::Hand, "{}", p.log());
    assert_eq!((p.zone(outside[0]), p.zone(shock)), (Zone::Sideboard, Zone::Hand));
}

// --- abilities used from exile and from the command zone ---

/// Java: `ActivationZone$`.
#[test]
fn abilities_can_be_used_from_exile() {
    let mut p = with(&["Swamp", "Swamp", "Swamp", "Swamp", "Swamp"]);
    let elemental = p.put(ME, Zone::Exile, &["Torrent Elemental"])[0];
    p.moves(ME, &["use Torrent Elemental"]);
    p.run(1);
    assert_eq!(p.zone(elemental), Zone::Battlefield, "{}", p.log());
    assert!(p.game.card(elemental).tapped);
}

#[test]
fn a_suspended_card_can_lose_counters_earlier() {
    let mut p = with(&["Mountain", "Mountain"]);
    let gargadon = p.hand(ME, &["Greater Gargadon"])[0];
    p.moves(ME, &["special Suspend Greater Gargadon", "use Greater Gargadon", "Mountain"]);
    p.run(1);
    assert_eq!(p.zone(gargadon), Zone::Exile, "{}", p.log());
    assert_eq!(p.game.card(gargadon).counters.iter().map(|(_, n)| n).sum::<i32>(), 9, "{}", p.log());
}

#[test]
fn a_commander_can_be_put_onto_the_battlefield_by_its_ability() {
    let mut p = with(&["Forest", "Plains", "Island", "Island"]);
    let rules = p.field(YOU, &["Derevi, Empyrial Tactician"])[0];
    let rules = p.game.card(rules).whole.clone();
    p.game.add_commanders(ME, vec![rules]);
    let derevi = p.game.player(ME).commanders[0];
    p.moves(ME, &["use Derevi, Empyrial Tactician", "no"]);
    p.run(1);
    assert_eq!(p.zone(derevi), Zone::Battlefield, "{}", p.log());
}

/// The effect makes mana for life, as often as its owner likes.
#[test]
fn an_effect_can_make_mana() {
    let mut p = with(&["Forest", "Forest", "Forest", "Forest"]);
    p.hand(ME, &["Channel", "Craw Wurm"]);
    p.moves(ME, &["cast Channel", "cast Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(ME), 16, "{}", p.log());
    assert!(p.board(ME).contains(&"Craw Wurm"));
}

#[test]
fn an_effect_can_have_an_ability_about_what_it_remembers() {
    let mut p = with(&["Plains", "Plains", "Plains"]);
    p.field(YOU, &["Mountain"]);
    p.hand(ME, &["Guardian Angel"]);
    p.hand(YOU, &["Lightning Bolt"]);
    p.moves(ME, &["cast Guardian Angel", "0", "me", "use Guardian Angel's Effect", "use Guardian Angel's Effect"]);
    p.moves(YOU, &["main2", "cast Lightning Bolt", "me"]);
    p.run(1);
    assert_eq!(p.life(ME), 19, "{}", p.log());
}

/// The card in exile gains an ability that makes copies of itself to cast.
#[test]
fn a_card_in_exile_can_gain_an_ability() {
    let mut p = with(&["Mountain", "Mountain", "Mountain", "Mountain"]);
    let bolt = p.put(ME, Zone::Library, &["Lightning Bolt"])[0];
    let q = p.hand(ME, &["Q, Stacking the Deck", "Forest"])[0];
    p.moves(ME, &["cast Q, Stacking the Deck", "use Lightning Bolt", "then cast Lightning Bolt", "you"]);
    p.run(1);
    assert_eq!(p.zone(q), Zone::Battlefield);
    assert_eq!(p.zone(bolt), Zone::Exile, "{}", p.log());
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}
