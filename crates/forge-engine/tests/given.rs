//! Keywords with parts that depend on the card that gives them, and what else only one or two cards give.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, Told, YOU};
use forge_cards::editions::{Border, Printed};
use forge_engine::PlayerId;
use forge_engine::rules::{CounterKind, Zone};
use forge_engine::state::CardId;

fn with(land: &str, n: usize, cards: &[&str]) -> Position {
    let mut p = Position::new();
    p.field(ME, &vec![land; n]);
    p.field(ME, cards);
    p
}

fn find(p: &Position, name: &str) -> CardId {
    let found = p.game.battlefield.iter().find(|id| p.game.name(**id) == name);
    *found.unwrap_or_else(|| panic!("no {name}\n{}", p.log()))
}

/// An Aura or Equipment that is attached from the beginning.
fn attached(p: &mut Position, who: PlayerId, what: &str, to: CardId) -> CardId {
    let id = p.field(who, &[what])[0];
    p.game.card_mut(id).attached_to = Some(to);
    id
}

// --- protection ---

#[test]
fn protection_from_the_colors_you_have() {
    let mut p = with("Forest", 0, &["Grizzly Bears"]);
    let bears = find(&p, "Grizzly Bears");
    attached(&mut p, ME, "Pledge of Loyalty", bears);
    let theirs = p.field(YOU, &["Hill Giant", "Serra Angel", "Llanowar Elves"]);
    p.game.refresh();
    // white because of the Aura, which stays, and green because of the creature
    let safe: Vec<_> = theirs.iter().map(|id| p.game.is_guarded_from(bears, *id)).collect();
    assert_eq!(safe, [false, true, true]);
    p.run(1);
    assert!(p.board(ME).contains(&"Pledge of Loyalty"), "{}", p.log());
}

#[test]
fn protection_from_all_but_one_number() {
    let mut p = with("Forest", 0, &["Haktos the Unscarred"]);
    let haktos = find(&p, "Haktos the Unscarred");
    let theirs = p.field(YOU, &["Grizzly Bears", "Hill Giant"]);
    p.game.card_mut(haktos).chosen.number = Some(2);
    p.game.refresh();
    let safe: Vec<_> = theirs.iter().map(|id| p.game.is_guarded_from(haktos, *id)).collect();
    assert_eq!(safe, [false, true]);
}

fn bears_are_blocked(rescued: bool) -> Position {
    let mut p = with("Forest", 0, &["Cliffside Rescuer", "Grizzly Bears"]);
    p.field(YOU, &["Hill Giant"]);
    if rescued {
        p.moves(ME, &["use Cliffside Rescuer", "Grizzly Bears"]);
    }
    p.moves(ME, &["attack Grizzly Bears"]);
    p.moves(YOU, &["Hill Giant blocks Grizzly Bears"]);
    p.run(1);
    p
}

#[test]
fn protection_from_opponents_is_not_there_before() {
    assert_eq!(bears_are_blocked(false).life(YOU), 20);
}

#[test]
#[should_panic(expected = "never happened")]
fn protection_from_opponents_of_who_gave_it() {
    bears_are_blocked(true);
}

#[test]
fn protection_from_colors_of_nobodys_commander() {
    // without a commander there are no such colors
    let mut p = with("Forest", 0, &["Grizzly Bears"]);
    let bears = find(&p, "Grizzly Bears");
    attached(&mut p, ME, "Commander's Plate", bears);
    let giant = p.field(YOU, &["Hill Giant", "Llanowar Elves"]);
    p.game.refresh();
    assert!(!p.game.is_guarded_from(bears, giant[0]));
    let mine = p.put(ME, Zone::Command, &["Llanowar Elves"])[0];
    p.game.make_commander(mine);
    p.game.refresh();
    let safe: Vec<_> = giant.iter().map(|id| p.game.is_guarded_from(bears, *id)).collect();
    assert_eq!(safe, [true, false]);
}

#[test]
fn an_aura_of_the_same_player_stays() {
    for (who, stays) in [(ME, true), (YOU, false)] {
        let mut p = with("Forest", 0, &["Grizzly Bears"]);
        let bears = find(&p, "Grizzly Bears");
        let strength = attached(&mut p, who, "Holy Strength", bears);
        let blessing = attached(&mut p, ME, "Benevolent Blessing", bears);
        // white
        p.game.card_mut(blessing).chosen.colors = Some(forge_cards::mana::Colors::WHITE);
        p.run(1);
        assert_eq!(p.zone(strength) == Zone::Battlefield, stays, "{}", p.log());
        assert_eq!(p.zone(blessing), Zone::Battlefield, "{}", p.log());
    }
}

#[test]
fn players_are_protected_too() {
    let mut p = with("Forest", 0, &["Runed Halo"]);
    let halo = find(&p, "Runed Halo");
    p.game.card_mut(halo).chosen.names = vec!["Hill Giant".to_owned()];
    p.field(YOU, &["Hill Giant", "Grizzly Bears"]);
    p.moves(YOU, &["attack Hill Giant", "attack Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.life(ME), 18, "{}", p.log());

    let mut p = with("Forest", 0, &["Gor Muldrak, Amphinologist"]);
    p.field(YOU, &["Amphin Cutthroat", "Grizzly Bears"]);
    p.moves(YOU, &["attack Amphin Cutthroat", "attack Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.life(ME), 18, "{}", p.log());
}

#[test]
fn protection_for_a_turn_from_a_chosen_color() {
    let mut p = with("Plains", 4, &[]);
    p.field(YOU, &["Hill Giant", "Grizzly Bears"]);
    p.hand(ME, &["Seht's Tiger"]);
    p.moves(YOU, &["attack Hill Giant", "attack Grizzly Bears"]);
    p.moves(ME, &["declareblockers", "cast Seht's Tiger", "then red"]);
    p.run(2);
    assert_eq!(p.life(ME), 18, "{}", p.log());
}

#[test]
fn a_titan_that_wakes_up_is_safe_from_what_woke_it() {
    let mut p = with("Forest", 0, &["Opal Titan"]);
    let titan = find(&p, "Opal Titan");
    p.field(YOU, &["Mountain", "Mountain", "Mountain", "Mountain"]);
    let giant = p.hand(YOU, &["Hill Giant"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(YOU, &["cast Hill Giant"]);
    p.run(2);
    assert_eq!(p.game.snap(titan).now.power, 4, "{}", p.log());
    assert!(p.game.is_guarded_from(titan, giant) && !p.game.is_guarded_from(titan, bears), "{}", p.log());
}

#[test]
fn protection_is_shared_one_color_at_a_time() {
    let mut p = with("Forest", 0, &["Escaped Shapeshifter"]);
    let shifter = find(&p, "Escaped Shapeshifter");
    let theirs = p.field(YOU, &["White Knight", "Hill Giant"]);
    let black = p.put(YOU, Zone::Hand, &["Doom Blade"])[0];
    p.game.refresh();
    assert!(p.game.is_guarded_from(shifter, black));
    assert!(!p.game.is_guarded_from(shifter, theirs[1]));
}

// --- others ---

#[test]
fn hexproof_from_its_own_colors() {
    let mut p = with("Forest", 0, &["Tam, Mindful First-Year", "Hill Giant"]);
    let giant = find(&p, "Hill Giant");
    let shock = p.put(YOU, Zone::Hand, &["Shock"])[0];
    let blade = p.put(YOU, Zone::Hand, &["Doom Blade"])[0];
    p.game.refresh();
    assert!(p.game.is_guarded_from(giant, shock) && !p.game.is_guarded_from(giant, blade));
}

fn treefolk_is_blocked(land: &str) -> Position {
    let mut p = with(land, 1, &["Magnigoth Treefolk"]);
    p.field(YOU, &["Forest", "Hill Giant"]);
    p.moves(ME, &["attack Magnigoth Treefolk"]);
    p.moves(YOU, &["Hill Giant blocks Magnigoth Treefolk"]);
    p.run(1);
    p
}

#[test]
fn no_landwalk_for_lands_that_only_they_have() {
    assert_eq!(treefolk_is_blocked("Swamp").life(YOU), 20);
}

#[test]
#[should_panic(expected = "never happened")]
fn landwalk_for_the_lands_you_have() {
    treefolk_is_blocked("Forest");
}

// --- rules of one or two cards ---

fn power(p: &Position, name: &str) -> i32 {
    p.game.snap(find(p, name)).now.power
}

/// A library of these cards and no others.
fn stack_library(p: &mut Position, who: PlayerId, cards: &[&str]) {
    for id in std::mem::take(&mut p.game.player_mut(who).library) {
        p.game.card_mut(id).zone = Zone::Nowhere;
    }
    p.put(who, Zone::Library, cards);
}

#[test]
fn radiation_can_be_healthy() {
    let mut p = with("Mountain", 1, &["Strong, the Brutish Thespian"]);
    stack_library(&mut p, ME, &["Forest", "Shock", "Shock", "Forest", "Forest"]);
    p.hand(ME, &["Shock"]);
    // three counters for damage to Strong
    p.moves(ME, &["cast Shock", "Strong, the Brutish Thespian"]);
    p.run(1);
    // two of the three cards are no lands
    assert_eq!(p.life(ME), 22, "{}", p.log());
}

#[test]
fn planeswalkers_can_do_without_loyalty() {
    for (cards, there) in [(&["Sanctum Lurker", "Karn Liberated"][..], true), (&["Karn Liberated"], false)] {
        let mut p = with("Forest", 0, cards);
        let karn = find(&p, "Karn Liberated");
        p.game.card_mut(karn).counters.clear();
        p.run(1);
        assert_eq!(p.zone(karn) == Zone::Battlefield, there, "{}", p.log());
    }
}

#[test]
fn some_damage_is_absorbed() {
    let mut p = with("Mountain", 1, &["Lymph Sliver"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Lymph Sliver"]);
    p.run(1);
    assert!(p.log().contains("deals 1 damage to Lymph Sliver"), "{}", p.log());
}

#[test]
fn soulshift_counts_the_spirit_itself() {
    let mut p = with("Swamp", 2, &["Kodama of the Center Tree"]);
    // it is the only Spirit, so that is one
    let cheap = p.put(ME, Zone::Graveyard, &["Kodama of the Center Tree", "Erdwal Illuminator"]);
    p.hand(ME, &["Doom Blade"]);
    p.moves(ME, &["cast Doom Blade", "Kodama of the Center Tree"]);
    p.run(1);
    assert!(p.log().contains("Kodama of the Center Tree is destroyed"), "{}", p.log());
    assert!(cheap.iter().all(|id| p.zone(*id) == Zone::Graveyard), "{}", p.log());
    assert_eq!(soulshift(2), 2);
}

fn was_offered(p: &Position, what: &str) -> bool {
    p.offered.borrow().iter().any(|(who, choice)| *who == ME && choice.starts_with(what))
}

/// How much the soulshift of Kodama is with this many Spirits.
fn soulshift(spirits: usize) -> usize {
    let mut p = with("Forest", 0, &["Kodama of the Center Tree"]);
    p.field(ME, &vec!["Erdwal Illuminator"; spirits - 1]);
    p.game.refresh();
    let kodama = p.game.snap(find(&p, "Kodama of the Center Tree"));
    let shifts = kodama.rules.named.iter().filter_map(|n| n.name.strip_prefix("Soulshift:")?.parse::<usize>().ok());
    shifts.sum()
}

#[test]
fn scotty_does_not_beam_himself() {
    let mut p = with("Island", 3, &["Scotty, Miracle Worker"]);
    p.put(ME, Zone::Graveyard, &["Shock"]);
    p.field(ME, &["Mountain"]);
    p.run(1);
    assert!(!was_offered(&p, "cast Shock"), "{}", p.log());

    let mut p = with("Island", 3, &["Scotty, Miracle Worker", "Mountain"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let shock = p.put(ME, Zone::Graveyard, &["Shock"])[0];
    p.moves(ME, &["cast Shock with BeamMeUp", "you"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.zone(shock), p.life(YOU)), (Zone::Hand, Zone::Exile, 18), "{}", p.log());
}

#[test]
fn the_turn_is_upside_down() {
    let mut p = with("Forest", 0, &["Topsy Turvy", "Grizzly Bears"]);
    p.hand(ME, &["Ornithopter", "Memnite"]);
    p.moves(ME, &["main2", "cast Ornithopter", "attack Grizzly Bears", "main1", "cast Memnite"]);
    p.run(1);
    let log = p.log();
    let at = |text: &str| log.find(text).unwrap_or_else(|| panic!("no {text}\n{log}"));
    assert!(
        at("casts Ornithopter") < at("Grizzly Bears (2/2) attacks")
            && at("Grizzly Bears (2/2) attacks") < at("casts Memnite")
    );
}

#[test]
fn one_of_a_kind_has_to_block() {
    for (equipment, kind) in [("The Masamune", "Grizzly Bears"), ("Slayer's Cleaver", "Grizzly Bears")] {
        let mut p = with("Forest", 0, &["Llanowar Elves"]);
        let elves = find(&p, "Llanowar Elves");
        attached(&mut p, ME, equipment, elves);
        p.field(YOU, &[kind, "Hill Giant"]);
        let told = Told::default();
        p.told = Some(told.clone());
        p.moves(ME, &["attack Llanowar Elves"]);
        p.moves(YOU, &["stay back"]);
        p.run(1);
        // neither of them is an Eldrazi
        assert_eq!(told.borrow().is_empty(), equipment == "Slayer's Cleaver", "{:?}\n{}", told.borrow(), p.log());
    }
}

#[test]
fn a_land_comes_back_to_the_hand() {
    let mut p = with("Forest", 0, &["Undiscovered Paradise"]);
    let land = find(&p, "Undiscovered Paradise");
    p.hand(ME, &["Llanowar Elves"]);
    p.moves(ME, &["cast Llanowar Elves"]);
    p.run(2);
    assert_eq!(p.zone(land), Zone::Battlefield, "{}", p.log());
    p.run(1);
    assert_eq!(p.zone(land), Zone::Hand, "{}", p.log());
}

#[test]
fn the_defender_divides_the_damage() {
    let mut p = with("Forest", 0, &["Defensive Formation", "Llanowar Elves", "Grizzly Bears"]);
    p.field(YOU, &["Hill Giant"]);
    p.moves(YOU, &["attack Hill Giant"]);
    p.moves(ME, &["Llanowar Elves blocks Hill Giant", "Grizzly Bears blocks Hill Giant", "then 3"]);
    p.run(2);
    // all of it goes to the first one
    let there = ["Llanowar Elves", "Grizzly Bears"].iter().filter(|n| p.board(ME).contains(n)).count();
    assert_eq!(there, 1, "{}", p.log());
}

#[test]
fn only_one_kind_untaps() {
    let mut p = with("Forest", 2, &["Storage Matrix", "Grizzly Bears"]);
    for id in p.game.battlefield.clone() {
        if p.game.name(id) != "Storage Matrix" {
            p.game.card_mut(id).tapped = true;
        }
    }
    p.moves(ME, &["Land"]);
    p.run(1);
    let tapped = |name: &str| p.game.card(find(&p, name)).tapped;
    assert_eq!((tapped("Forest"), tapped("Grizzly Bears")), (false, true), "{}", p.log());
}

#[test]
fn the_musician_wants_to_be_paid() {
    let mut p = with("Island", 0, &["Musician"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(ME, &["use Musician", "Grizzly Bears"]);
    p.moves(YOU, &["no"]);
    p.run(2);
    assert!(!p.board(YOU).contains(&"Grizzly Bears"), "{}", p.log());
}

#[test]
fn a_copy_vanishes_if_it_does_not_already() {
    let mut p = with("Island", 4, &["Forest"]);
    p.field(YOU, &["Hill Giant"]);
    p.hand(ME, &["Flesh Duplicate"]);
    p.moves(ME, &["cast Flesh Duplicate"]);
    p.run(1);
    let mine =
        p.game.battlefield.iter().find(|id| p.game.card(**id).controller == ME && p.game.name(**id) == "Hill Giant");
    let copy = p.game.snap(*mine.unwrap_or_else(|| panic!("{}", p.log())));
    assert_eq!(copy.counters(&CounterKind::Named("TIME".into())), 3, "{}", p.log());
}

#[test]
fn all_equipment_comes_off() {
    let mut p = with("Island", 1, &[]);
    let giant = p.field(YOU, &["Hill Giant"])[0];
    let star = attached(&mut p, YOU, "Vulshok Morningstar", giant);
    let strength = attached(&mut p, YOU, "Holy Strength", giant);
    p.hand(ME, &["Disarm"]);
    p.moves(ME, &["cast Disarm", "Hill Giant"]);
    p.run(1);
    assert_eq!(p.game.card(star).attached_to, None, "{}", p.log());
    assert_eq!(p.game.card(strength).attached_to, Some(giant), "{}", p.log());
}

#[test]
fn equipment_is_found_for_whoever_was_exerted() {
    let mut p = with("Plains", 0, &["Rohirrim Chargers"]);
    stack_library(&mut p, ME, &["Shock", "Vulshok Morningstar", "Shock"]);
    p.moves(ME, &["attack Rohirrim Chargers", "then yes"]);
    p.run(1);
    let riders = find(&p, "Rohirrim Chargers");
    assert_eq!(p.game.card(find(&p, "Vulshok Morningstar")).attached_to, Some(riders), "{}", p.log());
}

#[test]
fn there_is_one_for_each_creature() {
    let mut p = with("Swamp", 6, &[]);
    p.field(YOU, &["Hill Giant", "Serra Angel"]);
    p.hand(ME, &["Perforator Crocodile"]);
    p.moves(ME, &["cast Perforator Crocodile"]);
    p.run(1);
    assert_eq!((power(&p, "Hill Giant"), power(&p, "Serra Angel")), (1, 2), "{}", p.log());
}

#[test]
fn cards_for_the_auras_that_were_on_it() {
    let mut p = with("Swamp", 2, &["Hateful Eidolon"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    attached(&mut p, ME, "Holy Strength", bears);
    attached(&mut p, YOU, "Holy Strength", bears);
    let before = p.game.player(ME).hand.len();
    p.hand(ME, &["Doom Blade"]);
    p.moves(ME, &["cast Doom Blade", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), before + 1, "{}", p.log());
}

#[test]
fn life_instead_of_black_mana() {
    let mut p = with("Forest", 2, &["K'rrik, Son of Yawgmoth"]);
    p.hand(ME, &["Diabolic Tutor"]);
    p.moves(ME, &["cast Diabolic Tutor"]);
    p.run(1);
    assert_eq!(p.life(ME), 16, "{}", p.log());
}

#[test]
fn searching_costs_two_more() {
    for (lands, found) in [(2, false), (4, true)] {
        let mut p = with("Forest", lands, &["Leonin Arbiter"]);
        let before = p.game.player(ME).library.len();
        p.hand(ME, &["Rampant Growth"]);
        if found {
            p.moves(ME, &["special Ignore Leonin Arbiter"]);
        }
        p.moves(ME, &["cast Rampant Growth", "Forest"]);
        p.run(1);
        assert_eq!(p.game.player(ME).library.len() < before, found, "{}", p.log());
    }
}

#[test]
fn whoever_has_most_plays_nothing_more() {
    let mut p = with("Forest", 3, &["Damping Engine"]);
    p.hand(ME, &["Sol Ring", "Grizzly Bears"]);
    p.run(1);
    assert!(!was_offered(&p, "cast Grizzly Bears"), "{}", p.log());
    p.hand(ME, &["Sol Ring"]);
    p.run(1);
    p.moves(ME, &["special Ignore Damping Engine", "Forest", "cast Grizzly Bears"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
}

#[test]
fn any_artifact_is_a_club() {
    let mut p = with("Forest", 4, &["Bludgeon Brawl", "Clay Golem", "Sol Ring", "Grizzly Bears"]);
    p.moves(ME, &["use Sol Ring", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(power(&p, "Grizzly Bears"), 3, "{}", p.log());
}

#[test]
fn villains_make_them_choose_twice() {
    for (cards, times) in [(&["The Valeyard"][..], 2), (&[], 1)] {
        let mut p = with("Swamp", 6, cards);
        p.field(ME, &["Island"]);
        p.hand(YOU, &["Shock", "Shock", "Shock", "Shock", "Shock", "Shock", "Shock"]);
        p.hand(ME, &["Great Intelligence's Plan"]);
        p.moves(ME, &["cast Great Intelligence's Plan", "you"]);
        p.run(1);
        assert_eq!(p.game.player(YOU).hand.len(), 7 - 3 * times, "{}", p.log());
    }
}

// --- the last of the casting cards ---

#[test]
fn an_aura_trades_places() {
    let mut p = with("Island", 3, &["Grizzly Bears"]);
    let bears = find(&p, "Grizzly Bears");
    let wings = attached(&mut p, ME, "Arcanum Wings", bears);
    let strength = p.hand(ME, &["Holy Strength"])[0];
    p.moves(ME, &["use Arcanum Wings", "Holy Strength"]);
    p.run(1);
    assert_eq!((p.zone(wings), p.game.card(strength).attached_to), (Zone::Hand, Some(bears)), "{}", p.log());
}

#[test]
fn the_mana_cost_of_what_is_exiled() {
    for (dead, lands, works) in
        [("Grizzly Bears", 2, true), ("Hill Giant", 2, false), ("Hill Giant", 4, true), ("Dryad Arbor", 0, true)]
    {
        // red or green, whichever it needs
        let mut p = with(if dead == "Hill Giant" { "Mountain" } else { "Forest" }, lands, &["Back from the Brink"]);
        let card = p.put(ME, Zone::Graveyard, &[dead])[0];
        if works {
            p.moves(ME, &["use Back from the Brink"]);
        }
        p.run(1);
        assert_eq!(p.board(ME).contains(&dead), works, "{}", p.log());
        assert_eq!(p.zone(card) == Zone::Exile, works, "{}", p.log());
    }
}

#[test]
fn two_of_a_kind_are_beheld() {
    for beheld in [false, true] {
        let mut p = with("Forest", 3, &["Grizzly Bears", "Grizzly Bears"]);
        stack_library(&mut p, ME, &["Forest", "Grizzly Bears", "Forest"]);
        p.hand(ME, &["Celestial Reunion"]);
        let pay = if beheld { &["yes", "2", "Bear"][..] } else { &["no", "2"] };
        p.moves(ME, &["cast Celestial Reunion"]);
        p.moves(ME, pay);
        let found = if beheld { 3 } else { 1 };
        p.moves(ME, &["then Grizzly Bears"; 3][..found]);
        p.run(1);
        let there = p.board(ME).iter().filter(|n| **n == "Grizzly Bears").count();
        assert_eq!(there, if beheld { 3 } else { 2 }, "{}", p.log());
    }
}

#[test]
fn more_mana_makes_it_bigger() {
    let mut p = with("Forest", 5, &["Chorus of the Conclave"]);
    p.hand(ME, &["Grizzly Bears"]);
    p.moves(ME, &["cast Grizzly Bears", "3"]);
    p.run(1);
    assert_eq!(power(&p, "Grizzly Bears"), 5, "{}", p.log());
}

#[test]
fn someone_else_is_tapped_to_attack_and_to_block() {
    let mut p = with("Forest", 0, &["Hollow Warrior", "Grizzly Bears"]);
    p.moves(ME, &["attack Hollow Warrior", "then yes"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
    assert!(p.game.card(find(&p, "Grizzly Bears")).tapped, "{}", p.log());
    // whoever is not paid for can be tapped for the other one
    let mut p = with("Forest", 0, &["Hollow Warrior", "Hollow Warrior"]);
    p.moves(ME, &["attack Hollow Warrior", "attack Hollow Warrior", "then yes"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
    // nobody is left to tap
    let mut p = with("Forest", 0, &["Hollow Warrior"]);
    p.moves(ME, &["attack Hollow Warrior"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
}

#[test]
fn one_card_for_each_type_that_was_cast() {
    let mut p = with("Forest", 1, &["Hurkyl, Master Wizard"]);
    stack_library(&mut p, ME, &["Sol Ring", "Shock", "Forest", "Ornithopter", "Hill Giant", "Forest"]);
    p.hand(ME, &["Sol Ring"]);
    p.moves(ME, &["cast Sol Ring", "then Ornithopter"]);
    p.run(1);
    let hand: Vec<_> = p.game.player(ME).hand.iter().map(|id| p.game.name(*id)).collect();
    assert_eq!(hand, ["Ornithopter"], "{}", p.log());
}

#[test]
fn players_manifest_from_their_hands() {
    let mut p = with("Forest", 9, &[]);
    p.hand(ME, &["Kozilek, the Broken Reality", "Shock", "Shock"]);
    p.moves(ME, &["cast Kozilek, the Broken Reality", "then me"]);
    p.run(1);
    let down = p.game.battlefield.iter().filter(|id| p.game.card(**id).face.is_down()).count();
    assert_eq!(down, 2, "{}", p.log());
}

#[test]
fn whoever_stayed_at_home_is_destroyed() {
    let mut p = with("Forest", 0, &["Season of the Witch", "Grizzly Bears", "Hill Giant"]);
    let wall = p.field(YOU, &["Serra Angel"])[0];
    p.moves(ME, &["then yes", "attack Grizzly Bears"]);
    p.run(1);
    // the giant could have attacked, and it is not the turn of the angel
    assert!(p.board(ME).contains(&"Grizzly Bears") && !p.board(ME).contains(&"Hill Giant"), "{}", p.log());
    assert_eq!(p.zone(wall), Zone::Battlefield, "{}", p.log());
}

#[test]
fn ward_with_a_choice() {
    for (lands, alive) in [(1, true), (3, false)] {
        let mut p = with("Forest", 0, &["Titania, Rugged Rumbler"]);
        let titania = find(&p, "Titania, Rugged Rumbler");
        p.field(YOU, &vec!["Mountain"; lands]);
        p.hand(YOU, &["Shock"]);
        p.game.card_mut(titania).damage = 3;
        p.moves(YOU, &["cast Shock", "Titania, Rugged Rumbler"]);
        p.run(1);
        assert_eq!(p.zone(titania) == Zone::Battlefield, alive, "{}", p.log());
    }
}

#[test]
fn henzie_gives_blitz_to_the_big_ones() {
    let mut p = with("Mountain", 4, &["Henzie \"Toolbox\" Torre"]);
    p.hand(ME, &["Hill Giant", "Grizzly Bears"]);
    p.moves(ME, &["cast Hill Giant with Blitz", "attack Hill Giant"]);
    p.run(1);
    assert!(!was_offered(&p, "cast Grizzly Bears with Blitz"), "{}", p.log());
    assert_eq!(p.life(YOU), 17, "{}", p.log());
    assert!(!p.board(ME).contains(&"Hill Giant"), "{}", p.log());
}

#[test]
fn fateful_hour_protects_everything() {
    let mut p = with("Plains", 1, &["Grizzly Bears"]);
    p.game.player_mut(ME).life = 5;
    p.field(YOU, &["Hill Giant"]);
    p.hand(ME, &["Faith's Shield"]);
    p.moves(YOU, &["attack Hill Giant"]);
    p.moves(ME, &["declareblockers", "cast Faith's Shield", "Grizzly Bears", "then red"]);
    p.run(2);
    assert_eq!(p.life(ME), 5, "{}", p.log());
}

// --- what recorded games showed ---

#[test]
fn a_number_with_another_name_is_asked_for() {
    let mut p = with("Forest", 6, &[]);
    p.hand(ME, &["Taste of Paradise"]);
    p.moves(ME, &["cast Taste of Paradise", "1"]);
    p.run(1);
    assert_eq!(p.life(ME), 26, "{}", p.log());

    let mut p = with("Mountain", 9, &["Grizzly Bears", "Hill Giant"]);
    p.hand(ME, &["Explosive Singularity"]);
    p.moves(ME, &["cast Explosive Singularity", "2", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 10, "{}", p.log());
    assert!(p.game.card(find(&p, "Hill Giant")).tapped, "{}", p.log());
}

#[test]
fn whoever_had_more_life_only_had_to_have_it_then() {
    let mut p = with("Mountain", 1, &["Keeper of the Flame"]);
    p.game.player_mut(ME).life = 19;
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["use Keeper of the Flame"]);
    p.moves(YOU, &["respond", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn boltbender_is_asked_about_itself_too() {
    let mut p = with("Mountain", 5, &[]);
    p.field(YOU, &["Mountain"]);
    p.hand(ME, &["Boltbender"]);
    p.hand(YOU, &["Shock"]);
    let turn = "special TurnUp Boltbender";
    p.moves(
        ME,
        &["cast Boltbender with FaceDown", "main2", "respond", turn, "then yes", "then yes", "then yes", "you"],
    );
    p.moves(YOU, &["main2", "cast Shock", "me"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 18), "{}", p.log());
}

#[test]
fn a_card_from_nowhere_is_cast() {
    let mut p = with("Mountain", 1, &["Forest", "Swamp"]);
    let first = p.hand(ME, &["Jund 'Em Out"])[0];
    p.moves(ME, &["cast Jund 'Em Out"]);
    p.run(1);
    assert_eq!(p.zone(first), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.log().matches(" casts ").count(), 2, "{}", p.log());
}

#[test]
fn what_triggers_in_exile_is_turned_up() {
    let mut p = with("Forest", 0, &["Darigaaz, Shivan Champion"]);
    p.run(3);
    let eggs = p.game.player(ME).exile.iter().map(|id| p.game.card(*id)).map(|c| (c.face.is_down(), &c.counters));
    let eggs: Vec<_> = eggs.map(|(down, n)| (down, n.iter().map(|(_, n)| n).sum::<i32>())).collect();
    // one from the turn before last, and a new one
    assert_eq!(eggs, [(false, 2), (true, 3)], "{}", p.log());
}

#[test]
fn whoever_helped_to_pay_draws_too() {
    for (help, drawn) in [(true, 1), (false, 0)] {
        let mut p = with("Forest", 2, &["Yume, Chronicler of Valor"]);
        p.field(YOU, &["Forest"]);
        p.hand(ME, &["Grizzly Bears"]);
        let before = p.game.player(ME).library.len();
        p.moves(ME, &["cast Grizzly Bears"]);
        if help {
            p.moves(ME, &["you", "1"]);
            p.moves(YOU, &["1"]);
        }
        p.run(1);
        let mine = before - p.game.player(ME).library.len();
        // nobody else is asked to draw on the first turn
        assert_eq!((mine, p.game.player(YOU).hand.len()), (drawn, drawn), "{}", p.log());
    }
}

#[test]
fn a_secret_player_is_revealed_as_a_cost() {
    for chosen in ["you", "third"] {
        let mut p = Position::with_players(3);
        p.field(ME, &["Mountain"; 6]);
        p.field(YOU, &["Mountain"]);
        p.hand(ME, &["Emissary of Grudges"]);
        p.hand(YOU, &["Shock"]);
        p.moves(
            ME,
            &["cast Emissary of Grudges", &format!("then {chosen}"), "main2", "respond", "use Emissary of Grudges"],
        );
        if chosen == "you" {
            p.moves(ME, &["then you"]);
        }
        p.moves(YOU, &["main2", "cast Shock", "me"]);
        p.run(1);
        // only the spells of the player who was chosen
        let lives = if chosen == "you" { (20, 18) } else { (18, 20) };
        assert_eq!((p.life(ME), p.life(YOU)), lives, "{}", p.log());
    }
}

#[test]
fn a_saga_about_its_own_edition() {
    let mut p = with("Swamp", 4, &[]);
    p.hand(ME, &["War of the Spark"]);
    for (who, first) in [(ME, "WAR"), (YOU, "LEA")] {
        let mut rules = forge_engine::rules::CardRules::clone(&common::rules("Scathe Zombies"));
        rules.printed = Printed { first: Some(first.into()), border: Border::Black };
        p.game.place(std::sync::Arc::new(rules), who, Zone::Graveyard);
    }
    p.moves(ME, &["cast War of the Spark", "then Scathe Zombies"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Scathe Zombies"), "{}", p.log());
    assert!(!p.board(YOU).contains(&"Scathe Zombies"), "{}", p.log());
}

#[test]
fn it_has_the_names_of_all_creatures() {
    let mut p = with("Swamp", 3, &["Forest", "Isamaru, Hound of Konda"]);
    p.game.library = common::library(&["Grizzly Bears", "Isamaru, Hound of Konda", "Shock"]);
    let dog = find(&p, "Isamaru, Hound of Konda");
    attached(&mut p, ME, "Spy Kit", dog);
    p.field(YOU, &["Grizzly Bears", "Hill Giant"]);
    p.hand(ME, &["Maelstrom Pulse"]);
    p.moves(ME, &["cast Maelstrom Pulse", "Grizzly Bears"]);
    p.run(1);
    // no giant is in that library
    assert_eq!(p.board(YOU), ["Hill Giant"], "{}", p.log());
    assert_eq!(p.zone(dog), Zone::Graveyard, "{}", p.log());
}

#[test]
fn each_nissa_is_another_one() {
    let mut p = with("Forest", 8, &["The Disciple of Nissa"]);
    p.game.library = common::library(&["Nissa, Vital Force", "Nissa, Steward of Elements", "Grizzly Bears"]);
    p.moves(ME, &["attack The Disciple of Nissa", "then 2"]);
    p.run(1);
    let mut made: Vec<_> = p.board(ME).into_iter().filter(|n| n.starts_with("Nissa")).collect();
    made.sort_unstable();
    assert_eq!(made, ["Nissa, Steward of Elements", "Nissa, Vital Force"], "{}", p.log());
}

#[test]
fn all_color_words_become_blue() {
    let mut p = with("Swamp", 2, &["Swirl the Mists", "Bad Moon", "Merfolk of the Pearl Trident", "White Knight"]);
    let swirl = find(&p, "Swirl the Mists");
    p.game.library =
        common::library(&["Swirl the Mists", "Bad Moon", "Merfolk of the Pearl Trident", "White Knight", "Doom Blade"]);
    p.field(YOU, &["Scathe Zombies", "Prodigal Sorcerer"]);
    p.hand(ME, &["Doom Blade"]);
    p.game.card_mut(swirl).chosen.colors = Some(forge_cards::mana::Colors::BLUE);
    // protection from black is protection from blue now, and what is not blue can be destroyed
    p.moves(ME, &["attack White Knight", "main2", "cast Doom Blade", "Scathe Zombies"]);
    p.moves(YOU, &["nothing"]);
    p.run(1);
    assert_eq!((power(&p, "Merfolk of the Pearl Trident"), power(&p, "White Knight")), (2, 2), "{}", p.log());
    assert!(!p.board(YOU).contains(&"Scathe Zombies"), "{}", p.log());
    let sorcerer = p.game.snap(find(&p, "Prodigal Sorcerer"));
    let knight = p.game.snap(find(&p, "White Knight"));
    assert!(p.game.is_guarded_from(knight.obj.id, sorcerer.obj.id), "{}", p.log());
}

#[test]
fn two_topsy_turvies_are_as_good_as_none() {
    for n in [1, 2] {
        let mut p = with("Forest", 0, &vec!["Topsy Turvy"; n]);
        p.field(ME, &["Grizzly Bears"]);
        p.hand(ME, &["Ornithopter"]);
        // the second main phase is the first one if phases are reversed
        let moves = ["attack Grizzly Bears", "main2", "cast Ornithopter"];
        p.moves(ME, &if n == 1 { [moves[1], moves[2], moves[0]] } else { moves });
        p.run(1);
        let cast = p.log().find("casts Ornithopter");
        let attack = p.log().find("Grizzly Bears (2/2) attacks");
        assert_eq!(cast < attack, n == 1, "{}", p.log());
    }
}

#[test]
fn a_state_is_looked_at_while_it_changes() {
    let mut p = with("Forest", 0, &["City in a Bottle"]);
    for _ in 0..2 {
        let mut rules = forge_engine::rules::CardRules::clone(&common::rules("Hill Giant"));
        rules.printed = Printed { first: Some("ARN".into()), border: Border::Black };
        p.game.place(std::sync::Arc::new(rules), YOU, Zone::Battlefield);
    }
    p.run(1);
    assert_eq!(p.log().matches("City in a Bottle triggers").count(), 1, "{}", p.log());
}

#[test]
fn it_gets_the_name_of_a_card_that_nobody_has() {
    let mut p = with("Forest", 2, &["Psychic Paper", "Grizzly Bears"]);
    p.game.library = common::library(&["Grizzly Bears", "Hill Giant", "Shock"]);
    p.moves(ME, &["use Psychic Paper", "then Hill Giant", "then Giant"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Hill Giant"), "{}", p.log());
}
