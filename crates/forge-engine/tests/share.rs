//! Cards that only needed one more piece each. What is right is whatever Forge does.

mod common;

use common::{ME, Position, THIRD, YOU};
use forge_engine::rules::{CounterKind, Face, Kw, Zone};
use forge_engine::state::CardId;

/// Whether I was able to do this whenever I had priority so far.
fn could(p: &Position, what: &str) -> bool {
    p.offered.borrow().contains(&(ME, what.to_owned()))
}

#[test]
fn werewolves_turn_when_nobody_casts_anything_and_back_after_two_spells() {
    let mut p = Position::new();
    let waif = p.field(ME, &["Reckless Waif"])[0];
    p.field(ME, &["Mountain", "Mountain"]);
    // Java only looks at a list of spells, which is empty before the first turn as well
    p.run(1);
    assert_eq!(p.game.card(waif).face, Face::Backside, "{}", p.log());
    p.run(1);
    // one spell is not enough to turn it back
    p.hand(ME, &["Shock", "Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(2);
    assert_eq!(p.game.card(waif).face, Face::Backside, "{}", p.log());
    p.moves(ME, &["cast Shock", "you", "cast Shock", "you"]);
    p.run(2);
    assert_eq!(p.game.card(waif).face, Face::Original, "{}", p.log());
}

#[test]
fn whoever_has_more_than_each_other_player_gets_it() {
    // with equal life nobody does
    let mut p = Position::with_players(3);
    let dogs = p.field(ME, &["Wild Dogs"])[0];
    p.run(1);
    assert_eq!(p.game.card(dogs).controller, ME, "{}", p.log());
    let mut p = Position::with_players(3);
    p.field(ME, &["Wild Dogs", "Sokenzan Renegade"]);
    p.game.player_mut(YOU).life = 21;
    p.hand(THIRD, &["Forest", "Forest"]);
    p.hand(YOU, &["Forest"]);
    p.run(1);
    assert_eq!(p.board(YOU), ["Wild Dogs"], "{}", p.log());
    assert_eq!(p.board(THIRD), ["Sokenzan Renegade"], "{}", p.log());
    // two with the same number of cards, and nobody gets it
    let mut p = Position::with_players(3);
    let renegade = p.field(ME, &["Sokenzan Renegade"])[0];
    p.hand(THIRD, &["Forest"]);
    p.hand(YOU, &["Forest"]);
    p.run(1);
    assert_eq!(p.game.card(renegade).controller, ME, "{}", p.log());
}

#[test]
fn barren_glory_wants_nothing_else_and_an_empty_hand() {
    for (mine, hand, wins) in [(&[][..], &[][..], true), (&["Forest"], &[], false), (&[], &["Forest"], false)] {
        let mut p = Position::new();
        p.field(ME, &["Barren Glory"]);
        p.field(ME, mine);
        p.hand(ME, hand);
        // what opponents have does not matter
        p.field(YOU, &["Forest"]);
        p.run(1);
        assert_eq!(p.game.winner.is_some(), wins, "{mine:?} {hand:?}: {}", p.log());
    }
}

#[test]
fn the_first_upkeep_of_a_turn_is_followed_by_another_one() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island"]);
    p.hand(ME, &["Paradox Haze"]);
    p.moves(ME, &["cast Paradox Haze", "you"]);
    p.run(2);
    // once in their turn, and not again in the upkeep that it adds
    assert_eq!(p.log().matches("Paradox Haze triggers").count(), 1, "{}", p.log());
    p.run(2);
    assert_eq!(p.log().matches("Paradox Haze triggers").count(), 2, "{}", p.log());
}

#[test]
fn several_phases_are_added_at_once() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain", "Mountain", "Mountain", "Grizzly Bears"]);
    p.hand(ME, &["Full Throttle"]);
    // before the usual combat there are two more, and what attacked untaps each time
    let attack = "attack Grizzly Bears";
    p.moves(ME, &["cast Full Throttle", attack, attack, attack]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());

    // two damage, two more upkeeps, each of which draws a card
    let mut p = Position::new();
    p.field(ME, &["Obeka, Splitter of Seconds", "Phyrexian Arena"]);
    p.moves(ME, &["attack Obeka, Splitter of Seconds"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.life(ME)), (18, 17), "{}", p.log());
}

#[test]
fn creatures_are_protected_from_the_color_that_was_chosen() {
    // the Giant is red, and can block only if they are protected from something else
    for (color, life) in [("red", 18), ("blue", 20)] {
        let mut p = Position::new();
        p.field(ME, &["Plains", "Plains", "Plains", "Grizzly Bears"]);
        p.hand(ME, &["Akroma's Blessing"]);
        p.field(YOU, &["Hill Giant"]);
        p.moves(ME, &["cast Akroma's Blessing", color, "attack Grizzly Bears"]);
        if color == "blue" {
            p.moves(YOU, &["Hill Giant blocks Grizzly Bears"]);
        }
        p.run(1);
        assert_eq!(p.life(YOU), life, "{color}: {}", p.log());
    }
}

#[test]
fn a_shield_gives_protection_from_the_color_it_was_made_for() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Plains", "Grizzly Bears", "Craw Wurm"]);
    p.hand(ME, &["Floating Shield"]);
    p.field(YOU, &["Hill Giant"]);
    p.moves(ME, &["cast Floating Shield", "Grizzly Bears", "red"]);
    // sacrificed, it protects another one from the same color
    p.moves(ME, &["use Floating Shield", "Craw Wurm", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
    assert!(!p.board(ME).contains(&"Floating Shield"), "{}", p.log());
}

#[test]
fn hexproof_from_the_chosen_color_only_stops_that() {
    for (color, dies) in [("black", false), ("red", true)] {
        let mut p = Position::new();
        p.field(ME, &["Plains", "Skrelv, Defector Mite"]);
        let bears = p.field(ME, &["Grizzly Bears"])[0];
        p.field(YOU, &["Swamp", "Swamp", "Swamp"]);
        p.hand(YOU, &["Murder"]);
        p.moves(ME, &["use Skrelv, Defector Mite", color, "Grizzly Bears"]);
        // if it cannot be the target, the Mite is the only one that is left
        p.moves(YOU, &["end", "cast Murder", "Grizzly Bears"]);
        p.run(1);
        assert_eq!(p.zone(bears) == Zone::Graveyard, dies, "{color}: {}", p.log());
    }
}

#[test]
fn foretelling_costs_less_and_can_be_done_in_the_turns_of_others() {
    let foretell = "special Foretell Doomskar";
    let mut p = Position::new();
    p.field(ME, &["Plains", "Cosmos Charger"]);
    let card = p.hand(ME, &["Doomskar"])[0];
    p.run(1);
    p.moves(ME, &[foretell]);
    p.run(1);
    assert_eq!(p.zone(card), Zone::Exile, "{}", p.log());
    // without it neither is possible
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains"]);
    p.run(1);
    p.hand(ME, &["Doomskar"]);
    p.run(1);
    assert!(!could(&p, foretell), "{}", p.log());
    // in my own turn, but for two mana
    p.run(1);
    assert!(could(&p, foretell), "{}", p.log());
    let mut p = Position::new();
    p.field(ME, &["Plains"]);
    p.hand(ME, &["Doomskar"]);
    p.run(1);
    assert!(!could(&p, foretell), "{}", p.log());
}

#[test]
fn plotting_and_unlocking_can_cost_less() {
    // each with exactly the mana that it costs then
    let cases: [(&[&str], &str, &str, &[&str]); 2] = [
        (&["Doc Aurlock, Grizzled Genius"], "Aloe Alchemist", "special Plot Aloe Alchemist", &["Forest"]),
        (
            &["Inquisitive Glimmer"],
            "",
            "special UnlockRight Derelict Attic // Widow's Walk",
            &["Swamp", "Swamp", "Swamp"],
        ),
    ];
    for (with, hand, action, lands) in cases {
        for (help, possible) in [(true, true), (false, false)] {
            let mut p = Position::new();
            p.field(ME, lands);
            if help {
                p.field(ME, with);
            }
            if hand.is_empty() {
                p.hand(ME, &["Derelict Attic"]);
                p.moves(ME, &["cast Derelict Attic"]);
                p.run(2);
            } else {
                p.hand(ME, &[hand]);
            }
            p.run(1);
            assert_eq!(could(&p, action), possible, "{action}: {}", p.log());
        }
    }
}

#[test]
fn what_is_face_down_can_cost_more_or_less_to_turn_up() {
    // Battering Craghorn has morph for three mana, and after it is cast there are as many
    let up = "special TurnUp Battering Craghorn";
    for (others, possible) in [(&[][..], true), (&["Exiled Doomsayer"], false)] {
        let mut p = Position::new();
        p.field(ME, &["Mountain", "Mountain", "Mountain"]);
        // it does not matter who has it
        p.field(YOU, others);
        p.hand(ME, &["Battering Craghorn"]);
        p.moves(ME, &["cast Battering Craghorn with FaceDown"]);
        p.run(3);
        assert_eq!(could(&p, up), possible, "{others:?}: {}", p.log());
    }
    // the Swarm makes whatever is face down cheaper, and better once it is turned up
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Forest"]);
    let craghorn = p.hand(ME, &["Battering Craghorn", "Harrowing Swarm"])[0];
    p.moves(ME, &["cast Battering Craghorn with FaceDown"]);
    p.run(2);
    p.moves(ME, &["cast Harrowing Swarm"]);
    p.run(2);
    let mountains = p.field(ME, &["Mountain", "Mountain"]);
    p.moves(ME, &[up]);
    p.run(1);
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
    // {1}{R}{R} less two generic mana, of which there is only one
    assert!(mountains.iter().all(|id| p.game.card(*id).tapped) && tapped == 2, "{tapped}: {}", p.log());
    let card = p.game.card(craghorn);
    assert_eq!((card.rules.name.as_str(), card.counters.len()), ("Battering Craghorn", 1), "{}", p.log());
}

#[test]
fn triggers_of_a_player_who_has_lost_are_not_put_on_the_stack() {
    let mut p = Position::with_players(3);
    let garruk = p.field(ME, &["Garruk, Curse Breaker"])[0];
    p.game.card_mut(garruk).counters = vec![(CounterKind::Loyalty, 5)];
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(ME, &["use Garruk, Curse Breaker #2"]);
    p.run(1);
    assert_eq!(p.game.cards_in(Zone::Command).len(), 1, "{}", p.log());
    // the effect goes on without me, but its trigger isn't put on the stack (CR 800.4d)
    p.game.player_mut(ME).life = 0;
    p.moves(YOU, &["attack Grizzly Bears at third"]);
    p.run(1);
    assert!(p.game.player(ME).lost, "{}", p.log());
    assert_eq!(p.life(THIRD), 18, "{}", p.log());
}

#[test]
fn a_source_that_has_moved_is_not_animated() {
    for (killed, subtypes) in [(false, 2), (true, 1)] {
        let mut p = Position::new();
        p.field(ME, &["Swamp"]);
        let sleeper = p.field(ME, &["Evolved Sleeper"])[0];
        p.moves(ME, &["use Evolved Sleeper"]);
        if killed {
            p.field(YOU, &["Swamp", "Swamp", "Swamp"]);
            p.hand(YOU, &["Murder"]);
            p.moves(YOU, &["cast Murder", "Evolved Sleeper"]);
        }
        p.run(1);
        assert_eq!(p.zone(sleeper) == Zone::Graveyard, killed, "{}", p.log());
        assert_eq!(p.game.card(sleeper).rules.types.subtypes.len(), subtypes, "{}", p.log());
    }
}

#[test]
fn nothing_on_the_battlefield_changes_what_is_phased_out() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Glorious Anthem"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Slip Out the Back"]);
    p.moves(ME, &["cast Slip Out the Back", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.game.card(bears).now.power), (Zone::PhasedOut, 3), "{}", p.log());
    p.run(2);
    assert_eq!((p.zone(bears), p.game.card(bears).now.power), (Zone::Battlefield, 4), "{}", p.log());
    // nor does what it says about itself
    let mut p = Position::new();
    p.field(ME, &["Island"]);
    let courier = p.field(ME, &["Transguild Courier"])[0];
    p.hand(ME, &["Slip Out the Back"]);
    p.moves(ME, &["cast Slip Out the Back", "Transguild Courier"]);
    for (zone, colors) in [(Zone::PhasedOut, 0), (Zone::PhasedOut, 0), (Zone::Battlefield, 5)] {
        p.run(1);
        assert_eq!((p.zone(courier), p.game.card(courier).rules.colors.count()), (zone, colors), "{}", p.log());
    }
}

#[test]
fn a_curse_finds_another_player_as_it_transforms() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp"]);
    let curse = p.hand(ME, &["Curse of Leeches"])[0];
    p.moves(ME, &["cast Curse of Leeches", "you"]);
    p.run(2);
    assert_eq!(p.game.card(curse).marks.enchants, Some(YOU), "{}", p.log());
    // nobody cast anything in the last turn
    p.field(ME, &["Mountain", "Mountain"]);
    p.hand(ME, &["Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "you", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.game.card(curse).rules.name, "Leeching Lurker", "{}", p.log());
    p.moves(ME, &["me"]);
    p.run(1);
    assert_eq!(p.game.card(curse).rules.name, "Curse of Leeches", "{}", p.log());
    assert_eq!(p.game.card(curse).marks.enchants, Some(ME), "{}", p.log());
}

/// Zenos enters, and everything but him and the creature that I choose gets -2/-2.
fn zenos(p: &mut Position, chosen: &str) -> CardId {
    p.field(ME, &["Swamp"; 8]);
    let zenos = p.hand(ME, &["Zenos yae Galvus", "Murder"])[0];
    p.moves(ME, &["cast Zenos yae Galvus", chosen]);
    zenos
}

#[test]
fn whoever_was_chosen_as_it_transformed_loses_and_i_win() {
    let mut p = Position::with_players(3);
    p.field(YOU, &["Craw Wurm"]);
    p.field(THIRD, &["Craw Wurm"]);
    let zenos = zenos(&mut p, "Craw Wurm");
    p.run(1);
    p.run(2);
    p.moves(ME, &["cast Murder", "Craw Wurm", "third"]);
    p.run(1);
    assert_eq!(p.game.card(zenos).rules.name, "Shinryu, Transcendent Rival", "{}", p.log());
    p.game.player_mut(THIRD).life = 0;
    p.run(1);
    assert_eq!(p.game.winner, Some(Some(ME)), "{}", p.log());
}

#[test]
fn an_emblem_comes_with_the_fourth_creature_that_died() {
    let mut p = Position::new();
    let sephiroth = p.field(ME, &["Sephiroth, Fabled SOLDIER"])[0];
    p.field(YOU, &["Craw Wurm", "Grizzly Bears", "Grizzly Bears", "Grizzly Bears", "Grizzly Bears"]);
    zenos(&mut p, "Craw Wurm");
    p.moves(ME, &["you", "you", "you", "you"]);
    p.run(1);
    assert_eq!(p.game.card(sephiroth).rules.name, "Sephiroth, One-Winged Angel", "{}", p.log());
    assert_eq!((p.life(ME), p.life(YOU)), (24, 16), "{}", p.log());
    // from now on that is what the emblem does
    p.field(ME, &["Swamp", "Swamp", "Swamp"]);
    p.run(1);
    p.moves(ME, &["cast Murder", "Craw Wurm", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (25, 15), "{}", p.log());
}

#[test]
fn ludevic_becomes_a_creature_that_he_exiled() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Swamp", "Swamp", "Swamp"]);
    let ludevic = p.field(ME, &["Ludevic, Necrogenius"])[0];
    let wurm = p.put(ME, Zone::Graveyard, &["Craw Wurm"])[0];
    p.moves(ME, &["use Ludevic, Necrogenius", "1", "Craw Wurm"]);
    p.run(1);
    let card = p.game.card(ludevic);
    assert_eq!((card.rules.name.as_str(), p.zone(wurm)), ("Olag, Ludevic's Hubris", Zone::Exile), "{}", p.log());
    assert_eq!((card.now.power, card.now.toughness), (5, 5), "{}", p.log());
    let has = |t: &str| card.rules.types.has_subtype(t);
    assert!(has("Wurm") && has("Zombie"), "{:?}", card.rules.types);
    assert_eq!(card.rules.colors.count(), 3, "{}", p.log());
}

#[test]
fn an_aura_goes_to_the_player_who_attacked() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Island", "Swamp", "Swamp"]);
    let aura = p.hand(ME, &["Archnemesis"])[0];
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(ME, &["cast Archnemesis", "third", "yes"]);
    p.run(1);
    assert_eq!(p.game.card(aura).marks.enchants, Some(THIRD), "{}", p.log());
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.card(aura).marks.enchants, Some(YOU), "{}", p.log());
}

#[test]
fn the_first_equip_of_a_turn_can_be_free() {
    let mut p = Position::new();
    p.field(ME, &["Bruenor Battlehammer", "Grizzly Bears"]);
    let stars = p.field(ME, &["Vulshok Morningstar", "Vulshok Morningstar"]);
    let lands = p.field(ME, &["Plains", "Plains", "Plains"]);
    p.moves(ME, &["use Vulshok Morningstar", "another cost", "Grizzly Bears"]);
    // the second one is paid for
    p.moves(ME, &["use Vulshok Morningstar #1", "Grizzly Bears"]);
    p.run(1);
    assert!(stars.iter().all(|id| p.game.card(*id).attached_to.is_some()), "{}", p.log());
    assert_eq!(lands.iter().filter(|id| p.game.card(**id).tapped).count(), 2, "{}", p.log());
    // whoever can pay both ways chooses
    for (answer, tapped) in [("another cost", 0), ("2", 2)] {
        let mut p = Position::new();
        p.field(ME, &["Bruenor Battlehammer", "Grizzly Bears", "Vulshok Morningstar"]);
        let lands = p.field(ME, &["Plains", "Plains"]);
        p.moves(ME, &["use Vulshok Morningstar", answer, "Grizzly Bears"]);
        p.run(1);
        assert_eq!(lands.iter().filter(|id| p.game.card(**id).tapped).count(), tapped, "{}", p.log());
    }
}

#[test]
fn cycling_can_be_free_too() {
    let mut p = Position::new();
    p.field(ME, &["Gavi, Nest Warden"]);
    let lands = p.field(ME, &["Plains", "Plains", "Plains"]);
    let cards = p.hand(ME, &["Gilded Light", "Gilded Light"]);
    p.moves(ME, &["use Gilded Light", "another cost", "use Gilded Light"]);
    p.run(1);
    assert!(cards.iter().all(|id| p.zone(*id) == Zone::Graveyard), "{}", p.log());
    assert_eq!(lands.iter().filter(|id| p.game.card(**id).tapped).count(), 2, "{}", p.log());
    // with seven cards in hand always, and with six never
    for (others, free) in [(6, true), (5, false)] {
        let mut p = Position::new();
        p.field(ME, &["New Perspectives"]);
        p.hand(ME, &["Gilded Light"]);
        p.hand(ME, &vec!["Forest"; others]);
        p.run(1);
        assert_eq!(could(&p, "use Gilded Light"), free, "{others}: {}", p.log());
    }
}

#[test]
fn a_planeswalker_can_crew() {
    let mut p = Position::new();
    let [garruk, _] = p.field(ME, &["Garruk, Curse Breaker", "Heart of Kiran"])[..] else { panic!() };
    p.game.card_mut(garruk).counters = vec![(CounterKind::Loyalty, 5)];
    p.moves(ME, &["use Heart of Kiran", "attack Heart of Kiran"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
    assert_eq!(p.game.snap(garruk).counters(&CounterKind::Loyalty), 4, "{}", p.log());
}

#[test]
fn a_card_incorporates_mana_for_good() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Forest"]);
    let bears = p.hand(ME, &["Guildpact Greenwalker", "Grizzly Bears"])[1];
    p.moves(ME, &["cast Guildpact Greenwalker", "Grizzly Bears"]);
    p.run(1);
    let mana = |p: &Position, id| p.game.card(id).rules.mana_cost.clone().map(|m| (m.generic, m.symbols.len()));
    assert_eq!(mana(&p, bears), Some((2, 2)), "{}", p.log());
    // three lands are not enough now, and four are
    p.offered.borrow_mut().clear();
    p.run(2);
    assert!(!could(&p, "cast Grizzly Bears"), "{}", p.log());
    p.field(ME, &["Forest"]);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(2);
    let now = p.game.card(bears).now;
    assert_eq!((p.zone(bears), now.power, now.toughness), (Zone::Battlefield, 6, 6), "{}", p.log());
    assert_eq!(mana(&p, bears), Some((2, 2)), "{}", p.log());

    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain"]);
    let murder = p.hand(ME, &["Construction Arsonist", "Murder"])[1];
    p.moves(ME, &["cast Construction Arsonist", "Murder"]);
    p.run(2);
    assert_eq!(p.game.card(murder).rules.colors.count(), 2, "{}", p.log());
    p.field(ME, &["Swamp", "Swamp"]);
    p.field(YOU, &["Craw Wurm"]);
    p.moves(ME, &["cast Murder", "Craw Wurm"]);
    p.run(1);
    // it deals 2 damage as it is cast, and the Arsonist likes two colors
    assert_eq!((p.life(YOU), p.board(YOU).contains(&"Craw Wurm")), (18, false), "{}", p.log());
}

#[test]
fn a_card_gets_another_mana_cost_for_good() {
    let mut p = Position::new();
    p.field(ME, &["Plains"]);
    p.hand(ME, &["Thought Partition"]);
    let bears = p.hand(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["cast Thought Partition", "Grizzly Bears"]);
    p.run(1);
    let rules = &p.game.card(bears).rules;
    let mana = rules.mana_cost.clone().unwrap_or_default();
    assert_eq!((mana.generic, mana.symbols.len(), rules.colors.0), (5, 0, 1), "{}", p.log());
}

#[test]
fn a_source_that_the_ability_itself_has_returned_is_animated() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"]);
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.put(ME, Zone::Graveyard, &["Craving of Yeenoghu"]);
    p.moves(ME, &["use Craving of Yeenoghu", "Craw Wurm"]);
    p.run(1);
    // +3/+2 for the Aura, and -1/-1 for what it has gained
    let now = p.game.card(wurm).now;
    assert_eq!((now.power, now.toughness), (8, 5), "{}", p.log());
}

#[test]
fn riot_that_something_else_gives_is_asked_for_as_well() {
    for (answer, life, counters) in [("yes", 20, 1), ("no", 18, 0)] {
        let mut p = Position::new();
        p.field(ME, &["Rhythm of the Wild", "Forest", "Forest"]);
        let bears = p.hand(ME, &["Grizzly Bears"])[0];
        p.moves(ME, &["cast Grizzly Bears", answer]);
        if counters == 0 {
            p.moves(ME, &["attack Grizzly Bears"]);
        }
        p.run(1);
        assert_eq!((p.life(YOU), p.game.card(bears).counters.len()), (life, counters), "{}", p.log());
    }
}

#[test]
fn riot_is_asked_for_once_for_each_card_that_gives_it() {
    let mut p = Position::new();
    p.field(ME, &["Rhythm of the Wild", "Rhythm of the Wild", "Rhythm of the Wild", "Forest", "Forest"]);
    let bears = p.hand(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &["cast Grizzly Bears", "yes", "yes", "no", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.snap(bears).counters(&CounterKind::P1P1), 2, "{}", p.log());
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn planeswalkers_share_their_loyalty_abilities() {
    let mut p = Position::new();
    let others = ["Garruk, Curse Breaker", "Nicol Bolas, Dragon-God", "Kasmina, Enigma Sage"];
    let walkers = p.field(ME, &others);
    for id in &walkers {
        p.game.card_mut(*id).counters = vec![(CounterKind::Loyalty, 4)];
    }
    p.run(1);
    // each has three of its own. Kasmina gives hers to the others, and Bolas takes those of both
    let n: Vec<_> = walkers.iter().map(|id| p.game.card(*id).rules.activated.len()).collect();
    assert_eq!((n[0], n[2]), (6, 3), "{n:?}: {}", p.log());
    assert!(n[1] >= 9, "{n:?}");
}

/// Mairsil with a card in exile that has an ability for {B}, and two lands for it.
fn mairsil() -> Position {
    let mut p = Position::new();
    p.field(ME, &["Island", "Swamp", "Swamp", "Mountain"]);
    p.hand(ME, &["Mairsil, the Pretender", "Evolved Sleeper"]);
    p.moves(ME, &["cast Mairsil, the Pretender", "yes", "Evolved Sleeper"]);
    p.run(1);
    p.field(ME, &["Swamp", "Swamp"]);
    p.moves(ME, &["use Mairsil, the Pretender"]);
    p
}

#[test]
fn abilities_of_caged_cards_are_used_once_a_turn() {
    let mut p = mairsil();
    p.run(1);
    let mairsil = p.game.battlefield.iter().find(|id| p.game.name(**id) == "Mairsil, the Pretender").copied();
    let now = p.game.card(mairsil.unwrap()).now;
    // it became a Human Cleric with base power and toughness 2/2
    assert_eq!((now.power, now.toughness), (2, 2), "{}", p.log());
    // and again in the next turn
    p.moves(ME, &["use Mairsil, the Pretender"]);
    p.run(1);
}

#[test]
#[should_panic(expected = "never happened")]
fn and_not_twice_in_the_same_turn() {
    let mut p = mairsil();
    p.moves(ME, &["use Mairsil, the Pretender"]);
    p.run(1);
}

#[test]
fn any_mana_pays_for_the_abilities_of_the_chosen_card() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Island"]);
    p.field(YOU, &["Evolved Sleeper"]);
    let fence = p.hand(ME, &["Scheming Fence"])[0];
    p.moves(ME, &["cast Scheming Fence", "Evolved Sleeper"]);
    p.run(2);
    // {B} out of a land that makes {W} or {U}
    p.moves(ME, &["use Scheming Fence"]);
    p.run(1);
    assert!(p.game.card(fence).rules.types.has_subtype("Cleric"), "{}", p.log());
}

#[test]
fn only_what_has_such_an_ability_is_a_target() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Magewright's Stone", "Prodigal Sorcerer", "Grizzly Bears"]);
    p.moves(ME, &["use Prodigal Sorcerer", "you", "use Magewright's Stone", "use Prodigal Sorcerer", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    let mut p = Position::new();
    p.field(ME, &["Island", "Magewright's Stone", "Grizzly Bears"]);
    p.run(1);
    assert!(!could(&p, "use Magewright's Stone"), "{}", p.log());
}

#[test]
fn the_elemental_has_the_abilities_of_its_target() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Quicksilver Elemental"]);
    p.field(YOU, &["Prodigal Sorcerer"]);
    p.moves(ME, &["use Quicksilver Elemental", "Prodigal Sorcerer", "use Quicksilver Elemental", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 19, "{}", p.log());
}

#[test]
fn the_player_to_the_right_gets_the_rope() {
    let mut p = Position::with_players(3);
    let rope = p.field(ME, &["Hithlain Rope"])[0];
    p.field(ME, &["Forest", "Forest"]);
    p.moves(ME, &["use Hithlain Rope #1"]);
    p.run(1);
    assert_eq!(p.game.card(rope).controller, THIRD, "{}", p.log());
}

#[test]
fn what_enchants_a_player_comes_off_if_it_becomes_a_creature() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp"]);
    let curse = p.hand(ME, &["Curse of Leeches"])[0];
    p.moves(ME, &["cast Curse of Leeches", "you"]);
    p.run(3);
    let card = p.game.card(curse);
    assert_eq!((card.rules.name.as_str(), card.marks.enchants), ("Leeching Lurker", None), "{}", p.log());
}

#[test]
fn what_a_loser_had_leaves_nothing_behind() {
    // an Aura that is phased out together with what it enchants
    let mut p = Position::with_players(3);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    let aura = p.field(ME, &["Essence Leak", "Island"])[0];
    p.game.card_mut(aura).attached_to = Some(bears);
    p.hand(ME, &["Slip Out the Back"]);
    p.moves(ME, &["cast Slip Out the Back", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(aura), p.game.card(aura).attached_to), (Zone::PhasedOut, Some(bears)), "{}", p.log());
    p.game.player_mut(YOU).life = 0;
    p.run(1);
    assert_eq!(p.game.card(aura).attached_to, None, "{}", p.log());
    // the last one takes a spell along
    let mut p = Position::new();
    p.field(YOU, &["Swamp", "Swamp", "Swamp"]);
    p.hand(YOU, &["Murder"]);
    p.field(ME, &["Mountain", "Grizzly Bears"]);
    p.hand(ME, &["Shock"]);
    p.game.player_mut(YOU).life = 2;
    p.moves(YOU, &["cast Murder", "Grizzly Bears"]);
    p.moves(ME, &["respond", "cast Shock", "you"]);
    p.run(2);
    assert_eq!((p.game.winner, p.game.stack.len()), (Some(Some(ME)), 0), "{}", p.log());
}

#[test]
fn types_that_java_does_not_know_are_forgotten() {
    // Minotaur Child Guest, and no list has Child
    let mut p = Position::new();
    let champion = p.field(ME, &["Wee Champion"])[0];
    assert_eq!(p.game.card(champion).rules.types.subtypes, ["Minotaur", "Guest"]);
}

#[test]
fn cards_of_a_player_who_has_lost_do_not_count_as_exiled() {
    let mut p = Position::with_players(3);
    p.field(ME, &["River Song's Diary", "Mountain", "Mountain"]);
    p.field(YOU, &["Mountain", "Mountain"]);
    p.hand(ME, &["Shock", "Shock"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "third", "cast Shock", "third"]);
    p.moves(YOU, &["main1", "cast Shock", "third", "cast Shock", "third"]);
    p.run(2);
    p.game.player_mut(YOU).life = 0;
    p.run(2);
    assert!(p.game.player(YOU).lost, "{}", p.log());
    // CR 800.4a: they have left the game, and two are not four
    assert!(!p.log().contains("if there are four or more cards exiled"), "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("after its owner has lost")), "{}", p.log());
}

#[test]
fn creatures_without_abilities_do_not_devour() {
    for splendor in [false, true] {
        let mut p = Position::new();
        p.field(ME, &["Swamp", "Swamp", "Swamp", "Swamp", "Swamp", "Swamp", "Craw Wurm", "Grizzly Bears"]);
        let feaster = p.hand(ME, &["Feaster of Fools"])[0];
        if splendor {
            let aura = p.field(YOU, &["Overwhelming Splendor"])[0];
            p.game.card_mut(aura).marks.enchants = Some(ME);
        }
        p.moves(ME, &["cast Feaster of Fools"]);
        if !splendor {
            p.moves(ME, &["yes", "Craw Wurm", "Grizzly Bears"]);
        }
        p.run(1);
        let devoured = p.game.card(feaster).marks.devoured.len();
        assert_eq!(devoured, if splendor { 0 } else { 2 }, "{}", p.log());
    }
}

#[test]
fn a_gargoyle_that_is_back_can_only_haunt_itself() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 7]);
    p.hand(ME, &["Necromantic Selection"]);
    let gargoyle = p.field(YOU, &["Graven Dominator"])[0];
    p.moves(ME, &["cast Necromantic Selection", "Graven Dominator"]);
    p.run(1);
    // it was exiled from the battlefield then
    assert_eq!(p.zone(gargoyle), Zone::Exile, "{}", p.log());
}

#[test]
fn a_bestowed_card_stays_an_aura_if_its_host_goes_with_a_loser() {
    let mut p = Position::with_players(3);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.field(ME, &["Forest", "Forest"]);
    let elk = p.hand(ME, &["Trickster's Elk"])[0];
    p.moves(ME, &["cast Trickster's Elk with Bestow", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.card(elk).attached_to, Some(bears), "{}", p.log());
    p.game.player_mut(YOU).life = 0;
    p.run(1);
    assert_eq!(p.zone(elk), Zone::Graveyard, "{}", p.log());
}

#[test]
fn what_happens_at_the_end_of_turn_is_also_set_up_for_what_has_left() {
    let mut p = Position::new();
    p.field(ME, &["Chimeric Coils", "Island", "Island"]);
    p.field(YOU, &["Forest", "Forest", "Forest"]);
    p.hand(YOU, &["Naturalize"]);
    p.moves(ME, &["use Chimeric Coils", "1"]);
    p.moves(YOU, &["respond", "cast Naturalize", "Chimeric Coils"]);
    p.run(1);
    assert!(p.log().contains("Chimeric Coils triggers: Sacrifice at End"), "{}", p.log());
}

#[test]
fn each_other_creature_becomes_a_copy_of_the_chosen_one() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island", "Island", "Craw Wurm", "Grizzly Bears", "Grizzly Bears"]);
    p.hand(ME, &["Sakashima's Will"]);
    let clone = "Choose a creature you control. Each other creature you control becomes a copy of that creature \
                 until end of turn.";
    p.moves(
        ME,
        &["cast Sakashima's Will", clone, "Craw Wurm", "attack Craw Wurm", "attack Craw Wurm", "attack Craw Wurm"],
    );
    p.run(1);
    assert_eq!(p.life(YOU), 2, "{}", p.log());
}

#[test]
fn an_embalmed_vizier_is_a_white_zombie_whatever_it_copies() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island", "Island", "Island", "Grizzly Bears"]);
    p.put(ME, Zone::Graveyard, &["Vizier of Many Faces"]);
    p.moves(ME, &["use Vizier of Many Faces", "yes", "Grizzly Bears"]);
    p.run(1);
    let token = p.game.battlefield.iter().copied().find(|id| p.game.card(*id).token).expect("a token");
    let rules = &p.game.card(token).rules;
    assert_eq!((rules.name.as_str(), rules.colors.0, &rules.mana_cost), ("Grizzly Bears", 1, &None), "{}", p.log());
    assert!(rules.types.has_subtype("Zombie") && rules.types.has_subtype("Bear"), "{:?}", rules.types);
    // cast from the hand it is just a Bear
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island", "Island", "Grizzly Bears"]);
    let vizier = p.hand(ME, &["Vizier of Many Faces"])[0];
    p.moves(ME, &["cast Vizier of Many Faces", "yes", "Grizzly Bears"]);
    p.run(1);
    let rules = &p.game.card(vizier).rules;
    assert_eq!((rules.name.as_str(), rules.mana_cost.is_some()), ("Grizzly Bears", true), "{}", p.log());
    assert!(!rules.types.has_subtype("Zombie"), "{:?}", rules.types);
}

#[test]
fn a_shapeshifter_stops_being_a_copy_when_it_is_turned_down() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island", "Island", "Island", "Craw Wurm"]);
    let shifter = p.hand(ME, &["Vesuvan Shapeshifter"])[0];
    p.moves(ME, &["cast Vesuvan Shapeshifter", "yes", "Craw Wurm"]);
    p.run(2);
    assert_eq!(p.game.card(shifter).rules.name, "Craw Wurm", "{}", p.log());
    p.moves(ME, &["yes"]);
    p.run(1);
    assert!(p.game.card(shifter).face.is_down(), "{}", p.log());
    assert_eq!(p.game.card(shifter).now.power, 2, "{}", p.log());
}

#[test]
fn a_planeswalker_can_be_used_again() {
    let mut p = Position::new();
    p.field(ME, &["The Chain Veil", "Island", "Island", "Island", "Island"]);
    let jace = p.field(ME, &["Jace, Mirror Mage"])[0];
    p.game.card_mut(jace).counters = vec![(CounterKind::Loyalty, 4)];
    p.moves(ME, &["use Jace, Mirror Mage", "use The Chain Veil", "use Jace, Mirror Mage"]);
    p.run(1);
    // twice +1, and no life is lost for not using any
    let loyalty = p.game.snap(jace).counters(&CounterKind::Loyalty);
    assert_eq!((loyalty, p.life(ME)), (6, 20), "{}", p.log());
}

#[test]
fn a_false_peace_begins_with_the_next_turn() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Grizzly Bears"]);
    p.hand(ME, &["False Peace"]);
    p.moves(ME, &["cast False Peace", "me", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    // there is no combat in my next turn, so this has to wait for the turn after it
    p.moves(ME, &["attack Grizzly Bears"]);
    p.run(4);
    let log = p.log();
    let second = log.rfind("Grizzly Bears (2/2) attacks").expect("an attack");
    assert!(second > log.find("Turn 5, ").expect("a fifth turn"), "{log}");
    assert_eq!(p.life(YOU), 16, "{log}");
}

#[test]
fn halfdane_changes_at_the_end_of_the_next_upkeep() {
    let mut p = Position::new();
    let halfdane = p.field(ME, &["Halfdane"])[0];
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    let size = |p: &Position| (p.game.card(halfdane).now.power, p.game.card(halfdane).now.toughness);
    p.run(1);
    assert_eq!(size(&p), (6, 4), "{}", p.log());
    p.run(1);
    assert_eq!(size(&p), (6, 4), "{}", p.log());
    // without another creature nothing new is chosen, and it ends
    p.game.card_mut(wurm).damage = 4;
    p.run(1);
    assert_ne!(size(&p), (6, 4), "{}", p.log());
}

#[test]
fn a_world_at_war_fights_twice() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain", "Mountain", "Grizzly Bears"]);
    p.hand(ME, &["World at War"]);
    p.moves(ME, &["attack Grizzly Bears", "main2", "cast World at War", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn squee_comes_back_from_anywhere() {
    for zone in [Zone::Graveyard, Zone::Exile] {
        let mut p = Position::new();
        p.field(ME, &["Mountain", "Mountain", "Mountain"]);
        let squee = p.put(ME, zone, &["Squee, the Immortal"])[0];
        p.moves(ME, &["cast Squee, the Immortal"]);
        p.run(1);
        assert_eq!(p.zone(squee), Zone::Battlefield, "{zone:?}: {}", p.log());
    }
}

#[test]
fn abilities_can_be_safe_from_being_countered() {
    for (punk, life) in [(false, 20), (true, 19)] {
        let mut p = Position::new();
        p.field(ME, &["Prodigal Sorcerer"]);
        if punk {
            p.field(ME, &["Spider-Punk"]);
        }
        p.field(YOU, &["Island"]);
        p.hand(YOU, &["Stifle"]);
        p.moves(ME, &["use Prodigal Sorcerer", "you"]);
        p.moves(YOU, &["respond", "cast Stifle"]);
        p.run(1);
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}

#[test]
fn nobody_sacrifices_creatures_or_pays_life_as_a_cost() {
    let mut p = Position::new();
    p.field(ME, &["Angel of Jubilation", "Subversive Acolyte", "Swamp", "Swamp"]);
    p.run(1);
    assert!(!could(&p, "use Subversive Acolyte"), "{}", p.log());
    let mut p = Position::new();
    let acolyte = p.field(ME, &["Subversive Acolyte", "Swamp", "Swamp"])[0];
    let cleric = "CARDNAME becomes a Human Cleric. It gets +1/+1 and gains lifelink.";
    p.moves(ME, &["use Subversive Acolyte", cleric]);
    p.run(1);
    // it becomes a Human Cleric. Java looks for one type with the name `Human Cleric`, and so it has none
    let card = p.game.card(acolyte);
    assert_eq!(card.now.power, card.rules.power + 1, "{}", p.log());
    assert_eq!(card.rules.types.subtypes, ["Human", "Cleric"], "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("Subversive Acolyte")), "{}", p.log());
}

#[test]
fn tokens_of_the_master_stay() {
    let mut p = Position::with_players(3);
    p.field(ME, &["The Master, Multiplied"]);
    p.moves(ME, &["attack The Master, Multiplied", "yes"]);
    p.run(1);
    let masters = p.board(ME).iter().filter(|n| **n == "The Master, Multiplied").count();
    assert_eq!(masters, 2, "{}", p.log());
}

#[test]
fn an_opponent_gets_the_angel() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Balefang the Unslayable"]);
    p.moves(ME, &["cast Balefang the Unslayable"]);
    p.run(1);
    assert_eq!(p.board(YOU), ["Baneslayer Angel"], "{}", p.log());
}

#[test]
fn copies_can_lack_what_made_them() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Inchblade Companion", "Grizzly Bears"]);
    p.moves(ME, &["use Inchblade Companion", "Grizzly Bears"]);
    p.run(1);
    let token = p.game.battlefield.iter().copied().find(|id| p.game.card(*id).token).expect("a token");
    let rules = &p.game.card(token).rules;
    assert_eq!((rules.name.as_str(), rules.triggers.len()), ("Inchblade Companion", 0), "{}", p.log());
    // a kicked Jace brings another one with one counter
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island", "Island", "Island"]);
    p.hand(ME, &["Jace, Mirror Mage"]);
    p.moves(ME, &["cast Jace, Mirror Mage", "1"]);
    p.run(1);
    let token = p.game.battlefield.iter().copied().find(|id| p.game.card(*id).token).expect("a token");
    assert_eq!(p.game.snap(token).counters(&CounterKind::Loyalty), 1, "{}", p.log());
}

#[test]
fn a_mirror_match_blocks_everything() {
    let mut p = Position::new();
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.field(YOU, &["Island", "Island", "Island", "Island", "Island", "Island"]);
    p.hand(YOU, &["Mirror Match"]);
    p.moves(ME, &["attack Craw Wurm"]);
    p.moves(YOU, &["declareblockers", "cast Mirror Match"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(wurm)), (20, Zone::Graveyard), "{}", p.log());
}

#[test]
fn oil_makes_the_fuseling_stronger() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"]);
    let fuseling = p.hand(ME, &["Exuberant Fuseling"])[0];
    p.moves(ME, &["cast Exuberant Fuseling"]);
    p.run(1);
    let card = p.game.card(fuseling);
    assert_eq!(card.now.power, card.rules.power + 1, "{}", p.log());
}

#[test]
fn the_irencrag_becomes_an_equipment_if_i_like() {
    for (answer, name) in [("yes", "Everflame, Heroes' Legacy"), ("no", "The Irencrag")] {
        let mut p = Position::new();
        let crag = p.field(ME, &["The Irencrag", "Mountain", "Mountain", "Mountain"])[0];
        p.hand(ME, &["Squee, the Immortal"]);
        p.moves(ME, &["cast Squee, the Immortal", answer]);
        p.run(1);
        let rules = &p.game.card(crag).rules;
        assert_eq!((rules.name.as_str(), rules.types.has_subtype("Equipment")), (name, answer == "yes"), "{}", p.log());
    }
}

#[test]
fn a_stolen_identity_keeps_its_owner_tapped() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island", "Island"]);
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    let wall = p.hand(ME, &["Wall of Stolen Identity"])[0];
    p.moves(ME, &["cast Wall of Stolen Identity", "yes", "Craw Wurm"]);
    p.run(1);
    assert!(p.game.card(wurm).tapped, "{}", p.log());
    p.run(1);
    assert_eq!((p.game.card(wall).rules.name.as_str(), p.game.card(wurm).tapped), ("Craw Wurm", true), "{}", p.log());
}

#[test]
fn mana_gives_riot() {
    let mut p = Position::new();
    let domri = p.field(ME, &["Domri, Chaos Bringer", "Forest"])[0];
    p.game.card_mut(domri).counters = vec![(CounterKind::Loyalty, 5)];
    let bears = p.hand(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Domri, Chaos Bringer", "cast Grizzly Bears", "yes"]);
    p.run(1);
    assert_eq!(p.game.snap(bears).counters(&CounterKind::P1P1), 1, "{}", p.log());
}

#[test]
fn miracles_can_cost_less_than_the_card() {
    // {1}{W}{W} less {4} is {W}{W}
    let mut p = Position::new();
    p.field(ME, &["Aminatou, Veil Piercer", "Plains", "Plains"]);
    p.run(1);
    // the upkeep looks at it first, and leaves it there
    let anthem = p.put(ME, Zone::Library, &["Glorious Anthem"])[0];
    p.game.player_mut(ME).library.rotate_right(1);
    p.run(1);
    p.moves(ME, &["then yes", "then cast Glorious Anthem"]);
    p.run(1);
    assert_eq!(p.zone(anthem), Zone::Battlefield, "{}", p.log());
}

#[test]
fn vampires_have_madness_for_their_mana_cost() {
    let mut p = Position::new();
    p.field(ME, &["Falkenrath Gorger", "Mountain", "Swamp", "Swamp"]);
    p.hand(ME, &["Faithless Looting", "Forest"]);
    let vampire = p.hand(ME, &["Vampire Interloper"])[0];
    p.moves(ME, &["cast Faithless Looting", "Vampire Interloper", "Forest", "then cast Vampire Interloper"]);
    p.run(1);
    assert_eq!(p.zone(vampire), Zone::Battlefield, "{}", p.log());
}

#[test]
fn outlaws_have_encore_for_as_much_as_they_cost() {
    let mut p = Position::new();
    let lands = p.field(ME, &["Swamp", "Swamp", "Swamp"]);
    p.field(ME, &["Graywater's Fixer"]);
    p.put(ME, Zone::Graveyard, &["Vampire Interloper", "Goblin Guide"]);
    // a Vampire Scout is none, but the Fixer's own kind is
    let fixer = p.put(ME, Zone::Graveyard, &["Construction Arsonist"])[0];
    p.moves(ME, &["use Construction Arsonist"]);
    p.run(1);
    assert_eq!(p.zone(fixer), Zone::Exile, "{}", p.log());
    assert_eq!(lands.iter().filter(|id| p.game.card(**id).tapped).count(), 2, "{}", p.log());
}

#[test]
fn it_can_be_plotted_from_the_library() {
    let mut p = Position::new();
    p.field(ME, &["Fblthp, Lost on the Range", "Forest", "Forest"]);
    let bears = p.put(ME, Zone::Library, &["Grizzly Bears"])[0];
    // not while something else is on top
    p.run(1);
    assert!(!could(&p, "special Plot Grizzly Bears"), "{}", p.log());
    p.run(1);
    // it is the second card, as the first one is drawn
    let at = p.game.player(ME).library.iter().position(|id| *id == bears).expect("it is there");
    p.game.player_mut(ME).library.remove(at);
    p.game.player_mut(ME).library.insert(1, bears);
    p.moves(ME, &["special Plot Grizzly Bears"]);
    p.run(1);
    assert!(p.zone(bears) == Zone::Exile && p.game.card(bears).plotted, "{}", p.log());
    // plot was only given to it in the library, and still it can be cast now
    p.moves(ME, &["cast Grizzly Bears with Plotted"]);
    p.run(2);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_creature_with_little_power_dies_to_little_damage() {
    for (zilortha, dies) in [(false, false), (true, true)] {
        let mut p = Position::new();
        p.field(ME, &["Mountain"]);
        // 2/5
        let vizier = p.field(YOU, &["Gavi, Nest Warden"])[0];
        if zilortha {
            p.field(ME, &["Zilortha, Strength Incarnate"]);
        }
        let own = p.field(ME, &["Gavi, Nest Warden"])[0];
        p.hand(ME, &["Shock"]);
        p.moves(ME, &["cast Shock", "Gavi, Nest Warden"]);
        p.run(1);
        // only my own creatures, and the first Gavi is mine
        let gone = [own, vizier].iter().any(|id| p.zone(*id) == Zone::Graveyard);
        assert_eq!(gone, dies, "{}", p.log());
    }
}

#[test]
fn a_ghoul_is_as_large_as_what_it_has_eaten() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp", "Swamp", "Swamp", "Swamp", "Swamp"]);
    p.put(ME, Zone::Graveyard, &["Craw Wurm", "Grizzly Bears"]);
    let ghoul = p.hand(ME, &["Sutured Ghoul"])[0];
    p.moves(ME, &["cast Sutured Ghoul", "Craw Wurm", "Grizzly Bears"]);
    p.run(1);
    let now = p.game.card(ghoul).now;
    assert_eq!((now.power, now.toughness), (8, 6), "{}", p.log());
}

#[test]
fn a_taxi_is_a_copy_for_one_turn_and_remembers_what_of() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Grizzly Bears", "Grizzly Bears"]);
    p.put(ME, Zone::Graveyard, &["Craw Wurm"]);
    let taxi = p.hand(ME, &["Dermotaxi"])[0];
    p.moves(ME, &["cast Dermotaxi", "Craw Wurm"]);
    p.run(2);
    for _ in 0..2 {
        p.moves(ME, &["use Dermotaxi", "attack Craw Wurm"]);
        p.run(2);
    }
    assert_eq!(p.life(YOU), 8, "{}", p.log());
    assert_eq!(p.game.card(taxi).rules.name, "Dermotaxi", "{}", p.log());
}

#[test]
fn takklemaggot_returns_as_an_enchantment_that_remembers() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp", "Swamp"]);
    p.field(YOU, &["Goblin Guide"]);
    let maggot = p.hand(ME, &["Takklemaggot"])[0];
    p.moves(ME, &["cast Takklemaggot", "Goblin Guide"]);
    // -0/-1 at each of their upkeeps, until it dies and there is nothing else to enchant
    p.run(6);
    assert_eq!(p.zone(maggot), Zone::Battlefield, "{}", p.log());
    assert!(!p.game.card(maggot).rules.types.has_subtype("Aura"), "{}", p.log());
    let before = p.life(YOU);
    p.run(2);
    assert_eq!(p.life(YOU), before - 1, "{}", p.log());
}

#[test]
fn cosima_comes_back_with_what_she_has_seen() {
    let mut p = Position::new();
    let cosima = p.field(ME, &["Cosima, God of the Voyage"])[0];
    p.moves(ME, &["yes"]);
    p.run(1);
    assert_eq!(p.zone(cosima), Zone::Exile, "{}", p.log());
    p.hand(ME, &["Island", "Island"]);
    p.moves(ME, &["main1", "play Island", "yes"]);
    p.run(2);
    assert_eq!(p.zone(cosima), Zone::Exile, "{}", p.log());
    p.moves(ME, &["main1", "play Island", "no"]);
    p.run(2);
    assert_eq!(p.zone(cosima), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.game.snap(cosima).counters(&CounterKind::P1P1), 1, "{}", p.log());
}

#[test]
fn a_hidden_agent_is_turned_up_for_its_mana_cost() {
    let mut p = Position::new();
    p.field(ME, &["Disguise Agent", "Forest", "Forest", "Forest", "Forest", "Forest"]);
    let bears = p.hand(ME, &["Grizzly Bears"])[0];
    p.game.card_mut(bears).commander = true;
    p.moves(ME, &["cast Grizzly Bears with FaceDown", "main2", "special TurnUp Grizzly Bears"]);
    p.run(1);
    // three for a card that is face down, and {1}{G} for this one
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
    assert_eq!((p.game.card(bears).face.is_down(), tapped), (false, 5), "{}", p.log());
}

#[test]
fn a_creature_remembers_the_spell_that_was_exiled_for_it() {
    let mut p = Position::new();
    p.field(ME, &["Massimo, the Magician", "Forest", "Forest"]);
    let shock = p.put(ME, Zone::Graveyard, &["Shock"])[0];
    p.hand(ME, &["Grizzly Bears"]);
    p.moves(ME, &["cast Grizzly Bears", "Shock"]);
    p.run(2);
    assert_eq!(p.zone(shock), Zone::Exile, "{}", p.log());
    p.moves(ME, &["attack Grizzly Bears", "then cast Shock", "then you"]);
    p.run(1);
    // two from the Bears and two from the copy, while the card stays where it is
    assert_eq!((p.life(YOU), p.zone(shock)), (16, Zone::Exile), "{}", p.log());
}

#[test]
fn a_spell_becomes_a_creature_that_casts_it() {
    let mut p = Position::new();
    p.field(ME, &["Magar of the Magic Strings", "Mountain", "Swamp", "Swamp"]);
    let shock = p.put(ME, Zone::Graveyard, &["Shock"])[0];
    p.moves(ME, &["use Magar of the Magic Strings", "Shock"]);
    p.run(2);
    assert_eq!(p.game.card(shock).now.power, 3, "{}", p.log());
    p.moves(ME, &["attack a face-down card", "then cast Shock", "then you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 15, "{}", p.log());
}

#[test]
fn a_card_from_exile_can_have_undaunted() {
    let mut p = Position::new();
    p.field(ME, &["Durnan of the Yawning Portal", "Forest"]);
    let bears = p.put(ME, Zone::Library, &["Grizzly Bears"])[0];
    p.game.player_mut(ME).library.rotate_right(1);
    p.game.player_mut(ME).library.swap(0, 1);
    p.moves(ME, &["attack Durnan of the Yawning Portal", "then Grizzly Bears", "main2", "cast Grizzly Bears"]);
    p.run(1);
    // {1}{G} is only {G} against one opponent
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

#[test]
fn what_the_saga_exiled_is_cast_with_any_mana() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Swamp", "Mountain"]);
    p.hand(ME, &["King Narfi's Betrayal"]);
    let bears = p.put(YOU, Zone::Graveyard, &["Grizzly Bears"])[0];
    p.moves(ME, &["cast King Narfi's Betrayal", "then Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.zone(bears), Zone::Exile, "{}", p.log());
    p.moves(ME, &["main1", "cast Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.game.card(bears).controller), (Zone::Battlefield, ME), "{}", p.log());
}

#[test]
fn snow_mana_casts_what_is_frozen() {
    for (land, cast) in [("Snow-Covered Swamp", true), ("Swamp", false)] {
        let mut p = Position::new();
        p.field(ME, &["Draugr Necromancer", land, land, "Mountain", "Prodigal Sorcerer"]);
        let bears = p.field(YOU, &["Grizzly Bears"])[0];
        p.hand(ME, &["Shock"]);
        p.moves(ME, &["cast Shock", "Grizzly Bears"]);
        p.run(1);
        // it would have died
        assert_eq!(p.zone(bears), Zone::Exile, "{}", p.log());
        assert_eq!(p.game.snap(bears).counters(&CounterKind::named("ICE")), 1, "{}", p.log());
        p.run(1);
        p.offered.borrow_mut().clear();
        if cast {
            p.moves(ME, &["cast Grizzly Bears"]);
        }
        p.run(1);
        assert_eq!(could(&p, "cast Grizzly Bears"), cast, "{}", p.log());
        assert_eq!(p.zone(bears) == Zone::Battlefield, cast, "{}", p.log());
    }
}

#[test]
fn a_spell_is_cast_by_swinging_home() {
    // Isamaru is legendary and white, Grizzly Bears are not legendary
    let mut p = Position::new();
    let peter = p.field(ME, &["Peter Parker"])[0];
    p.field(ME, &["Forest", "Plains", "Island", "Forest", "Plains", "Island", "Plains", "Plains"]);
    let sick = p.field(ME, &["Craw Wurm"])[0];
    p.moves(ME, &["use Peter Parker", "attack Craw Wurm"]);
    p.run(2);
    assert_ne!(p.game.card(peter).face, Face::Original, "{}", p.log());
    p.hand(ME, &["Isamaru, Hound of Konda", "Grizzly Bears"]);
    p.offered.borrow_mut().clear();
    p.moves(ME, &["attack Craw Wurm", "main2", "cast Isamaru, Hound of Konda with WebSlinging", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(sick), Zone::Hand, "{}", p.log());
    assert!(p.board(ME).contains(&"Isamaru, Hound of Konda"), "{}", p.log());
    assert!(!could(&p, "cast Grizzly Bears with WebSlinging"));
}

#[test]
fn a_shapeshifter_says_what_the_top_of_the_graveyard_says() {
    let mut p = Position::new();
    let shifter = p.field(ME, &["Volrath's Shapeshifter", "Island", "Island"])[0];
    let angel = p.put(ME, Zone::Graveyard, &["Serra Angel"])[0];
    p.hand(ME, &["Goblin Guide", "Island"]);
    p.moves(ME, &["attack Serra Angel", "main2", "use Serra Angel", "Goblin Guide"]);
    p.run(1);
    // it flew for four, and now it is a Goblin with haste
    assert_eq!(p.life(YOU), 16, "{}", p.log());
    let card = p.game.card(shifter);
    assert_eq!((card.rules.name.as_str(), card.now.power, card.now.kws.has(Kw::Haste)), ("Goblin Guide", 2, true));
    assert!(!card.now.kws.has(Kw::Flying) && card.rules.types.has_subtype("Goblin"), "{:?}", card.rules.types);
    // a copy of it is none of that
    assert_eq!(card.original().name, "Volrath's Shapeshifter");
    // without a creature on top it is only itself
    p.put(ME, Zone::Graveyard, &["Island"]);
    p.game.refresh();
    assert_eq!((p.game.name(shifter), p.game.card(shifter).now.power), ("Volrath's Shapeshifter", 0));
    assert_eq!(p.zone(angel), Zone::Graveyard);
}

#[test]
fn the_text_of_another_card_can_help_others() {
    let mut p = Position::new();
    p.field(ME, &["Volrath's Shapeshifter"]);
    let elves = p.field(ME, &["Llanowar Elves"])[0];
    let before = p.game.card(elves).now.power;
    p.put(ME, Zone::Graveyard, &["Elvish Archdruid"]);
    p.game.refresh();
    assert_eq!(p.game.card(elves).now.power, before + 1);
}

#[test]
fn a_monster_is_made_of_others() {
    for (cards, zone) in [(2, Zone::Battlefield), (1, Zone::Graveyard)] {
        let mut p = Position::new();
        p.field(ME, &["Swamp", "Swamp", "Swamp", "Swamp"]);
        let parts = p.put(ME, Zone::Graveyard, &["Craw Wurm", "Grizzly Bears"][..cards]);
        let monster = p.hand(ME, &["Frankenstein's Monster"])[0];
        p.moves(ME, &["cast Frankenstein's Monster", "2"]);
        if cards == 2 {
            p.moves(ME, &["then Craw Wurm", "then Grizzly Bears", "then 1", "then 0"]);
        }
        p.run(1);
        assert_eq!(p.zone(monster), zone, "{}", p.log());
        let gone = parts.iter().filter(|id| p.zone(**id) == Zone::Exile).count();
        // without enough of them none is taken. Java: `ConditionCheckSVar$ CheckYard`
        assert_eq!(gone, if cards == 2 { 2 } else { 0 }, "{}", p.log());
        if cards == 2 {
            // 0/1, one +2/+0 and one +0/+2
            let now = p.game.card(monster).now;
            assert_eq!((now.power, now.toughness), (2, 3), "{}", p.log());
        }
    }
}

#[test]
fn a_deck_has_to_fit_its_companion() {
    let all = [
        "Umori, the Collector",
        "Gyruda, Doom of Depths",
        "Zirda, the Dawnwaker",
        "Obosh, the Preypiercer",
        "Kaheera, the Orphanguard",
        "Keruga, the Macrosage",
        "Lutri, the Spellchaser",
        "Yorion, Sky Nomad",
        "Lurrus of the Dream-Den",
    ];
    let open = |cards: &[&str]| {
        let mut p = Position::new();
        p.put(ME, Zone::Library, cards);
        p.game.add_sideboard(ME, all.iter().map(|n| common::rules(n)).collect());
        let found = p.game.possible_companions(ME);
        found.iter().map(|id| p.game.name(*id).split([',', ' ']).next().unwrap().to_owned()).collect::<Vec<_>>()
    };
    // ten Forests: only the size is wrong
    let most = ["Umori", "Gyruda", "Zirda", "Obosh", "Kaheera", "Keruga", "Lutri", "Lurrus"];
    assert_eq!(open(&[]), most);
    assert_eq!(open(&["Forest"; 70]), [&most[..7], &["Yorion", "Lurrus"]].concat());
    // {1}{G}, a Bear, and twice the same
    assert_eq!(open(&["Grizzly Bears", "Grizzly Bears"]), ["Umori", "Gyruda", "Lurrus"]);
    // {4}{G}{G}, a Wurm
    assert_eq!(open(&["Craw Wurm"]), ["Umori", "Gyruda", "Keruga", "Lutri"]);
    // a creature and an instant for {R} share no type
    assert_eq!(open(&["Llanowar Elves", "Shock"]), ["Zirda", "Obosh", "Lutri", "Lurrus"]);
}

#[test]
fn a_companion_is_taken_into_the_hand_for_three() {
    let mut p = Position::new();
    p.game.add_sideboard(ME, vec![common::rules("Lurrus of the Dream-Den")]);
    let lurrus = p.game.possible_companions(ME)[0];
    p.game.make_companion(lurrus);
    let lands = p.field(ME, &["Forest", "Forest", "Forest"]);
    p.field(YOU, &["Forest", "Forest", "Forest"]);
    p.moves(ME, &["special Companion Lurrus of the Dream-Den"]);
    p.run(1);
    assert_eq!(p.zone(lurrus), Zone::Hand, "{}", p.log());
    assert!(lands.iter().all(|id| p.game.card(*id).tapped), "{}", p.log());
    // whose turn it is not cannot do it
    let offered = p.offered.borrow().iter().any(|(who, what)| *who == YOU && what.starts_with("special Companion"));
    assert!(!offered);
}

#[test]
fn a_companion_is_chosen_before_the_game() {
    for choice in ["Lutri, the Spellchaser", "nothing"] {
        let mut p = Position::new();
        p.game.add_sideboard(ME, vec![common::rules("Lutri, the Spellchaser")]);
        let lutri = p.game.player(ME).sideboard[0];
        p.moves(ME, &[choice]);
        p.from_start = true;
        p.run(1);
        let there = if choice == "nothing" { Zone::Sideboard } else { Zone::Command };
        assert_eq!((p.zone(lutri), p.game.card(lutri).companion), (there, choice != "nothing"), "{}", p.log());
    }
}

#[test]
fn what_comes_back_has_lost_what_it_had() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 10]);
    p.field(ME, &["The Guardian of Forever"]);
    let wall = p.field(ME, &["Flowstone Wall"])[0];
    // six times +1/-1 waits on the stack while it is sacrificed, and does nothing to the card in the graveyard
    p.moves(ME, &["use Flowstone Wall"; 6]);
    p.moves(ME, &["use The Guardian of Forever", "Flowstone Wall"]);
    p.run(1);
    assert_eq!(p.zone(wall), Zone::Battlefield, "{}", p.log());
}

#[test]
fn what_left_with_its_equipment_gets_no_counters() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Plains", "Plains", "Plains", "Plains"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let cleaver = p.field(ME, &["Tarrian's Soulcleaver"])[0];
    p.field(ME, &["Craw Wurm"]);
    p.game.card_mut(cleaver).attached_to = Some(bears);
    p.game.refresh();
    p.hand(ME, &["Planar Cleansing"]);
    p.moves(ME, &["cast Planar Cleansing"]);
    p.run(1);
    assert!(p.log().contains("Tarrian's Soulcleaver triggers"), "{}", p.log());
    assert_eq!((p.zone(bears), p.game.snap(bears).counters(&CounterKind::P1P1)), (Zone::Graveyard, 0), "{}", p.log());
}

#[test]
fn everybody_else_loses_when_somebody_wins() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Felidar Sovereign"]);
    p.game.player_mut(ME).life = 40;
    let wurm = p.field(THIRD, &["Craw Wurm"])[0];
    p.run(1);
    assert_eq!(p.game.winner, Some(Some(ME)), "{}", p.log());
    assert!(p.game.player(YOU).lost && p.game.player(THIRD).lost && !p.game.player(ME).lost);
    // Java takes away what they had, except for the last of them
    assert!(p.game.player(YOU).gone && p.zone(wurm) == Zone::Battlefield, "{}", p.log());
}
