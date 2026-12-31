//! Cards that were among the last to become playable, one or a few for each thing that only they need.

mod common;

use common::{ME, Position, YOU};
use rf_engine::rules::{CounterKind, Kw, Zone};

fn with_lands() -> Position {
    let mut p = Position::new();
    for who in [ME, YOU] {
        for land in ["Plains", "Island", "Swamp", "Mountain", "Forest"] {
            p.field(who, &[land, land, land]);
        }
    }
    p
}

fn counters(p: &Position, id: rf_engine::state::CardId) -> i32 {
    p.game.card(id).counters.iter().map(|(_, n)| n).sum()
}

// --- effects that count effects ---

#[test]
fn a_second_approach_of_the_second_sun_wins() {
    let mut p = with_lands();
    p.hand(ME, &["Approach of the Second Sun", "Approach of the Second Sun"]);
    p.moves(ME, &["cast Approach of the Second Sun"]);
    p.run(1);
    assert_eq!(p.life(ME), 27, "{}", p.log());
    assert_eq!(p.game.name(p.game.player(ME).library[6]), "Approach of the Second Sun", "{}", p.log());
    p.run(1);
    p.moves(ME, &["cast Approach of the Second Sun"]);
    p.run(1);
    assert!(p.log().contains("me wins"), "{}", p.log());
}

#[test]
fn a_gollum_remembers_whom_it_has_hurt() {
    for attacks in [true, false] {
        let mut p = with_lands();
        p.field(ME, &["Gollum, Obsessed Stalker", "Ajani's Welcome"]);
        p.hand(ME, &["Grizzly Bears"]);
        if attacks {
            p.moves(ME, &["attack Gollum, Obsessed Stalker"]);
        }
        p.moves(ME, &["main2", "cast Grizzly Bears"]);
        p.run(1);
        assert_eq!(p.life(YOU), if attacks { 18 } else { 20 }, "{}", p.log());
    }
}

#[test]
fn a_rainbow_dash_cashes_in_her_badges() {
    let mut p = with_lands();
    p.field(ME, &["Rainbow Dash", "Wind Drake", "Wind Drake", "Wind Drake", "Wind Drake"]);
    for _ in 0..3 {
        p.moves(ME, &["attack Rainbow Dash", "attack Wind Drake", "attack Wind Drake"]);
        p.run(2);
    }
    let badges = p.game.player(ME).command.len();
    assert_eq!(badges, 9, "{}", p.log());
}

#[test]
fn a_fourth_yidaro_comes_to_the_battlefield() {
    let mut p = with_lands();
    p.hand(ME, &["Yidaro, Wandering Monster"; 4]);
    p.field(ME, &["Mountain"]);
    p.moves(ME, &["use Yidaro, Wandering Monster"; 4]);
    p.run(1);
    let here = p.game.battlefield.iter().filter(|id| p.game.name(**id).starts_with("Yidaro")).count();
    assert_eq!(here, 1, "{}", p.log());
}

// --- exiled with the source of an effect ---

#[test]
fn a_rod_of_absorption_gives_back_what_it_took() {
    let mut p = with_lands();
    let rod = p.field(ME, &["Rod of Absorption"])[0];
    let shock = p.hand(ME, &["Shock"])[0];
    p.moves(ME, &["cast Shock", "you", "main2", "use Rod of Absorption", "1", "cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(rod)), (16, Zone::Graveyard), "{}", p.log());
    assert_ne!(p.zone(shock), Zone::Library);
}

#[test]
fn a_forgers_foundry_can_keep_what_it_paid_for() {
    let mut p = Position::new();
    p.field(ME, &["Forger's Foundry"]);
    let opt = p.hand(ME, &["Opt"])[0];
    p.moves(ME, &["cast Opt", "then yes"]);
    p.run(1);
    assert_eq!(p.zone(opt), Zone::Exile, "{}", p.log());
}

#[test]
fn a_river_songs_diary_fills_up() {
    let mut p = with_lands();
    p.field(ME, &["River Song's Diary", "Mountain"]);
    let shocks = p.hand(ME, &["Shock"; 4]);
    p.moves(ME, &["cast Shock", "you", "cast Shock", "you", "cast Shock", "you", "cast Shock", "you"]);
    p.run(2);
    assert!(shocks.iter().all(|id| p.zone(*id) == Zone::Exile), "{}", p.log());
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 10, "{}", p.log());
}

// --- phasing for longer ---

#[test]
fn an_oubliette_lets_go_when_it_leaves() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Oubliette"]);
    p.moves(ME, &["cast Oubliette"]);
    p.run(3);
    assert_eq!(p.zone(bears), Zone::PhasedOut, "{}", p.log());
    p.hand(YOU, &["Naturalize"]);
    p.moves(YOU, &["cast Naturalize", "Oubliette"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.game.card(bears).tapped), (Zone::Battlefield, true), "{}", p.log());
    assert!(p.game.player(ME).command.is_empty());
}

#[test]
fn an_out_of_time_counts_whom_it_takes() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let spell = p.hand(ME, &["Out of Time"])[0];
    p.moves(ME, &["cast Out of Time"]);
    p.run(2);
    assert_eq!(
        (p.zone(wurm), p.zone(bears), counters(&p, spell)),
        (Zone::PhasedOut, Zone::PhasedOut, 2),
        "{}",
        p.log()
    );
    p.run(3);
    assert_eq!((p.zone(wurm), p.zone(bears)), (Zone::Battlefield, Zone::Battlefield), "{}", p.log());
}

#[test]
fn a_pandorica_keeps_it_while_it_is_tapped() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.field(ME, &["The Pandorica"]);
    p.moves(ME, &["use The Pandorica", "Craw Wurm"]);
    p.run(2);
    assert_eq!(p.zone(wurm), Zone::PhasedOut, "{}", p.log());
    assert!(!p.board(YOU).contains(&"Craw Wurm"));
}

// --- attached to players ---

#[test]
fn a_bitterheart_witch_curses() {
    let mut p = with_lands();
    p.field(ME, &["Bitterheart Witch"]);
    p.hand(ME, &["Shock"]);
    let curse = p.put(ME, Zone::Library, &["Curse of the Pierced Heart"])[0];
    p.moves(ME, &["cast Shock", "Bitterheart Witch", "then you", "then yes", "then Curse of the Pierced Heart"]);
    p.run(1);
    assert_eq!(p.game.card(curse).marks.enchants, Some(YOU), "{}", p.log());
}

#[test]
fn a_lynde_hands_curses_on() {
    let mut p = with_lands();
    p.field(ME, &["Lynde, Cheerful Tormentor"]);
    let curse = p.hand(YOU, &["Curse of the Pierced Heart"])[0];
    p.run(1);
    p.moves(YOU, &["cast Curse of the Pierced Heart", "me"]);
    p.run(1);
    assert_eq!(p.game.card(curse).marks.enchants, Some(ME), "{}", p.log());
    p.moves(ME, &["then yes", "then Curse of the Pierced Heart"]);
    p.run(1);
    assert_eq!(p.game.card(curse).marks.enchants, Some(YOU), "{}", p.log());
    assert_eq!(p.game.player(ME).hand.len(), 3, "{}", p.log());
}

#[test]
fn an_enchantment_alteration_moves_an_aura() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Grizzly Bears", "Craw Wurm", "Holy Strength"]);
    p.game.card_mut(ids[2]).attached_to = Some(ids[0]);
    p.hand(ME, &["Enchantment Alteration"]);
    p.moves(ME, &["cast Enchantment Alteration", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.game.card(ids[2]).attached_to, Some(ids[1]), "{}", p.log());
}

// --- classes ---

#[test]
fn an_artists_talent_adds_to_damage() {
    let mut p = with_lands();
    p.field(ME, &["Artist's Talent"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["use Artist's Talent", "use Artist's Talent", "main2", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn an_innkeepers_talent_doubles_counters_on_players_too() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Innkeeper's Talent", "Grizzly Bears"])[1];
    p.moves(ME, &["use Innkeeper's Talent", "use Innkeeper's Talent"]);
    p.run(1);
    assert_eq!(counters(&p, bears), 2, "{}", p.log());
}

// --- what causes damage ---

#[test]
fn a_bronze_horse_shrugs_off_spells_that_target_it() {
    for (others, dies) in [(true, false), (false, true)] {
        let mut p = with_lands();
        let horse = p.field(YOU, &["Bronze Horse"])[0];
        if others {
            p.field(YOU, &["Grizzly Bears"]);
        }
        p.hand(ME, &["Char"]);
        p.moves(ME, &["cast Char", "Bronze Horse"]);
        p.run(1);
        assert_eq!(p.zone(horse) == Zone::Graveyard, dies, "{}", p.log());
    }
}

#[test]
fn an_imodane_repeats_what_a_spell_did_to_its_only_target() {
    let mut p = with_lands();
    p.field(ME, &["Imodane, the Pyrohammer"]);
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Shock", "Pyroclasm"]);
    p.moves(ME, &["cast Shock", "Craw Wurm", "cast Pyroclasm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn a_silhouette_is_safe_from_what_targets_it() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(YOU, &["Silhouette"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Grizzly Bears"]);
    p.moves(YOU, &["respond", "cast Silhouette"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

// --- choosing players by targeting them ---

#[test]
fn a_cruel_entertainment_lets_them_play_each_other() {
    let mut p = with_lands();
    p.hand(ME, &["Cruel Entertainment"]);
    p.moves(ME, &["cast Cruel Entertainment", "me", "you"]);
    p.run(1);
    assert!(p.game.player_ids().all(|q| p.game.player(q).reigns.iter().any(|r| r.by != q)), "{}", p.log());
}

#[test]
fn a_captains_maneuver_sends_damage_elsewhere() {
    let mut p = with_lands();
    p.hand(ME, &["Captain's Maneuver"]);
    p.hand(YOU, &["Char"]);
    p.run(1);
    p.moves(YOU, &["cast Char", "me"]);
    p.moves(ME, &["respond", "cast Captain's Maneuver", "3", "me", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (19, 15), "{}", p.log());
}

// --- regeneration with more to it ---

#[test]
fn a_matopi_golem_comes_back_smaller() {
    let mut p = with_lands();
    let golem = p.field(ME, &["Matopi Golem"])[0];
    p.hand(ME, &["Char"]);
    p.moves(ME, &["use Matopi Golem", "main2", "cast Char", "Matopi Golem"]);
    p.run(1);
    assert_eq!((p.zone(golem), counters(&p, golem)), (Zone::Battlefield, 1), "{}", p.log());
}

#[test]
fn a_skeleton_scavengers_pays_for_each_counter() {
    let mut p = with_lands();
    let bones = p.hand(ME, &["Skeleton Scavengers"])[0];
    p.hand(ME, &["Char"]);
    p.moves(ME, &["cast Skeleton Scavengers", "use Skeleton Scavengers", "main2", "cast Char", "Skeleton Scavengers"]);
    p.run(1);
    assert_eq!((p.zone(bones), counters(&p, bones)), (Zone::Battlefield, 2), "{}", p.log());
}

#[test]
fn a_debt_of_loyalty_takes_whom_it_saves() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Debt of Loyalty", "Doom Blade"]);
    p.moves(ME, &["cast Debt of Loyalty", "main2", "cast Doom Blade"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.game.card(wurm).controller), (Zone::Battlefield, ME), "{}", p.log());
}

// --- effects that their source keeps in mind ---

#[test]
fn an_unstable_amulet_only_allows_the_last_card() {
    let mut p = with_lands();
    p.hand(ME, &["Unstable Amulet"]);
    let cards = p.put(ME, Zone::Library, &["Shock", "Grizzly Bears"]);
    p.game.player_mut(ME).library.rotate_right(2);
    p.moves(ME, &["cast Unstable Amulet", "use Unstable Amulet"]);
    p.run(1);
    assert_eq!((p.zone(cards[0]), p.game.player(ME).command.len()), (Zone::Exile, 1), "{}", p.log());
}

// --- bidding life ---

#[test]
fn an_illicit_auction_goes_to_who_pays_more() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Illicit Auction"]);
    p.moves(ME, &["cast Illicit Auction", "yes", "2", "yes", "1", "no"]);
    p.moves(YOU, &["yes", "1", "no", "no"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU), p.game.card(wurm).controller), (16, 20, ME), "{}", p.log());
}

#[test]
fn a_mages_contest_counters_if_you_win() {
    for (theirs, lives) in [(&["then no"][..], (19, 20)), (&["then yes", "then 3", "then no"][..], (18, 16))] {
        let mut p = with_lands();
        p.hand(ME, &["Mages' Contest"]);
        p.hand(YOU, &["Shock"]);
        p.run(1);
        p.moves(YOU, &["cast Shock", "me"]);
        p.moves(YOU, theirs);
        p.moves(ME, &["respond", "cast Mages' Contest", "then no", "then no"][..theirs.len().min(2) + 2]);
        p.run(1);
        assert_eq!((p.life(ME), p.life(YOU)), lives, "{}", p.log());
    }
}

// --- paying life on the way in ---

#[test]
fn a_minion_of_the_wastes_is_as_large_as_what_was_paid() {
    let mut p = with_lands();
    let minion = p.hand(ME, &["Minion of the Wastes"])[0];
    p.moves(ME, &["cast Minion of the Wastes", "7"]);
    p.run(1);
    assert_eq!((p.life(ME), p.game.card(minion).now.power), (13, 7), "{}", p.log());
}

#[test]
fn a_nameless_race_is_limited_by_white_cards() {
    let mut p = with_lands();
    p.field(YOU, &["Savannah Lions"]);
    p.put(YOU, Zone::Graveyard, &["Savannah Lions"]);
    let race = p.hand(ME, &["Nameless Race"])[0];
    p.moves(ME, &["cast Nameless Race", "2"]);
    p.run(1);
    assert_eq!((p.life(ME), p.game.card(race).now.power), (18, 2), "{}", p.log());
}

// --- tapping by whoever controls it ---

#[test]
fn a_power_sink_drains_who_does_not_pay() {
    let mut p = with_lands();
    p.hand(ME, &["Power Sink"]);
    let bears = p.hand(YOU, &["Grizzly Bears"])[0];
    p.run(1);
    p.moves(YOU, &["cast Grizzly Bears", "then no"]);
    p.moves(ME, &["respond", "cast Power Sink", "3"]);
    p.run(1);
    let untapped = p.game.battlefield.iter().filter(|id| {
        let c = p.game.card(**id);
        c.controller == YOU && !c.tapped
    });
    assert_eq!((p.zone(bears), untapped.count()), (Zone::Graveyard, 0), "{}", p.log());
}

#[test]
fn a_sands_of_time_turns_everything_over() {
    let mut p = Position::new();
    let ids = p.field(ME, &["Grizzly Bears", "Craw Wurm", "Sands of Time"]);
    p.game.card_mut(ids[0]).tapped = true;
    p.run(1);
    let tapped: Vec<_> = ids.iter().map(|id| p.game.card(*id).tapped).collect();
    assert_eq!(tapped, [false, true, true], "{}", p.log());
}

// --- directions ---

#[test]
fn a_mystic_barrier_protects_all_but_the_next() {
    for (way, safe) in [("left", true), ("right", false)] {
        let mut p = Position::with_players(3);
        p.field(ME, &["Raging Goblin", "Mystic Barrier"]);
        // whom I may attack is the player next to me on that side
        p.moves(ME, &["then left"]);
        if way == "right" {
            p = Position::with_players(3);
            p.field(ME, &["Raging Goblin", "Mystic Barrier"]);
            p.moves(ME, &["then right"]);
        }
        let to = if safe { "attack Raging Goblin" } else { "attack Raging Goblin at third" };
        p.moves(ME, &[to]);
        p.run(1);
        assert!(p.log().contains("Raging Goblin (1/1) attacks"), "{way} {}", p.log());
    }
}

#[test]
fn an_order_of_succession_goes_around() {
    let mut p = Position::with_players(3);
    for land in ["Island", "Island", "Island", "Island"] {
        p.field(ME, &[land]);
    }
    let mine = p.field(ME, &["Grizzly Bears"])[0];
    let yours = p.field(YOU, &["Craw Wurm"])[0];
    let theirs = p.field(common::THIRD, &["Raging Goblin"])[0];
    p.hand(ME, &["Order of Succession"]);
    p.moves(ME, &["cast Order of Succession", "left"]);
    p.run(1);
    let who = [mine, yours, theirs].map(|id| p.game.card(id).controller);
    assert_eq!(who, [common::THIRD, ME, YOU], "{}", p.log());
}

// --- more events that something can replace ---

#[test]
fn an_alms_collector_shares_what_others_draw() {
    let mut p = with_lands();
    p.field(YOU, &["Alms Collector"]);
    p.hand(ME, &["Counsel of the Soratami"]);
    p.moves(ME, &["cast Counsel of the Soratami"]);
    p.run(1);
    assert_eq!((p.game.player(ME).hand.len(), p.game.player(YOU).hand.len()), (1, 1), "{}", p.log());
}

#[test]
fn a_bruvac_doubles_what_is_milled() {
    let mut p = with_lands();
    p.field(ME, &["Bruvac the Grandiloquent"]);
    p.hand(ME, &["Tome Scour"]);
    p.moves(ME, &["cast Tome Scour", "you"]);
    p.run(1);
    assert_eq!(p.game.player(YOU).graveyard.len(), 10, "{}", p.log());
}

#[test]
fn a_deification_leaves_one_loyalty() {
    let mut p = with_lands();
    p.hand(ME, &["Deification"]);
    p.field(ME, &["Grizzly Bears"]);
    let chandra = p.field(ME, &["Nicol Bolas, Planeswalker"])[0];
    p.game.card_mut(chandra).counters = vec![(CounterKind::Loyalty, 2)];
    p.moves(ME, &["cast Deification", "Bolas"]);
    p.run(1);
    p.field(YOU, &["Craw Wurm"]);
    p.moves(YOU, &["attack Craw Wurm at Nicol Bolas, Planeswalker"]);
    p.run(1);
    assert_eq!((p.zone(chandra), counters(&p, chandra)), (Zone::Battlefield, 1), "{}", p.log());
}

#[test]
fn a_fear_of_sleep_paralysis_keeps_them_stunned() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Fear of Sleep Paralysis"]);
    p.moves(ME, &["cast Fear of Sleep Paralysis", "Craw Wurm"]);
    p.run(4);
    assert_eq!((p.game.card(wurm).tapped, counters(&p, wurm)), (true, 1), "{}", p.log());
}

#[test]
fn an_eligeth_draws_instead_of_scrying() {
    let mut p = with_lands();
    p.field(ME, &["Eligeth, Crossroads Augur"]);
    p.hand(ME, &["Opt"]);
    p.moves(ME, &["cast Opt"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 2, "{}", p.log());
}

#[test]
fn a_kenessos_looks_one_deeper() {
    let mut p = with_lands();
    p.field(ME, &["Kenessos, Priest of Thassa"]);
    p.hand(ME, &["Opt"]);
    p.moves(ME, &["cast Opt"]);
    p.run(1);
    assert!(p.log().contains("me scries 2"), "{}", p.log());
}

#[test]
fn a_topography_tracker_explores_twice() {
    let mut p = with_lands();
    let tracker = p.field(ME, &["Topography Tracker", "Map Token"])[0];
    p.put(ME, Zone::Library, &["Shock", "Shock"]);
    p.game.player_mut(ME).library.rotate_right(2);
    p.moves(ME, &["use Map Token", "Topography Tracker"]);
    p.run(1);
    assert_eq!(counters(&p, tracker), 2, "{}", p.log());
}

#[test]
fn a_sanctuary_blade_asks_for_a_color_each_time() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Sanctuary Blade", "Grizzly Bears"])[1];
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["use Sanctuary Blade", "then red"]);
    p.run(1);
    assert_eq!(p.game.card(bears).now.power, 4, "{}", p.log());
    // it cannot be targeted any more
    p.moves(YOU, &["cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

#[test]
fn an_averna_takes_a_land_from_a_cascade() {
    let mut p = with_lands();
    p.field(ME, &["Averna, the Chaos Bloom"]);
    p.hand(ME, &["Bloodbraid Elf"]);
    let ids = p.put(ME, Zone::Library, &["Forest", "Shock"]);
    p.game.player_mut(ME).library.rotate_right(2);
    p.moves(ME, &["cast Bloodbraid Elf", "Forest"]);
    p.run(1);
    assert_eq!((p.zone(ids[0]), p.game.card(ids[0]).tapped), (Zone::Battlefield, true), "{}", p.log());
}

#[test]
fn a_bewitching_leechcraft_has_to_be_fed() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Grizzly Bears", "Bewitching Leechcraft"]);
    p.game.card_mut(ids[1]).attached_to = Some(ids[0]);
    p.game.card_mut(ids[0]).counters = vec![(CounterKind::P1P1, 1)];
    p.game.card_mut(ids[0]).tapped = true;
    p.run(1);
    assert_eq!((p.game.card(ids[0]).tapped, counters(&p, ids[0])), (false, 0), "{}", p.log());
    p.game.card_mut(ids[0]).tapped = true;
    p.run(2);
    assert!(p.game.card(ids[0]).tapped, "{}", p.log());
}

#[test]
fn a_font_of_agonies_fills_with_life_that_is_paid() {
    let mut p = with_lands();
    let font = p.field(ME, &["Font of Agonies"])[0];
    p.hand(ME, &["Minion of the Wastes"]);
    p.moves(ME, &["cast Minion of the Wastes", "5"]);
    p.run(1);
    assert_eq!(counters(&p, font), 5, "{}", p.log());
}

#[test]
fn a_guile_steals_what_it_counters() {
    let mut p = with_lands();
    p.field(ME, &["Guile"]);
    p.hand(ME, &["Counterspell"]);
    p.hand(YOU, &["Char"]);
    p.run(1);
    p.moves(YOU, &["cast Char", "me"]);
    p.moves(ME, &["respond", "cast Counterspell", "then cast Char", "then you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (18, 16), "{}", p.log());
}

#[test]
fn a_leader_draws_before_anyone_connives() {
    let mut p = Position::new();
    let leader = p.field(ME, &["Leader, Super-Genius"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["then Shock"]);
    p.run(1);
    assert_eq!((p.game.player(ME).hand.len(), counters(&p, leader)), (2, 1), "{}", p.log());
}

#[test]
fn a_retriever_phoenix_comes_back_for_learning() {
    let mut p = with_lands();
    let phoenix = p.put(ME, Zone::Graveyard, &["Retriever Phoenix"])[0];
    p.hand(ME, &["Retriever Phoenix"]);
    p.moves(ME, &["cast Retriever Phoenix", "then yes"]);
    p.run(1);
    assert_eq!(p.zone(phoenix), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_tekuthal_proliferates_twice() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Tekuthal, Inquiry Dominus", "Grizzly Bears"]);
    p.game.card_mut(ids[1]).counters = vec![(CounterKind::P1P1, 1)];
    p.hand(ME, &["Steady Progress"]);
    p.moves(ME, &["cast Steady Progress", "Grizzly Bears", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(counters(&p, ids[1]), 3, "{}", p.log());
}

#[test]
fn a_beast_notices_creatures_that_turn_on_their_owner() {
    let mut p = with_lands();
    p.field(YOU, &["Craw Wurm"]);
    p.field(ME, &["Grizzly Bears"]);
    let beast = p.hand(ME, &["The Beast, Deathless Prince"])[0];
    p.moves(ME, &["cast The Beast, Deathless Prince", "Craw Wurm", "attack Craw Wurm", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.player(ME).hand.len(), counters(&p, beast)), (12, 1, 5), "{}", p.log());
}

/// Every use remembers what earlier ones sent away as well. Nobody is sent away again when all come back.
#[test]
fn a_moment_gives_everybody_back() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Grizzly Bears", "Craw Wurm", "The Moment"]);
    p.moves(ME, &["use The Moment", "Grizzly Bears"]);
    p.run(2);
    p.moves(ME, &["use The Moment"]);
    p.run(1);
    assert_eq!([p.zone(ids[0]), p.zone(ids[1])], [Zone::PhasedOut; 2], "{}", p.log());
    p.hand(YOU, &["Naturalize"]);
    p.moves(YOU, &["cast Naturalize", "The Moment"]);
    p.run(1);
    assert_eq!([p.zone(ids[0]), p.zone(ids[1])], [Zone::Battlefield; 2], "{}", p.log());
}

#[test]
fn an_aeon_engine_turns_the_order_around() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Aeon Engine"]);
    p.moves(ME, &["use Aeon Engine"]);
    p.run(2);
    assert!(p.log().contains("Turn 2, third's turn"), "{}", p.log());
}

// --- what cards do themselves about where they go ---

/// A permanent with one of these, and somebody else's Dauthi Voidwalker. Its owner says what happens.
#[test]
fn finality_counters_take_turns_with_other_replacements() {
    for (first, marked) in [("If Grizzly Bears would die, exile it instead.", 0), ("Voidwalker", 1)] {
        let mut p = with_lands();
        let bears = p.field(ME, &["Grizzly Bears"])[0];
        p.game.card_mut(bears).counters = vec![(CounterKind::Named("FINALITY".into()), 1)];
        p.field(YOU, &["Dauthi Voidwalker"]);
        p.hand(ME, &["Shock"]);
        let other = "If a card would be put into an opponent's graveyard from anywhere, instead exile it with a void \
                     counter on it.";
        let choice = if marked == 1 { other } else { first };
        p.moves(ME, &["cast Shock", "Grizzly Bears", &format!("then {choice}")]);
        p.run(1);
        assert_eq!((p.zone(bears), counters(&p, bears)), (Zone::Exile, marked), "{}", p.log());
    }
}

#[test]
fn madness_takes_turns_with_other_replacements() {
    for (choice, cast) in [("then Madness", true), ("", false)] {
        let mut p = with_lands();
        p.field(YOU, &["Dauthi Voidwalker"]);
        p.hand(ME, &["Fiery Temper"]);
        p.hand(YOU, &["Mind Rot"]);
        p.run(1);
        p.moves(YOU, &["cast Mind Rot", "me"]);
        if cast {
            p.moves(ME, &[choice, "then cast Fiery Temper", "then you"]);
        } else {
            let other = "If a card would be put into an opponent's graveyard from anywhere, instead exile it with a \
                         void counter on it.";
            p.moves(ME, &[&format!("then {other}")]);
        }
        p.run(1);
        assert_eq!(p.life(YOU), if cast { 17 } else { 20 }, "{}", p.log());
    }
}

/// What was unearthed is exiled wherever it would go. With a Voidwalker on the other side its controller chooses.
#[test]
fn unearth_takes_turns_with_other_replacements() {
    let void = "If a card would be put into an opponent's graveyard from anywhere, instead exile it with a void \
                counter on it.";
    let own = "If Creature would leave the battlefield,  exile it instead of putting it anywhere else.";
    for (choice, marked) in [(own, 0), (void, 1)] {
        let mut p = with_lands();
        let zombie = p.put(ME, Zone::Graveyard, &["Dregscape Zombie"])[0];
        p.field(YOU, &["Dauthi Voidwalker"]);
        p.hand(ME, &["Shock"]);
        p.moves(ME, &["use Dregscape Zombie", "main2", "cast Shock", "Dregscape Zombie", &format!("then {choice}")]);
        p.run(1);
        assert_eq!((p.zone(zombie), counters(&p, zombie)), (Zone::Exile, marked), "{}", p.log());
    }
}

#[test]
fn what_one_effect_took_still_replaces() {
    let mut p = with_lands();
    let walker = p.field(YOU, &["Dauthi Voidwalker", "Craw Wurm"])[0];
    let mine = p.field(ME, &["Grizzly Bears", "Raging Goblin"]);
    p.hand(YOU, &["Tergrid's Shadow"]);
    p.run(1);
    p.moves(YOU, &["cast Tergrid's Shadow"]);
    p.run(1);
    assert_eq!(p.zone(walker), Zone::Graveyard, "{}", p.log());
    let marked: Vec<_> = mine.iter().map(|id| (p.zone(*id), counters(&p, *id))).collect();
    assert_eq!(marked, [(Zone::Exile, 1); 2], "{}", p.log());
}

// --- batch 3 ---

/// I am safe from what my opponent controls, but not from my own things.
#[test]
fn protection_from_opponents() {
    let mut p = with_lands();
    let virtue = p.field(ME, &["Absolute Virtue"])[0];
    p.hand(YOU, &["Shock"]);
    p.hand(ME, &["Shock"]);
    p.moves(YOU, &["attack Raging Goblin", "cast Shock", "then you"]);
    p.field(YOU, &["Raging Goblin"]);
    p.moves(ME, &["main2", "cast Shock", "me"]);
    p.run(2);
    // two from my own Shock, none from theirs or from the Goblin
    assert_eq!((p.life(ME), p.life(YOU)), (18, 18), "{}", p.log());
    assert_eq!(p.zone(virtue), Zone::Battlefield);
}

#[test]
fn figure_of_fable_ends_up_with_protection_from_opponents() {
    let mut p = with_lands();
    p.field(ME, &["Forest"; 6]);
    let figure = p.field(ME, &["Figure of Fable"])[0];
    p.moves(ME, &["use Figure of Fable", "main2", "use Figure of Fable #1"]);
    p.run(2);
    p.moves(ME, &["use Figure of Fable #2"]);
    p.run(1);
    assert_eq!((p.game.card(figure).now.power, p.game.card(figure).now.toughness), (7, 8), "{}", p.log());
    let (theirs, mine) = (p.hand(YOU, &["Murder"])[0], p.hand(ME, &["Murder"])[0]);
    let target = rf_engine::state::Target::Card(p.game.obj(figure));
    assert!(!p.game.could_target(YOU, theirs, target));
    assert!(p.game.could_target(ME, mine, target));
}

/// The opponent who exiles the card is the one who may cast it.
#[test]
fn whoever_takes_a_card_with_allure_of_the_unknown_may_cast_it() {
    let mut p = with_lands();
    let top = p.put(ME, Zone::Library, &["Shock", "Murder", "Forest", "Forest", "Forest", "Forest"]);
    p.game.player_mut(ME).library.rotate_right(6);
    p.hand(ME, &["Allure of the Unknown"]);
    p.moves(ME, &["cast Allure of the Unknown"]);
    p.moves(YOU, &["then Shock", "then cast Shock", "then me"]);
    p.run(1);
    assert_eq!((p.life(ME), p.zone(top[0])), (18, Zone::Graveyard), "{}", p.log());
    assert!(top[1..].iter().all(|id| p.zone(*id) == Zone::Hand), "{}", p.log());
}

#[test]
fn memories_returning_takes_turns_with_an_opponent() {
    let mut p = with_lands();
    let top = p.put(ME, Zone::Library, &["Shock", "Murder", "Naturalize", "Mind Rot", "Unsummon"]);
    p.game.player_mut(ME).library.rotate_right(5);
    p.hand(ME, &["Memories Returning"]);
    p.moves(ME, &["cast Memories Returning", "then Shock", "then Naturalize"]);
    p.moves(YOU, &["then Murder", "then Mind Rot"]);
    p.run(1);
    let zones: Vec<_> = top.iter().map(|id| p.zone(*id)).collect();
    let (hand, library) = (Zone::Hand, Zone::Library);
    assert_eq!(zones, [hand, library, hand, library, hand], "{}", p.log());
    assert_eq!(p.game.player(ME).library.last(), Some(&top[3]), "{}", p.log());
}

/// Each opponent cannot cast them during their own next turn, and only then.
#[test]
fn sphinxs_decree_waits_for_the_next_turn_of_each_opponent() {
    let mut p = with_lands();
    p.hand(ME, &["Sphinx's Decree"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Sphinx's Decree"]);
    p.run(2);
    assert_eq!(p.game.player(YOU).hand.len(), 2, "{}", p.log());
    let shock = p.game.player(YOU).hand[0];
    p.moves(YOU, &["main1", "cast Shock", "me"]);
    p.run(2);
    assert_eq!((p.zone(shock), p.life(ME)), (Zone::Graveyard, 18), "{}", p.log());
}

/// The Arbor is untapped and attacks twice. The Bears could have attacked, but not in the second combat.
#[test]
#[should_panic(expected = "never happened: [\"attack Grizzly Bears\"]")]
fn only_lands_attack_in_the_combat_that_bumi_adds() {
    let mut p = with_lands();
    p.field(ME, &["Bumi, Unleashed", "Dryad Arbor", "Grizzly Bears"]);
    let arbor = "attack Dryad Arbor";
    p.moves(ME, &["attack Bumi, Unleashed", arbor, arbor, "attack Grizzly Bears"]);
    p.run(1);
}

#[test]
fn bumi_adds_a_combat() {
    let mut p = with_lands();
    p.field(ME, &["Bumi, Unleashed", "Dryad Arbor"]);
    p.moves(ME, &["attack Bumi, Unleashed", "attack Dryad Arbor", "attack Dryad Arbor"]);
    p.run(1);
    assert_eq!(p.life(YOU), 13, "{}", p.log());
}

fn last_night(moves: &[&str]) -> Position {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Craw Wurm", "Raging Goblin"]);
    p.hand(ME, &["Last Night Together"]);
    p.moves(ME, &[&["main2", "cast Last Night Together", "Grizzly Bears", "Craw Wurm"][..], moves].concat());
    p.run(1);
    p
}

#[test]
fn last_night_together_adds_a_combat_for_two() {
    let p = last_night(&["attack Grizzly Bears", "attack Craw Wurm"]);
    // 4 and 8 with their counters
    assert_eq!(p.life(YOU), 8, "{}", p.log());
}

#[test]
#[should_panic(expected = "never happened: [\"attack Raging Goblin\"]")]
fn nobody_else_attacks_after_last_night_together() {
    last_night(&["attack Grizzly Bears", "attack Craw Wurm", "attack Raging Goblin"]);
}

/// The Wurm is not blocked and the Bears fight mine. A shield for two damage takes one from each.
#[test]
fn a_shield_is_divided_between_me_and_my_creature() {
    let mut p = with_lands();
    let mine = p.field(ME, &["Grizzly Bears"])[0];
    p.field(YOU, &["Craw Wurm", "Hill Giant"]);
    p.hand(ME, &["Divine Deflection"]);
    p.run(1);
    p.moves(ME, &["cast Divine Deflection", "2", "you", "Grizzly Bears blocks Hill Giant", "then 1", "then 1"]);
    p.moves(YOU, &["attack Craw Wurm", "attack Hill Giant"]);
    p.run(1);
    // 5 of 6, and 2 of 3 are enough for the Bears
    assert_eq!((p.life(ME), p.life(YOU)), (15, 18), "{}", p.log());
    assert_eq!(p.zone(mine), Zone::Graveyard, "{}", p.log());
}

/// Whoever gets nothing of it is dealt all the damage.
#[test]
fn a_divided_shield_can_be_for_one_only() {
    // whoever is asked about first can take all of it, and then nobody asks about the other
    let cases = [(&["then 2"][..], 16, Zone::Graveyard), (&["then 0", "then 2"], 14, Zone::Battlefield)];
    for (shares, life, zone) in cases {
        let mut p = with_lands();
        let mine = p.field(ME, &["Centaur Courser"])[0];
        p.field(YOU, &["Craw Wurm", "Hill Giant"]);
        p.hand(ME, &["Divine Deflection"]);
        p.run(1);
        let moves = ["cast Divine Deflection", "2", "you", "Centaur Courser blocks Hill Giant"];
        p.moves(ME, &[&moves[..], shares].concat());
        p.moves(YOU, &["attack Craw Wurm", "attack Hill Giant"]);
        p.run(1);
        assert_eq!((p.life(ME), p.zone(mine), p.life(YOU)), (life, zone, 18), "{}", p.log());
    }
}

/// Everything that one source deals is divided in the same way, and dealt to somebody else instead.
#[test]
fn harms_way_moves_damage_away_from_several() {
    let mut p = with_lands();
    let mine = p.field(ME, &["Hill Giant"])[0];
    p.hand(YOU, &["Earthquake"]);
    p.hand(ME, &["Harm's Way"]);
    p.run(1);
    p.moves(YOU, &["cast Earthquake", "3"]);
    p.moves(ME, &["respond", "cast Harm's Way", "you", "Earthquake", "then 1", "then 1"]);
    p.run(1);
    // 3 - 1 to me, 3 - 1 to the Giant, and 3 + 2 to them
    assert_eq!((p.life(ME), p.life(YOU)), (18, 15), "{}", p.log());
    assert_eq!((p.zone(mine), p.game.card(mine).damage), (Zone::Battlefield, 0), "{}", p.log());
}

#[test]
fn an_opponent_chooses_the_mode_of_misfortune() {
    let good = "Put a +1/+1 counter on each creature you control. You gain 4 life.";
    let bad =
        "You put a -1/-1 counter on each creature that player controls and CARDNAME deals 4 damage to that player.";
    for (mode, lives, power) in [(good, (24, 20), 3), (bad, (20, 16), 2)] {
        let mut p = with_lands();
        let mine = p.field(ME, &["Grizzly Bears"])[0];
        let theirs = p.field(YOU, &["Hill Giant"])[0];
        p.hand(ME, &["Misfortune"]);
        p.moves(ME, &["cast Misfortune"]);
        p.moves(YOU, &[&format!("then {mode}")]);
        p.run(1);
        assert_eq!((p.life(ME), p.life(YOU)), lives, "{}", p.log());
        assert_eq!(p.game.card(mine).now.power, power, "{}", p.log());
        assert_eq!(p.game.card(theirs).now.power, if mode == good { 3 } else { 2 }, "{}", p.log());
    }
}

/// Only creatures of whoever chose can be destroyed, and that player draws.
#[test]
fn fatal_lore_is_about_whoever_chose_its_mode() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    let theirs = p.field(YOU, &["Hill Giant", "Craw Wurm"]);
    p.hand(ME, &["Fatal Lore"]);
    p.moves(ME, &["cast Fatal Lore", "then Hill Giant", "then Craw Wurm"]);
    p.moves(YOU, &["then You destroy up to two target creatures that opponent controls and that player draws up to three cards. Those creatures can't be regenerated.", "then 3"]);
    p.run(1);
    assert!(theirs.iter().all(|id| p.zone(*id) == Zone::Graveyard), "{}", p.log());
    assert_eq!((p.game.player(ME).hand.len(), p.game.player(YOU).hand.len()), (0, 3), "{}", p.log());
}

// cards: Predator's Gambit
#[test]
fn auras_count_the_creatures_of_whoever_controls_their_host() {
    let has = |others: &[&str], aura: &str, kw: Kw| {
        let mut p = with_lands();
        let giant = p.field(ME, &["Hill Giant"])[0];
        p.field(ME, others);
        p.field(YOU, &["Craw Wurm", "Raging Goblin"]);
        p.hand(ME, &[aura]);
        p.moves(ME, &[&format!("cast {aura}"), "Hill Giant"]);
        p.run(1);
        p.game.card(giant).now.kws.has(kw)
    };
    assert!(!has(&[], "Favorable Destiny", Kw::Shroud));
    assert!(has(&["Grizzly Bears"], "Favorable Destiny", Kw::Shroud));
    assert!(has(&[], "Predator's Gambit", Kw::Intimidate));
    assert!(!has(&["Grizzly Bears"], "Predator's Gambit", Kw::Intimidate));
}

/// Old Man of the Sea gives a creature back as soon as it is stronger than he is.
#[test]
fn old_man_of_the_sea_keeps_the_weak() {
    let mut p = with_lands();
    p.field(ME, &["Old Man of the Sea"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Old Man of the Sea", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.card(bears).controller, ME, "{}", p.log());
    p.hand(YOU, &["Giant Growth"]);
    p.moves(YOU, &["cast Giant Growth", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.card(bears).controller, YOU, "{}", p.log());
    // it does not come back when it is weak again
    p.run(1);
    assert_eq!((p.game.card(bears).controller, p.game.card(bears).now.power), (YOU, 2), "{}", p.log());
}

#[test]
fn rootwater_matriarch_keeps_what_is_enchanted() {
    let mut p = with_lands();
    p.field(ME, &["Rootwater Matriarch"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Favorable Destiny"]);
    p.moves(ME, &["cast Favorable Destiny", "Grizzly Bears", "main2", "use Rootwater Matriarch", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.card(bears).controller, ME, "{}", p.log());
    p.hand(YOU, &["Naturalize"]);
    p.moves(YOU, &["cast Naturalize", "Favorable Destiny"]);
    p.run(1);
    assert_eq!(p.game.card(bears).controller, YOU, "{}", p.log());
}

/// What I get is no stronger than what I give.
#[test]
fn spawnbroker_gets_nothing_stronger() {
    let mut p = with_lands();
    let giant = p.field(ME, &["Hill Giant"])[0];
    let theirs = p.field(YOU, &["Craw Wurm", "Grizzly Bears"]);
    p.hand(ME, &["Spawnbroker"]);
    p.moves(ME, &["cast Spawnbroker", "Hill Giant", "then yes"]);
    p.run(1);
    let controllers = [giant, theirs[0], theirs[1]].map(|id| p.game.card(id).controller);
    assert_eq!(controllers, [YOU, YOU, ME], "{}", p.log());
}

#[test]
fn moraug_untaps_everything_for_another_combat() {
    let mut p = with_lands();
    p.field(ME, &["Moraug, Fury of Akoum", "Grizzly Bears"]);
    p.hand(ME, &["Forest"]);
    let (moraug, bears) = ("attack Moraug, Fury of Akoum", "attack Grizzly Bears");
    // the added combat comes right after the main phase in which the land is played
    p.moves(ME, &[moraug, bears, "main2", "play Forest", moraug, bears]);
    p.run(1);
    // each gets +1/+0 for each time it has attacked: 7 + 3, then 8 + 4
    assert_eq!(p.life(YOU), 20 - 10 - 12, "{}", p.log());
}

/// Played before combat, the added combat comes first, and only at its beginning does anything untap: the combat of
/// the turn follows with whoever is still untapped. With two lands there are two added ones.
#[test]
fn moraug_adds_a_combat_before_the_one_of_the_turn() {
    for lands in [1, 2] {
        let mut p = with_lands();
        let moraug = p.field(ME, &["Moraug, Fury of Akoum", "Exploration"])[0];
        p.hand(ME, &["Forest", "Forest"]);
        p.moves(ME, &[&["play Forest"; 2][..lands], &["attack Moraug, Fury of Akoum"; 2][..lands]].concat());
        p.run(1);
        let damage = (1..=lands as i32).map(|n| 6 + n).sum::<i32>();
        assert_eq!(p.life(YOU), 20 - damage, "{lands}: {}", p.log());
        assert_eq!(p.game.combats_over, lands as i32 + 1);
        assert!(p.game.card(moraug).tapped);
    }
}

/// Only what I turn up counts.
#[test]
fn growing_dread_watches_what_i_turn_up() {
    let mut p = with_lands();
    let mine = p.put(ME, Zone::Hand, &["Battering Craghorn"])[0];
    let theirs = p.put(YOU, Zone::Hand, &["Battering Craghorn"])[0];
    p.field(ME, &["Growing Dread"]);
    p.moves(ME, &["cast Battering Craghorn with FaceDown", "main2", "special TurnUp Battering Craghorn"]);
    p.run(1);
    p.moves(YOU, &["cast Battering Craghorn with FaceDown", "main2", "special TurnUp Battering Craghorn"]);
    p.run(1);
    assert_eq!((counters(&p, mine), counters(&p, theirs)), (1, 0), "{}", p.log());
}

/// The first instant, the first sorcery and the first Otter each turn.
#[test]
fn alania_copies_the_first_of_each_kind() {
    let mut p = with_lands();
    p.field(ME, &["Alania, Divergent Storm"]);
    p.hand(ME, &["Shock", "Shock", "Lava Spike"]);
    let shock = ["main2", "cast Shock", "you", "then yes", "then you"];
    p.moves(ME, &[&shock[..], &["cast Shock", "you", "cast Lava Spike", "you", "then yes", "then you"]].concat());
    p.run(1);
    // two copies, and each lets them draw a card
    assert_eq!((p.life(YOU), p.game.player(YOU).hand.len()), (20 - 2 * 3 - 3 * 2, 2), "{}", p.log());
}

#[test]
fn bold_plagiarist_gets_the_same_counters() {
    let mut p = with_lands();
    let thief = p.field(ME, &["Bold Plagiarist"])[0];
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(YOU, &["Battlegrowth", "Battlegrowth"]);
    p.run(1);
    p.moves(YOU, &["cast Battlegrowth", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(counters(&p, thief), 1, "{}", p.log());
    // not for a counter on mine
    p.moves(YOU, &["cast Battlegrowth", "Bold Plagiarist"]);
    p.run(2);
    assert_eq!(counters(&p, thief), 2, "{}", p.log());
}

/// The copy is for a permanent of another opponent.
#[test]
fn exterminator_magmarch_needs_another_opponent() {
    for (others, destroyed) in [(&["Craw Wurm"][..], 2), (&[], 1)] {
        let mut p = Position::with_players(3);
        p.field(ME, &["Swamp", "Swamp", "Swamp", "Exterminator Magmarch"]);
        let first = p.field(YOU, &["Hill Giant", "Grizzly Bears"]);
        let third = p.field(common::THIRD, others);
        p.hand(ME, &["Murder"]);
        p.moves(ME, &["cast Murder", "Hill Giant"]);
        p.run(1);
        let gone = first.iter().chain(&third).filter(|id| p.zone(**id) == Zone::Graveyard).count();
        assert_eq!(gone, destroyed, "{}", p.log());
        assert_eq!(p.zone(first[1]), Zone::Battlefield, "{}", p.log());
    }
}

#[test]
fn zevlor_copies_for_each_other_opponent() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Mountain", "Mountain", "Mountain", "Zevlor, Elturel Exile"]);
    let bears = p.field(common::THIRD, &["Grizzly Bears"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["use Zevlor, Elturel Exile", "main2", "cast Shock", "you", "then Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.life(common::THIRD), p.life(ME)), (18, 20, 20), "{}", p.log());
    assert_eq!(p.zone(bears), Zone::Graveyard, "{}", p.log());
}

// --- damage with rare parameters ---

/// Each enchantment deals 2 to its controller, and each Aura on a creature 2 to that.
#[test]
fn aura_barbs_is_about_each_enchantment() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.field(YOU, &["Growing Dread"]);
    p.hand(ME, &["Favorable Destiny", "Aura Barbs"]);
    p.moves(ME, &["cast Favorable Destiny", "Craw Wurm", "main2", "cast Aura Barbs"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (18, 18), "{}", p.log());
    assert!(p.log().contains("deals 2 damage to Craw Wurm"), "{}", p.log());
    assert_eq!(p.zone(wurm), Zone::Battlefield);
}

#[test]
fn creeping_bloodsucker_gains_what_it_dealt() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Creeping Bloodsucker"]);
    p.run(1);
    assert_eq!([ME, YOU, common::THIRD].map(|w| p.life(w)), [22, 19, 19], "{}", p.log());
}

/// 5 among two is 2 each, and the second target costs one more.
#[test]
fn fireball_divides_evenly() {
    let mut p = with_lands();
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Fireball"]);
    p.moves(ME, &["cast Fireball", "5", "you", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    assert!(p.log().contains("Fireball deals 2 damage to Craw Wurm"), "{}", p.log());
}

/// Harm's Way would send two of it elsewhere, but not if it is dealt to a creature.
#[test]
fn lava_burst_cannot_be_redirected_from_a_creature() {
    for (target, sent) in [("Craw Wurm", 0), ("you", 2)] {
        let mut p = with_lands();
        p.field(YOU, &["Craw Wurm"]);
        p.hand(ME, &["Lava Burst"]);
        p.hand(YOU, &["Harm's Way"]);
        p.moves(ME, &["cast Lava Burst", "3", target]);
        p.moves(YOU, &["respond", "cast Harm's Way", "me", "Lava Burst"]);
        p.run(1);
        assert_eq!(p.life(ME), 20 - sent, "{}", p.log());
    }
}

#[test]
fn keeper_of_the_flame_only_hurts_who_has_more_life() {
    let mut p = with_lands();
    p.field(ME, &["Keeper of the Flame"]);
    p.game.player_mut(ME).life = 19;
    p.moves(ME, &["use Keeper of the Flame"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

/// Both have as much.
#[test]
#[should_panic(expected = "never happened: [\"use Keeper of the Flame\"]")]
fn keeper_of_the_flame_needs_somebody_with_more_life() {
    let mut p = with_lands();
    p.field(ME, &["Keeper of the Flame"]);
    p.moves(ME, &["use Keeper of the Flame"]);
    p.run(1);
}

#[test]
fn ian_hits_his_target_and_me() {
    let mut p = with_lands();
    let ian = p.field(ME, &["Ian the Reckless"])[0];
    p.game.card_mut(ian).counters = vec![(CounterKind::P1P1, 1)];
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.moves(ME, &["attack Ian the Reckless", "Craw Wurm", "yes"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (17, 17), "{}", p.log());
    assert!(p.log().contains("Ian the Reckless deals 3 damage to Craw Wurm"), "{}", p.log());
    assert_eq!(p.zone(wurm), Zone::Battlefield);
}

/// Each deals its toughness to the other.
#[test]
fn grim_contest_counts_toughness() {
    let mut p = with_lands();
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    let goblin = p.field(YOU, &["Raging Goblin"])[0];
    p.hand(ME, &["Grim Contest"]);
    p.moves(ME, &["cast Grim Contest", "Craw Wurm", "Raging Goblin"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.zone(goblin)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
    assert!(p.log().contains("Craw Wurm deals 4 damage to Raging Goblin"), "{}", p.log());
    assert!(p.log().contains("Raging Goblin deals 1 damage to Craw Wurm"), "{}", p.log());
}

#[test]
fn kindle_the_carnage_goes_on_while_i_discard() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Kindle the Carnage", "Grizzly Bears"]);
    p.moves(ME, &["cast Kindle the Carnage", "then no"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.game.player(ME).hand.len(), 0);
}

/// Whatever it damaged is exiled if it dies.
#[test]
fn serpentine_spike_exiles_what_it_damaged() {
    let mut p = with_lands();
    let theirs = p.field(YOU, &["Grizzly Bears", "Hill Giant", "Craw Wurm"]);
    p.hand(ME, &["Serpentine Spike"]);
    p.moves(ME, &["cast Serpentine Spike", "Grizzly Bears", "Hill Giant", "Craw Wurm"]);
    p.run(1);
    assert!(theirs.iter().all(|id| p.zone(*id) == Zone::Exile), "{}", p.log());
}

// cards: Snow-Covered Swamp
#[test]
fn withering_wisps_counts_snow_covered_swamps() {
    for (swamps, uses) in [(0, 0), (2, 2)] {
        let mut p = with_lands();
        p.field(ME, &vec!["Snow-Covered Swamp"; swamps]);
        let wurm = p.field(ME, &["Withering Wisps", "Craw Wurm"])[1];
        p.moves(ME, &vec!["use Withering Wisps"; uses]);
        p.run(1);
        assert_eq!(p.life(YOU), 20 - uses as i32, "{}", p.log());
        assert_eq!(p.zone(wurm), Zone::Battlefield);
        let wisps = p.game.battlefield.iter().copied().find(|id| p.game.name(*id) == "Withering Wisps").unwrap();
        assert_eq!(p.game.card(wisps).rules.activated.len(), 1);
    }
}

// --- conditions of triggers ---

#[test]
fn freyalises_winds_freeze_whatever_becomes_tapped() {
    let mut p = with_lands();
    p.field(ME, &["Freyalise's Winds"]);
    let goblin = p.field(ME, &["Raging Goblin"])[0];
    p.moves(ME, &["attack Raging Goblin"]);
    p.run(1);
    assert_eq!(counters(&p, goblin), 1, "{}", p.log());
    // the counter comes off instead
    p.run(2);
    assert_eq!((counters(&p, goblin), p.game.card(goblin).tapped), (0, true), "{}", p.log());
    p.run(2);
    assert!(!p.game.card(goblin).tapped, "{}", p.log());
}

/// What Braided Net tapped cannot use its abilities until it untaps.
#[test]
fn braided_net_lasts_until_its_target_untaps() {
    let mut p = with_lands();
    let net = p.field(ME, &["Braided Net"])[0];
    p.game.card_mut(net).counters = vec![(CounterKind::Named("NET".into()), 3)];
    let keeper = p.field(YOU, &["Keeper of the Flame"])[0];
    p.moves(ME, &["use Braided Net", "Keeper of the Flame"]);
    p.run(1);
    let effects = |p: &Position| p.game.cards_in(Zone::Command).len();
    assert_eq!((p.game.card(keeper).tapped, effects(&p)), (true, 1), "{}", p.log());
    p.run(1);
    assert_eq!((p.game.card(keeper).tapped, effects(&p)), (false, 0), "{}", p.log());
}

#[test]
fn breathkeeper_seraph_returns_her_partner() {
    let mut p = with_lands();
    p.field(ME, &["Breathkeeper Seraph"]);
    p.hand(ME, &["Grizzly Bears", "Shock"]);
    p.moves(ME, &["cast Grizzly Bears", "then Breathkeeper Seraph", "main2", "cast Shock", "Grizzly Bears"]);
    p.run(2);
    let bears = p.game.player(ME).graveyard.iter().copied().find(|id| p.game.name(*id) == "Grizzly Bears");
    let bears = bears.unwrap_or_else(|| panic!("{}", p.log()));
    p.moves(ME, &["then yes"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

#[test]
fn canal_courier_wants_two_players_attacked() {
    for (bears, trigger) in [("attack Grizzly Bears at third", true), ("attack Grizzly Bears", false)] {
        let mut p = Position::with_players(3);
        p.field(ME, &["Canal Courier", "Grizzly Bears"]);
        p.moves(ME, &["attack Canal Courier", bears]);
        p.run(1);
        assert_eq!(p.log().contains("Canal Courier triggers"), trigger, "{}", p.log());
    }
}

/// Whoever cast the creature may tap it, and otherwise I get a Vampire.
#[test]
fn charismatic_conqueror_asks_whoever_had_the_creature() {
    for (answer, vampires) in [("then yes", 0), ("then no", 1)] {
        let mut p = with_lands();
        p.field(ME, &["Charismatic Conqueror"]);
        p.hand(YOU, &["Grizzly Bears"]);
        p.run(1);
        p.moves(YOU, &["cast Grizzly Bears", answer]);
        p.run(1);
        let made = p.game.battlefield.iter().filter(|id| p.game.card(**id).token).count();
        assert_eq!(made, vampires, "{}", p.log());
    }
}

/// Java: `ChangeZoneAllEffect` calls `setController` before the card moves.
#[test]
fn charismatic_conqueror_asks_who_has_the_creature_now() {
    for (answer, taps) in [("then yes", true), ("then no", false)] {
        let mut p = with_lands();
        p.field(ME, &["Charismatic Conqueror"]);
        p.field(YOU, &["Swamp"; 5]);
        let bears = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
        p.hand(YOU, &["Rise from the Grave"]);
        p.run(1);
        p.moves(YOU, &["cast Rise from the Grave", answer]);
        p.run(1);
        assert_eq!(p.game.card(bears).tapped, taps, "{}", p.log());
    }
}

#[test]
fn codespell_cleric_is_the_second_spell() {
    for (first, n) in [(&["cast Shock", "you"][..], 1), (&[], 0)] {
        let mut p = with_lands();
        let bears = p.field(ME, &["Grizzly Bears"])[0];
        p.hand(ME, &["Codespell Cleric", "Shock"]);
        let cleric = ["main2", "cast Codespell Cleric", "Grizzly Bears"];
        p.moves(ME, &[first, if n == 1 { &cleric } else { &cleric[..2] }].concat());
        p.run(1);
        assert_eq!(counters(&p, bears), n, "{}", p.log());
    }
}

// --- one of a kind ---

#[test]
fn crafty_cutpurse_takes_their_tokens() {
    let mut p = with_lands();
    p.hand(ME, &["Crafty Cutpurse"]);
    p.hand(YOU, &["Raise the Alarm"]);
    p.moves(ME, &["cast Crafty Cutpurse"]);
    p.moves(YOU, &["main2", "cast Raise the Alarm"]);
    p.run(1);
    let tokens: Vec<_> = p.game.battlefield.iter().filter(|id| p.game.card(**id).token).collect();
    assert_eq!(tokens.len(), 2, "{}", p.log());
    assert!(tokens.iter().all(|id| p.game.card(**id).controller == ME), "{}", p.log());
}

#[test]
fn cultural_exchange_swaps_as_many() {
    let mut p = with_lands();
    let mine = p.field(ME, &["Grizzly Bears", "Raging Goblin"]);
    let theirs = p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Cultural Exchange"]);
    p.moves(ME, &["cast Cultural Exchange", "me", "you", "then Raging Goblin", "then Craw Wurm"]);
    p.run(1);
    let who = [mine[0], mine[1], theirs[0]].map(|id| p.game.card(id).controller);
    assert_eq!(who, [ME, YOU, ME], "{}", p.log());
}

#[test]
fn dance_of_the_manse_makes_creatures_if_x_is_enough() {
    for (x, power) in [("6", 4), ("2", 0)] {
        let mut p = with_lands();
        let found = p.put(ME, Zone::Graveyard, &["Psychic Paper"])[0];
        p.hand(ME, &["Dance of the Manse"]);
        p.moves(ME, &["cast Dance of the Manse", x, "Psychic Paper"]);
        p.run(1);
        assert_eq!((p.zone(found), p.game.card(found).now.power), (Zone::Battlefield, power), "{}", p.log());
    }
}

/// The Bears have mana value 2, and that many cards have to be in the graveyard.
#[test]
fn drown_in_the_loch_counts_their_graveyard() {
    for (n, legal) in [(1, false), (2, true)] {
        let mut p = with_lands();
        let bears = p.field(YOU, &["Grizzly Bears"])[0];
        p.put(YOU, Zone::Graveyard, &vec!["Forest"; n]);
        let drown = p.hand(ME, &["Drown in the Loch"])[0];
        if legal {
            p.moves(ME, &["cast Drown in the Loch"]);
        }
        p.run(1);
        assert_eq!(p.zone(drown) == Zone::Graveyard, legal, "{}", p.log());
        assert_eq!(p.zone(bears) == Zone::Graveyard, legal, "{}", p.log());
    }
}

#[test]
fn eriette_controls_it_while_the_aura_is_there() {
    let mut p = with_lands();
    p.field(ME, &["Eriette, the Beguiler"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Favorable Destiny"]);
    p.moves(ME, &["cast Favorable Destiny", "Grizzly Bears"]);
    p.run(1);
    // the Aura costs 2, which is as much as the Bears
    assert_eq!(p.game.card(bears).controller, ME, "{}", p.log());
    p.hand(YOU, &["Naturalize"]);
    p.moves(YOU, &["cast Naturalize", "Favorable Destiny"]);
    p.run(1);
    assert_eq!(p.game.card(bears).controller, YOU, "{}", p.log());
}

/// Only if a white instant or sorcery gave the life.
#[test]
fn firesong_wants_life_from_a_white_spell() {
    let mut p = with_lands();
    p.field(ME, &["Firesong and Sunspeaker"]);
    p.hand(ME, &["Healing Salve", "Shock"]);

    p.moves(ME, &["cast Shock", "you", "main2", "cast Healing Salve", "Target player gains 3 life.", "me", "then you"]);
    p.run(1);
    // lifelink of the red Shock is no such life: 2 from that, and 3 from the Salve
    assert_eq!((p.life(ME), p.life(YOU)), (20 + 2 + 3, 20 - 2 - 3), "{}", p.log());
}

#[test]
fn gilded_drake_sacrifices_itself_if_nothing_was_exchanged() {
    for gone in [false, true] {
        let mut p = with_lands();
        let bears = p.field(YOU, &["Grizzly Bears"])[0];
        let drake = p.hand(ME, &["Gilded Drake"])[0];
        p.hand(YOU, &["Shock"]);
        p.moves(ME, &["cast Gilded Drake", "Grizzly Bears"]);
        if gone {
            p.moves(YOU, &["respond", "respond", "cast Shock", "Grizzly Bears"]);
        }
        p.run(1);
        assert_eq!(p.zone(drake), if gone { Zone::Graveyard } else { Zone::Battlefield }, "{}", p.log());
        assert_eq!(p.game.card(bears).controller, if gone { YOU } else { ME }, "{}", p.log());
    }
}

#[test]
fn island_sanctuary_only_replaces_the_draw_of_the_turn() {
    let mut p = with_lands();
    p.field(ME, &["Island Sanctuary"]);
    p.field(YOU, &["Craw Wurm"]);
    p.run(2);
    p.moves(ME, &["then yes"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 0, "{}", p.log());
    let wurm = p.game.battlefield.iter().copied().find(|id| p.game.name(*id) == "Craw Wurm").unwrap();
    assert!(p.game.cards_in(Zone::Command).len() == 1, "{}", p.log());
    assert_eq!(p.game.card(wurm).controller, YOU);
}

#[test]
fn kaust_draws_for_what_was_turned_up() {
    let mut p = with_lands();
    p.field(ME, &["Kaust, Eyes of the Glade", "Raging Goblin"]);
    p.hand(ME, &["Battering Craghorn"]);
    p.moves(ME, &["cast Battering Craghorn with FaceDown"]);
    p.run(2);
    let before = p.game.player(ME).hand.len();
    p.moves(ME, &["special TurnUp Battering Craghorn", "attack Battering Craghorn", "attack Raging Goblin"]);
    p.run(1);
    // one for the Craghorn, none for the Goblin, and one for the turn
    assert_eq!(p.game.player(ME).hand.len(), before + 2, "{}", p.log());
}

#[test]
fn regna_makes_warriors_if_i_gained_life() {
    for (life, warriors) in [(true, 2), (false, 0)] {
        let mut p = with_lands();
        p.field(ME, &["Regna, the Redeemer"]);
        p.hand(ME, &["Healing Salve"]);
        if life {
            p.moves(ME, &["cast Healing Salve", "Target player gains 3 life.", "me"]);
        }
        p.run(1);
        let made = p.game.battlefield.iter().filter(|id| p.game.card(**id).token).count();
        assert_eq!(made, warriors, "{}", p.log());
    }
}

#[test]
fn savor_the_moment_gives_a_turn_without_untapping() {
    let mut p = with_lands();
    let goblin = p.field(ME, &["Raging Goblin"])[0];
    p.hand(ME, &["Savor the Moment"]);
    p.moves(ME, &["attack Raging Goblin", "main2", "cast Savor the Moment"]);
    p.run(2);
    assert!(p.log().contains("Turn 2, me's turn") && p.game.card(goblin).tapped, "{}", p.log());
    p.run(2);
    assert!(!p.game.card(goblin).tapped, "{}", p.log());
}

#[test]
fn septic_rats_grow_if_the_defender_is_poisoned() {
    let mut p = with_lands();
    p.field(ME, &["Septic Rats"]);
    p.moves(ME, &["attack Septic Rats"]);
    p.run(2);
    assert!(!p.log().contains("Septic Rats triggers"), "{}", p.log());
    p.moves(ME, &["attack Septic Rats"]);
    p.run(1);
    assert!(p.log().contains("Septic Rats triggers"), "{}", p.log());
    assert_eq!((p.life(YOU), p.game.player(YOU).counters.iter().map(|(_, n)| n).sum::<i32>()), (20, 5));
}

#[test]
fn psychic_paper_gives_a_name_and_a_type() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Psychic Paper", "Grizzly Bears"])[1];
    p.field(YOU, &["Craw Wurm"]);
    p.moves(ME, &["use Psychic Paper", "then Craw Wurm", "then Goblin"]);
    p.run(1);
    let now = &p.game.card(bears).rules;
    assert_eq!(now.name, "Craw Wurm", "{}", p.log());
    assert!(now.types.has_subtype("Goblin") && !now.types.has_subtype("Bear"), "{:?}", now.types);
}

// --- the last ones ---

#[test]
fn mongrel_pack_only_leaves_dogs_in_combat() {
    for (fights, dogs) in [(true, 4), (false, 0)] {
        let mut p = with_lands();
        p.field(ME, &["Mongrel Pack"]);
        p.field(YOU, &["Craw Wurm"]);
        p.hand(ME, &["Murder"]);
        if fights {
            p.moves(ME, &["attack Mongrel Pack"]);
            p.moves(YOU, &["Craw Wurm blocks Mongrel Pack"]);
        } else {
            p.moves(ME, &["cast Murder", "Mongrel Pack"]);
        }
        p.run(1);
        let made = p.game.battlefield.iter().filter(|id| p.game.card(**id).token).count();
        assert_eq!(made, dogs, "{}", p.log());
    }
}

/// Whatever one of the two is dealt, the other one loses.
#[test]
fn sower_of_discord_ties_two_players() {
    let mut p = with_lands();
    p.hand(ME, &["Sower of Discord", "Shock"]);
    p.moves(ME, &["cast Sower of Discord", "then me", "main2", "cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (18, 18), "{}", p.log());
}

#[test]
fn hercules_grows_the_first_time_he_is_hurt() {
    let mut p = with_lands();
    let hero = p.field(ME, &["Hercules, Olympian Hero"])[0];
    p.hand(ME, &["Shock", "Shock"]);
    let shock = ["cast Shock", "Hercules, Olympian Hero"];
    p.moves(ME, &[&shock[..], &["main2"], &shock[..]].concat());
    p.run(1);
    assert_eq!((p.zone(hero), counters(&p, hero)), (Zone::Battlefield, 2), "{}", p.log());
}

/// Two damage to one of them is enough, three is not two.
#[test]
fn matoc_wants_exactly_two() {
    for (spell, triggers) in [("Shock", true), ("Lightning Bolt", false)] {
        let mut p = with_lands();
        p.field(ME, &["Matoc, Lavamancer"]);
        p.hand(ME, &[spell]);
        p.moves(ME, &[&format!("cast {spell}"), "you"]);
        p.run(1);
        assert_eq!(p.log().contains("Matoc, Lavamancer triggers"), triggers, "{}", p.log());
    }
}

/// Only if I was the monarch as the turn began.
#[test]
fn knights_of_the_black_rose_avenge_the_crown() {
    let mut p = with_lands();
    p.hand(ME, &["Knights of the Black Rose"]);
    p.field(YOU, &["Raging Goblin"]);
    p.moves(ME, &["cast Knights of the Black Rose"]);
    p.moves(YOU, &["attack Raging Goblin"]);
    p.run(2);
    // 1 from the Goblin and 2 back
    assert_eq!((p.life(ME), p.life(YOU)), (21, 18), "{}", p.log());
}

#[test]
fn ob_nixilis_wants_one_life_lost() {
    let mut p = with_lands();
    let demon = p.field(ME, &["Ob Nixilis, Captive Kingpin"])[0];
    p.field(ME, &["Creeping Bloodsucker"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["main2", "cast Shock", "you"]);
    p.run(1);
    // one for the Bloodsucker, none for the two of Shock
    assert_eq!(counters(&p, demon), 1, "{}", p.log());
}

#[test]
fn psychic_purge_punishes_whoever_made_me_discard() {
    let mut p = with_lands();
    p.hand(ME, &["Psychic Purge"]);
    p.hand(YOU, &["Mind Rot"]);
    p.run(1);
    p.moves(YOU, &["cast Mind Rot", "me"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 15), "{}", p.log());
}

/// Life from something of mine is lost instead, and life from theirs is gained.
#[test]
fn rain_of_gore_asks_whose_spell_it_is() {
    for (caster, life) in [(ME, 17), (YOU, 23)] {
        let mut p = with_lands();
        p.field(ME, &["Rain of Gore"]);
        p.hand(caster, &["Healing Salve"]);
        p.run(if caster == ME { 0 } else { 1 });
        p.moves(caster, &["cast Healing Salve", "Target player gains 3 life.", "me"]);
        p.run(1);
        assert_eq!(p.life(ME), life, "{}", p.log());
    }
}

#[test]
fn sahir_grows_for_one_life() {
    let mut p = with_lands();
    let sahir = p.field(ME, &["Sahir, Visitor in Darkness"])[0];
    p.run(1);
    // his own damage in the upkeep
    assert_eq!((p.life(ME), counters(&p, sahir)), (19, 1), "{}", p.log());
}

#[test]
fn scourge_of_the_throne_attacks_whoever_has_most_life() {
    // the first attack gives a counter and another combat, but by then they have less life than I do
    for (life, attacks, damage) in [(20, 2, 6 + 6), (10, 1, 5)] {
        let mut p = with_lands();
        p.field(ME, &["Scourge of the Throne"]);
        p.game.player_mut(YOU).life = life;
        p.moves(ME, &vec!["attack Scourge of the Throne"; attacks]);
        p.run(1);
        assert_eq!(life - p.life(YOU), damage, "{}", p.log());
    }
}

#[test]
fn skyshroud_ambush_draws_for_the_winner() {
    for (mine, theirs, cards) in [("Craw Wurm", "Grizzly Bears", 1), ("Grizzly Bears", "Craw Wurm", 0)] {
        let mut p = with_lands();
        p.field(ME, &[mine]);
        p.field(YOU, &[theirs]);
        p.hand(ME, &["Skyshroud Ambush"]);
        p.moves(ME, &["cast Skyshroud Ambush"]);
        p.run(1);
        assert_eq!(p.game.player(ME).hand.len(), cards, "{}", p.log());
        assert!(p.game.cards_in(Zone::Command).is_empty(), "{}", p.log());
    }
}

/// The player whose turn it is may end it.
#[test]
fn obeka_asks_the_active_player() {
    for (answer, life) in [("then yes", 20), ("then no", 19)] {
        let mut p = with_lands();
        p.field(ME, &["Obeka, Brute Chronologist"]);
        p.field(YOU, &["Raging Goblin"]);
        p.run(1);
        p.moves(ME, &["use Obeka, Brute Chronologist"]);
        p.moves(YOU, &[&[answer][..], if life == 19 { &["attack Raging Goblin"] } else { &[] }].concat());
        p.run(1);
        assert_eq!(p.life(ME), life, "{}", p.log());
    }
}

/// A discard for an effect can go on top of the library, one for a cost cannot.
#[test]
fn library_of_leng_is_about_effects() {
    let mut p = with_lands();
    p.field(ME, &["Library of Leng"]);
    let cards = p.hand(ME, &["Shock", "Murder"]);
    p.hand(YOU, &["Mind Rot"]);
    p.run(1);
    p.moves(YOU, &["cast Mind Rot", "me"]);
    p.moves(ME, &["then yes", "then no"]);
    p.run(1);
    let zones = [p.zone(cards[0]), p.zone(cards[1])];
    assert!(zones.contains(&Zone::Library) && zones.contains(&Zone::Graveyard), "{zones:?} {}", p.log());
}

#[test]
fn arbiter_of_the_ideal_makes_enchantments() {
    let mut p = with_lands();
    p.field(ME, &["Arbiter of the Ideal"]);
    p.moves(ME, &["attack Arbiter of the Ideal"]);
    p.run(2);
    let top = p.put(ME, Zone::Library, &["Grizzly Bears"])[0];
    p.game.player_mut(ME).library.rotate_right(1);
    p.moves(ME, &["then Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(top), Zone::Battlefield, "{}", p.log());
    let types = &p.game.card(top).rules.types;
    assert!(types.has_subtype("Bear") && format!("{types}").contains("Enchantment"), "{types}");
    assert_eq!(counters(&p, top), 1, "{}", p.log());
}

#[test]
fn panoptic_projektor_doubles_what_turning_up_triggers() {
    let mut p = with_lands();
    let goat = p.hand(ME, &["Battering Craghorn"])[0];
    p.field(ME, &["Growing Dread", "Panoptic Projektor"]);
    p.moves(ME, &["cast Battering Craghorn with FaceDown", "main2", "special TurnUp Battering Craghorn"]);
    p.run(1);
    assert_eq!(counters(&p, goat), 2, "{}", p.log());
}

#[test]
fn khârn_goes_to_an_opponent_instead_of_being_hurt() {
    let mut p = with_lands();
    let kharn = p.field(ME, &["Khârn the Betrayer"])[0];
    p.hand(YOU, &["Shock"]);
    p.run(1);
    p.moves(YOU, &["cast Shock", "Khârn the Betrayer"]);
    p.run(1);
    assert_eq!((p.zone(kharn), p.game.card(kharn).controller), (Zone::Battlefield, YOU), "{}", p.log());
    // whoever had him draws two
    assert_eq!(p.game.player(ME).hand.len(), 2, "{}", p.log());
}

#[test]
fn guardian_beast_keeps_artifacts() {
    for tapped in [false, true] {
        let mut p = with_lands();
        let beast = p.field(ME, &["Guardian Beast", "Panoptic Projektor"]);
        p.hand(YOU, &["Steal Artifact"]);
        p.run(1);
        p.game.card_mut(beast[0]).tapped = tapped;
        p.moves(YOU, &["cast Steal Artifact", "Panoptic Projektor"]);
        p.run(1);
        assert_eq!(p.game.card(beast[1]).controller, if tapped { YOU } else { ME }, "{}", p.log());
    }
}

#[test]
fn rasputin_never_has_more_than_seven() {
    let mut p = with_lands();
    let rasputin = p.hand(ME, &["Rasputin Dreamweaver"])[0];
    p.moves(ME, &["cast Rasputin Dreamweaver"]);
    p.run(1);
    assert_eq!(counters(&p, rasputin), 7, "{}", p.log());
    p.run(2);
    // he began my turn untapped, but there is no room
    assert!(p.log().contains("Rasputin Dreamweaver triggers"), "{}", p.log());
    assert_eq!(counters(&p, rasputin), 7, "{}", p.log());
}

#[test]
fn quicksilver_servitor_wants_a_card_from_this_turn() {
    let mut p = with_lands();
    p.field(ME, &["Quicksilver Servitor"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(2);
    assert!(!p.log().contains("Quicksilver Servitor triggers"), "{}", p.log());
    p.put(ME, Zone::Library, &["Shock"]);
    p.game.player_mut(ME).library.rotate_right(1);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert!(p.log().contains("Quicksilver Servitor triggers"), "{}", p.log());
}

#[test]
fn ugins_nexus_gives_a_turn_to_whoever_had_it() {
    let mut p = with_lands();
    p.field(ME, &["Ugin's Nexus"]);
    p.hand(YOU, &["Naturalize"]);
    p.run(1);
    p.moves(YOU, &["cast Naturalize"]);
    p.run(3);
    assert!(p.log().contains("Turn 3, me's turn") && p.log().contains("Turn 4, me's turn"), "{}", p.log());
}

/// A Curse that is not on that player yet.
#[test]
fn curse_of_misfortunes_finds_a_new_one() {
    let mut p = with_lands();
    p.hand(ME, &["Curse of Misfortunes"]);
    p.moves(ME, &["cast Curse of Misfortunes", "you"]);
    p.run(2);
    let found = p.put(ME, Zone::Library, &["Curse of Misfortunes", "Curse of Thirst"]);
    p.moves(ME, &["then yes", "then Curse of Thirst"]);
    p.run(1);
    assert_eq!([p.zone(found[0]), p.zone(found[1])], [Zone::Library, Zone::Battlefield], "{}", p.log());
}

#[test]
fn cogwork_tracker_attacks_if_it_can() {
    let mut p = with_lands();
    p.field(ME, &["Cogwork Tracker"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

/// It goes on as long as the die shows a 20.
#[test]
fn sword_of_dungeons_and_dragons_makes_a_dragon() {
    let mut p = with_lands();
    p.field(ME, &["Sword of Dungeons & Dragons", "Grizzly Bears"]);
    p.moves(ME, &["use Sword of Dungeons & Dragons", "attack Grizzly Bears"]);
    p.run(1);
    let made = p.game.battlefield.iter().filter(|id| p.game.card(**id).token).count();
    assert_eq!((p.life(YOU), made >= 1), (16, true), "{}", p.log());
}

#[test]
fn soldevi_sentry_lets_the_opponent_draw() {
    let mut p = with_lands();
    let sentry = p.field(ME, &["Soldevi Sentry"])[0];
    p.hand(ME, &["Murder"]);
    p.moves(ME, &["use Soldevi Sentry", "main2", "cast Murder", "Soldevi Sentry"]);
    p.moves(YOU, &["then yes"]);
    p.run(1);
    assert_eq!(p.zone(sentry), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.game.player(YOU).hand.len(), 1, "{}", p.log());
}

#[test]
fn surge_of_salvation_stops_red_and_black() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Surge of Salvation"]);
    p.hand(YOU, &["Pyroclasm"]);
    p.run(1);
    p.moves(YOU, &["cast Pyroclasm"]);
    p.moves(ME, &["respond", "cast Surge of Salvation"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

/// Red and black things deal colorless damage, which protection from red does not stop.
#[test]
fn ghostly_flame_takes_the_color_of_damage_away() {
    for (flame, dies) in [(&["Ghostly Flame"][..], true), (&[], false)] {
        let mut p = with_lands();
        p.field(ME, flame);
        let knight = p.field(YOU, &["Silver Knight"])[0];
        p.hand(ME, &["Pyroclasm"]);
        p.moves(ME, &["cast Pyroclasm"]);
        p.run(1);
        assert_eq!(p.zone(knight) == Zone::Graveyard, dies, "{}", p.log());
    }
}

#[test]
fn reverse_the_sands_trades_life_totals() {
    let mut p = with_lands();
    p.game.player_mut(ME).life = 5;
    p.hand(ME, &["Reverse the Sands"]);
    p.moves(ME, &["cast Reverse the Sands", "then me", "then you", "then 20"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 5), "{}", p.log());
}

#[test]
fn cybership_makes_cybermen_of_their_cards() {
    let mut p = with_lands();
    p.field(ME, &["Cybership", "Craw Wurm"]);
    let top = p.put(YOU, Zone::Library, &["Shock", "Grizzly Bears"]);
    p.game.player_mut(YOU).library.rotate_right(2);
    p.moves(ME, &["use Cybership", "Craw Wurm", "attack Cybership"]);
    p.run(1);
    for id in top {
        let card = p.game.card(id);
        assert_eq!((card.zone, card.controller, card.now.power), (Zone::Battlefield, ME, 2), "{}", p.log());
        assert!(card.face.is_down() && card.rules.types.has_subtype("Cyberman"), "{}", card.rules.types);
    }
}

/// It hurts whoever it has hurt before, and nobody else.
#[test]
fn the_fallen_remember() {
    let mut p = with_lands();
    p.field(ME, &["The Fallen"]);
    p.run(2);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
    p.moves(ME, &["attack The Fallen"]);
    p.run(2);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn twinning_glass_wants_the_name_of_a_spell_cast_this_turn() {
    let mut p = with_lands();
    p.field(ME, &["Twinning Glass"]);
    p.hand(ME, &["Shock", "Shock", "Murder"]);
    p.moves(ME, &["cast Shock", "you", "main2", "use Twinning Glass", "then cast Shock", "then you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.player(ME).hand.len()), (16, 1), "{}", p.log());
}

/// Cycling a nonland card looks for one of the same type instead of drawing.
#[test]
fn unpredictable_cyclone_casts_something_alike() {
    let mut p = with_lands();
    p.field(ME, &["Unpredictable Cyclone"]);
    let cyclone = p.hand(ME, &["Unpredictable Cyclone"])[0];
    let top = p.put(ME, Zone::Library, &["Shock", "Growing Dread"]);
    p.game.player_mut(ME).library.rotate_right(2);
    p.moves(ME, &["use Unpredictable Cyclone", "then cast Growing Dread"]);
    p.run(1);
    assert_eq!((p.zone(cyclone), p.zone(top[1])), (Zone::Graveyard, Zone::Battlefield), "{}", p.log());
    assert_eq!(p.zone(top[0]), Zone::Library, "{}", p.log());
}

#[test]
fn sandswirl_wanderglyph_stops_spells_of_whoever_attacked_me() {
    let mut p = with_lands();
    let glyph = p.field(ME, &["Unstable Glyphbridge"])[0];
    p.game.show_face(glyph, rf_engine::rules::Face::Backside);
    p.game.refresh();
    p.field(YOU, &["Raging Goblin"]);
    let shock = p.hand(YOU, &["Shock"])[0];
    p.run(1);
    p.moves(YOU, &["attack Raging Goblin"]);
    p.run(1);
    assert_eq!((p.life(ME), p.zone(shock)), (19, Zone::Hand), "{}", p.log());
}

#[test]
fn spire_phantasm_knows_no_notes() {
    let mut p = with_lands();
    p.hand(ME, &["Spire Phantasm"]);
    p.moves(ME, &["cast Spire Phantasm"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 0, "{}", p.log());
}

/// The creature that I cast next enters with a counter.
#[test]
fn kumano_gives_the_next_creature_a_counter() {
    let mut p = with_lands();
    p.hand(ME, &["Kumano Faces Kakkazan"]);
    p.moves(ME, &["cast Kumano Faces Kakkazan"]);
    p.run(2);
    assert_eq!(p.life(YOU), 19, "{}", p.log());
    let bears = p.hand(ME, &["Grizzly Bears", "Grizzly Bears"]);
    p.moves(ME, &["cast Grizzly Bears", "main2", "cast Grizzly Bears"]);
    p.run(1);
    let mut on: Vec<_> = bears.iter().map(|id| counters(&p, *id)).collect();
    on.sort_unstable();
    assert_eq!(on, [0, 1], "{}", p.log());
}

/// A Treasure for each creature that dealt combat damage to a player.
#[test]
fn excess_counts_who_dealt_combat_damage() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Raging Goblin"]);
    let card = p.put(ME, Zone::Graveyard, &["Indulge"])[0];
    p.moves(ME, &["attack Grizzly Bears", "attack Raging Goblin", "main2", "cast Excess"]);
    p.run(1);
    let made = p.game.battlefield.iter().filter(|id| p.game.card(**id).token).count();
    assert_eq!((made, p.zone(card)), (2, Zone::Exile), "{}", p.log());
}

/// All targets are looked at before any of them is taken away, so the second one is still compared with the first.
#[test]
fn a_target_is_compared_with_one_that_is_no_longer_legal() {
    let mut p = with_lands();
    let giant = p.field(ME, &["Hill Giant"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Spawnbroker"]);
    p.hand(YOU, &["Murder"]);
    p.moves(ME, &["cast Spawnbroker", "Hill Giant", "then no"]);
    p.moves(YOU, &["respond", "respond", "cast Murder", "Hill Giant"]);
    p.run(1);
    // the ability goes on with the Bears alone and still asks, but there is nothing to exchange
    assert_eq!((p.zone(giant), p.game.card(bears).controller), (Zone::Graveyard, YOU), "{}", p.log());
    assert!(!p.log().contains("no legal target"), "{}", p.log());
}

/// The player whose turn it is gives something first, and I may take nothing back.
#[test]
fn cultural_exchange_can_be_a_gift() {
    let mut p = with_lands();
    let mine = p.field(ME, &["Grizzly Bears"])[0];
    let theirs = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Cultural Exchange"]);
    p.moves(ME, &["cast Cultural Exchange", "you", "me", "then Grizzly Bears"]);
    p.run(1);
    assert_eq!([mine, theirs].map(|id| p.game.card(id).controller), [YOU, YOU], "{}", p.log());
}

// --- from the casting worker's list ---

/// Foretold for two, and cast on a later turn for two less than it costs.
#[test]
fn dream_devourer_foretells_everything() {
    let mut p = with_lands();
    let demon = p.field(ME, &["Dream Devourer"])[0];
    let wurm = p.hand(ME, &["Craw Wurm"])[0];
    p.moves(ME, &["special Foretell Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.game.card(wurm).foretold), (Zone::Exile, true), "{}", p.log());
    assert!(p.log().contains("Dream Devourer triggers"), "{}", p.log());
    assert_eq!(p.game.card(demon).controller, ME);
    // 2 G G of 4 G G, so four lands are enough
    let lands: Vec<_> = p.game.battlefield.iter().copied().filter(|id| p.game.card(*id).controller == ME).collect();
    let keep = ["Forest", "Forest", "Forest", "Island"];
    let mut left = keep.to_vec();
    for id in lands {
        let name = p.game.name(id).to_owned();
        match left.iter().position(|n| *n == name) {
            Some(i) => drop(left.remove(i)),
            None if name != "Dream Devourer" => p.game.card_mut(id).exerted_by.push(ME),
            None => {}
        }
    }
    p.moves(ME, &["cast Craw Wurm with Foretold"]);
    p.run(2);
    assert_eq!(p.zone(wurm), Zone::Battlefield, "{}", p.log());
}

#[test]
fn the_1996_world_champion_gives_an_emblem_from_the_library() {
    let mut p = with_lands();
    p.put(ME, Zone::Library, &["1996 World Champion"]);
    p.hand(ME, &["Shock"]);
    p.run(2);
    let emblems = p.game.cards_in(Zone::Command).len();
    assert_eq!(emblems, 1, "{}", p.log());
    // in my upkeep I discard my hand to find it
    p.moves(ME, &["use Emblem — 1996 World Champion", "then 1996 World Champion"]);
    p.run(1);
    let hand: Vec<_> = p.game.player(ME).hand.iter().map(|id| p.game.name(*id).to_owned()).collect();
    assert_eq!(hand, ["1996 World Champion"], "{}", p.log());
}

#[test]
fn arcane_savant_has_noted_nothing() {
    let mut p = with_lands();
    let savant = p.hand(ME, &["Arcane Savant"])[0];
    p.field(ME, &["Volatile Chimera", "Caller of the Untamed"]);
    p.moves(ME, &["cast Arcane Savant", "main2", "use Volatile Chimera"]);
    p.run(1);
    assert_eq!(p.zone(savant), Zone::Battlefield, "{}", p.log());
}

#[test]
fn butcher_orgg_divides_its_damage_among_everybody() {
    let mut p = with_lands();
    p.field(ME, &["Butcher Orgg"]);
    let theirs = p.field(YOU, &["Grizzly Bears", "Raging Goblin"]);
    p.moves(ME, &["attack Butcher Orgg", "then yes", "then 2", "then 1"]);
    p.run(1);
    assert!(theirs.iter().all(|id| p.zone(*id) == Zone::Graveyard), "{}", p.log());
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn cunning_giant_hits_a_creature_if_nobody_blocks() {
    for (answer, life) in [("then yes", 20), ("then no", 16)] {
        let mut p = with_lands();
        p.field(ME, &["Cunning Giant"]);
        let bears = p.field(YOU, &["Grizzly Bears"])[0];
        p.moves(ME, &["attack Cunning Giant", answer]);
        p.run(1);
        let zone = if life == 20 { Zone::Graveyard } else { Zone::Battlefield };
        assert_eq!((p.life(YOU), p.zone(bears)), (life, zone), "{}", p.log());
    }
}

/// The opponent pays nothing for a Lotus of their own.
#[test]
fn mirrored_lotus_can_be_had_by_everybody() {
    for (answer, lotuses) in [("then yes", 2), ("then no", 1)] {
        let mut p = with_lands();
        p.hand(ME, &["Mirrored Lotus"]);
        p.moves(ME, &["cast Mirrored Lotus"]);
        p.moves(YOU, &[answer]);
        p.run(1);
        let all: Vec<_> = p.game.battlefield.iter().filter(|id| p.game.name(**id) == "Mirrored Lotus").collect();
        assert_eq!(all.len(), lotuses, "{}", p.log());
        assert!(all.iter().skip(1).all(|id| p.game.card(**id).controller == YOU), "{}", p.log());
    }
}

#[test]
fn bob_has_as_much_loyalty_as_there_are_beebles() {
    let mut p = with_lands();
    let bob = p.hand(ME, &["B.O.B. (Bevy of Beebles)"])[0];
    p.moves(ME, &["cast B.O.B. (Bevy of Beebles)"]);
    p.run(1);
    let beebles = |p: &Position| p.game.battlefield.iter().filter(|id| p.game.card(**id).token).count() as i32;
    assert!(beebles(&p) > 0, "{}", p.log());
    assert_eq!((p.zone(bob), counters(&p, bob)), (Zone::Battlefield, beebles(&p)), "{}", p.log());
}

#[test]
fn the_face_of_boe_casts_for_the_suspend_cost() {
    let mut p = with_lands();
    p.field(ME, &["The Face of Boe"]);
    let card = p.hand(ME, &["Rift Bolt"])[0];
    p.moves(ME, &["use The Face of Boe", "then cast Rift Bolt", "then you"]);
    p.run(1);
    assert_eq!((p.zone(card), p.life(YOU)), (Zone::Graveyard, 17), "{}", p.log());
}

#[test]
fn oscorp_industries_is_played_from_the_graveyard_if_it_was_discarded() {
    let mut p = with_lands();
    let land = p.hand(ME, &["Oscorp Industries"])[0];
    p.field(ME, &["Library of Leng"]);
    p.hand(ME, &["Kindle the Carnage"]);
    p.moves(ME, &["cast Kindle the Carnage", "then no", "then no", "main2", "play Oscorp Industries"]);
    p.run(1);
    assert_eq!((p.zone(land), p.life(ME)), (Zone::Battlefield, 18), "{}", p.log());
}

/// The last time counter comes off as three of them have gone, one for each use.
#[test]
fn alaundo_casts_what_he_has_exiled() {
    let mut p = with_lands();
    p.field(ME, &["Alaundo the Seer"]);
    let goblin = p.hand(ME, &["Raging Goblin"])[0];
    p.moves(ME, &["use Alaundo the Seer", "then Raging Goblin"]);
    p.run(1);
    assert_eq!((p.zone(goblin), counters(&p, goblin)), (Zone::Exile, 1), "{}", p.log());
    p.run(1);
    p.moves(ME, &["use Alaundo the Seer", "then cast Raging Goblin"]);
    p.run(1);
    assert_eq!(p.zone(goblin), Zone::Battlefield, "{}", p.log());
}

/// The mana of The Rebellious Intelligence pays for colored symbols and for nothing else.
#[test]
fn some_mana_never_pays_for_generic_costs() {
    let mut p = Position::new();
    p.field(ME, &["The Rebellious Intelligence", "Forest", "Forest"]);
    let bears = p.hand(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
    // both Forests pay for the generic part, so there is one mana too few with only one of them
    let mut p = Position::new();
    p.field(ME, &["Jegantha, the Wellspring"]);
    let cards = p.hand(ME, &["Grizzly Bears", "Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!([p.zone(cards[0]), p.zone(cards[1])], [Zone::Hand, Zone::Graveyard], "{}", p.log());
}

#[test]
#[should_panic(expected = "never happened: [\"cast Grizzly Bears\"]")]
fn one_green_mana_is_not_enough_for_bears() {
    let mut p = Position::new();
    p.field(ME, &["Jegantha, the Wellspring"]);
    p.hand(ME, &["Grizzly Bears"]);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
}

/// One mana of each color, so X is at most as high as there are colors.
#[test]
fn emblazoned_golem_wants_different_colors() {
    let mut p = with_lands();
    let golem = p.hand(ME, &["Emblazoned Golem"])[0];
    p.moves(ME, &["cast Emblazoned Golem", "then yes", "then 5"]);
    p.run(1);
    assert_eq!((p.zone(golem), counters(&p, golem)), (Zone::Battlefield, 5), "{}", p.log());
    let spent = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
    assert_eq!(spent, 7, "{}", p.log());
}

#[test]
#[should_panic(expected = "never happened: [\"then 6\"]")]
fn emblazoned_golem_has_no_sixth_color() {
    let mut p = with_lands();
    p.hand(ME, &["Emblazoned Golem"]);
    p.moves(ME, &["cast Emblazoned Golem", "then yes", "then 6"]);
    p.run(1);
}

fn sectors(theirs: &str) -> Position {
    let mut p = with_lands();
    let walker = p.field(ME, &["Space Beleren"])[0];
    p.game.card_mut(walker).counters.push((rf_engine::rules::CounterKind::Loyalty, 3));
    p.field(ME, &["Grizzly Bears"]);
    p.field(YOU, &["Hill Giant"]);
    p.moves(ME, &["then Alpha", "use Space Beleren", "attack Grizzly Bears"]);
    p.moves(YOU, &[theirs, "Hill Giant blocks Grizzly Bears"]);
    p.run(1);
    p
}

#[test]
fn creatures_in_the_same_sector_can_block() {
    let p = sectors("then Alpha");
    assert_eq!(p.life(YOU), 20, "{}", p.log());
}

#[test]
#[should_panic(expected = "never happened: [\"Hill Giant blocks Grizzly Bears\"]")]
fn creatures_in_different_sectors_cannot_block_each_other() {
    sectors("then Beta");
}

#[test]
fn space_beleren_strengthens_one_sector() {
    let mut p = with_lands();
    let walker = p.field(ME, &["Space Beleren"])[0];
    p.game.card_mut(walker).counters.push((rf_engine::rules::CounterKind::Loyalty, 3));
    let two = p.field(ME, &["Grizzly Bears", "Hill Giant"]);
    p.moves(ME, &["then Alpha", "then Gamma", "use Space Beleren #1", "then Gamma"]);
    p.run(1);
    assert_eq!([counters(&p, two[0]), counters(&p, two[1])], [0, 1], "{}", p.log());
}

#[test]
fn panglacial_wurm_is_cast_while_searching() {
    let mut p = with_lands();
    let wurm = p.put(ME, Zone::Library, &["Panglacial Wurm"])[0];
    p.hand(ME, &["Rampant Growth"]);
    p.moves(ME, &["cast Rampant Growth", "then cast Panglacial Wurm", "then Forest"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.game.battlefield.len(), 32, "{}", p.log());
}

/// The same die is rolled in all of these games. Paying for it changes it once, and a six makes a Zombie.
#[test]
fn night_shift_changes_a_die() {
    let game = |answers: &[&str]| {
        let mut p = with_lands();
        p.field(ME, &["Night Shift of the Living Dead", "Chicken à la King", "Storm Crow"]);
        p.moves(ME, &[&["use Chicken à la King"], answers].concat());
        p.run(1);
        (p.life(ME), p)
    };
    let (life, p) = game(&[]);
    let log = p.log();
    let at = log.find(" rolls ").expect("a die is rolled") + " rolls ".len();
    let n: i32 = log[at..=at].parse().expect("one die");
    assert_eq!(life, 20, "{log}");
    for (way, then) in [("increase", n + 1), ("decrease", n - 1)] {
        let (life, p) = game(&[&format!("then {n}"), &format!("then {way}")]);
        assert_eq!(life, 19, "{}", p.log());
        assert!(p.log().contains(&format!("{n} is now {then}")), "{}", p.log());
        let zombies = p.game.battlefield.iter().filter(|id| p.game.name(**id).contains("zombie")).count();
        assert_eq!(zombies, usize::from(then == 6), "{}", p.log());
    }
}

/// For a counter, as long as there are any.
#[test]
fn xenosquirrels_change_a_die_for_a_counter() {
    let mut p = with_lands();
    let squirrels = p.hand(ME, &["Xenosquirrels"])[0];
    p.field(ME, &["Chicken à la King", "Storm Crow"]);
    p.moves(ME, &["cast Xenosquirrels"]);
    p.run(1);
    assert_eq!(counters(&p, squirrels), 2, "{}", p.log());
}

#[test]
fn miss_highwater_gets_what_the_loser_had() {
    let mut p = Position::with_players(3);
    p.field(ME, &["Miss Highwater"]);
    p.field(YOU, &["Grizzly Bears", "Forest", "Millstone"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["attack Miss Highwater"]);
    p.moves(YOU, &["then yes"]);
    p.run(1);
    assert_eq!(p.game.player(YOU).hand.len(), 7, "{:?} {}", p.game.player(YOU).counters, p.log());
    assert_eq!(p.game.player(YOU).counters.len(), 1, "{}", p.log());
    p.game.player_mut(YOU).life = 0;
    p.run(1);
    let mut mine: Vec<_> = p.game.battlefield.iter().map(|id| p.game.name(*id).to_owned()).collect();
    mine.sort_unstable();
    assert_eq!(mine, ["Grizzly Bears", "Millstone", "Miss Highwater"], "{}", p.log());
}

#[test]
fn obscura_confluence_returns_from_that_players_graveyard() {
    let mut p = with_lands();
    let theirs = p.put(YOU, Zone::Graveyard, &["Grizzly Bears"])[0];
    let mine = p.put(ME, Zone::Graveyard, &["Hill Giant"])[0];
    p.hand(ME, &["Obscura Confluence"]);
    let give = "Target player returns a creature card from their graveyard to their hand.";
    p.moves(ME, &["cast Obscura Confluence", give, give, give, "you", "me", "you"]);
    p.run(1);
    assert_eq!([p.zone(theirs), p.zone(mine)], [Zone::Hand; 2], "{}", p.log());
}

/// A first striker hits one, which then goes to whoever has another. The legend rule takes it there, so one player
/// draws because it died and the other because it was lost.
#[test]
fn a_kharn_that_comes_to_another_one_is_drawn_for_twice() {
    let mut p = with_lands();
    let mine = p.field(ME, &["Khârn the Betrayer"])[0];
    let theirs = p.field(YOU, &["Khârn the Betrayer", "Capashen Knight"])[0];
    p.moves(ME, &["attack Khârn the Betrayer"]);
    p.moves(YOU, &["Capashen Knight blocks Khârn the Betrayer"]);
    p.run(1);
    assert_eq!([p.zone(mine), p.zone(theirs)], [Zone::Graveyard, Zone::Battlefield], "{}", p.log());
    assert_eq!((p.game.player(ME).hand.len(), p.game.player(YOU).hand.len()), (2, 2), "{}", p.log());
}

/// The same with one that has been on the other side before.
#[test]
fn a_kharn_that_comes_back_is_still_drawn_for_twice() {
    let mut p = with_lands();
    let khârn = p.field(ME, &["Khârn the Betrayer"])[0];
    p.hand(ME, &["Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "Khârn the Betrayer"]);
    p.run(1);
    assert_eq!(p.game.card(khârn).controller, YOU, "{}", p.log());
    p.moves(ME, &["cast Shock", "Khârn the Betrayer"]);
    p.run(1);
    assert_eq!(p.game.card(khârn).controller, ME, "{}", p.log());
    p.field(YOU, &["Khârn the Betrayer", "Capashen Knight"]);
    let hands = [ME, YOU].map(|q| p.game.player(q).hand.len());
    // what enchants it goes away at the same time
    p.hand(ME, &["Fearsome Temper"]);
    p.moves(ME, &["cast Fearsome Temper", "Khârn the Betrayer", "attack Khârn the Betrayer"]);
    p.moves(YOU, &["Capashen Knight blocks Khârn the Betrayer"]);
    p.run(1);
    assert_eq!(p.zone(khârn), Zone::Graveyard, "{}", p.log());
    // and one for my turn
    let now = [ME, YOU].map(|q| p.game.player(q).hand.len());
    assert_eq!(now, [hands[0] + 3, hands[1] + 2], "{}", p.log());
}

#[test]
fn library_of_leng_saves_a_card_from_conniving() {
    let mut p = with_lands();
    p.field(ME, &["Library of Leng"]);
    let shock = p.hand(ME, &["Raffine's Informant", "Shock"])[1];
    p.moves(ME, &["cast Raffine's Informant", "then Shock", "then yes"]);
    p.run(1);
    assert_eq!(p.zone(shock), Zone::Library, "{}", p.log());
}

/// Both begin with a Curse on me. At night it is a creature, and no creature is attached to anybody.
#[test]
fn a_curse_that_becomes_a_creature_comes_off() {
    let mut p = with_lands();
    let curse = p.hand(ME, &["Curse of Leeches"])[0];
    p.moves(ME, &["cast Curse of Leeches", "you"]);
    p.run(1);
    assert_eq!(p.game.card(curse).marks.enchants, Some(YOU), "{}", p.log());
    // the opponent casts nothing, and it becomes night
    p.run(2);
    assert_eq!(p.game.name(curse), "Leeching Lurker", "{}", p.log());
    assert_eq!((p.game.card(curse).marks.enchants, p.zone(curse)), (None, Zone::Battlefield), "{}", p.log());
    // two spells in one turn make it day, and as it turns back I choose whom it curses
    p.hand(YOU, &["Shock", "Shock"]);
    p.moves(YOU, &["cast Shock", "me", "cast Shock", "me"]);
    p.moves(ME, &["then me"]);
    let triggered = |p: &Position| p.log().matches("Curse of Leeches triggers").count();
    let before = triggered(&p);
    p.run(2);
    assert_eq!(p.game.name(curse), "Curse of Leeches", "{}", p.log());
    assert_eq!(p.game.card(curse).marks.enchants, Some(ME), "{}", p.log());
    // that is before the upkeep begins
    assert_eq!(triggered(&p), before + 1, "{}", p.log());
}

/// Khârn kills a creature, but by then he is on the other side. So he is not what my Etching looks for, and the
/// creature is not exiled.
#[test]
fn what_dealt_the_damage_belongs_to_who_has_it_now() {
    for (blocker, zone) in [("Grizzly Bears", Zone::Graveyard), ("Wall of Wood", Zone::Exile)] {
        let mut p = with_lands();
        p.hand(ME, &["Kumano Faces Kakkazan"]);
        p.moves(ME, &["cast Kumano Faces Kakkazan"]);
        p.run(4);
        let blocks = p.field(YOU, &[blocker])[0];
        p.field(ME, &["Khârn the Betrayer"]);
        p.moves(ME, &["attack Khârn the Betrayer"]);
        p.moves(YOU, &[&format!("{blocker} blocks Khârn the Betrayer")]);
        p.run(1);
        assert_eq!(p.zone(blocks), zone, "{}", p.log());
    }
}

/// Any creature card with the same mana cost can be named, and nothing else. It lasts as long as the costume is worn.
#[test]
fn killer_cosplay_makes_a_copy_of_any_card() {
    let mut p = with_lands();
    p.game.library = common::library(&["Grizzly Bears", "Hill Giant", "Wild Mongrel", "Rampant Growth"]);
    let cards = p.field(ME, &["Killer Cosplay", "Grizzly Bears", "Hill Giant"]);
    p.moves(ME, &["use Killer Cosplay", "Grizzly Bears", "then Wild Mongrel"]);
    p.run(1);
    assert_eq!(p.game.card(cards[1]).rules.name, "Wild Mongrel", "{}", p.log());
    p.moves(ME, &["use Killer Cosplay", "Hill Giant"]);
    p.run(2);
    // only Hill Giant costs as much as itself
    let names = [cards[1], cards[2]].map(|id| p.game.card(id).rules.name.clone());
    assert_eq!(names, ["Grizzly Bears", "Hill Giant"], "{}", p.log());
}

#[test]
#[should_panic(expected = "never happened: [\"then Rampant Growth\"]")]
fn killer_cosplay_names_no_sorcery() {
    let mut p = with_lands();
    p.game.library = common::library(&["Grizzly Bears", "Wild Mongrel", "Rampant Growth"]);
    p.field(ME, &["Killer Cosplay", "Grizzly Bears"]);
    p.moves(ME, &["use Killer Cosplay", "Grizzly Bears", "then Rampant Growth"]);
    p.run(1);
}

#[test]
fn mysterious_confluence_casts_another_one() {
    let mut p = with_lands();
    p.hand(ME, &["Mysterious Confluence"]);
    // the dice of this game choose that one
    p.moves(ME, &["cast Mysterious Confluence", "then cast Brokers Confluence"]);
    p.run(1);
    let cast = p.log().lines().filter(|l| l.contains("casts") && l.contains("Confluence")).count();
    assert_eq!(cast, 2, "{}", p.log());
}

#[test]
fn monitor_monitor_rolls_again() {
    let game = |answers: &[&str]| {
        let mut p = with_lands();
        p.field(ME, &["Monitor Monitor", "Chicken à la King", "Storm Crow", "Storm Crow"]);
        p.moves(ME, &[&["use Chicken à la King"], answers].concat());
        p.run(1);
        p
    };
    let rolled = |p: &Position| {
        let log = p.log();
        let at = log.find(" rolls ").expect("a die is rolled") + " rolls ".len();
        log[at..=at].to_owned()
    };
    let p = game(&[]);
    assert!(!p.log().contains("Monitor Monitor:"), "{}", p.log());
    let n = rolled(&p);
    // once each turn, so the second die stays
    let p = game(&[&format!("then {n}"), "use Chicken à la King"]);
    assert_eq!(p.log().matches("Monitor Monitor: me has ").count(), 1, "{}", p.log());
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
    assert_eq!(tapped, 3, "{}", p.log());
}

// --- found with `rf unmoved` ---

#[test]
fn arboria_remembers_who_did_something() {
    let mut p = with_lands();
    let arboria = p.field(ME, &["Arboria"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert!(!p.game.card(arboria).remembered.is_empty(), "{}", p.log());
}

#[test]
fn timesifter_gives_a_turn_to_the_greatest_mana_value() {
    let mut p = with_lands();
    p.field(ME, &["Timesifter"]);
    let top = p.put(ME, Zone::Library, &["Craw Wurm"])[0];
    p.game.player_mut(ME).library.rotate_right(1);
    p.run(1);
    assert_eq!(p.zone(top), Zone::Exile, "{}", p.log());
    assert_eq!(p.game.extra_turns.len(), 1, "{}", p.log());
}

#[test]
fn death_pits_of_rath_destroy_what_is_damaged() {
    let mut p = with_lands();
    p.field(ME, &["Death Pits of Rath"]);
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Graveyard, "{}", p.log());
}

#[test]
fn dwarven_shrine_counts_the_same_names() {
    let mut p = with_lands();
    p.field(ME, &["Dwarven Shrine"]);
    p.put(ME, Zone::Graveyard, &["Shock", "Shock"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (16, 18), "{}", p.log());
}

#[test]
fn stasis_cell_moves() {
    let mut p = with_lands();
    let two = p.field(YOU, &["Grizzly Bears", "Hill Giant"]);
    let cell = p.hand(ME, &["Stasis Cell"])[0];
    p.moves(ME, &["cast Stasis Cell", "Grizzly Bears", "use Stasis Cell", "Hill Giant"]);
    p.run(1);
    assert_eq!(p.game.card(cell).attached_to, Some(two[1]), "{}", p.log());
}

#[test]
fn soul_foundry_makes_copies() {
    let mut p = with_lands();
    p.hand(ME, &["Soul Foundry", "Grizzly Bears"]);
    p.moves(ME, &["cast Soul Foundry", "then yes", "then Grizzly Bears", "use Soul Foundry"]);
    p.run(1);
    let made = p.game.battlefield.iter().filter(|id| p.game.card(**id).token).count();
    assert_eq!(made, 1, "{}", p.log());
}

/// What dealt damage to me this turn is remembered as it ends, and the next Herald destroys all of that name.
#[test]
fn herald_of_vengeance_remembers() {
    let mut p = with_lands();
    let herald = p.field(ME, &["Herald of Vengeance"])[0];
    p.field(YOU, &["Raging Goblin"]);
    p.run(1);
    p.moves(YOU, &["attack Raging Goblin"]);
    p.run(1);
    assert!(!p.game.card(herald).remembered.is_empty(), "{}", p.log());
}

#[test]
fn knowledge_pool_forgets_what_was_cast() {
    let mut p = with_lands();
    p.hand(ME, &["Knowledge Pool"]);
    p.moves(ME, &["cast Knowledge Pool"]);
    p.run(1);
    assert_eq!(p.game.player(YOU).exile.len(), 3, "{}", p.log());
}

#[test]
fn krovikan_plague_deals_damage() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Krovikan Plague"]);
    p.moves(ME, &["cast Krovikan Plague", "Grizzly Bears", "use Krovikan Plague", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.card(bears).now.toughness), (19, 1), "{}", p.log());
}

#[test]
fn wojek_investigator_counts_hands() {
    let mut p = with_lands();
    p.field(ME, &["Wojek Investigator"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.run(1);
    assert!(p.game.battlefield.iter().any(|id| p.game.card(*id).token), "{}", p.log());
}

#[test]
fn fractal_harness_grows() {
    let mut p = with_lands();
    p.hand(ME, &["Fractal Harness"]);
    p.moves(ME, &["cast Fractal Harness", "then 3"]);
    p.run(1);
    let fractal = p.game.battlefield.iter().copied().find(|id| p.game.card(*id).token).expect("a token");
    assert_eq!(counters(&p, fractal), 3, "{}", p.log());
    p.moves(ME, &["attack Fractal Token"]);
    p.run(2);
    assert_eq!(counters(&p, fractal), 6, "{}", p.log());
}

#[test]
fn pathway_arrows_tap_what_is_colorless() {
    let mut p = with_lands();
    let golem = p.field(YOU, &["Emblazoned Golem"])[0];
    p.field(ME, &["Pathway Arrows", "Grizzly Bears"]);
    p.moves(ME, &["use Pathway Arrows", "Grizzly Bears", "use Grizzly Bears", "Emblazoned Golem"]);
    p.run(1);
    assert!(p.game.card(golem).tapped, "{}", p.log());
}

#[test]
fn ghost_ark_gives_unearth() {
    let mut p = with_lands();
    p.field(ME, &["Ghost Ark", "Hill Giant"]);
    let golem = p.put(ME, Zone::Graveyard, &["Emblazoned Golem"])[0];
    p.moves(ME, &["use Ghost Ark", "Hill Giant", "use Emblazoned Golem"]);
    p.run(1);
    assert!(p.log().contains("Emblazoned Golem enters the battlefield") || p.zone(golem) == Zone::Exile, "{}", p.log());
}

#[test]
fn grave_betrayal_takes_what_died() {
    let mut p = with_lands();
    p.field(ME, &["Grave Betrayal"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Grizzly Bears"]);
    p.run(1);
    let c = p.game.card(bears);
    assert_eq!((c.zone, c.controller, counters(&p, bears)), (Zone::Battlefield, ME, 1), "{}", p.log());
}

#[test]
fn relic_barrier_taps_an_artifact() {
    let mut p = with_lands();
    let golem = p.field(YOU, &["Emblazoned Golem"])[0];
    p.field(ME, &["Relic Barrier"]);
    p.moves(ME, &["use Relic Barrier", "Emblazoned Golem"]);
    p.run(1);
    assert!(p.game.card(golem).tapped, "{}", p.log());
}

/// Two damage do not kill a Hill Giant, but with a -0/-2 counter they do.
#[test]
fn greater_werewolf_weakens_what_it_fought() {
    let mut p = with_lands();
    p.field(ME, &["Greater Werewolf"]);
    let giant = p.field(YOU, &["Hill Giant"])[0];
    p.moves(ME, &["attack Greater Werewolf"]);
    p.moves(YOU, &["Hill Giant blocks Greater Werewolf"]);
    p.run(1);
    assert_eq!(p.zone(giant), Zone::Graveyard, "{}", p.log());
}

#[test]
fn blue_mana_battery_gives_what_was_stored() {
    let mut p = Position::new();
    let battery = p.field(ME, &["Blue Mana Battery"])[0];
    p.game.card_mut(battery).counters.push((rf_engine::rules::CounterKind::Named("CHARGE".into()), 3));
    let drake = p.hand(ME, &["Craw Wurm", "Storm Crow"])[1];
    p.moves(ME, &["cast Storm Crow"]);
    p.run(1);
    assert_eq!(p.zone(drake), Zone::Battlefield, "{}", p.log());
}

/// The spell targets a player as well, who gets no stun counter.
#[test]
fn homesickness_stuns_only_creatures() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Homesickness"]);
    p.moves(ME, &["cast Homesickness", "me", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((counters(&p, bears), p.game.player(ME).counters.len()), (1, 0), "{}", p.log());
}

fn tickets() -> rf_engine::rules::CounterKind {
    rf_engine::rules::CounterKind::Named("TICKET".into())
}

fn indestructible(p: &Position, id: rf_engine::state::CardId) -> bool {
    p.game.card(id).now.kws.has(Kw::Indestructible)
}

/// The sticker is on a Grizzly Bears on the battlefield, and the Chameleon has its ability.
#[test]
fn clandestine_chameleon_has_the_abilities_of_stickers_on_other_cards() {
    let mut p = with_lands();
    p.put(ME, Zone::StickerSheets, &["Unsanctioned Ancient Juggler"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let chameleon = p.hand(ME, &["Clandestine Chameleon"])[0];
    p.game.player_mut(ME).counters.push((tickets(), 2));
    let sticker = "Unsanctioned Ancient Juggler STK8: Indestructible";
    p.moves(ME, &["cast Clandestine Chameleon", "then Grizzly Bears", &format!("then {sticker}")]);
    p.run(1);
    assert_eq!(p.game.card(bears).stickers.len(), 1, "{}", p.log());
    assert!(indestructible(&p, bears) && indestructible(&p, chameleon), "{}", p.log());
}

/// A sticker on a card in the graveyard counts too.
#[test]
fn clandestine_chameleon_has_the_abilities_of_stickers_in_the_graveyard() {
    let mut p = with_lands();
    p.put(ME, Zone::StickerSheets, &["Unsanctioned Ancient Juggler"]);
    let bears = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
    let chameleon = p.field(ME, &["Clandestine Chameleon"])[0];
    p.hand(ME, &["Scampire"]);
    p.game.player_mut(ME).counters.push((tickets(), 3));
    let sticker = "Unsanctioned Ancient Juggler STK8: Indestructible";
    p.moves(ME, &["cast Scampire", "then Grizzly Bears", &format!("then {sticker}")]);
    p.run(1);
    assert_eq!((p.zone(bears), p.game.card(bears).stickers.len()), (Zone::Graveyard, 1), "{}", p.log());
    assert!(indestructible(&p, chameleon), "{}", p.log());
}

/// Nothing is gained without a sticker.
#[test]
fn clandestine_chameleon_alone_has_nothing() {
    let mut p = with_lands();
    let chameleon = p.field(ME, &["Clandestine Chameleon"])[0];
    p.run(1);
    assert!(!indestructible(&p, chameleon), "{}", p.log());
}

/// The sticker costs nothing, whatever X is, and the equipped creature has what is on the Equipment.
#[test]
fn pin_collection_gives_its_stickers_to_the_equipped_creature() {
    let mut p = with_lands();
    p.put(ME, Zone::StickerSheets, &["Unsanctioned Ancient Juggler"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let pins = p.hand(ME, &["Pin Collection"])[0];
    let sticker = "Unsanctioned Ancient Juggler STK8: Indestructible";
    p.moves(ME, &["cast Pin Collection", "4", &format!("then {sticker}")]);
    p.moves(ME, &["use Pin Collection"]);
    p.run(1);
    assert_eq!(p.game.card(pins).stickers.len(), 1, "{}", p.log());
    assert!(p.game.player(ME).counters.iter().all(|(k, n)| *k != tickets() || *n == 0), "{}", p.log());
    // it has its own sticker as well
    assert!(indestructible(&p, pins) && indestructible(&p, bears), "{}", p.log());
    assert_eq!((p.game.card(bears).now.power, p.game.card(bears).now.toughness), (3, 3), "{}", p.log());
}

/// A sticker that costs four tickets is not there for X = 3.
#[test]
#[should_panic(expected = "never happened")]
fn pin_collection_does_not_offer_stickers_that_cost_more_than_x() {
    let mut p = with_lands();
    p.put(ME, Zone::StickerSheets, &["Unsanctioned Ancient Juggler"]);
    p.hand(ME, &["Pin Collection"]);
    p.moves(ME, &["cast Pin Collection", "3", "then Unsanctioned Ancient Juggler STK8: Indestructible"]);
    p.run(1);
}

/// One die is rolled twice as it enters, without the Whacker doing anything yet. Then it trades the result of the
/// die that Chicken à la King rolls.
#[test]
fn the_squirrel_whacker_trades_a_die_for_power_or_toughness() {
    let game = |answers: &[&str]| {
        let mut p = with_lands();
        let whacker = p.hand(ME, &["Vedalken Squirrel-Whacker"])[0];
        p.field(ME, &["Chicken à la King", "Storm Crow"]);
        p.moves(ME, &["cast Vedalken Squirrel-Whacker"]);
        p.run(1);
        p.moves(ME, &[&["use Chicken à la King"], answers].concat());
        p.run(2);
        (whacker, p)
    };
    let (whacker, p) = game(&[]);
    let size = p.game.card(whacker).now.own_size;
    let log = p.log();
    let at = log.rfind(" rolls ").expect("a die is rolled") + " rolls ".len();
    let n: i32 = log[at..=at].parse().expect("one die");
    assert!(!log.contains("exchanged"), "{log}");
    for (side, then) in [("power", (n, size.1)), ("toughness", (size.0, n))] {
        let (whacker, p) = game(&[&format!("then {n}"), &format!("then {side}")]);
        assert_eq!(p.game.card(whacker).now.own_size, then, "{}", p.log());
        assert!(p.log().contains(&format!("{n} is exchanged with its base {side}")), "{}", p.log());
    }
}
