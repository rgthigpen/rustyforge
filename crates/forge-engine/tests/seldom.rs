//! Cards that Forge's AI never uses, or so seldom that recorded games say nothing about them. Each stands for
//! something that no other card shows.

mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::Zone;

fn with_lands() -> Position {
    let mut p = Position::new();
    for who in [ME, YOU] {
        for land in ["Plains", "Island", "Swamp", "Mountain", "Forest"] {
            p.field(who, &[land, land, land]);
        }
    }
    p
}

#[test]
fn what_acolytes_reward_prevents_comes_back() {
    let mut p = with_lands();
    // two white mana symbols
    p.field(ME, &["Serra Angel"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Acolyte's Reward"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "Grizzly Bears"]);
    p.moves(ME, &["respond", "cast Acolyte's Reward", "you", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.life(YOU)), (Zone::Battlefield, 18), "{}", p.log());
}

#[test]
fn a_flooded_land_is_an_island_too() {
    let mut p = with_lands();
    p.hand(ME, &["Aquitect's Will"]);
    let land = p.field(YOU, &["Mountain"])[0];
    p.field(ME, &["Merfolk Branchwalker"]);
    let hand = p.game.cards_in(Zone::Hand).len();
    p.moves(ME, &["cast Aquitect's Will", "Mountain"]);
    p.run(1);
    let flooded = p.game.cards_in(Zone::Battlefield).into_iter().find(|id| !p.game.card(*id).counters.is_empty());
    let flooded = flooded.unwrap_or(land);
    let types = &p.game.card(flooded).rules.types;
    assert!(types.has_subtype("Island") && types.has_subtype("Mountain"), "{}", p.log());
    // one card was cast and one drawn
    assert_eq!(p.game.cards_in(Zone::Hand).len(), hand, "{}", p.log());
}

#[test]
fn azorius_ploy_prevents_what_one_deals_and_another_is_dealt() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm", "Grizzly Bears"]);
    p.hand(YOU, &["Azorius Ploy"]);
    p.moves(ME, &["attack Craw Wurm", "attack Grizzly Bears"]);
    p.moves(YOU, &["cast Azorius Ploy", "Craw Wurm", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn bail_out_returns_what_dies() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Bail Out", "Shock"]);
    p.moves(ME, &["cast Bail Out", "Grizzly Bears", "main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.game.card(bears).tapped), (Zone::Battlefield, true), "{}", p.log());
    assert_eq!(p.life(YOU), 19, "{}", p.log());
}

#[test]
fn dog_umbra_protects_its_own_side_and_stops_the_other() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Dog Umbra", "Shock"]);
    p.moves(ME, &["cast Dog Umbra", "Grizzly Bears", "attack Grizzly Bears", "main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.life(YOU)), (Zone::Battlefield, 18), "{}", p.log());
    assert!(!p.board(ME).contains(&"Dog Umbra"), "{}", p.log());

    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    p.hand(YOU, &["Dog Umbra", "Taunt"]);
    // it would have to attack if it could
    p.moves(YOU, &["cast Dog Umbra", "Grizzly Bears", "cast Taunt", "me"]);
    p.run(3);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
}

#[test]
fn duct_crawler_keeps_one_creature_from_blocking_it() {
    let mut p = with_lands();
    p.field(ME, &["Duct Crawler"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(ME, &["use Duct Crawler", "Grizzly Bears", "attack Duct Crawler"]);
    p.run(1);
    assert_eq!(p.life(YOU), 19, "{}", p.log());
}

#[test]
fn embolden_is_divided() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Embolden"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.moves(ME, &["cast Embolden", "me", "Grizzly Bears", "1"]);
    p.moves(YOU, &["main2", "cast Shock", "Grizzly Bears", "cast Shock", "me"]);
    p.run(1);
    // one of the two for the player and all of them for the bears
    assert_eq!((p.zone(bears), p.life(ME)), (Zone::Battlefield, 19), "{}", p.log());
}

#[test]
fn endless_whispers_gives_the_dead_to_an_opponent() {
    let mut p = with_lands();
    p.field(ME, &["Endless Whispers"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.game.card(bears).controller), (Zone::Battlefield, YOU), "{}", p.log());
}

#[test]
fn feast_of_blood_needs_two_vampires() {
    for vampires in 1..=2 {
        let mut p = with_lands();
        p.field(ME, &["Blood Artist", "Blood Artist"][..vampires]);
        p.field(YOU, &["Grizzly Bears"]);
        p.hand(ME, &["Feast of Blood"]);
        if vampires == 2 {
            p.moves(ME, &["cast Feast of Blood", "Grizzly Bears", "you", "you"]);
        }
        p.run(1);
        // both artists see it die
        assert_eq!(p.life(ME), if vampires == 2 { 26 } else { 20 }, "{}", p.log());
    }
}

#[test]
fn nobody_attacks_during_a_festival() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    p.hand(YOU, &["Festival"]);
    p.moves(YOU, &["cast Festival"]);
    p.run(1);
    assert!(p.log().contains("casts Festival"), "{}", p.log());
    assert_eq!(p.game.phase, forge_engine::rules::Phase::Cleanup, "{}", p.log());
}

#[test]
fn kor_chant_moves_damage_to_another_creature() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let scout = p.field(YOU, &["Raging Goblin"])[0];
    p.hand(ME, &["Kor Chant"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "Grizzly Bears"]);
    // each target is the only one there is, so only the source is asked for
    p.moves(ME, &["respond", "cast Kor Chant", "Shock"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.zone(scout)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
}

#[test]
fn moonlight_geist_is_out_of_combat_damage() {
    let mut p = with_lands();
    let geist = p.field(ME, &["Moonlight Geist"])[0];
    let angel = p.field(YOU, &["Serra Angel"])[0];
    p.moves(ME, &["attack Moonlight Geist", "use Moonlight Geist"]);
    p.moves(YOU, &["Serra Angel blocks Moonlight Geist"]);
    p.run(1);
    assert_eq!((p.zone(geist), p.zone(angel)), (Zone::Battlefield, Zone::Battlefield), "{}", p.log());
    assert!(!p.log().contains("damage to"), "{}", p.log());
}

#[test]
fn an_octopus_umbra_taps_a_blocker() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Octopus Umbra"]);
    p.moves(ME, &["cast Octopus Umbra", "Grizzly Bears", "attack Grizzly Bears", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 12, "{}", p.log());
}

#[test]
fn the_next_spell_can_be_cast_at_any_time() {
    for (card, what, again) in
        [("Quicken", "cast Quicken", "Wrath of God"), ("Progenitor's Icon", "use Progenitor's Icon", "Grizzly Bears")]
    {
        let mut p = with_lands();
        if card == "Quicken" {
            p.hand(ME, &[card]);
        } else {
            p.hand(ME, &[card]);
            p.moves(ME, &["cast Progenitor's Icon", "Bear"]);
        }
        let cards = p.hand(ME, &[again, again]);
        let cast = format!("cast {again}");
        p.moves(ME, &["end", what, &cast]);
        p.run(2);
        let left = cards.iter().filter(|id| p.zone(**id) == Zone::Hand).count();
        assert_eq!(left, 1, "{}", p.log());
    }
}

#[test]
fn shieldmage_advocate_prevents_all_damage_of_a_source() {
    let mut p = with_lands();
    p.field(ME, &["Shieldmage Advocate"]);
    p.put(YOU, Zone::Graveyard, &["Grizzly Bears"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "me"]);
    p.moves(ME, &["respond", "use Shieldmage Advocate", "me", "Shock"]);
    p.run(1);
    assert_eq!(p.life(ME), 20, "{}", p.log());
    assert_eq!(p.game.cards_in(Zone::Hand).len(), 1, "{}", p.log());
}

#[test]
fn a_showstopper_shoots_when_its_creatures_die() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    let goblin = p.field(YOU, &["Raging Goblin"])[0];
    p.hand(ME, &["Showstopper", "Shock"]);
    p.moves(ME, &["cast Showstopper", "main2", "cast Shock", "Grizzly Bears", "Raging Goblin"]);
    p.run(1);
    assert_eq!(p.zone(goblin), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_slave_of_bolas_attacks_and_is_sacrificed() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Slave of Bolas"]);
    p.moves(ME, &["cast Slave of Bolas", "Craw Wurm", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.life(YOU)), (Zone::Graveyard, 14), "{}", p.log());
}

#[test]
fn a_stalked_researcher_attacks_after_an_enchantment_enters() {
    let mut p = with_lands();
    p.field(ME, &["Stalked Researcher"]);
    p.hand(ME, &["Endless Whispers"]);
    p.moves(ME, &["cast Endless Whispers", "attack Stalked Researcher"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn a_surprise_deployment_is_only_for_this_turn() {
    let mut p = with_lands();
    p.field(ME, &["Raging Goblin"]);
    let wurm = p.hand(YOU, &["Craw Wurm"])[0];
    p.hand(YOU, &["Surprise Deployment"]);
    p.moves(ME, &["attack Raging Goblin"]);
    p.moves(YOU, &["cast Surprise Deployment", "Craw Wurm", "Craw Wurm blocks Raging Goblin"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.life(YOU)), (Zone::Hand, 20), "{}", p.log());
    assert!(!p.board(ME).contains(&"Raging Goblin"), "{}", p.log());
}

#[test]
fn swiftspears_teachings_give_a_spell_a_keyword_that_stays() {
    let mut p = with_lands();
    p.hand(ME, &["Swiftspear's Teachings", "Craw Wurm"]);
    p.moves(ME, &["cast Swiftspear's Teachings", "cast Craw Wurm", "Haste", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
}

#[test]
fn tears_of_rage_costs_the_attackers() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Grizzly Bears", "Craw Wurm"]);
    p.hand(ME, &["Tears of Rage"]);
    p.moves(ME, &["attack Grizzly Bears", "attack Grizzly Bears", "cast Tears of Rage"]);
    p.run(1);
    assert_eq!(p.life(YOU), 12, "{}", p.log());
    assert!(p.board(ME).contains(&"Craw Wurm") && !p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
}

#[test]
fn the_master_changes_what_it_returns() {
    let mut p = with_lands();
    p.field(ME, &["The Master, Transcendent"]);
    p.put(ME, Zone::Graveyard, &["Craw Wurm"]);
    let milled = p.field(ME, &["Grizzly Bears"])[0];
    p.put(ME, Zone::Library, &["Craw Wurm"; 12]);
    p.hand(ME, &["Dread Arrival"]);
    p.moves(ME, &["cast Dread Arrival"]);
    p.run(1);
    // the wurm in the graveyard was not milled, and manifesting dread does not mill either
    assert!(!p.board(ME).contains(&"Craw Wurm"), "{}", p.log());
    assert_eq!(p.zone(milled), Zone::Battlefield);
}

#[test]
fn time_stop_exiles_what_is_on_the_stack() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    p.hand(ME, &["Shock"]);
    p.hand(YOU, &["Time Stop"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.moves(YOU, &["respond", "cast Time Stop"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20, "{}", p.log());
    assert_eq!(p.game.cards_in(Zone::Exile).len(), 2, "{}", p.log());
}

#[test]
fn a_treacherous_vampire_hurts_with_a_full_graveyard() {
    for (cards, life) in [(7, 14), (0, 20)] {
        let mut p = with_lands();
        for _ in 0..cards {
            p.put(ME, Zone::Graveyard, &["Forest"]);
        }
        p.field(ME, &["Treacherous Vampire"]);
        p.hand(ME, &["Wrath of God"]);
        p.moves(ME, &["cast Wrath of God"]);
        p.run(1);
        assert_eq!(p.life(ME), life, "{}", p.log());
    }
}

#[test]
fn unstable_footing_gets_through_shields() {
    let mut p = with_lands();
    p.field(YOU, &["Samite Healer"]);
    p.hand(ME, &["Unstable Footing"]);
    // it is kicked
    p.moves(ME, &["cast Unstable Footing", "you"]);
    p.moves(YOU, &["respond", "use Samite Healer", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 15, "{}", p.log());
}

#[test]
fn a_verdant_outrider_is_not_blocked_by_the_small() {
    let mut p = with_lands();
    p.field(ME, &["Verdant Outrider"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(ME, &["use Verdant Outrider", "attack Verdant Outrider"]);
    p.run(1);
    assert_eq!(p.life(YOU), 16, "{}", p.log());
}

#[test]
fn verdant_rebirth_returns_a_creature_to_its_owner() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Verdant Rebirth", "Shock"]);
    p.moves(ME, &["cast Verdant Rebirth", "Grizzly Bears", "main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Hand, "{}", p.log());
}

#[test]
fn days_undoing_ends_the_turn() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    p.hand(ME, &["Day's Undoing", "Shock"]);
    p.put(ME, Zone::Library, &["Forest"; 12]);
    p.put(YOU, Zone::Library, &["Forest"; 12]);
    p.moves(ME, &["cast Day's Undoing"]);
    p.run(1);
    assert_eq!(p.game.cards_in(Zone::Hand).len(), 14, "{}", p.log());
    assert_eq!(p.game.cards_in(Zone::Exile).len(), 1, "{}", p.log());
}

#[test]
fn aegis_of_honor_sends_damage_back_once() {
    let mut p = with_lands();
    p.field(ME, &["Aegis of Honor"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.moves(YOU, &["cast Shock", "me", "main2", "cast Shock", "me"]);
    p.moves(ME, &["respond", "use Aegis of Honor"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (18, 18), "{}", p.log());
}

#[test]
fn blood_frenzy_destroys_what_it_helped() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Blood Frenzy"]);
    p.moves(ME, &["attack Grizzly Bears", "cast Blood Frenzy"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(bears)), (14, Zone::Graveyard), "{}", p.log());
}

#[test]
fn a_bullwhip_makes_a_creature_attack() {
    let mut p = with_lands();
    p.field(ME, &["Bullwhip"]);
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.moves(ME, &["use Bullwhip", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(wurm)), (14, Zone::Battlefield), "{}", p.log());
}

#[test]
fn what_cant_stay_away_is_exiled_when_it_dies() {
    let mut p = with_lands();
    let bears = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
    p.hand(ME, &["Can't Stay Away", "Shock"]);
    p.moves(ME, &["cast Can't Stay Away", "main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Exile, "{}", p.log());
}

#[test]
fn a_cauldron_dance_returns_one_and_sacrifices_the_other() {
    let mut p = with_lands();
    let bears = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
    p.field(ME, &["Raging Goblin"]);
    p.hand(ME, &["Cauldron Dance"]);
    let wurm = p.hand(ME, &["Craw Wurm"])[0];
    p.moves(ME, &["attack Raging Goblin", "cast Cauldron Dance", "yes", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.zone(wurm)), (Zone::Hand, Zone::Graveyard), "{}", p.log());
}

#[test]
fn delirium_turns_a_creature_on_its_controller() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    p.hand(YOU, &["Delirium"]);
    p.moves(YOU, &["cast Delirium"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (14, 20), "{}", p.log());
}

#[test]
fn two_blockers_fight_each_other() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm", "Raging Goblin"]);
    let blockers = p.field(YOU, &["Grizzly Bears", "Giant Spider"]);
    p.hand(ME, &["Dissension in the Ranks"]);
    p.moves(ME, &["attack Craw Wurm", "attack Raging Goblin", "cast Dissension in the Ranks"]);
    p.moves(YOU, &["Grizzly Bears blocks Raging Goblin", "Giant Spider blocks Raging Goblin"]);
    p.run(1);
    // the spider has four toughness, and the goblin does one more damage to it
    let zones = [p.zone(blockers[0]), p.zone(blockers[1])];
    assert_eq!(zones, [Zone::Graveyard, Zone::Battlefield], "{}", p.log());
}

#[test]
fn even_the_odds_counts_the_creatures_of_others() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    p.field(YOU, &["Grizzly Bears", "Grizzly Bears"]);
    p.hand(ME, &["Even the Odds"]);
    p.moves(ME, &["cast Even the Odds"]);
    p.run(1);
    assert_eq!(p.board(ME).len(), 15 + 1 + 3, "{}", p.log());
}

#[test]
fn magus_of_the_unseen_gives_an_artifact_back_tapped() {
    let mut p = with_lands();
    let whip = p.field(YOU, &["Bullwhip"])[0];
    p.field(ME, &["Magus of the Unseen"]);
    p.moves(ME, &["use Magus of the Unseen"]);
    p.run(1);
    assert_eq!((p.game.card(whip).controller, p.game.card(whip).tapped), (YOU, true), "{}", p.log());
}

#[test]
fn panic_draws_a_card_in_the_next_upkeep() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Panic"]);
    p.moves(ME, &["cast Panic", "Craw Wurm", "attack Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    assert_eq!(p.game.cards_in(Zone::Hand).len(), 2, "{}", p.log());
}

#[test]
fn peace_talks_last_until_the_end_of_the_next_turn() {
    let mut p = with_lands();
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Peace Talks"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Peace Talks"]);
    p.moves(YOU, &["main2", "cast Shock", "me", "attack Grizzly Bears"]);
    p.run(4);
    let log = p.log();
    let (talks, shock) = (log.find("casts Peace Talks"), log.find("casts Shock"));
    let fourth = log.find("--- Turn 4");
    assert!(talks < shock && shock < fourth && fourth < log.find("Grizzly Bears attacks"), "{log}");
    assert_eq!(p.life(ME), 16, "{log}");
}

#[test]
fn blocking_costs_mana_after_a_war_cadence() {
    let mut p = with_lands();
    p.field(ME, &["War Cadence", "Grizzly Bears"]);
    p.field(YOU, &["Craw Wurm"]);
    p.moves(ME, &["use War Cadence", "3", "attack Grizzly Bears"]);
    p.moves(YOU, &["Craw Wurm blocks Grizzly Bears"]);
    p.run(1);
    let tapped = |g: &forge_engine::Game, id| g.card(id).controller == YOU && g.card(id).tapped;
    assert_eq!(p.game.battlefield.iter().filter(|id| tapped(&p.game, **id)).count(), 3, "{}", p.log());
}

#[test]
fn teleport_gets_an_attacker_through() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Teleport"]);
    p.moves(ME, &["attack Grizzly Bears", "cast Teleport", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}
