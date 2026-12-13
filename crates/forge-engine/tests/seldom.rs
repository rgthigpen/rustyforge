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

// --- building blocks that no recorded game has shown at work (see `forge proven`) ---

/// Lands of this player that were tapped.
fn tapped(p: &Position, who: forge_engine::PlayerId) -> usize {
    let own = |id: &&forge_engine::state::CardId| p.game.card(**id).controller == who && p.game.card(**id).tapped;
    p.game.battlefield.iter().filter(own).count()
}

#[test]
fn limits_on_blockers_need_their_conditions() {
    for (cards, damage) in [(0, 0), (8, 7)] {
        let mut p = with_lands();
        p.field(ME, &["Akawalli, the Seething Tower"]);
        for _ in 0..cards {
            p.put(ME, Zone::Graveyard, &["Forest"]);
        }
        p.field(YOU, &["Grizzly Bears", "Craw Wurm"]);
        p.moves(ME, &["attack Akawalli, the Seething Tower"]);
        let block = "blocks Akawalli, the Seething Tower";
        p.moves(YOU, &[&format!("Grizzly Bears {block}"), &format!("Craw Wurm {block}")]);
        p.run(1);
        assert_eq!(p.life(YOU), 20 - damage, "{}", p.log());
    }
}

#[test]
fn pathrazer_of_ulamog_needs_three_blockers() {
    for (blockers, life) in [(2, 11), (3, 20)] {
        let mut p = with_lands();
        p.field(ME, &["Pathrazer of Ulamog"]);
        p.field(YOU, &["Craw Wurm", "Craw Wurm", "Craw Wurm"][..blockers]);
        p.moves(ME, &["attack Pathrazer of Ulamog"]);
        // annihilator takes lands
        p.moves(YOU, &["Plains", "Plains", "Plains"]);
        for _ in 0..blockers {
            p.moves(YOU, &["Craw Wurm blocks Pathrazer of Ulamog"]);
        }
        p.run(1);
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}

#[test]
fn a_crown_helps_everything_that_shares_a_type() {
    let mut p = with_lands();
    let mine = p.field(ME, &["Grizzly Bears", "Grizzly Bears"]);
    p.hand(ME, &["Crown of Awe"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Crown of Awe", "Grizzly Bears", "use Crown of Awe"]);
    p.moves(YOU, &["main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert!(mine.iter().all(|id| p.zone(*id) == Zone::Battlefield), "{}", p.log());
    assert_eq!(p.life(ME), 18, "{}", p.log());
}

#[test]
fn donate_gives_the_second_target_to_the_first() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Donate"]);
    p.moves(ME, &["cast Donate", "you", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.card(bears).controller, YOU, "{}", p.log());
}

#[test]
fn edgewalker_only_saves_colored_mana() {
    let mut p = Position::new();
    p.field(ME, &["Edgewalker", "Forest"]);
    p.hand(ME, &["Samite Healer"]);
    p.moves(ME, &["cast Samite Healer"]);
    p.run(1);
    assert_eq!(tapped(&p, ME), 1, "{}", p.log());
}

#[test]
fn goblin_brawler_carries_no_equipment() {
    let mut p = with_lands();
    p.field(ME, &["Goblin Brawler"]);
    let axe = p.field(ME, &["Bonesplitter"])[0];
    p.moves(ME, &["use Bonesplitter", "Goblin Brawler"]);
    p.run(1);
    assert_eq!(p.game.card(axe).attached_to, None, "{}", p.log());
}

#[test]
fn some_creatures_get_fewer_counters_or_none() {
    for (guard, counters) in [("Darksteel Angel", 0), ("Vizier of Remedies", 0), ("Grizzly Bears", 1)] {
        let mut p = with_lands();
        p.field(ME, &["Gore Vassal", guard]);
        let wurm = p.field(ME, &["Craw Wurm"])[0];
        p.moves(ME, &["use Gore Vassal", "Craw Wurm"]);
        p.run(1);
        assert_eq!(p.game.card(wurm).counters.len(), counters, "{guard}\n{}", p.log());
    }
}

#[test]
fn gore_vassal_regenerates_what_survives_the_counter() {
    let mut p = with_lands();
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.field(ME, &["Gore Vassal"]);
    p.hand(ME, &["Wrath of God"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.moves(ME, &["use Gore Vassal", "Craw Wurm"]);
    p.moves(YOU, &["main2", "cast Shock", "Craw Wurm", "cast Shock", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.game.card(wurm).tapped), (Zone::Battlefield, true), "{}", p.log());
}

#[test]
fn legerdemain_swaps_permanents_of_one_type() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    // not an artifact or a creature
    p.field(YOU, &["Endless Whispers"]);
    p.hand(ME, &["Legerdemain"]);
    p.moves(ME, &["cast Legerdemain", "Grizzly Bears", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.game.card(bears).controller, p.game.card(wurm).controller), (YOU, ME), "{}", p.log());
}

#[test]
fn night_soil_takes_both_cards_from_one_graveyard() {
    let mut p = with_lands();
    p.field(ME, &["Night Soil"]);
    p.put(ME, Zone::Graveyard, &["Grizzly Bears"]);
    let theirs = p.put(YOU, Zone::Graveyard, &["Craw Wurm", "Craw Wurm"]);
    p.moves(ME, &["use Night Soil"]);
    p.run(1);
    assert!(theirs.iter().all(|id| p.zone(*id) == Zone::Exile), "{}", p.log());
    assert!(p.board(ME).contains(&"Goblin Token"), "{}", p.log());
}

#[test]
fn a_treacherous_link_hurts_the_controller() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Treacherous Link", "Shock"]);
    p.moves(ME, &["cast Treacherous Link", "Grizzly Bears", "main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.life(YOU)), (Zone::Battlefield, 18), "{}", p.log());
}

#[test]
fn an_honorable_passage_punishes_red_sources() {
    let mut p = with_lands();
    p.hand(ME, &["Honorable Passage"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "me"]);
    p.moves(ME, &["respond", "cast Honorable Passage", "me", "Shock"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 18), "{}", p.log());
}

#[test]
fn words_of_war_turn_a_draw_into_damage() {
    let mut p = with_lands();
    p.field(ME, &["Words of War"]);
    p.hand(ME, &["Quicken"]);
    p.moves(ME, &["use Words of War", "you", "main2", "cast Quicken"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
    assert!(p.game.cards_in(Zone::Hand).is_empty(), "{}", p.log());
}

#[test]
fn a_creature_destroys_itself_and_something_else() {
    let mut p = with_lands();
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.hand(ME, &["Self-Destruct"]);
    p.moves(ME, &["cast Self-Destruct", "you"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.life(YOU)), (Zone::Graveyard, 14), "{}", p.log());
}

#[test]
fn friendly_fire_is_as_big_as_the_card_revealed() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Friendly Fire"]);
    p.hand(YOU, &["Craw Wurm"]);
    p.moves(ME, &["cast Friendly Fire", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.life(YOU)), (Zone::Graveyard, 14), "{}", p.log());
}

#[test]
fn spells_cost_at_least_three_with_a_trinisphere() {
    let mut p = with_lands();
    p.field(YOU, &["Trinisphere"]);
    p.hand(ME, &["Shock", "Craw Wurm"]);
    p.moves(ME, &["cast Shock", "you", "cast Craw Wurm"]);
    p.run(1);
    assert_eq!(tapped(&p, ME), 3 + 6, "{}", p.log());
}

#[test]
fn grenzo_looks_at_the_bottom_card() {
    let mut p = with_lands();
    p.field(ME, &["Grenzo, Dungeon Warden"]);
    let [wurm, bears] = p.put(ME, Zone::Library, &["Craw Wurm", "Grizzly Bears"])[..] else { panic!() };
    p.moves(ME, &["use Grenzo, Dungeon Warden", "main2", "use Grenzo, Dungeon Warden"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.zone(wurm)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
}

#[test]
fn a_demigod_of_revenge_brings_the_others_when_it_is_cast() {
    let mut p = with_lands();
    p.hand(ME, &["Demigod of Revenge"]);
    p.put(ME, Zone::Graveyard, &["Demigod of Revenge"]);
    p.moves(ME, &["cast Demigod of Revenge", "attack Demigod of Revenge", "attack Demigod of Revenge"]);
    p.run(1);
    assert_eq!(p.life(YOU), 10, "{}", p.log());
}

#[test]
fn only_who_loses_something_to_fade_from_history_gets_a_token() {
    let mut p = with_lands();
    p.field(YOU, &["Trinisphere"]);
    p.hand(ME, &["Fade from History"]);
    p.moves(ME, &["cast Fade from History"]);
    p.run(1);
    let has = |who| p.board(who).contains(&"Goblin Token");
    assert_eq!((has(ME), has(YOU)), (false, true), "{}", p.log());
    assert!(!p.board(YOU).contains(&"Trinisphere"), "{}", p.log());
}

#[test]
fn holistic_wisdom_returns_a_card_of_the_same_type() {
    for (given, zone) in [("Craw Wurm", Zone::Hand), ("Shock", Zone::Graveyard)] {
        let mut p = with_lands();
        p.field(ME, &["Holistic Wisdom"]);
        p.hand(ME, &[given]);
        let bears = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
        p.moves(ME, &["use Holistic Wisdom"]);
        p.run(1);
        assert_eq!(p.zone(bears), zone, "{}", p.log());
    }
}

#[test]
fn soulblast_takes_every_creature() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Craw Wurm"]);
    p.hand(ME, &["Soulblast"]);
    p.moves(ME, &["cast Soulblast", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.board(ME).len()), (12, 15), "{}", p.log());
}

#[test]
fn a_door_to_nothingness_ends_the_game() {
    let mut p = with_lands();
    p.field(ME, &["Door to Nothingness"]);
    p.moves(ME, &["use Door to Nothingness", "you"]);
    assert_eq!(p.run(1), forge_engine::Outcome::Finished(Some(ME)), "{}", p.log());
}

#[test]
fn a_nefarious_lich_pays_with_the_graveyard() {
    for (cards, wins) in [(3, None), (1, Some(YOU))] {
        let mut p = with_lands();
        p.field(ME, &["Nefarious Lich"]);
        for _ in 0..cards {
            p.put(ME, Zone::Graveyard, &["Forest"]);
        }
        p.hand(YOU, &["Shock"]);
        p.moves(YOU, &["cast Shock", "me"]);
        p.run(1);
        assert_eq!((p.life(ME), p.game.winner.flatten()), (20, wins), "{}", p.log());
        if wins.is_none() {
            assert_eq!(p.game.cards_in(Zone::Exile).len(), 2, "{}", p.log());
        }
    }
}

#[test]
fn a_diabolic_servitude_comes_back_when_its_creature_dies() {
    let mut p = with_lands();
    let bears = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
    let deal = p.hand(ME, &["Diabolic Servitude"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Diabolic Servitude", "main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.zone(deal)), (Zone::Exile, Zone::Hand), "{}", p.log());
}

#[test]
fn a_rakdos_augermage_costs_both_players_a_card() {
    let mut p = with_lands();
    p.field(ME, &["Rakdos Augermage"]);
    let mine = p.hand(ME, &["Shock", "Craw Wurm"]);
    let yours = p.hand(YOU, &["Shock", "Craw Wurm"]);
    p.moves(ME, &["use Rakdos Augermage"]);
    p.run(1);
    let left = [mine, yours].map(|cards| cards.iter().filter(|id| p.zone(**id) == Zone::Hand).count());
    assert_eq!(left, [1, 1], "{}", p.log());
}

#[test]
fn a_kitsune_palliator_helps_everybody() {
    let mut p = with_lands();
    p.field(ME, &["Kitsune Palliator"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Shock", "Shock"]);
    p.moves(ME, &["use Kitsune Palliator", "main2", "cast Shock", "you", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(bears)), (19, Zone::Battlefield), "{}", p.log());
}

#[test]
fn an_ivory_gargoyle_returns_for_the_next_draw() {
    let mut p = with_lands();
    let gargoyle = p.field(ME, &["Ivory Gargoyle"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["main1", "cast Shock", "Ivory Gargoyle"]);
    p.run(3);
    assert_eq!(p.zone(gargoyle), Zone::Battlefield, "{}", p.log());
    assert!(!p.log().contains("me draws"), "{}", p.log());
}

#[test]
fn abilities_can_be_used_as_though_with_haste() {
    let mut p = with_lands();
    p.field(ME, &["Thousand-Year Elixir"]);
    p.hand(ME, &["Samite Healer"]);
    p.moves(ME, &["cast Samite Healer", "use Samite Healer", "me"]);
    p.run(1);
    assert!(p.log().contains("activates Samite Healer"), "{}", p.log());
}

#[test]
fn gigadrowse_is_replicated_for_each_time_it_is_paid() {
    let mut p = with_lands();
    let theirs = p.field(YOU, &["Grizzly Bears", "Craw Wurm", "Serra Angel"]);
    p.hand(ME, &["Gigadrowse"]);
    p.moves(ME, &["cast Gigadrowse", "2", "Grizzly Bears", "Craw Wurm", "Serra Angel"]);
    p.run(1);
    let tapped = theirs.iter().filter(|id| p.game.card(**id).tapped).count();
    assert_eq!(tapped, 3, "{}", p.log());
}

#[test]
fn conspirators_copy_a_spell() {
    let mut p = with_lands();
    p.field(ME, &["Raging Goblin", "Goblin Brawler"]);
    p.hand(ME, &["Burn Trail"]);
    p.moves(ME, &["cast Burn Trail", "yes", "you", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
}

#[test]
fn a_cockatrice_destroys_what_blocks_it_after_combat() {
    let mut p = with_lands();
    p.field(ME, &["Cockatrice"]);
    let angel = p.field(YOU, &["Serra Angel"])[0];
    p.moves(ME, &["attack Cockatrice"]);
    p.moves(YOU, &["Serra Angel blocks Cockatrice"]);
    p.run(1);
    // two damage would not have been enough
    assert_eq!(p.zone(angel), Zone::Graveyard, "{}", p.log());
}

#[test]
fn the_anger_of_the_gods_exiles() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Anger of the Gods", "Shock"]);
    p.moves(ME, &["cast Anger of the Gods", "main2", "cast Shock", "Craw Wurm"]);
    p.run(1);
    // what was dealt damage is exiled later in the turn too
    assert_eq!((p.zone(bears), p.zone(wurm)), (Zone::Exile, Zone::Exile), "{}", p.log());
}

#[test]
fn a_simic_guildmage_moves_auras_to_the_same_side_only() {
    let mut p = with_lands();
    // with the second of its abilities only
    p.field(ME, &["Simic Guildmage"]);
    p.field(YOU, &["Craw Wurm", "Grizzly Bears"]);
    p.hand(ME, &["Pacifism"]);
    p.moves(ME, &["cast Pacifism", "Craw Wurm", "main2", "use Simic Guildmage"]);
    p.run(1);
    let aura = p.game.battlefield.iter().find(|id| p.game.name(**id) == "Pacifism");
    let host = aura.and_then(|id| p.game.card(*id).attached_to);
    assert!(host.is_some_and(|h| p.game.card(h).controller == YOU), "{}", p.log());
    assert!(host.is_some_and(|h| p.game.name(h) != "Craw Wurm"), "{}", p.log());
}

#[test]
fn an_isochron_scepter_copies_its_card_every_turn() {
    use forge_engine::state::{Obj, Target};
    let mut p = with_lands();
    let scepter = p.field(ME, &["Isochron Scepter"])[0];
    let shock = p.put(ME, Zone::Exile, &["Shock"])[0];
    // as if it had been exiled when the scepter entered
    let obj = |p: &Position, id| Obj { id, stay: p.game.card(id).stay };
    let (here, there) = (obj(&p, scepter), obj(&p, shock));
    p.game.card_mut(scepter).imprinted.push(Target::Card(there));
    p.game.card_mut(shock).exiled_with = Some(here);
    p.moves(ME, &["use Isochron Scepter", "cast Shock", "you", "use Isochron Scepter", "cast Shock", "you"]);
    p.run(3);
    assert_eq!((p.zone(shock), p.life(YOU)), (Zone::Exile, 16), "{}", p.log());
}

#[test]
fn swampwalk_does_not_help_in_a_quagmire() {
    for (land, life) in [(&["Quagmire"][..], 20), (&[][..], 17)] {
        let mut p = with_lands();
        p.field(ME, &["Bog Wraith"]);
        p.field(YOU, &["Craw Wurm"]);
        p.field(YOU, land);
        p.moves(ME, &["attack Bog Wraith"]);
        if !land.is_empty() {
            p.moves(YOU, &["Craw Wurm blocks Bog Wraith"]);
        }
        p.run(1);
        assert_eq!(p.life(YOU), life, "{}", p.log());
    }
}

#[test]
fn primal_clay_is_molded_as_it_enters() {
    let mut p = with_lands();
    let clay = p.hand(ME, &["Primal Clay"])[0];
    p.moves(ME, &["cast Primal Clay"]);
    p.run(1);
    let now = &p.game.card(clay).now;
    assert_eq!((p.zone(clay), now.power, now.toughness), (Zone::Battlefield, 3, 3), "{}", p.log());
}

#[test]
fn a_chain_of_smog_can_be_passed_on() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp"]);
    p.hand(ME, &["Chain of Smog", "Shock", "Shock"]);
    p.hand(YOU, &["Craw Wurm", "Craw Wurm"]);
    p.moves(ME, &["cast Chain of Smog", "you", "no"]);
    p.moves(YOU, &["yes", "me"]);
    p.run(1);
    assert!(p.game.cards_in(Zone::Hand).is_empty(), "{}", p.log());
}

#[test]
fn an_assault_suit_keeps_its_creature_from_being_sacrificed() {
    for (suit, creatures) in [(&["Assault Suit"][..], 1), (&[][..], 0)] {
        let mut p = with_lands();
        p.field(ME, &["Grizzly Bears"]);
        p.field(ME, suit);
        p.hand(ME, &["Soulblast"]);
        if !suit.is_empty() {
            p.moves(ME, &["use Assault Suit", "Grizzly Bears"]);
        }
        p.moves(ME, &["main2", "cast Soulblast", "you"]);
        p.run(1);
        let left = p.board(ME).iter().filter(|n| **n == "Grizzly Bears").count();
        assert_eq!(left, creatures, "{}", p.log());
    }
}

#[test]
fn a_devouring_greed_counts_the_spirits() {
    let mut p = with_lands();
    p.field(ME, &["Moonlight Geist", "Moonlight Geist", "Moonlight Geist"]);
    p.hand(ME, &["Devouring Greed"]);
    p.moves(ME, &["cast Devouring Greed", "2", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (26, 14), "{}", p.log());
}

#[test]
fn a_goblin_welder_swaps_artifacts_of_one_player() {
    let mut p = with_lands();
    p.field(ME, &["Goblin Welder"]);
    let there = p.field(YOU, &["Trinisphere"])[0];
    let back = p.put(YOU, Zone::Graveyard, &["Bonesplitter"])[0];
    p.put(ME, Zone::Graveyard, &["Academy Manufactor"]);
    p.moves(ME, &["use Goblin Welder"]);
    p.run(1);
    assert_eq!((p.zone(there), p.zone(back)), (Zone::Graveyard, Zone::Battlefield), "{}", p.log());
    assert_eq!(p.game.card(back).controller, YOU);
}

#[test]
fn ghave_takes_counters_from_any_of_its_side() {
    let mut p = with_lands();
    let ghave = p.hand(ME, &["Ghave, Guru of Spores"])[0];
    p.moves(ME, &["cast Ghave, Guru of Spores", "main2", "use Ghave, Guru of Spores"]);
    p.run(1);
    assert_eq!(p.game.card(ghave).counters.iter().map(|(_, n)| *n).sum::<i32>(), 4, "{}", p.log());
    assert!(p.board(ME).contains(&"Goblin Token"), "{}", p.log());
}

#[test]
fn a_suicidal_charge_is_not_optional() {
    let mut p = with_lands();
    p.field(ME, &["Suicidal Charge"]);
    p.field(YOU, &["Craw Wurm", "Raging Goblin"]);
    // a sorcery, so it is their turn
    p.hand(YOU, &["Taunt"]);
    p.moves(YOU, &["cast Taunt", "you"]);
    p.moves(ME, &["respond", "use Suicidal Charge"]);
    p.run(2);
    assert_eq!(p.life(ME), 20 - 5, "{}", p.log());
}

#[test]
fn a_sacred_boon_leaves_counters_for_what_it_prevented() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Sacred Boon"]);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "Grizzly Bears"]);
    p.moves(ME, &["respond", "cast Sacred Boon"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.game.card(bears).now.toughness), (Zone::Battlefield, 4), "{}", p.log());
}

#[test]
fn a_spike_cannibal_eats_all_counters() {
    let mut p = with_lands();
    p.field(YOU, &["Heartfire Hero"]);
    let hero = p.field(ME, &["Heartfire Hero"])[0];
    p.hand(ME, &["Verdant Rebirth"]);
    let spike = p.hand(ME, &["Spike Cannibal"])[0];
    p.moves(ME, &["cast Verdant Rebirth", "Heartfire Hero", "main2", "cast Spike Cannibal"]);
    p.run(1);
    let sizes = [hero, spike].map(|id| p.game.card(id).now.power);
    assert_eq!(sizes.iter().sum::<i32>(), 3, "{sizes:?}\n{}", p.log());
}

#[test]
fn a_hero_is_valiant_once_each_turn() {
    let mut p = with_lands();
    let hero = p.field(ME, &["Heartfire Hero"])[0];
    p.hand(ME, &["Verdant Rebirth", "Verdant Rebirth"]);
    let name = "Heartfire Hero";
    p.moves(ME, &["cast Verdant Rebirth", name, "main2", "cast Verdant Rebirth", name]);
    p.run(1);
    assert_eq!(p.game.card(hero).now.power, 2, "{}", p.log());
}

#[test]
fn harsh_mercy_spares_one_type_of_each_player() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Craw Wurm"]);
    p.field(YOU, &["Grizzly Bears", "Raging Goblin"]);
    p.hand(ME, &["Harsh Mercy"]);
    p.moves(ME, &["cast Harsh Mercy"]);
    p.run(1);
    assert!(p.log().contains("is destroyed"), "{}", p.log());
}

#[test]
fn an_academy_manufactor_makes_one_of_each() {
    let mut p = with_lands();
    p.field(ME, &["Academy Manufactor"]);
    p.hand(ME, &["Krenko's Command"]);
    p.moves(ME, &["cast Krenko's Command"]);
    p.run(1);
    let count = |name| p.board(ME).iter().filter(|n| **n == name).count();
    assert_eq!([count("Goblin Token"), count("Food Token"), count("Rebel Token")], [2, 2, 2], "{}", p.log());
}

#[test]
fn flourishing_defenses_notice_every_counter() {
    let mut p = with_lands();
    p.field(ME, &["Flourishing Defenses", "Gore Vassal", "Craw Wurm"]);
    p.moves(ME, &["use Gore Vassal", "Craw Wurm"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Goblin Token"), "{}", p.log());
}

#[test]
fn an_ion_storm_is_paid_with_counters_on_something_else() {
    let mut p = with_lands();
    p.field(ME, &["Ion Storm"]);
    p.hand(ME, &["Ghave, Guru of Spores"]);
    p.moves(ME, &["cast Ghave, Guru of Spores", "main2", "use Ion Storm", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn a_meletis_charlatan_copies_for_whoever_cast_it() {
    let mut p = with_lands();
    p.field(YOU, &["Meletis Charlatan", "Leonin Lightscribe"]);
    let cleric = p.field(ME, &["Leonin Lightscribe"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.moves(YOU, &["respond", "use Meletis Charlatan"]);
    p.run(1);
    // the copy is mine, wherever it goes
    assert!(p.log().contains("me copies Shock"), "{}", p.log());
    // once for the spell and once for its copy
    let triggers = p.log().matches("Leonin Lightscribe triggers").count();
    assert_eq!((p.zone(cleric), triggers), (Zone::Battlefield, 2), "{}", p.log());
}

#[test]
fn patriarchs_bidding_returns_the_chosen_types_of_everybody() {
    let mut p = with_lands();
    let bears = [ME, YOU].map(|who| p.put(who, Zone::Graveyard, &["Grizzly Bears"])[0]);
    let wurm = p.put(ME, Zone::Graveyard, &["Craw Wurm"])[0];
    p.hand(ME, &["Patriarch's Bidding"]);
    p.moves(ME, &["cast Patriarch's Bidding", "Bear"]);
    p.moves(YOU, &["Bear"]);
    p.run(1);
    let there = bears.map(|id| (p.zone(id), p.game.card(id).controller));
    assert_eq!(there, [(Zone::Battlefield, ME), (Zone::Battlefield, YOU)], "{}", p.log());
    assert_eq!(p.zone(wurm), Zone::Graveyard);
}

#[test]
fn ad_nauseam_goes_on_as_long_as_one_likes() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp", "Swamp", "Swamp"]);
    p.hand(ME, &["Ad Nauseam"]);
    p.moves(ME, &["cast Ad Nauseam", "yes", "yes", "no"]);
    p.run(1);
    assert_eq!(p.game.cards_in(Zone::Hand).len(), 3, "{}", p.log());
}

#[test]
fn a_gaze_of_pain_trades_combat_damage_for_something_else() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    let angel = p.field(YOU, &["Serra Angel"])[0];
    p.hand(ME, &["Gaze of Pain"]);
    p.moves(ME, &["cast Gaze of Pain", "attack Craw Wurm", "Serra Angel", "yes"]);
    p.run(1);
    assert_eq!((p.zone(angel), p.life(YOU)), (Zone::Graveyard, 20), "{}", p.log());
}

#[test]
fn what_is_hunted_down_is_blocked() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Hunt Down"]);
    p.moves(ME, &["cast Hunt Down", "Craw Wurm", "Grizzly Bears", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.life(YOU)), (Zone::Graveyard, 20), "{}", p.log());
}

#[test]
fn the_second_spell_hurts_with_an_ichneumon_druid() {
    let mut p = with_lands();
    p.field(ME, &["Ichneumon Druid"]);
    p.hand(YOU, &["Shock", "Shock", "Shock"]);
    p.moves(YOU, &["cast Shock", "me", "main1", "cast Shock", "me", "main2", "cast Shock", "me"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (14, 12), "{}", p.log());
}

#[test]
fn tragic_arrogance_leaves_one_of_each_kind() {
    let mut p = with_lands();
    for who in [ME, YOU] {
        p.field(who, &["Craw Wurm", "Grizzly Bears", "Trinisphere", "Door to Nothingness"]);
    }
    p.hand(ME, &["Tragic Arrogance"]);
    p.moves(ME, &["cast Tragic Arrogance"]);
    p.run(1);
    assert_eq!([p.board(ME).len(), p.board(YOU).len()], [15 + 2, 15 + 2], "{}", p.log());
}

#[test]
fn kynaios_and_tiro_let_everybody_play_a_land_or_draw() {
    for (land, cards) in [(&["Forest"][..], 0), (&[][..], 1)] {
        let mut p = with_lands();
        p.field(ME, &["Kynaios and Tiro of Meletis"]);
        p.hand(YOU, land);
        p.moves(YOU, land);
        p.run(1);
        assert_eq!(p.game.player(YOU).hand.len(), cards, "{}", p.log());
    }
}

#[test]
fn a_retriever_counts_corrupted_opponents() {
    for (poison, returned) in [(3, 1), (2, 0)] {
        let mut p = with_lands();
        let retriever = p.field(ME, &["Glissa's Retriever"])[0];
        p.game.player_mut(YOU).counters = vec![(forge_engine::rules::CounterKind::Named("POISON".into()), poison)];
        let wurm = p.put(ME, Zone::Graveyard, &["Craw Wurm"])[0];
        p.hand(ME, &["Wrath of God"]);
        p.moves(ME, &["cast Wrath of God", "Craw Wurm"]);
        p.run(1);
        assert_eq!(p.zone(retriever), Zone::Exile, "{}", p.log());
        assert_eq!(usize::from(p.zone(wurm) == Zone::Hand), returned, "{}", p.log());
    }
}

#[test]
fn a_captive_audience_enters_on_the_other_side() {
    let mut p = with_lands();
    let audience = p.hand(ME, &["Captive Audience"])[0];
    p.moves(ME, &["cast Captive Audience"]);
    p.run(4);
    assert_eq!(p.game.card(audience).controller, YOU, "{}", p.log());
    // the first of its modes, and none of them twice
    assert_eq!(p.log().matches("Captive Audience triggers").count(), 2, "{}", p.log());
}

#[test]
fn everything_is_dealt_out_in_a_thieves_auction() {
    let mut p = with_lands();
    p.hand(ME, &["Thieves' Auction"]);
    p.field(YOU, &["Craw Wurm", "Grizzly Bears"]);
    p.field(ME, &["Mountain"]);
    p.moves(ME, &["cast Thieves' Auction"]);
    p.run(1);
    assert_eq!([p.board(ME).len(), p.board(YOU).len()], [17, 16], "{}", p.log());
    assert!(p.game.cards_in(Zone::Exile).is_empty(), "{}", p.log());
}

#[test]
fn a_lotus_vale_costs_two_untapped_lands() {
    for (lands, zone) in [(&["Forest", "Forest"][..], Zone::Battlefield), (&["Forest"][..], Zone::Graveyard)] {
        let mut p = Position::new();
        p.field(ME, lands);
        let vale = p.hand(ME, &["Lotus Vale"])[0];
        p.moves(ME, &["play Lotus Vale"]);
        p.run(1);
        assert_eq!(p.zone(vale), zone, "{}", p.log());
    }
}

#[test]
fn a_moment_of_silence_skips_combat() {
    let mut p = with_lands();
    p.field(ME, &["Raging Goblin"]);
    p.hand(YOU, &["Moment of Silence", "Taunt"]);
    p.moves(YOU, &["cast Moment of Silence", "me", "cast Taunt", "me"]);
    p.moves(ME, &["nothing"]);
    p.run(3);
    // the goblin has to attack in the third turn, and that is not skipped
    assert_eq!(p.life(YOU), 19, "{}", p.log());
}

#[test]
fn a_wild_defiance_answers_instants() {
    let mut p = with_lands();
    p.field(ME, &["Wild Defiance"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_fugitive_druid_notices_aura_spells_only() {
    for (spell, cards) in [("Rancor", 1), ("Verdant Rebirth", 0)] {
        let mut p = with_lands();
        p.field(YOU, &["Fugitive Druid"]);
        p.hand(ME, &[spell]);
        p.moves(ME, &[&format!("cast {spell}"), "Fugitive Druid"]);
        p.run(1);
        assert_eq!(p.game.player(YOU).hand.len(), cards, "{spell}\n{}", p.log());
    }
}

#[test]
fn reconnaissance_takes_an_attacker_back() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.field(ME, &["Reconnaissance"]);
    p.moves(ME, &["attack Grizzly Bears", "use Reconnaissance"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.card(bears).tapped), (20, false), "{}", p.log());
}

// --- what the source itself allowed, and how that is paid ---

#[test]
fn cards_taken_by_a_spellbinder_cost_more() {
    for (thief, more) in [("Elite Spellbinder", 2), ("Lightstall Inquisitor", 1)] {
        let mut p = with_lands();
        p.hand(ME, &[thief]);
        p.hand(YOU, &["Craw Wurm"]);
        p.moves(ME, &[&format!("cast {thief}"), "Craw Wurm"]);
        p.moves(YOU, &["cast Craw Wurm"]);
        p.run(2);
        assert!(p.board(YOU).contains(&"Craw Wurm"), "{}", p.log());
        assert_eq!(tapped(&p, YOU), 6 + more, "{}", p.log());
    }
}

#[test]
fn a_land_taken_by_an_inquisitor_enters_tapped() {
    let mut p = with_lands();
    p.hand(ME, &["Lightstall Inquisitor"]);
    let land = p.hand(YOU, &["Swamp"])[0];
    p.moves(ME, &["cast Lightstall Inquisitor"]);
    p.moves(YOU, &["play Swamp"]);
    p.run(2);
    assert_eq!((p.zone(land), p.game.card(land).tapped), (Zone::Battlefield, true), "{}", p.log());
}

#[test]
fn chiss_goria_gives_affinity_to_what_it_lets_be_cast() {
    let mut p = with_lands();
    p.field(ME, &["Chiss-Goria, Forge Tyrant", "Trinket", "Trinket", "Trinket"]);
    p.put(ME, Zone::Library, &["Door to Nothingness"]);
    p.game.player_mut(ME).library.rotate_right(1);
    p.moves(ME, &["attack Chiss-Goria, Forge Tyrant", "cast Door to Nothingness"]);
    p.run(1);
    // the dragon and the door itself enter or attack tapped
    assert!(p.board(ME).contains(&"Door to Nothingness"), "{}", p.log());
    assert_eq!(tapped(&p, ME), 2 + (5 - 3), "{}", p.log());
}

#[test]
fn a_soul_jar_lets_dead_elves_be_cast() {
    let mut p = with_lands();
    p.field(ME, &["Serpent's Soul-Jar"]);
    let elf = p.field(ME, &["Llanowar Elves"])[0];
    p.hand(ME, &["Shock"]);
    let moves = ["cast Shock", "Llanowar Elves", "main1", "use Serpent's Soul-Jar", "main2", "cast Llanowar Elves"];
    p.moves(ME, &moves);
    p.run(1);
    assert_eq!((p.zone(elf), p.life(ME)), (Zone::Battlefield, 18), "{}", p.log());
}

#[test]
fn a_myr_superion_is_paid_for_by_creatures() {
    let mut p = with_lands();
    let elves = p.field(ME, &["Llanowar Elves", "Llanowar Elves"]);
    p.hand(ME, &["Myr Superion"]);
    p.moves(ME, &["cast Myr Superion"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Myr Superion"), "{}", p.log());
    assert!(elves.iter().all(|id| p.game.card(*id).tapped) && tapped(&p, ME) == 2, "{}", p.log());
}

#[test]
fn a_casualty_copies_the_spell() {
    for (answer, cards) in [("yes", 2), ("no", 1)] {
        let mut p = with_lands();
        let goblin = p.field(ME, &["Raging Goblin"])[0];
        p.hand(ME, &["A Little Chat"]);
        p.moves(ME, &["cast A Little Chat", answer]);
        p.run(1);
        assert_eq!(p.game.player(ME).hand.len(), cards, "{}", p.log());
        assert_eq!(p.zone(goblin) == Zone::Graveyard, answer == "yes", "{}", p.log());
    }
}

#[test]
fn a_mastery_gives_a_card_if_it_was_cheap() {
    for (how, cards, mana) in [("cast Baleful Mastery", 0, 4), ("cast Baleful Mastery with AltCost", 1, 2)] {
        let mut p = with_lands();
        let wurm = p.field(YOU, &["Craw Wurm"])[0];
        p.hand(ME, &["Baleful Mastery"]);
        p.moves(ME, &[how, "Craw Wurm"]);
        p.run(1);
        assert_eq!((p.zone(wurm), p.game.player(YOU).hand.len()), (Zone::Exile, cards), "{}", p.log());
        assert_eq!(tapped(&p, ME), mana, "{}", p.log());
    }
}

// --- what fresh games showed ---

/// `AbilityUtils.resolveSubAbilities` settles what triggered before the card is there.
#[test]
fn a_hammer_jammer_does_not_notice_its_own_die() {
    let mut p = with_lands();
    let goblin = p.hand(ME, &["Hammer Jammer"])[0];
    p.moves(ME, &["cast Hammer Jammer"]);
    p.run(1);
    assert!(!p.game.card(goblin).counters.is_empty(), "{}", p.log());
    assert!(!p.log().contains("Hammer Jammer triggers"), "{}", p.log());
}

/// `GameAction.setHoldCheckingStaticAbilities`
#[test]
fn how_things_are_is_not_looked_at_while_creatures_die() {
    let mut p = with_lands();
    let scarecrow = p.field(ME, &["Lurebound Scarecrow"])[0];
    p.field(ME, &["Raging Goblin"]);
    p.game.card_mut(scarecrow).chosen.colors = Some(forge_cards::mana::Colors::RED);
    p.hand(ME, &["Anger of the Gods", "Shock"]);
    p.moves(ME, &["cast Shock", "Lurebound Scarecrow", "main2", "cast Anger of the Gods"]);
    p.run(1);
    assert_eq!(p.zone(scarecrow), Zone::Exile, "{}", p.log());
    assert!(!p.log().contains("Lurebound Scarecrow triggers"), "{}", p.log());
}

#[test]
fn yes_man_pays_for_being_given_away() {
    let mut p = with_lands();
    let robot = p.field(ME, &["Yes Man, Personal Securitron"])[0];
    p.moves(ME, &["use Yes Man, Personal Securitron"]);
    p.run(1);
    assert_eq!((p.game.card(robot).controller, p.game.player(ME).hand.len()), (YOU, 2), "{}", p.log());
}

/// `CardZoneTable.triggerChangesZoneAll`: once as it was, and once as it is in the graveyard.
#[test]
fn a_soul_shredder_that_dies_too_notices_twice() {
    let mut p = with_lands();
    p.field(ME, &["Soul Shredder", "Grizzly Bears", "Raging Goblin"]);
    p.hand(ME, &["Wrath of God"]);
    p.moves(ME, &["use Soul Shredder", "cast Wrath of God"]);
    p.moves(ME, &[]);
    p.run(1);
    let times = p.log().matches("Soul Shredder triggers").count();
    assert_eq!(times, if p.board(ME).contains(&"Soul Shredder") { 1 } else { 2 }, "{}", p.log());
}

#[test]
fn what_a_necromantic_selection_returns_stays_a_zombie() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Necromantic Selection"]);
    p.field(ME, &["Swamp"]);
    p.moves(ME, &["cast Necromantic Selection", "Craw Wurm"]);
    p.run(2);
    let types = &p.game.card(wurm).rules.types;
    assert!(p.game.card(wurm).controller == ME && types.has_subtype("Zombie"), "{}", p.log());
}

#[test]
fn a_guiltfeeder_counts_for_a_planeswalker_too() {
    let mut p = with_lands();
    let jace = p.field(YOU, &["Jace Beleren"])[0];
    p.game.card_mut(jace).counters = vec![(forge_engine::rules::CounterKind::Loyalty, 9)];
    p.put(YOU, Zone::Graveyard, &["Forest", "Forest", "Forest"]);
    p.field(ME, &["Guiltfeeder"]);
    p.moves(ME, &["attack Guiltfeeder at Jace Beleren"]);
    p.run(1);
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn a_land_sacrificed_to_keep_the_gitrog_monster_draws_a_card() {
    let mut p = with_lands();
    p.field(ME, &["The Gitrog Monster"]);
    p.moves(ME, &["yes"]);
    p.run(1);
    assert_eq!((p.game.player(ME).hand.len(), p.board(ME).len()), (1, 15), "{}", p.log());
}

#[test]
fn a_watcher_of_hours_looks_while_it_is_suspended() {
    let mut p = with_lands();
    p.hand(ME, &["Watcher of Hours"]);
    p.moves(ME, &["special Suspend Watcher of Hours"]);
    p.run(3);
    assert_eq!(p.log().matches("Whenever you remove a time counter").count(), 1, "{}", p.log());
}

#[test]
fn what_has_left_combat_is_not_unblocked() {
    for (trap, triggers) in [(&["Trap"][..], 0), (&[][..], 1)] {
        let mut p = with_lands();
        p.field(ME, &["Guiltfeeder"]);
        p.hand(YOU, trap);
        p.moves(ME, &["attack Guiltfeeder"]);
        if !trap.is_empty() {
            p.moves(YOU, &["cast Trap"]);
        }
        p.run(1);
        assert_eq!(p.log().matches("Guiltfeeder triggers").count(), triggers, "{}", p.log());
    }
}

/// `StaticAbilityDisableTriggers` and `StaticAbilityPanharmonicon` look at each card that moved.
#[test]
fn rules_about_cards_that_move_leave_the_others_alone() {
    for other in ["Karn, Argent Defender", "Teysa Karlov"] {
        let mut p = with_lands();
        p.field(ME, &["The Gitrog Monster", other]);
        p.moves(ME, &["yes"]);
        p.run(1);
        assert_eq!(p.game.player(ME).hand.len(), 1, "{other}: {}", p.log());
    }
}

#[test]
fn teysa_karlov_doubles_what_notices_several_deaths() {
    let mut p = with_lands();
    p.field(ME, &["Teysa Karlov", "Soul Shredder", "Raging Goblin"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Raging Goblin"]);
    p.run(1);
    assert_eq!(p.log().matches("Soul Shredder triggers").count(), 2, "{}", p.log());
}

#[test]
fn a_hushbringer_does_not_stop_what_notices_a_graveyard_from_anywhere() {
    let mut p = with_lands();
    let dread = p.field(ME, &["Dread", "Hushbringer"])[0];
    p.hand(ME, &["Murder"]);
    p.moves(ME, &["cast Murder", "Dread"]);
    p.run(1);
    assert_eq!(p.zone(dread), Zone::Library, "{}", p.log());
}

#[test]
fn wulfgar_only_doubles_for_creatures_of_his_controller() {
    for (who, life) in [(ME, 22), (YOU, 21)] {
        let mut p = with_lands();
        p.field(ME, &["Wulfgar of Icewind Dale", "Lookout"]);
        p.field(who, &["Raging Goblin"]);
        p.moves(who, &["attack Raging Goblin"]);
        p.run(if who == ME { 1 } else { 2 });
        let gained = p.log().matches("Lookout triggers").count();
        assert_eq!(gained, life - 20, "{}", p.log());
    }
}
