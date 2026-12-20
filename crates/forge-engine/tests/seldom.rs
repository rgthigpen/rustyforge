//! Cards that Forge's AI never uses, or so seldom that recorded games say nothing about them. Each stands for
//! something that no other card shows.

mod common;

use common::{ME, Position, YOU};
use forge_engine::Choice;
use forge_engine::rules::{Face, Zone};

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
    let fourth = log.find("Turn 4, ");
    assert!(talks < shock && shock < fourth && fourth < log.find("Grizzly Bears (2/2) attacks"), "{log}");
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
    // With eight cards Java refuses both and accepts either of them: `canAttackerBeBlockedWithAmount` at the end of
    // `CombatUtil.validateBlockRestrictions`. One of the blocks stays, and 7 trample over the 4 of Craw Wurm.
    for (cards, damage) in [(0, 0), (8, 3)] {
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

/// The copies are cast, but they are no cards, so they do not start it again.
#[test]
fn an_eye_of_the_storm_does_not_see_the_copies_that_it_makes() {
    let mut p = with_lands();
    p.field(ME, &["Eye of the Storm"]);
    let shock = p.hand(ME, &["Shock"])[0];
    p.moves(ME, &["cast Shock", "you", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.log().matches("Eye of the Storm triggers").count(), 1, "{}", p.log());
    // the card itself is exiled before it resolves, and one copy of it is cast
    assert_eq!((p.zone(shock), p.life(YOU)), (Zone::Exile, 18), "{}", p.log());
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

/// Java: `CostSacrifice.canPay` wants everything to go if the cost is to sacrifice all, so this spell cannot be cast
/// with a creature that stays. `Spell.canPlay` asks that before anything is paid.
#[test]
fn an_assault_suit_keeps_its_creature_from_being_sacrificed() {
    for (suit, creatures, zone) in [(&["Assault Suit"][..], 1, Zone::Hand), (&[][..], 0, Zone::Graveyard)] {
        let mut p = with_lands();
        p.field(ME, &["Grizzly Bears"]);
        p.field(ME, suit);
        let soulblast = p.hand(ME, &["Soulblast"])[0];
        if suit.is_empty() {
            p.moves(ME, &["main2", "cast Soulblast", "you"]);
        } else {
            p.moves(ME, &["use Assault Suit", "Grizzly Bears"]);
        }
        p.run(1);
        let left = p.board(ME).iter().filter(|n| **n == "Grizzly Bears").count();
        assert_eq!((left, p.zone(soulblast)), (creatures, zone), "{}", p.log());
    }
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    let suit = p.field(ME, &["Assault Suit"])[0];
    let soulblast = p.hand(ME, &["Soulblast"])[0];
    p.run(0);
    let offered = |p: &Position| p.game.allowed(ME).iter().any(|c| matches!(c, Choice::Cast(id) if *id == soulblast));
    assert!(offered(&p));
    p.game.attach_somewhere(suit);
    assert!(!offered(&p));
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

// cards: Gruul Guildgate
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

// --- more of what `forge proven` had not seen ---

fn m1m1(p: &Position, id: forge_engine::state::CardId) -> i32 {
    let card = p.game.card(id);
    card.counters.iter().filter(|(k, _)| *k == forge_engine::rules::CounterKind::M1M1).map(|(_, n)| n).sum()
}

#[test]
fn a_leech_bonder_moves_a_counter_from_the_first_target_to_the_second() {
    let mut p = with_lands();
    // it only untaps to pay
    p.field(YOU, &["Meekstone"]);
    let merfolk = p.field(ME, &["Leech Bonder", "Glorious Anthem", "Glorious Anthem"])[0];
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.game.card_mut(merfolk).counters = vec![(forge_engine::rules::CounterKind::M1M1, 2)];
    p.game.card_mut(merfolk).tapped = true;
    p.moves(ME, &["use Leech Bonder", "Leech Bonder", "Craw Wurm"]);
    p.run(1);
    assert_eq!((m1m1(&p, merfolk), m1m1(&p, wurm)), (1, 1), "{}", p.log());
}

#[test]
fn vannifar_cloaks_a_card() {
    let mut p = with_lands();
    p.field(ME, &["Vannifar, Evolved Enigma"]);
    let wurm = p.hand(ME, &["Craw Wurm"])[0];
    p.run(1);
    let card = p.game.card(wurm);
    assert_eq!((card.zone, card.now.power), (Zone::Battlefield, 2), "{}", p.log());
}

#[test]
fn what_a_spell_queller_exiled_is_cast_when_it_dies() {
    let mut p = with_lands();
    let bears = p.hand(YOU, &["Grizzly Bears", "Murder"])[0];
    p.hand(ME, &["Spell Queller"]);
    p.moves(YOU, &["cast Grizzly Bears", "main2", "cast Murder", "cast Grizzly Bears"]);
    p.moves(ME, &["respond", "cast Spell Queller"]);
    p.run(2);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

#[test]
fn an_isochron_scepter_casts_copies() {
    let mut p = with_lands();
    let shock = p.hand(ME, &["Isochron Scepter", "Shock"])[1];
    p.moves(ME, &["cast Isochron Scepter", "respond", "respond", "yes", "Shock", "main2", "use Isochron Scepter"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(shock)), (18, Zone::Exile), "{}", p.log());
}

#[test]
fn a_kicked_vesuvan_mist_conjures_the_card_it_returned() {
    let mut p = with_lands();
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Vesuvan Mist"]);
    p.moves(ME, &["cast Vesuvan Mist", "yes", "Grizzly Bears"]);
    p.run(1);
    let names =
        |p: &Position, who| p.game.player(who).hand.iter().filter(|c| p.game.name(**c) == "Grizzly Bears").count();
    assert_eq!((names(&p, ME), names(&p, YOU)), (1, 1), "{}", p.log());
}

#[test]
fn a_pampered_loamfrill_conjures_on_top_of_the_library() {
    let mut p = with_lands();
    p.put(ME, Zone::Graveyard, &["Pampered Loamfrill", "Grizzly Bears"]);
    p.moves(ME, &["use Pampered Loamfrill", "Grizzly Bears"]);
    p.run(1);
    let top = p.game.player(ME).library.iter().find(|c| p.game.name(**c) == "Grizzly Bears").copied();
    assert_eq!(top.map(|c| p.game.card(c).now.power), Some(3), "{}", p.log());
}

#[test]
fn an_overlord_waits_as_an_enchantment() {
    let mut p = with_lands();
    let horror = p.hand(ME, &["Overlord of the Boilerbilges"])[0];
    p.moves(ME, &["cast Overlord of the Boilerbilges with Impending"]);
    p.run(1);
    let card = p.game.card(horror);
    assert!(card.zone == Zone::Battlefield && !card.rules.is(forge_cards::CoreType::Creature), "{}", p.log());
    p.run(8);
    assert!(p.game.card(horror).rules.is(forge_cards::CoreType::Creature), "{}", p.log());
}

#[test]
fn a_chain_of_acid_goes_back_and_forth() {
    let mut p = with_lands();
    let mine = p.field(ME, &["Glorious Anthem"])[0];
    let theirs = p.field(YOU, &["Elfhame Sanctuary"])[0];
    p.hand(ME, &["Chain of Acid"]);
    p.moves(ME, &["cast Chain of Acid", "Elfhame Sanctuary"]);
    // they copy it, and do not keep what is gone as the target
    p.moves(YOU, &["yes", "no", "Glorious Anthem"]);
    p.run(1);
    assert_eq!((p.zone(mine), p.zone(theirs)), (Zone::Graveyard, Zone::Graveyard), "{}", p.log());
}

#[test]
fn a_porcuparrot_knows_how_often_it_has_mutated() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    p.hand(ME, &["Porcuparrot"]);
    p.moves(ME, &["cast Porcuparrot with Mutate", "Craw Wurm", "main2", "use Craw Wurm", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 19, "{}", p.log());
}

#[test]
fn vassals_duty_takes_some_of_the_damage() {
    let mut p = with_lands();
    let vannifar = p.field(ME, &["Vannifar, Evolved Enigma", "Vassal's Duty"])[0];
    p.hand(YOU, &["Lightning Bolt"]);
    p.moves(ME, &["use Vassal's Duty", "main2"]);
    p.moves(YOU, &["main2", "cast Lightning Bolt", "Vannifar, Evolved Enigma"]);
    p.run(1);
    assert_eq!((p.life(ME), p.game.card(vannifar).damage), (19, 0), "{}", p.log());
}

#[test]
fn what_does_not_attack_for_a_nettling_imp_is_destroyed() {
    for (able, zone, life) in [(true, Zone::Battlefield, 14), (false, Zone::Graveyard, 20)] {
        let mut p = with_lands();
        p.field(ME, &["Nettling Imp"]);
        let wurm = p.field(YOU, &["Craw Wurm"])[0];
        if !able {
            p.field(ME, &["Meekstone"]);
            p.game.card_mut(wurm).tapped = true;
        }
        p.moves(ME, &["use Nettling Imp"]);
        p.run(2);
        assert_eq!((p.zone(wurm), p.life(ME)), (zone, life), "{}", p.log());
    }
}

#[test]
fn time_to_feed_pays_for_the_death() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Time to Feed"]);
    p.moves(ME, &["cast Time to Feed", "Grizzly Bears", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.life(ME)), (Zone::Graveyard, 23), "{}", p.log());
}

#[test]
fn an_imperiosaur_wants_basic_lands() {
    for (other, there) in [("Forest", 1), ("Gruul Guildgate", 0)] {
        let mut p = Position::new();
        p.field(ME, &["Forest", "Forest", "Forest", other]);
        p.hand(ME, &["Imperiosaur"]);
        if there == 1 {
            p.moves(ME, &["cast Imperiosaur"]);
        }
        p.run(1);
        assert_eq!(p.board(ME).iter().filter(|n| **n == "Imperiosaur").count(), there, "{}", p.log());
    }
}

#[test]
fn jhoira_suspends_a_card() {
    let mut p = with_lands();
    p.field(ME, &["Jhoira of the Ghitu"]);
    let wurm = p.hand(ME, &["Craw Wurm"])[0];
    p.moves(ME, &["use Jhoira of the Ghitu", "Craw Wurm"]);
    p.run(8);
    assert_eq!(p.zone(wurm), Zone::Exile, "{}", p.log());
    p.moves(ME, &["cast Craw Wurm", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
}

#[test]
fn ad_nauseam_goes_on_while_its_owner_wants() {
    let mut p = with_lands();
    p.hand(ME, &["Ad Nauseam"]);
    p.put(ME, Zone::Library, &["Craw Wurm", "Grizzly Bears"]);
    p.game.player_mut(ME).library.rotate_right(2);
    p.moves(ME, &["main2", "cast Ad Nauseam", "yes", "no"]);
    p.run(1);
    let lost = 20 - p.life(ME);
    assert_eq!(lost, 8, "{}", p.log());
    assert_eq!(p.game.player(ME).hand.len(), 2, "{}", p.log());
}

#[test]
fn what_a_raphael_exiled_can_be_played_when_he_attacks() {
    let mut p = with_lands();
    p.field(ME, &["Raphael, Most Attitude"]);
    p.put(ME, Zone::Library, &["Shock"]);
    p.game.player_mut(ME).library.rotate_right(1);
    p.hand(ME, &["Raging Goblin"]);
    p.moves(ME, &["cast Raging Goblin", "yes", "attack Raphael, Most Attitude", "main2", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
}

#[test]
fn a_captive_audience_belongs_to_the_opponent() {
    let mut p = with_lands();
    p.hand(ME, &["Captive Audience"]);
    p.moves(ME, &["cast Captive Audience"]);
    p.run(2);
    assert!(p.board(YOU).contains(&"Captive Audience"), "{}", p.log());
    assert_eq!(p.life(YOU), 4, "{}", p.log());
}

#[test]
fn a_stalwart_realmwarden_taxes_one_spell_of_an_opponent() {
    let mut p = with_lands();
    p.hand(ME, &["Stalwart Realmwarden"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.moves(ME, &["cast Stalwart Realmwarden"]);
    p.run(1);
    p.moves(YOU, &["cast Shock", "me", "main2", "cast Shock", "me"]);
    p.run(1);
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).controller == YOU && p.game.card(**id).tapped);
    assert_eq!((tapped.count(), p.life(ME)), (4, 16), "{}", p.log());
}

#[test]
fn a_cloak_of_confusion_makes_them_discard_instead() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    p.hand(ME, &["Cloak of Confusion"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.moves(ME, &["cast Cloak of Confusion", "Craw Wurm", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.player(YOU).hand.len()), (20, 1), "{}", p.log());
}

#[test]
fn hunt_down_makes_one_creature_block_another() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm", "Giant Spider"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Hunt Down"]);
    p.moves(ME, &["cast Hunt Down", "Craw Wurm", "Grizzly Bears", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(bears)), (20, Zone::Graveyard), "{}", p.log());
}

#[test]
fn a_soul_partition_costs_opponents_more() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Soul Partition"]);
    p.moves(ME, &["cast Soul Partition", "Grizzly Bears"]);
    p.moves(YOU, &["cast Grizzly Bears"]);
    p.run(2);
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).controller == YOU && p.game.card(**id).tapped);
    assert_eq!((p.zone(bears), tapped.count()), (Zone::Battlefield, 4), "{}", p.log());
}

#[test]
fn a_quicksmith_rebel_only_lends_its_ability() {
    let mut p = with_lands();
    p.hand(ME, &["Quicksmith Rebel"]);
    p.field(ME, &["Ornithopter"]);
    p.moves(ME, &["cast Quicksmith Rebel", "main2", "use Ornithopter", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn nobody_plays_what_conjurers_ban_names() {
    let mut p = with_lands();
    p.hand(ME, &["Conjurer's Ban"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Conjurer's Ban", "Shock"]);
    p.run(2);
    let shock = p.game.player(YOU).hand[0];
    assert!(p.log().contains("Shock") && p.zone(shock) == Zone::Hand, "{}", p.log());
}

#[test]
fn an_experimental_frenzy_is_about_the_library() {
    let mut p = with_lands();
    p.field(ME, &["Experimental Frenzy"]);
    p.hand(ME, &["Plains"]);
    p.moves(ME, &["play Forest"]);
    p.run(1);
    assert!(p.game.player(ME).hand.iter().any(|c| p.game.name(*c) == "Plains"), "{}", p.log());
    assert!(p.board(ME).iter().filter(|n| **n == "Forest").count() == 4, "{}", p.log());
}

#[test]
fn a_rafter_demon_wants_a_spectacle() {
    let mut p = with_lands();
    p.hand(ME, &["Shock", "Rafter Demon"]);
    p.hand(YOU, &["Plains", "Plains"]);
    p.moves(ME, &["cast Shock", "you", "main2", "cast Rafter Demon with Spectacle"]);
    p.run(1);
    assert_eq!(p.game.player(YOU).hand.len(), 1, "{}", p.log());
}

#[test]
fn an_ichneumon_druid_only_minds_the_second_instant() {
    let mut p = with_lands();
    p.field(YOU, &["Ichneumon Druid"]);
    p.hand(ME, &["Shock", "Shock", "Grizzly Bears"]);
    p.moves(ME, &["cast Shock", "you", "main2", "cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (16, 16), "{}", p.log());
}

#[test]
fn a_winnowing_spares_one_kind() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Craw Wurm"]);
    p.field(YOU, &["Raging Goblin", "Goblin Piker", "Giant Spider"]);
    p.hand(ME, &["Winnowing"]);
    p.moves(ME, &["cast Winnowing", "Craw Wurm", "Raging Goblin"]);
    p.run(1);
    let of = |who| {
        p.board(who)
            .into_iter()
            .filter(|n| !["Plains", "Island", "Swamp", "Mountain", "Forest"].contains(n))
            .collect::<Vec<_>>()
    };
    assert_eq!((of(ME), of(YOU)), (vec!["Craw Wurm"], vec!["Goblin Piker", "Raging Goblin"]), "{}", p.log());
}

#[test]
fn an_oft_nabbed_goat_pays_everyone_but_its_owner() {
    let mut p = with_lands();
    p.field(YOU, &["Oft-Nabbed Goat"]);
    p.moves(ME, &["use Oft-Nabbed Goat"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Oft-Nabbed Goat"), "{}", p.log());
    p.hand(YOU, &["Murder"]);
    p.moves(YOU, &["cast Murder"]);
    p.run(1);
    // the owner is the opponent of the one who holds it now
    assert_eq!((p.life(ME), p.life(YOU)), (19, 20), "{}", p.log());
}

#[test]
fn a_wurmquake_counts_the_poisoned() {
    for (poison, wurms) in [(2, 1), (3, 2)] {
        let mut p = with_lands();
        p.hand(ME, &["Wurmquake"]);
        p.game.player_mut(YOU).counters = vec![(forge_engine::rules::CounterKind::Named("POISON".into()), poison)];
        p.moves(ME, &["cast Wurmquake"]);
        p.run(1);
        assert_eq!(p.board(ME).len(), 15 + wurms, "{}", p.log());
    }
}

#[test]
fn an_ashcloud_phoenix_comes_back_face_down() {
    let mut p = with_lands();
    let phoenix = p.field(ME, &["Ashcloud Phoenix"])[0];
    p.hand(ME, &["Murder"]);
    p.moves(ME, &["cast Murder", "main2", "special TurnUp Ashcloud Phoenix"]);
    p.run(1);
    assert_eq!((p.zone(phoenix), p.life(ME), p.life(YOU)), (Zone::Battlefield, 18, 18), "{}", p.log());
}

#[test]
fn a_faebloom_trick_taps_once() {
    let mut p = with_lands();
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Faebloom Trick"]);
    p.moves(ME, &["cast Faebloom Trick"]);
    p.run(1);
    let tapped = p.game.battlefield.iter().filter(|id| p.game.name(**id) == "Craw Wurm" && p.game.card(**id).tapped);
    assert_eq!((tapped.count(), p.board(ME).len()), (1, 17), "{}", p.log());
    assert_eq!(p.log().matches("Faebloom Trick triggers").count(), 1, "{}", p.log());
}

#[test]
fn what_is_incinerated_cannot_regenerate() {
    let mut p = with_lands();
    let troll = p.field(YOU, &["River Boa"])[0];
    p.hand(ME, &["Incinerate"]);
    p.moves(ME, &["cast Incinerate", "River Boa"]);
    p.moves(YOU, &["respond", "use River Boa"]);
    p.run(1);
    assert_eq!(p.zone(troll), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_ghastly_conscription_manifests_a_graveyard() {
    let mut p = with_lands();
    p.put(YOU, Zone::Graveyard, &["Craw Wurm", "Grizzly Bears", "Shock"]);
    p.hand(ME, &["Ghastly Conscription"]);
    p.moves(ME, &["cast Ghastly Conscription", "you"]);
    p.run(1);
    let down = p.game.battlefield.iter().filter(|id| p.game.card(**id).now.power == 2);
    assert_eq!((down.count(), p.board(ME).len()), (2, 17), "{}", p.log());
}

#[test]
fn a_patriarchs_bidding_asks_both_for_a_type() {
    let mut p = with_lands();
    p.put(ME, Zone::Graveyard, &["Grizzly Bears", "Craw Wurm"]);
    p.put(YOU, Zone::Graveyard, &["Raging Goblin", "Giant Spider"]);
    p.hand(ME, &["Patriarch's Bidding"]);
    p.moves(ME, &["cast Patriarch's Bidding", "Bear"]);
    p.moves(YOU, &["Goblin"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Grizzly Bears") && p.board(YOU).contains(&"Raging Goblin"), "{}", p.log());
    assert_eq!((p.board(ME).len(), p.board(YOU).len()), (16, 16), "{}", p.log());
}

#[test]
fn a_mnemonic_deluge_casts_three_copies() {
    let mut p = with_lands();
    let shock = p.put(ME, Zone::Graveyard, &["Shock"])[0];
    p.hand(ME, &["Mnemonic Deluge"]);
    p.moves(ME, &["cast Mnemonic Deluge", "Shock", "cast Shock", "you"]);
    p.moves(ME, &["Shock", "cast Shock", "you", "Shock", "cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(shock)), (14, Zone::Exile), "{}", p.log());
}

#[test]
fn zimone_and_dina_repeat_with_eight_lands() {
    for (lands, drawn) in [(7, 1), (8, 2)] {
        let mut p = Position::new();
        p.field(ME, &vec!["Forest"; lands]);
        p.field(ME, &["Zimone and Dina", "Grizzly Bears"]);
        p.moves(ME, &["use Zimone and Dina"]);
        p.run(1);
        assert_eq!(p.log().matches("me draws a card").count(), drawn, "{}", p.log());
    }
}

#[test]
fn a_sorcerous_spyglass_looks_and_names() {
    let mut p = with_lands();
    p.field(YOU, &["Prodigal Sorcerer"]);
    p.hand(YOU, &["Shock"]);
    p.hand(ME, &["Sorcerous Spyglass"]);
    p.moves(ME, &["cast Sorcerous Spyglass", "Prodigal Sorcerer"]);
    p.run(2);
    assert!(p.log().contains("names Prodigal Sorcerer"), "{}", p.log());
    assert_eq!(p.life(ME), 20, "{}", p.log());
}

#[test]
fn a_lotus_vale_wants_two_untapped_lands() {
    for lands in [1, 2] {
        let mut p = Position::new();
        p.field(ME, &vec!["Forest"; lands]);
        let vale = p.hand(ME, &["Lotus Vale"])[0];
        p.moves(ME, &["play Lotus Vale"]);
        p.run(1);
        let (zone, left) = if lands == 2 { (Zone::Battlefield, 1) } else { (Zone::Graveyard, 1) };
        assert_eq!((p.zone(vale), p.board(ME).len()), (zone, left), "{}", p.log());
    }
}

#[test]
fn a_disciple_of_deceit_finds_the_same_mana_value() {
    let mut p = with_lands();
    let disciple = p.field(ME, &["Disciple of Deceit"])[0];
    p.game.card_mut(disciple).tapped = true;
    let wanted = p.put(ME, Zone::Library, &["Grizzly Bears", "Shock"]);
    p.hand(ME, &["Goblin Piker"]);
    p.moves(ME, &["yes", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(wanted[0]), p.zone(wanted[1])), (Zone::Hand, Zone::Library), "{}", p.log());
}

#[test]
fn a_soldier_of_fortune_shuffles_a_library() {
    let mut p = with_lands();
    p.field(ME, &["Soldier of Fortune"]);
    let before = p.game.player(YOU).library.clone();
    p.moves(ME, &["use Soldier of Fortune", "you"]);
    p.run(1);
    assert_ne!(p.game.player(YOU).library, before, "{}", p.log());
}

#[test]
fn an_elfhame_sanctuary_costs_the_draw() {
    let mut p = with_lands();
    p.field(YOU, &["Elfhame Sanctuary"]);
    p.moves(YOU, &["yes", "Forest"]);
    p.run(2);
    assert_eq!(p.game.player(YOU).hand.len(), 1, "{}", p.log());
    assert!(!p.log().contains("you draws a card"), "{}", p.log());
    p.run(1);
    p.moves(YOU, &["no"]);
    p.run(1);
    assert_eq!(p.game.player(YOU).hand.len(), 2, "{}", p.log());
}

#[test]
fn a_fugitive_druid_only_minds_auras() {
    let mut p = with_lands();
    p.field(ME, &["Fugitive Druid"]);
    p.hand(ME, &["Dog Umbra", "Giant Growth"]);
    p.moves(ME, &["cast Dog Umbra", "Fugitive Druid", "main2", "cast Giant Growth", "Fugitive Druid"]);
    p.run(1);
    assert_eq!(p.log().matches("Fugitive Druid triggers").count(), 1, "{}", p.log());
}

#[test]
fn tinybones_pays_with_any_mana() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Tinybones, the Pickpocket"]);
    let bears = p.put(YOU, Zone::Graveyard, &["Grizzly Bears", "Forest"])[0];
    p.moves(ME, &["attack Tinybones, the Pickpocket", "cast Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.game.card(bears).controller), (Zone::Battlefield, ME), "{}", p.log());
}

#[test]
fn a_master_biomancer_changes_what_enters() {
    let mut p = with_lands();
    p.field(ME, &["Master Biomancer"]);
    let bears = p.hand(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    let card = p.game.card(bears);
    assert_eq!((card.now.power, card.rules.types.has_subtype("Mutant")), (4, true), "{}", p.log());
}

#[test]
fn a_reconnaissance_takes_an_attacker_back() {
    let mut p = with_lands();
    let wurm = p.field(ME, &["Craw Wurm", "Reconnaissance"])[0];
    p.moves(ME, &["attack Craw Wurm", "use Reconnaissance"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.card(wurm).tapped), (20, false), "{}", p.log());
}

#[test]
fn a_worldheart_phoenix_enters_with_counters_for_all_colours() {
    let mut p = with_lands();
    let phoenix = p.put(ME, Zone::Graveyard, &["Worldheart Phoenix"])[0];
    p.moves(ME, &["cast Worldheart Phoenix with AltCost"]);
    p.run(1);
    assert_eq!((p.zone(phoenix), p.game.card(phoenix).now.power), (Zone::Battlefield, 4), "{}", p.log());
}

#[test]
fn a_deep_sea_kraken_hurries_while_it_is_suspended() {
    let mut p = with_lands();
    let kraken = p.hand(ME, &["Deep-Sea Kraken"])[0];
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["special Suspend Deep-Sea Kraken"]);
    p.run(1);
    p.moves(YOU, &["cast Shock", "me"]);
    p.run(1);
    let left: i32 = p.game.card(kraken).counters.iter().map(|(_, n)| n).sum();
    assert_eq!(left, 8, "{}", p.log());
}

#[test]
fn casualty_copies_the_spell() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Craw Wurm"]);
    p.field(YOU, &["Giant Spider", "Raging Goblin"]);
    p.hand(ME, &["Light 'Em Up"]);
    p.moves(ME, &["cast Light 'Em Up", "Grizzly Bears", "Giant Spider", "yes", "Raging Goblin"]);
    p.run(1);
    assert!(p.log().contains("me copies Light 'Em Up"), "{}", p.log());
}

#[test]
fn sigardas_splendor_compares_with_the_life_it_noted() {
    let mut p = with_lands();
    p.hand(ME, &["Sigarda's Splendor"]);
    p.moves(ME, &["cast Sigarda's Splendor"]);
    p.run(2);
    p.game.player_mut(ME).life = 19;
    p.run(2);
    assert_eq!(p.log().matches("me draws a card").count(), 1, "{}", p.log());
    p.run(2);
    assert_eq!(p.log().matches("me draws a card").count(), 3, "{}", p.log());
}

#[test]
fn a_clockspinning_reaches_suspended_cards() {
    let mut p = with_lands();
    let kraken = p.hand(ME, &["Deep-Sea Kraken", "Clockspinning"])[0];
    p.moves(ME, &["special Suspend Deep-Sea Kraken", "cast Clockspinning", "Deep-Sea Kraken", "remove"]);
    p.run(1);
    let left: i32 = p.game.card(kraken).counters.iter().map(|(_, n)| n).sum();
    assert_eq!(left, 8, "{}", p.log());
}

#[test]
fn a_leonin_lightscribe_minds_copies_too() {
    let mut p = with_lands();
    p.field(ME, &["Leonin Lightscribe"]);
    p.hand(ME, &["Shock", "Twincast"]);
    p.moves(ME, &["cast Shock", "you", "respond", "cast Twincast", "yes", "you"]);
    p.run(1);
    assert_eq!(p.log().matches("Leonin Lightscribe triggers").count(), 3, "{}", p.log());
}

#[test]
fn a_crown_of_doom_goes_to_others_but_its_owner() {
    let mut p = with_lands();
    p.field(ME, &["Crown of Doom"]);
    p.field(YOU, &["Craw Wurm"]);
    p.moves(YOU, &["attack Craw Wurm"]);
    p.run(2);
    assert_eq!(p.life(ME), 12, "{}", p.log());
    p.moves(ME, &["use Crown of Doom"]);
    p.run(1);
    assert!(p.board(YOU).contains(&"Crown of Doom"), "{}", p.log());
}

#[test]
fn a_lavabrink_floodgates_bursts() {
    let mut p = with_lands();
    let gates = p.field(ME, &["Lavabrink Floodgates"])[0];
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.game.card_mut(gates).counters = vec![(forge_engine::rules::CounterKind::Named("DOOM".into()), 2)];
    p.moves(ME, &["yes", "put"]);
    p.run(1);
    assert_eq!((p.zone(gates), p.zone(wurm)), (Zone::Graveyard, Zone::Graveyard), "{}", p.log());
}

#[test]
fn a_mysterio_takes_his_illusions_along() {
    let mut p = with_lands();
    p.hand(ME, &["Mysterio, Master of Illusion", "Murder"]);
    p.moves(ME, &["cast Mysterio, Master of Illusion"]);
    p.run(1);
    assert_eq!(p.board(ME).len(), 17, "{}", p.log());
    p.moves(ME, &["cast Murder", "Mysterio, Master of Illusion"]);
    p.run(2);
    assert_eq!(p.board(ME).len(), 15, "{}", p.log());
}

#[test]
fn an_arcbond_spreads_damage() {
    let mut p = with_lands();
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Arcbond", "Shock"]);
    p.moves(ME, &["cast Arcbond", "Craw Wurm", "main2", "cast Shock", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.zone(bears)), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
    assert_eq!((p.life(ME), p.life(YOU)), (18, 18), "{}", p.log());
}

#[test]
fn a_tallowisp_finds_an_aura_for_creatures() {
    let mut p = with_lands();
    p.field(ME, &["Tallowisp"]);
    let cards = p.put(ME, Zone::Library, &["Dog Umbra", "Curse of Shaken Faith"]);
    p.hand(ME, &["Spell Queller"]);
    p.moves(ME, &["cast Spell Queller", "yes", "Dog Umbra"]);
    p.run(1);
    assert_eq!((p.zone(cards[0]), p.zone(cards[1])), (Zone::Hand, Zone::Library), "{}", p.log());
}

#[test]
fn a_merfolk_assassin_wants_an_islandwalker() {
    let mut p = with_lands();
    p.field(ME, &["Merfolk Assassin"]);
    let ids = p.field(YOU, &["River Boa", "Grizzly Bears"]);
    p.moves(ME, &["use Merfolk Assassin"]);
    p.run(1);
    assert_eq!((p.zone(ids[0]), p.zone(ids[1])), (Zone::Graveyard, Zone::Battlefield), "{}", p.log());
}

#[test]
fn a_xenic_poltergeist_wakes_an_artifact_until_the_next_upkeep() {
    let mut p = with_lands();
    p.field(ME, &["Xenic Poltergeist"]);
    let scepter = p.field(ME, &["Crown of Doom"])[0];
    p.moves(ME, &["use Xenic Poltergeist"]);
    p.run(2);
    assert_eq!(p.game.card(scepter).now.power, 3, "{}", p.log());
    p.run(1);
    assert!(!p.game.card(scepter).rules.is(forge_cards::CoreType::Creature), "{}", p.log());
}

#[test]
fn a_mind_bomb_hurts_who_discards_less() {
    let mut p = with_lands();
    p.hand(ME, &["Mind Bomb", "Shock", "Shock", "Shock"]);
    p.hand(YOU, &["Shock", "Shock", "Shock"]);
    p.moves(ME, &["cast Mind Bomb", "respond", "2"]);
    p.moves(YOU, &["0"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (19, 17), "{}", p.log());
    assert_eq!((p.game.player(ME).hand.len(), p.game.player(YOU).hand.len()), (1, 3), "{}", p.log());
}

#[test]
fn a_callous_oppressor_cannot_take_the_chosen_type() {
    let mut p = with_lands();
    let octopus = p.hand(ME, &["Callous Oppressor"])[0];
    let ids = p.field(YOU, &["Grizzly Bears", "Giant Spider"]);
    p.moves(ME, &["cast Callous Oppressor"]);
    p.moves(YOU, &["Bear"]);
    p.run(2);
    assert!(format!("{:?}", p.game.card(octopus).chosen).contains("Bear"), "{}", p.log());
    p.moves(ME, &["use Callous Oppressor", "Giant Spider"]);
    p.run(1);
    assert_eq!((p.game.card(ids[0]).controller, p.game.card(ids[1]).controller), (YOU, ME), "{}", p.log());
}

#[test]
fn doctor_doom_lets_his_target_connive() {
    let mut p = with_lands();
    let doom = p.field(ME, &["Doctor Doom, King of Latveria"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["attack Doctor Doom, King of Latveria"]);
    p.run(1);
    let grown = !p.game.card(doom).counters.is_empty();
    let shocks = p.game.player(ME).graveyard.iter().filter(|c| p.game.name(**c) == "Shock").count();
    assert_eq!((grown, p.log().contains("discards")), (shocks == 1, true), "{}", p.log());
}

#[test]
fn a_soul_foundry_pays_the_mana_value() {
    let mut p = with_lands();
    p.hand(ME, &["Soul Foundry", "Grizzly Bears"]);
    p.moves(ME, &["cast Soul Foundry", "respond", "yes", "Grizzly Bears", "main2", "use Soul Foundry"]);
    p.run(1);
    assert_eq!(p.board(ME).iter().filter(|n| **n == "Grizzly Bears").count(), 1, "{}", p.log());
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).controller == ME && p.game.card(**id).tapped);
    assert_eq!(tapped.count(), 7, "{}", p.log());
}

#[test]
fn a_venom_eats_a_graveyard() {
    let mut p = with_lands();
    let venom = p.field(ME, &["Venom, Deadly Devourer"])[0];
    p.put(YOU, Zone::Graveyard, &["Giant Spider"]);
    p.moves(ME, &["use Venom, Deadly Devourer"]);
    p.run(1);
    assert_eq!(p.game.card(venom).now.power, 8, "{}", p.log());
}

#[test]
fn a_great_unclean_one_compares_lives() {
    for (life, tokens) in [(20, 1), (10, 0)] {
        let mut p = with_lands();
        p.field(ME, &["Great Unclean One"]);
        p.game.player_mut(ME).life = life;
        p.run(1);
        assert_eq!(p.board(ME).len(), 16 + tokens, "{}", p.log());
    }
}

#[test]
fn a_biorhythm_counts_creatures() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Craw Wurm", "Giant Spider"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Biorhythm"]);
    p.moves(ME, &["cast Biorhythm"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (3, 1), "{}", p.log());
}

#[test]
fn a_chaos_lord_goes_over_when_permanents_are_even() {
    for (more, there) in [(0, ME), (1, YOU)] {
        let mut p = with_lands();
        let lord = p.field(ME, &["Chaos Lord"])[0];
        if more == 1 {
            p.field(YOU, &["Forest"]);
        }
        p.run(1);
        assert_eq!(p.game.card(lord).controller, there, "{}", p.log());
    }
}

#[test]
fn a_rock_hydra_loses_a_head_for_each_damage() {
    let mut p = with_lands();
    let hydra = p.hand(ME, &["Rock Hydra", "Lightning Bolt"])[0];
    p.moves(ME, &["cast Rock Hydra", "5", "main2", "cast Lightning Bolt", "Rock Hydra"]);
    p.run(1);
    let card = p.game.card(hydra);
    assert_eq!((card.zone, card.now.power), (Zone::Battlefield, 2), "{}", p.log());
}

#[test]
fn a_personal_decoy_is_exiled_instead() {
    let mut p = with_lands();
    let decoy = p.hand(ME, &["Personal Decoy"])[0];
    p.field(YOU, &["Craw Wurm"]);
    p.moves(ME, &["cast Personal Decoy"]);
    p.run(1);
    let loyalty: i32 = p.game.card(decoy).counters.iter().map(|(_, n)| n).sum();
    assert_eq!(loyalty, 20, "{}", p.log());
    p.hand(YOU, &["Vindicate"]);
    p.moves(YOU, &["cast Vindicate", "Personal Decoy"]);
    p.run(1);
    assert_eq!(p.zone(decoy), Zone::Exile, "{}", p.log());
}

#[test]
fn a_vexing_arcanix_asks_its_target_for_a_name() {
    let mut p = with_lands();
    p.field(ME, &["Vexing Arcanix"]);
    p.moves(ME, &["use Vexing Arcanix", "you"]);
    p.moves(YOU, &["Forest"]);
    p.run(1);
    assert_eq!((p.game.player(YOU).hand.len(), p.life(YOU)), (1, 20), "{}", p.log());
}

#[test]
fn a_scholar_of_the_lost_trove_exiles_what_it_casts() {
    let mut p = with_lands();
    p.hand(ME, &["Scholar of the Lost Trove"]);
    let shock = p.put(ME, Zone::Graveyard, &["Shock"])[0];
    p.moves(ME, &["cast Scholar of the Lost Trove", "cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(shock)), (18, Zone::Exile), "{}", p.log());
}

#[test]
fn an_invoke_calamity_minds_the_total() {
    let mut p = with_lands();
    let calamity = p.hand(ME, &["Invoke Calamity", "Shock"])[0];
    p.field(ME, &["Mountain"]);
    p.put(ME, Zone::Graveyard, &["Wurmquake", "Lightning Bolt"]);
    p.moves(ME, &["cast Invoke Calamity", "Lightning Bolt", "cast Lightning Bolt", "you"]);
    p.moves(ME, &["Shock", "cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.zone(calamity), p.life(YOU)), (Zone::Exile, 15), "{}", p.log());
    assert!(!p.log().contains("casts Wurmquake"), "{}", p.log());
}

#[test]
fn a_wishmonger_lets_the_creatures_controller_choose() {
    let mut p = with_lands();
    p.field(ME, &["Wishmonger"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["use Wishmonger", "Grizzly Bears", "main2", "cast Shock"]);
    p.moves(YOU, &["red"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_teleportal_makes_its_creature_hard_to_block() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    p.field(YOU, &["Giant Spider"]);
    p.hand(ME, &["Teleportal"]);
    p.moves(ME, &["cast Teleportal", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 13, "{}", p.log());
}

#[test]
fn a_sanctuary_wall_may_stun_itself_and_its_target() {
    let mut p = with_lands();
    let wall = p.field(ME, &["Sanctuary Wall"])[0];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Sanctuary Wall", "Grizzly Bears", "yes"]);
    p.run(1);
    assert_eq!((p.game.card(wall).counters.len(), p.game.card(bears).counters.len()), (1, 1), "{}", p.log());
}

#[test]
fn a_chancellor_of_the_annex_taxes_the_first_spell() {
    let mut p = with_lands();
    p.field(ME, &["Chancellor of the Annex"]);
    p.hand(YOU, &["Grizzly Bears"]);
    p.moves(YOU, &["cast Grizzly Bears", "no"]);
    p.run(2);
    assert!(!p.board(YOU).contains(&"Grizzly Bears"), "{}", p.log());
}

#[test]
fn an_ashling_keeps_red_mana() {
    let mut p = with_lands();
    p.field(ME, &["Ashling, Flame Dancer"]);
    p.hand(ME, &["Forest", "Forest", "Forest", "Forest", "Shock", "Shock", "Shock"]);
    p.moves(ME, &["cast Shock", "you", "main1", "cast Shock", "you", "main1", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 12, "{}", p.log());
}

#[test]
fn a_nesting_grounds_moves_any_counter() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Nesting Grounds", "Craw Wurm", "Grizzly Bears"]);
    p.game.card_mut(ids[1]).counters = vec![(forge_engine::rules::CounterKind::P1P1, 2)];
    p.moves(ME, &["use Nesting Grounds", "Craw Wurm", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.game.card(ids[1]).now.power, p.game.card(ids[2]).now.power), (7, 3), "{}", p.log());
}

#[test]
fn an_audacious_swap_gives_the_owner_something_else() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Audacious Swap"]);
    p.moves(ME, &["cast Audacious Swap", "Craw Wurm"]);
    // it happens to be on top after the shuffle
    p.moves(YOU, &["cast Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Battlefield, "{}", p.log());
    let exile: Vec<_> = p.game.player(YOU).exile.iter().map(|c| p.game.name(*c)).collect();
    assert_eq!((p.board(YOU).len(), exile), (16, vec![]), "{}", p.log());
}

#[test]
fn sylvan_echoes_hears_a_won_clash() {
    let mut p = with_lands();
    p.field(ME, &["Sylvan Echoes"]);
    p.field(YOU, &["Giant Spider"]);
    p.hand(ME, &["Lash Out"]);
    p.put(ME, Zone::Library, &["Craw Wurm"]);
    p.game.player_mut(ME).library.rotate_right(1);
    p.moves(ME, &["cast Lash Out", "yes"]);
    p.run(1);
    assert!(p.log().contains("Sylvan Echoes triggers"), "{}", p.log());
    assert_eq!(p.life(YOU), 17, "{}", p.log());
}

#[test]
fn what_comes_back_for_more_fights() {
    let mut p = with_lands();
    p.put(ME, Zone::Graveyard, &["Craw Wurm"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Back for More"]);
    p.moves(ME, &["cast Back for More", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_gatewatch_beacon_gives_its_loyalty_away() {
    let mut p = with_lands();
    p.hand(ME, &["Gatewatch Beacon", "Jace Beleren"]);
    p.moves(ME, &["cast Gatewatch Beacon", "main2", "cast Jace Beleren", "yes"]);
    p.run(1);
    let all = |p: &Position, name: &str| -> i32 {
        let id = p.game.battlefield.iter().find(|id| p.game.name(**id) == name).copied().expect(name);
        p.game.card(id).counters.iter().map(|(_, n)| n).sum()
    };
    assert_eq!((all(&p, "Gatewatch Beacon"), all(&p, "Jace Beleren")), (2, 4), "{}", p.log());
}

#[test]
fn a_berserk_is_for_the_time_before_damage() {
    let mut p = with_lands();
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.hand(ME, &["Berserk"]);
    p.moves(ME, &["cast Berserk", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(wurm)), (8, Zone::Graveyard), "{}", p.log());
}

#[test]
fn a_crown_of_winter_is_cheaper_on_its_own_turn() {
    let mut p = Position::new();
    p.field(ME, &["Hylda's Crown of Winter"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Hylda's Crown of Winter"]);
    p.run(1);
    assert!(p.game.card(bears).tapped, "{}", p.log());
}

#[test]
fn a_shadow_counter_gives_shadow() {
    let mut p = with_lands();
    p.field(ME, &["Minas Morgul, Dark Fortress", "Craw Wurm"]);
    p.field(YOU, &["Giant Spider"]);
    p.moves(ME, &["use Minas Morgul, Dark Fortress", "Craw Wurm", "attack Craw Wurm"]);
    p.moves(YOU, &[]);
    p.run(1);
    let wurm = p.game.battlefield.iter().find(|id| p.game.name(**id) == "Craw Wurm").copied().expect("it stays");
    assert!(p.game.card(wurm).rules.types.has_subtype("Wraith") && p.life(YOU) == 14, "{}", p.log());
}

#[test]
fn a_retraced_image_wants_a_name_that_is_there() {
    for (card, there) in [("Grizzly Bears", Zone::Battlefield), ("Craw Wurm", Zone::Hand)] {
        let mut p = with_lands();
        p.field(YOU, &["Grizzly Bears"]);
        p.hand(ME, &["Retraced Image"]);
        let id = p.hand(ME, &[card])[0];
        p.moves(ME, &["cast Retraced Image"]);
        p.run(1);
        assert_eq!(p.zone(id), there, "{}", p.log());
    }
}

#[test]
fn a_paragon_of_modernity_counts_the_colours_spent() {
    for (lands, power) in [(["Plains", "Island", "Swamp"], 3), (["Plains", "Plains", "Swamp"], 2)] {
        let mut p = Position::new();
        p.field(ME, &lands);
        let angel = p.field(ME, &["Paragon of Modernity"])[0];
        p.moves(ME, &["use Paragon of Modernity"]);
        p.run(1);
        assert_eq!(p.game.card(angel).now.power, power, "{}", p.log());
    }
}

#[test]
fn each_vote_for_an_expropriate_counts() {
    let mut p = with_lands();
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Expropriate"]);
    p.moves(ME, &["cast Expropriate"]);
    p.run(2);
    assert!(p.game.active == ME && p.game.turn == 2, "{}", p.log());
}

#[test]
fn a_regenerations_restored_minds_each_time_counters_go() {
    let mut p = with_lands();
    p.hand(ME, &["Regenerations Restored"]);
    p.moves(ME, &["cast Regenerations Restored"]);
    p.run(3);
    assert_eq!(p.life(ME), 21, "{}", p.log());
}

#[test]
fn a_stunning_strike_takes_an_attacker_out() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Stunning Strike", "Shock"]);
    p.run(1);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["attack Craw Wurm", "cast Shock", "me"]);
    p.moves(ME, &["respond", "cast Stunning Strike", "Craw Wurm"]);
    p.run(1);
    assert!(p.game.card(wurm).tapped && p.life(ME) == 18, "{}", p.log());
}

#[test]
fn squandered_resources_make_what_the_land_made() {
    let mut p = Position::new();
    p.field(ME, &["Squandered Resources", "Mountain"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn a_bioessence_hydra_grows_with_loyalty() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Bioessence Hydra", "Jace Beleren"]);
    p.game.card_mut(ids[1]).counters = vec![(forge_engine::rules::CounterKind::Loyalty, 3)];
    p.moves(ME, &["use Jace Beleren"]);
    p.run(1);
    assert_eq!(p.game.card(ids[0]).now.power, 6, "{}", p.log());
}

#[test]
fn yarus_turns_up_what_died_face_down() {
    let mut p = with_lands();
    p.field(ME, &["Yarus, Roar of the Old Gods"]);
    p.put(YOU, Zone::Graveyard, &["Craw Wurm"]);
    p.hand(ME, &["Ghastly Conscription", "Pyroclasm"]);
    p.moves(ME, &["cast Ghastly Conscription", "you"]);
    p.run(2);
    assert!(!p.board(ME).contains(&"Craw Wurm"), "{}", p.log());
    p.moves(ME, &["cast Pyroclasm"]);
    p.run(1);
    let wurms = p.game.battlefield.iter().filter(|id| p.game.name(**id) == "Craw Wurm").count();
    assert_eq!(wurms, 1, "{}", p.log());
}

#[test]
fn a_daniels_goes_to_the_bottom_of_the_library() {
    let mut p = with_lands();
    let daniels = p.put(ME, Zone::Graveyard, &["Daniels, Temporal Agent"])[0];
    p.moves(ME, &["use Daniels, Temporal Agent"]);
    p.run(1);
    assert_eq!((p.life(ME), p.game.player(ME).library.last()), (22, Some(&daniels)), "{}", p.log());
}

#[test]
fn a_consulate_surveillance_stops_a_source() {
    let mut p = with_lands();
    p.hand(ME, &["Consulate Surveillance"]);
    p.field(YOU, &["Craw Wurm"]);
    p.moves(ME, &["cast Consulate Surveillance"]);
    p.run(1);
    p.moves(YOU, &["attack Craw Wurm"]);
    p.moves(ME, &["main1", "use Consulate Surveillance", "respond", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(ME), 20, "{}", p.log());
}

#[test]
fn a_kardur_makes_the_others_attack() {
    let mut p = with_lands();
    p.hand(ME, &["Kardur, Doomscourge"]);
    p.field(YOU, &["Craw Wurm"]);
    p.moves(ME, &["cast Kardur, Doomscourge"]);
    p.run(2);
    assert_eq!(p.life(ME), 14, "{}", p.log());
}

#[test]
fn revoked_privileges_include_driving() {
    for (revoked, life) in [(false, 17), (true, 20)] {
        let mut p = with_lands();
        p.field(ME, &["Smuggler's Copter", "Grizzly Bears"]);
        p.hand(ME, &["Plains", "Plains"]);
        if revoked {
            p.hand(ME, &["Revoke Privileges"]);
            p.moves(ME, &["cast Revoke Privileges", "Grizzly Bears"]);
        } else {
            p.moves(ME, &["use Smuggler's Copter", "attack Smuggler's Copter"]);
        }
        p.run(1);
        let crew = p.game.battlefield.iter().find(|id| p.game.name(**id) == "Grizzly Bears").copied();
        assert_eq!((p.life(YOU), crew.is_some()), (life, true), "{}", p.log());
    }
}
#[test]
fn a_dance_of_the_dead_ends_with_the_aura() {
    let mut p = with_lands();
    let wurm = p.put(ME, Zone::Graveyard, &["Craw Wurm"])[0];
    p.hand(ME, &["Dance of the Dead"]);
    p.moves(ME, &["cast Dance of the Dead", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.game.card(wurm).tapped), (Zone::Battlefield, true), "{}", p.log());
    p.hand(YOU, &["Vindicate"]);
    p.moves(YOU, &["cast Vindicate", "Dance of the Dead"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_harnessed_mind_stone_blinks_something() {
    let mut p = with_lands();
    p.field(ME, &["The Mind Stone", "Wall of Omens"]);
    p.run(1);
    assert!(!p.log().contains("triggers"), "{}", p.log());
    p.moves(ME, &["use The Mind Stone", "Wall of Omens"]);
    p.run(2);
    assert_eq!(p.log().matches("The Mind Stone triggers").count(), 1, "{}", p.log());
}

#[test]
fn a_dual_nature_doubles_creatures_and_their_ends() {
    let mut p = with_lands();
    p.field(ME, &["Dual Nature"]);
    p.hand(ME, &["Grizzly Bears", "Murder"]);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    let bears = |p: &Position| p.board(ME).iter().filter(|n| **n == "Grizzly Bears").count();
    assert_eq!(bears(&p), 2, "{}", p.log());
    p.moves(YOU, &[]);
    p.moves(ME, &["cast Murder", "Grizzly Bears"]);
    p.run(2);
    assert_eq!(bears(&p), 0, "{}", p.log());
}

#[test]
fn a_kaylas_music_box_plays_what_it_hid() {
    let mut p = with_lands();
    p.field(ME, &["Kayla's Music Box"]);
    p.put(ME, Zone::Library, &["Shock"]);
    p.game.player_mut(ME).library.rotate_right(1);
    p.moves(ME, &["use Kayla's Music Box"]);
    p.run(2);
    assert_eq!(p.game.player(ME).exile.len(), 1, "{}", p.log());
}

#[test]
fn an_etrata_gives_back_what_cannot_be_turned_up() {
    let mut p = with_lands();
    p.field(ME, &["Etrata, Deadly Fugitive"]);
    p.put(YOU, Zone::Library, &["Shock"]);
    p.game.player_mut(YOU).library.rotate_right(1);
    p.moves(ME, &["attack Etrata, Deadly Fugitive"]);
    p.run(1);
    assert_eq!(p.board(ME).len(), 17, "{}", p.log());
}

#[test]
fn a_mystic_reflection_changes_what_enters_next() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    p.hand(ME, &["Mystic Reflection"]);
    let goblin = p.hand(ME, &["Raging Goblin"])[0];
    p.moves(ME, &["cast Mystic Reflection", "main2", "cast Raging Goblin"]);
    p.run(1);
    assert_eq!(p.game.name(goblin), "Craw Wurm", "{}", p.log());
}

#[test]
fn a_drana_lets_the_defender_choose() {
    let mut p = with_lands();
    p.field(ME, &["Drana, the Last Bloodchief"]);
    let ids = p.put(ME, Zone::Graveyard, &["Craw Wurm", "Grizzly Bears"]);
    p.moves(ME, &["attack Drana, the Last Bloodchief"]);
    p.moves(YOU, &["Grizzly Bears"]);
    p.run(1);
    let bears = p.game.card(ids[1]);
    assert_eq!((p.zone(ids[0]), bears.zone, bears.now.power), (Zone::Graveyard, Zone::Battlefield, 3), "{}", p.log());
    assert!(bears.rules.types.has_subtype("Vampire"), "{}", p.log());
}

#[test]
fn an_echocasting_symposium_gives_the_copy_to_its_target() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    p.hand(ME, &["Echocasting Symposium"]);
    p.moves(ME, &["cast Echocasting Symposium", "you"]);
    p.run(1);
    assert!(p.board(YOU).contains(&"Craw Wurm") && p.board(ME).contains(&"Craw Wurm"), "{}", p.log());
}

#[test]
fn a_damocles_base_offers_a_villainous_choice() {
    let mut p = with_lands();
    p.field(ME, &["Damocles Base, Sword of Kang", "Craw Wurm"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Damocles Base, Sword of Kang", "Craw Wurm", "attack Damocles Base, Sword of Kang"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.life(YOU)), (Zone::Graveyard, 15), "{}", p.log());
}

#[test]
fn a_snowfall_helps_with_upkeeps_only() {
    let mut p = with_lands();
    p.hand(ME, &["Snowfall"]);
    p.moves(ME, &["cast Snowfall"]);
    p.run(1);
    p.moves(ME, &["yes"]);
    p.run(2);
    assert!(p.board(ME).contains(&"Snowfall"), "{}", p.log());
}

#[test]
fn a_mitotic_manipulation_wants_a_name_that_is_there() {
    let mut p = with_lands();
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Mitotic Manipulation"]);
    p.put(ME, Zone::Library, &["Giant Spider", "Craw Wurm"]);
    p.game.player_mut(ME).library.rotate_right(2);
    p.moves(ME, &["cast Mitotic Manipulation", "Craw Wurm"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Craw Wurm") && !p.board(ME).contains(&"Giant Spider"), "{}", p.log());
}

#[test]
fn a_phantasmal_mount_and_its_rider_share_their_fate() {
    for victim in ["Phantasmal Mount", "Grizzly Bears"] {
        let mut p = with_lands();
        p.field(ME, &["Phantasmal Mount", "Grizzly Bears"]);
        p.hand(ME, &["Murder"]);
        p.moves(ME, &["use Phantasmal Mount", "Grizzly Bears", "main2", "cast Murder", victim]);
        p.run(1);
        assert_eq!(p.board(ME).len(), 15, "{}", p.log());
    }
}

#[test]
fn a_trouble_in_pairs_skips_extra_turns() {
    let mut p = with_lands();
    p.field(YOU, &["Trouble in Pairs"]);
    p.hand(ME, &["Time Walk"]);
    p.moves(ME, &["cast Time Walk"]);
    p.run(2);
    assert!(p.log().contains("Turn 2, you's turn"), "{}", p.log());
}

#[test]
fn an_elrond_counts_each_secret_vote() {
    let mut p = with_lands();
    let elf = p.hand(ME, &["Elrond of the White Council"])[0];
    p.field(YOU, &["Craw Wurm"]);
    p.moves(ME, &["cast Elrond of the White Council"]);
    p.run(1);
    // they vote for fellowship, and choose the only creature they have
    assert!(p.board(ME).contains(&"Craw Wurm") && p.zone(elf) == Zone::Battlefield, "{}", p.log());
}

#[test]
fn an_observed_stasis_counts_tapped_creatures() {
    let mut p = with_lands();
    let wurms = p.field(YOU, &["Craw Wurm", "Grizzly Bears"]);
    p.hand(ME, &["Observed Stasis"]);
    p.run(1);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["attack Craw Wurm", "attack Grizzly Bears", "cast Shock", "me"]);
    p.moves(ME, &["respond", "cast Observed Stasis", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.life(ME), p.game.player(ME).hand.len(), p.zone(wurms[0])), (16, 2, Zone::Battlefield), "{}", p.log());
}

#[test]
fn no_mana_pays_for_a_hogaak() {
    let mut p = with_lands();
    let hogaak = p.put(ME, Zone::Graveyard, &["Hogaak, Arisen Necropolis"])[0];
    p.put(ME, Zone::Graveyard, &["Forest", "Forest", "Forest", "Forest", "Forest"]);
    p.run(1);
    assert!(!p.log().contains("casts"), "{}", p.log());
    p.field(ME, &["Grizzly Bears", "Craw Wurm"]);
    p.run(1);
    p.moves(ME, &["cast Hogaak, Arisen Necropolis"]);
    p.run(1);
    assert_eq!(p.zone(hogaak), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_myr_superion_wants_mana_from_creatures() {
    let mut p = with_lands();
    p.field(ME, &["Llanowar Elves", "Llanowar Elves"]);
    let myr = p.hand(ME, &["Myr Superion"])[0];
    p.moves(ME, &["cast Myr Superion"]);
    p.run(1);
    let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped);
    let names: Vec<_> = tapped.map(|id| p.game.name(*id)).collect();
    assert_eq!((p.zone(myr), names), (Zone::Battlefield, vec!["Llanowar Elves"; 2]), "{}", p.log());
}

#[test]
fn a_sneaking_kunoichi_exiles_for_good() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    let fox = p.hand(ME, &["Turncoat Kunoichi"])[0];
    p.moves(ME, &["attack Craw Wurm", "cast Turncoat Kunoichi with Sneak"]);
    p.run(1);
    assert_eq!((p.zone(fox), p.zone(bears)), (Zone::Battlefield, Zone::Exile), "{}", p.log());
    assert!(!p.board(ME).contains(&"Craw Wurm"), "{}", p.log());
}

fn tapped_lands(p: &Position, who: forge_engine::state::PlayerId) -> usize {
    let mine = p.game.battlefield.iter().map(|id| p.game.card(*id));
    mine.filter(|c| c.controller == who && c.tapped && c.rules.is(forge_cards::CoreType::Land)).count()
}

#[test]
fn a_kaerveks_torch_is_dearer_to_answer() {
    let mut p = with_lands();
    p.hand(ME, &["Kaervek's Torch"]);
    p.hand(YOU, &["Counterspell"]);
    p.moves(ME, &["cast Kaervek's Torch", "3", "you"]);
    p.moves(YOU, &["respond", "cast Counterspell"]);
    p.run(1);
    assert_eq!((tapped_lands(&p, ME), tapped_lands(&p, YOU)), (4, 4), "{}", p.log());
}

#[test]
fn a_trinisphere_asks_for_three() {
    let mut p = with_lands();
    p.field(ME, &["Trinisphere"]);
    p.hand(ME, &["Shock", "Craw Wurm"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!(tapped_lands(&p, ME), 3, "{}", p.log());
}

#[test]
fn a_juxtapose_swaps_the_dearest() {
    let mut p = with_lands();
    let mine = p.field(ME, &["Raging Goblin", "Grizzly Bears"]);
    let theirs = p.field(YOU, &["Craw Wurm", "Goblin Piker"]);
    p.hand(ME, &["Juxtapose"]);
    p.moves(ME, &["cast Juxtapose", "you"]);
    p.run(1);
    let who = |id| p.game.card(id).controller;
    assert_eq!((who(mine[1]), who(theirs[0])), (YOU, ME), "{}", p.log());
    assert_eq!((who(mine[0]), who(theirs[1])), (ME, YOU), "{}", p.log());
}

#[test]
fn what_merieke_took_dies_with_her() {
    let mut p = with_lands();
    p.field(ME, &["Merieke Ri Berit"]);
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Murder"]);
    p.moves(ME, &["use Merieke Ri Berit", "Craw Wurm"]);
    p.run(2);
    assert_eq!(p.game.card(wurm).controller, ME, "{}", p.log());
    p.moves(ME, &["cast Murder", "Merieke Ri Berit"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_gideon_is_attacked_first() {
    let mut p = with_lands();
    let gideon = p.field(ME, &["Gideon Jura"])[0];
    p.game.card_mut(gideon).counters = vec![(forge_engine::rules::CounterKind::Loyalty, 6)];
    p.field(YOU, &["Craw Wurm"]);
    p.moves(ME, &["use Gideon Jura", "you"]);
    p.run(2);
    let loyalty: i32 = p.game.card(gideon).counters.iter().map(|(_, n)| n).sum();
    assert_eq!((loyalty, p.life(ME)), (2, 20), "{}", p.log());
}

#[test]
fn a_giant_oyster_holds_its_pearl() {
    let mut p = with_lands();
    p.field(ME, &["Giant Oyster"]);
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.game.card_mut(wurm).tapped = true;
    p.moves(ME, &["use Giant Oyster"]);
    p.run(2);
    assert!(p.game.card(wurm).tapped, "{}", p.log());
    p.moves(ME, &["no"]);
    p.run(1);
    assert_eq!(m1m1(&p, wurm), 1, "{}", p.log());
    // when it untaps at last, what it says about that still happens before the effect is over
    p.moves(ME, &["yes"]);
    p.run(2);
    assert_eq!(m1m1(&p, wurm), 0, "{}", p.log());
}

#[test]
fn a_brine_elemental_takes_an_untap_step() {
    let mut p = with_lands();
    p.field(ME, &["Brine Elemental"]);
    p.run(1);
    let mut p = with_lands();
    p.hand(ME, &["Brine Elemental"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Brine Elemental with FaceDown"]);
    p.run(2);
    p.moves(ME, &["special TurnUp Brine Elemental"]);
    p.moves(YOU, &["cast Shock", "me"]);
    p.run(2);
    assert_eq!(tapped_lands(&p, YOU), 1, "{}", p.log());
}

#[test]
fn a_fight_or_flight_splits_the_attackers() {
    let mut p = with_lands();
    p.field(ME, &["Fight or Flight"]);
    p.field(YOU, &["Craw Wurm", "Grizzly Bears"]);
    p.moves(ME, &["Craw Wurm"]);
    p.run(1);
    p.moves(ME, &["Craw Wurm"]);
    p.run(1);
    assert!(p.log().contains("Fight or Flight triggers"), "{}", p.log());
}

#[test]
fn gauntlets_of_chaos_swap_and_shed_auras() {
    let mut p = with_lands();
    p.field(ME, &["Gauntlets of Chaos"]);
    let goblin = p.field(ME, &["Raging Goblin"])[0];
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.moves(ME, &["use Gauntlets of Chaos", "Raging Goblin", "Craw Wurm"]);
    p.run(1);
    let who = |id| p.game.card(id).controller;
    assert_eq!((who(goblin), who(wurm)), (YOU, ME), "{}", p.log());
}

#[test]
fn a_tunnel_vision_digs_to_the_named_card() {
    let mut p = with_lands();
    p.put(YOU, Zone::Library, &["Shock", "Craw Wurm"]);
    p.game.player_mut(YOU).library.rotate_right(2);
    p.hand(ME, &["Tunnel Vision"]);
    p.moves(ME, &["cast Tunnel Vision", "you", "Craw Wurm"]);
    p.run(1);
    let top = p.game.player(YOU).library[0];
    assert_eq!((p.game.name(top), p.game.player(YOU).graveyard.len()), ("Craw Wurm", 1), "{}", p.log());
}

#[test]
fn a_defiler_of_instinct_takes_life_for_red_mana() {
    let mut p = Position::new();
    p.field(ME, &["Defiler of Instinct"]);
    let goblin = p.hand(ME, &["Raging Goblin"])[0];
    p.moves(ME, &["cast Raging Goblin", "yes", "you"]);
    p.run(1);
    assert_eq!((p.zone(goblin), p.life(ME), p.life(YOU)), (Zone::Battlefield, 18, 19), "{}", p.log());
}

#[test]
fn a_catalyst_stone_is_about_flashback() {
    let mut p = with_lands();
    p.field(ME, &["Catalyst Stone"]);
    p.put(ME, Zone::Graveyard, &["Think Twice"]);
    p.moves(ME, &["cast Think Twice with Flashback"]);
    p.run(1);
    assert_eq!(tapped_lands(&p, ME), 1, "{}", p.log());
}

#[test]
fn a_selective_obliteration_spares_the_chosen_colour() {
    let mut p = with_lands();
    p.field(ME, &["Wastes", "Wastes"]);
    let mine = p.field(ME, &["Grizzly Bears", "Raging Goblin"]);
    let theirs = p.field(YOU, &["Craw Wurm", "Goblin Piker"]);
    p.hand(ME, &["Selective Obliteration"]);
    p.moves(ME, &["cast Selective Obliteration", "red"]);
    p.moves(YOU, &["green"]);
    p.run(1);
    let zones = |ids: &[_]| ids.iter().map(|id| p.zone(*id)).collect::<Vec<_>>();
    assert_eq!(zones(&mine), [Zone::Exile, Zone::Battlefield], "{}", p.log());
    assert_eq!(zones(&theirs), [Zone::Battlefield, Zone::Exile], "{}", p.log());
}

#[test]
fn a_wild_ricochet_turns_a_spell_around_and_copies_it() {
    let mut p = with_lands();
    p.hand(ME, &["Wild Ricochet"]);
    p.hand(YOU, &["Lightning Bolt"]);
    p.moves(YOU, &["cast Lightning Bolt", "me"]);
    p.moves(ME, &["respond", "cast Wild Ricochet", "yes", "you", "you"]);
    p.run(1);
    assert_eq!(p.life(ME) + p.life(YOU), 34, "{}", p.log());
    assert_eq!(p.life(ME), 20, "{}", p.log());
}

#[test]
fn a_hokori_leaves_one_land() {
    let mut p = with_lands();
    p.field(ME, &["Hokori, Dust Drinker"]);
    for id in p.game.cards_in(Zone::Battlefield) {
        if p.game.card(id).controller == YOU {
            p.game.card_mut(id).tapped = true;
        }
    }
    p.run(2);
    assert_eq!(tapped_lands(&p, YOU), 14, "{}", p.log());
}

#[test]
fn leeches_take_the_poison_away() {
    let mut p = with_lands();
    p.game.player_mut(ME).counters = vec![(forge_engine::rules::CounterKind::Named("POISON".into()), 3)];
    p.hand(ME, &["Leeches"]);
    p.moves(ME, &["cast Leeches", "me"]);
    p.run(1);
    assert_eq!((p.life(ME), p.game.player(ME).counters.len()), (17, 0), "{}", p.log());
}

#[test]
fn a_teferi_keeps_opponents_to_sorcery_speed() {
    let mut p = with_lands();
    let teferi = p.field(ME, &["Teferi, Time Raveler"])[0];
    p.game.card_mut(teferi).counters = vec![(forge_engine::rules::CounterKind::Loyalty, 4)];
    p.hand(YOU, &["Shock"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.moves(YOU, &["cast Shock", "me"]);
    p.run(2);
    let log = p.log();
    let (turn, cast) = (log.find("Turn 2"), log.find("you casts Shock"));
    assert!(turn < cast, "{log}");
}

#[test]
fn a_dwarven_catapult_divides_evenly() {
    let mut p = with_lands();
    let ids = p.field(YOU, &["Grizzly Bears", "Craw Wurm"]);
    p.hand(ME, &["Dwarven Catapult"]);
    p.moves(ME, &["cast Dwarven Catapult", "5"]);
    p.run(1);
    assert_eq!((p.zone(ids[0]), p.zone(ids[1])), (Zone::Graveyard, Zone::Battlefield), "{}", p.log());
}

#[test]
fn a_touch_of_moonglove_makes_deaths_hurt() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Touch of Moonglove"]);
    p.moves(ME, &["cast Touch of Moonglove", "attack Grizzly Bears"]);
    p.moves(YOU, &["Craw Wurm blocks Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.board(YOU).len()), (18, 15), "{}", p.log());
}

#[test]
fn a_samite_censer_bearer_protects_everyone() {
    let mut p = with_lands();
    p.field(ME, &["Samite Censer-Bearer", "Grizzly Bears", "Raging Goblin"]);
    p.hand(ME, &["Pyroclasm"]);
    p.moves(ME, &["use Samite Censer-Bearer", "main2", "cast Pyroclasm"]);
    p.run(1);
    assert_eq!(p.board(ME).len(), 16, "{}", p.log());
}

#[test]
fn an_energy_vortex_wants_more_each_turn() {
    let mut p = with_lands();
    p.hand(ME, &["Energy Vortex"]);
    p.moves(ME, &["cast Energy Vortex"]);
    p.moves(YOU, &["no"]);
    p.run(2);
    assert!(p.life(YOU) == 17 || p.log().contains("Energy Vortex triggers"), "{}", p.log());
}

#[test]
fn a_wild_evocation_plays_what_it_reveals() {
    let mut p = with_lands();
    p.field(ME, &["Wild Evocation"]);
    p.hand(ME, &["Craw Wurm"]);
    p.hand(YOU, &["Forest"]);
    p.run(2);
    assert!(p.board(ME).contains(&"Craw Wurm") && p.board(YOU).len() == 16, "{}", p.log());
}

#[test]
fn a_kill_suit_cultist_makes_damage_deadly() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.field(ME, &["Kill-Suit Cultist"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["use Kill-Suit Cultist", "Craw Wurm", "main2", "cast Shock", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_heartmender_mends() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Heartmender", "Craw Wurm"])[1];
    p.game.card_mut(bears).counters = vec![(forge_engine::rules::CounterKind::M1M1, 2)];
    p.run(1);
    assert_eq!(m1m1(&p, bears), 1, "{}", p.log());
}

#[test]
fn a_burn_from_within_takes_indestructible_away() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Burn from Within"]);
    p.moves(ME, &["cast Burn from Within", "6", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Exile, "{}", p.log());
}

#[test]
fn a_magnetic_web_pulls_everyone_in() {
    let mut p = with_lands();
    p.field(ME, &["Magnetic Web"]);
    let ids = p.field(ME, &["Craw Wurm"]);
    let theirs = p.field(YOU, &["Grizzly Bears"]);
    for id in [ids[0], theirs[0]] {
        p.game.card_mut(id).counters = vec![(forge_engine::rules::CounterKind::Named("MAGNET".into()), 1)];
    }
    p.moves(ME, &["attack Craw Wurm"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(theirs[0])), (20, Zone::Graveyard), "{}", p.log());
}

#[test]
fn a_paroxysm_depends_on_the_top_card() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Paroxysm"]);
    p.moves(ME, &["cast Paroxysm", "Grizzly Bears"]);
    p.run(2);
    assert_eq!(p.zone(bears), Zone::Graveyard, "{}", p.log());
}

#[test]
fn an_eye_of_duskmantle_pays_life_for_what_was_surveilled() {
    let mut p = with_lands();
    p.field(ME, &["Eye of Duskmantle"]);
    p.hand(ME, &["Consider"]);
    p.put(ME, Zone::Library, &["Craw Wurm"]);
    p.game.player_mut(ME).library.rotate_right(1);
    p.moves(ME, &["cast Consider", "Craw Wurm", "main2", "cast Craw Wurm"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Craw Wurm") && p.life(ME) == 14, "{}", p.log());
}

#[test]
fn an_offsprings_revenge_makes_small_copies() {
    let mut p = with_lands();
    p.field(ME, &["Offspring's Revenge"]);
    p.put(ME, Zone::Graveyard, &["Serra Angel"]);
    p.moves(ME, &["attack Serra Angel"]);
    p.run(1);
    assert_eq!(p.life(YOU), 19, "{}", p.log());
}

#[test]
fn an_absorbed_energy_makes_the_same_kind_cheaper() {
    let mut p = with_lands();
    p.hand(ME, &["Absorb Energy", "Counsel of the Soratami", "Grizzly Bears"]);
    p.hand(YOU, &["Pyroclasm"]);
    p.run(1);
    p.moves(YOU, &["cast Pyroclasm"]);
    p.moves(ME, &["respond", "cast Absorb Energy"]);
    p.run(1);
    p.moves(ME, &["cast Counsel of the Soratami"]);
    p.run(1);
    assert_eq!(tapped_lands(&p, ME), 2, "{}", p.log());
}

#[test]
fn a_sawtooth_ogre_hurts_what_it_met() {
    let mut p = with_lands();
    p.field(ME, &["Sawtooth Ogre"]);
    let spider = p.field(YOU, &["Giant Spider"])[0];
    p.moves(ME, &["attack Sawtooth Ogre"]);
    p.moves(YOU, &["Giant Spider blocks Sawtooth Ogre"]);
    p.run(1);
    assert_eq!(p.zone(spider), Zone::Graveyard, "{}", p.log());
}

#[test]
fn an_incite_rebellion_counts_for_each_player() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    p.field(YOU, &["Craw Wurm", "Grizzly Bears", "Raging Goblin"]);
    p.hand(ME, &["Incite Rebellion"]);
    p.moves(ME, &["cast Incite Rebellion"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (19, 17), "{}", p.log());
    assert_eq!((p.board(ME).len(), p.board(YOU).len()), (16, 16), "{}", p.log());
}

#[test]
fn a_viviens_invocation_lets_the_creature_strike() {
    let mut p = with_lands();
    p.put(ME, Zone::Library, &["Craw Wurm"]);
    p.game.player_mut(ME).library.rotate_right(1);
    let spider = p.field(YOU, &["Giant Spider"])[0];
    p.hand(ME, &["Vivien's Invocation"]);
    p.moves(ME, &["cast Vivien's Invocation", "Craw Wurm"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Craw Wurm") && p.zone(spider) == Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_parallax_dementia_takes_its_creature_along() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Parallax Dementia"]);
    p.moves(ME, &["cast Parallax Dementia"]);
    p.run(4);
    assert_eq!(p.zone(wurm), Zone::Battlefield, "{}", p.log());
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_depressurize_destroys_the_powerless() {
    for (name, zone) in [("Giant Spider", Zone::Graveyard), ("Craw Wurm", Zone::Battlefield)] {
        let mut p = with_lands();
        let id = p.field(YOU, &[name])[0];
        p.hand(ME, &["Depressurize"]);
        p.moves(ME, &["cast Depressurize"]);
        p.run(1);
        assert_eq!(p.zone(id), zone, "{}", p.log());
    }
}

#[test]
fn a_lavinia_detains_the_small() {
    let mut p = with_lands();
    p.field(YOU, &["Grizzly Bears", "Craw Wurm"]);
    p.hand(ME, &["Lavinia of the Tenth"]);
    p.moves(ME, &["cast Lavinia of the Tenth"]);
    p.moves(YOU, &["attack Craw Wurm"]);
    p.run(2);
    assert_eq!(p.life(ME), 14, "{}", p.log());
    p.run(1);
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(ME), 12, "{}", p.log());
}

#[test]
fn a_primal_surge_goes_on_to_the_first_spell() {
    let mut p = with_lands();
    p.put(ME, Zone::Library, &["Craw Wurm", "Plains", "Shock", "Grizzly Bears"]);
    p.game.player_mut(ME).library.rotate_right(4);
    p.hand(ME, &["Primal Surge"]);
    p.moves(ME, &["cast Primal Surge", "yes", "yes"]);
    p.run(1);
    let exile: Vec<_> = p.game.player(ME).exile.iter().map(|c| p.game.name(*c)).collect();
    assert_eq!((p.board(ME).len(), exile), (17, vec!["Shock"]), "{}", p.log());
}

#[test]
fn a_thought_dissector_stops_at_x() {
    for (x, dead, found) in [("2", 2, false), ("3", 2, true)] {
        let mut p = with_lands();
        p.field(ME, &["Thought Dissector"]);
        p.put(YOU, Zone::Library, &["Shock", "Shock", "Ornithopter"]);
        p.game.player_mut(YOU).library.rotate_right(3);
        p.moves(ME, &["use Thought Dissector", x]);
        p.run(1);
        assert_eq!(p.game.player(YOU).graveyard.len(), dead, "{}", p.log());
        assert_eq!(p.board(ME).contains(&"Ornithopter"), found, "{}", p.log());
        assert_eq!(p.board(ME).contains(&"Thought Dissector"), !found, "{}", p.log());
    }
}

#[test]
fn an_alpha_brawl_is_everyone_against_one() {
    let mut p = with_lands();
    let ids = p.field(YOU, &["Craw Wurm", "Grizzly Bears", "Giant Spider", "Goblin Piker"]);
    p.hand(ME, &["Alpha Brawl"]);
    p.moves(ME, &["cast Alpha Brawl", "Craw Wurm"]);
    p.run(1);
    let dead = ids.iter().filter(|id| p.zone(**id) == Zone::Graveyard).count();
    assert_eq!(dead, 4, "{}", p.log());
}

#[test]
fn an_extraordinary_journey_draws_for_what_comes_back() {
    let mut p = with_lands();
    p.hand(ME, &["Extraordinary Journey"]);
    p.field(ME, &["Grizzly Bears"]);
    p.moves(ME, &["cast Extraordinary Journey", "1", "Grizzly Bears", "main2", "cast Grizzly Bears"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
    assert_eq!(p.game.player(ME).hand.len(), 1, "{}", p.log());
}

#[test]
fn a_thelon_eats_a_fungus() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Thelon of Havenwood", "Thallid"]);
    p.put(YOU, Zone::Graveyard, &["Thallid"]);
    p.moves(ME, &["use Thelon of Havenwood"]);
    p.run(1);
    assert_eq!((p.game.card(ids[1]).now.power, p.game.player(YOU).exile.len()), (3, 1), "{}", p.log());
}

#[test]
fn a_molten_sentry_is_one_or_the_other() {
    let mut p = with_lands();
    let sentry = p.hand(ME, &["Molten Sentry"])[0];
    p.moves(ME, &["cast Molten Sentry"]);
    p.run(1);
    let now = &p.game.card(sentry).now;
    assert!([(5, 2), (2, 5)].contains(&(now.power, now.toughness)), "{}", p.log());
}

#[test]
fn a_loreseekers_stone_is_dearer_with_a_full_hand() {
    let mut p = with_lands();
    p.field(ME, &["Loreseeker's Stone"]);
    p.hand(ME, &["Craw Wurm", "Craw Wurm"]);
    p.moves(ME, &["use Loreseeker's Stone"]);
    p.run(1);
    assert_eq!((tapped_lands(&p, ME), p.game.player(ME).hand.len()), (5, 5), "{}", p.log());
}

#[test]
fn a_street_savvy_blocks_landwalkers() {
    let mut p = with_lands();
    p.field(ME, &["River Boa"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(YOU, &["Street Savvy"]);
    p.run(1);
    p.moves(YOU, &["cast Street Savvy", "Grizzly Bears"]);
    p.run(1);
    p.moves(ME, &["attack River Boa"]);
    p.moves(YOU, &["Grizzly Bears blocks River Boa"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(bears)), (20, Zone::Battlefield), "{}", p.log());
}

#[test]
fn a_fealty_to_the_realm_follows_the_crown() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Fealty to the Realm"]);
    p.moves(ME, &["cast Fealty to the Realm"]);
    p.run(1);
    assert_eq!(p.game.card(wurm).controller, ME, "{}", p.log());
}

#[test]
fn an_elder_brain_takes_a_hand() {
    let mut p = with_lands();
    p.field(ME, &["Elder Brain"]);
    p.hand(YOU, &["Shock", "Grizzly Bears"]);
    p.moves(ME, &["attack Elder Brain", "main2", "cast Grizzly Bears"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
    assert_eq!(p.game.player(YOU).hand.len(), 2, "{}", p.log());
}

#[test]
fn a_krasis_incubation_grows_what_it_held() {
    let mut p = with_lands();
    let wurm = p.field(ME, &["Craw Wurm"])[0];
    p.hand(ME, &["Krasis Incubation"]);
    p.moves(ME, &["cast Krasis Incubation", "Craw Wurm", "main2", "use Krasis Incubation"]);
    p.run(1);
    assert_eq!(p.game.card(wurm).now.power, 8, "{}", p.log());
}

#[test]
fn an_obelisk_spider_drains_for_its_counters() {
    let mut p = with_lands();
    p.field(ME, &["Obelisk Spider"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.moves(ME, &["attack Obelisk Spider"]);
    p.moves(YOU, &["Grizzly Bears blocks Obelisk Spider"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (21, 19), "{}", p.log());
}

#[test]
fn a_game_of_chaos_doubles_the_stakes() {
    let mut p = with_lands();
    p.hand(ME, &["Game of Chaos"]);
    // whoever won decides
    p.moves(ME, &["cast Game of Chaos", "yes"]);
    p.moves(YOU, &["no"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (19, 21), "{}", p.log());
}

#[test]
fn an_ixalans_binding_forbids_the_name() {
    let mut p = with_lands();
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(YOU, &["Grizzly Bears", "Goblin Piker"]);
    p.hand(ME, &["Ixalan's Binding"]);
    p.moves(ME, &["cast Ixalan's Binding"]);
    p.run(1);
    p.moves(YOU, &["cast Goblin Piker"]);
    p.run(1);
    // casting the other one never becomes possible
    let cast = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        p.moves(YOU, &["cast Grizzly Bears"]);
        p.run(2);
    }));
    assert!(cast.is_err(), "{}", p.log());
}

#[test]
fn a_rivals_duel_wants_strangers() {
    let mut p = with_lands();
    let ids = p.field(YOU, &["Raging Goblin", "Goblin Piker", "Craw Wurm"]);
    p.hand(ME, &["Rivals' Duel"]);
    p.moves(ME, &["cast Rivals' Duel", "Raging Goblin", "Goblin Piker", "Craw Wurm"]);
    p.run(1);
    let there = |id| p.zone(id) == Zone::Battlefield;
    assert_eq!((there(ids[0]), there(ids[1]), there(ids[2])), (false, true, true), "{}", p.log());
}

#[test]
fn a_hazduhr_takes_what_was_meant_for_another() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Hazduhr the Abbot", "Serra Angel"]);
    p.hand(YOU, &["Lightning Bolt"]);
    p.moves(ME, &["use Hazduhr the Abbot", "2", "Serra Angel"]);
    p.moves(YOU, &["main2", "cast Lightning Bolt", "Serra Angel"]);
    p.run(1);
    assert!(p.log().contains("Lightning Bolt deals 2 damage to Hazduhr the Abbot"), "{}", p.log());
    assert!(p.log().contains("Lightning Bolt deals 1 damage to Serra Angel"), "{}", p.log());
    assert_eq!(p.zone(ids[1]), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_runesword_exiles_what_its_bearer_killed() {
    let mut p = with_lands();
    p.field(ME, &["Runesword", "Craw Wurm"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["attack Craw Wurm", "use Runesword"]);
    p.moves(YOU, &["Grizzly Bears blocks Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Exile, "{}", p.log());
    assert!(p.board(ME).contains(&"Runesword"), "{}", p.log());
}

#[test]
fn a_delifs_cube_collects_instead_of_damage() {
    let mut p = with_lands();
    let cube = p.field(ME, &["Delif's Cube", "Craw Wurm"])[0];
    p.moves(ME, &["use Delif's Cube", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.card(cube).counters.len()), (20, 1), "{}", p.log());
}

#[test]
fn a_ward_of_piety_sends_damage_on() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Ward of Piety"]);
    p.hand(YOU, &["Lightning Bolt"]);
    p.moves(ME, &["cast Ward of Piety", "Grizzly Bears", "main2"]);
    p.run(1);
    p.moves(ME, &["main1", "use Ward of Piety", "you"]);
    p.moves(YOU, &["main2", "cast Lightning Bolt", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.life(YOU)), (Zone::Graveyard, 19), "{}", p.log());
}

#[test]
fn an_impulsive_maneuver_is_all_or_twice() {
    let mut p = with_lands();
    p.field(ME, &["Impulsive Maneuvers", "Craw Wurm"]);
    p.moves(ME, &["attack Craw Wurm"]);
    p.run(1);
    assert!([20, 8].contains(&p.life(YOU)), "{}", p.log());
}

#[test]
fn who_becomes_anonymous_hides_among_others() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    p.hand(ME, &["Become Anonymous"]);
    p.moves(ME, &["cast Become Anonymous"]);
    p.run(1);
    let hidden = p.game.battlefield.iter().map(|id| p.game.card(*id));
    let hidden = hidden.filter(|c| c.controller == ME && c.now.power == 2 && c.tapped && c.now.toughness == 2);
    assert_eq!((hidden.count(), p.board(ME).len()), (3, 18), "{}", p.log());
}

#[test]
fn a_maddening_imp_punishes_who_stays_home() {
    let mut p = with_lands();
    p.field(ME, &["Maddening Imp", "Craw Wurm"]);
    let ids = p.field(YOU, &["Grizzly Bears", "Wall of Omens"]);
    p.moves(ME, &["use Maddening Imp"]);
    p.run(2);
    assert_eq!(p.life(ME), 18, "{}", p.log());
    assert_eq!((p.zone(ids[0]), p.zone(ids[1])), (Zone::Battlefield, Zone::Battlefield), "{}", p.log());
}

#[test]
fn an_illusionists_gambit_sends_attackers_elsewhere() {
    let mut p = with_lands();
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Illusionist's Gambit"]);
    p.run(1);
    p.moves(YOU, &["attack Craw Wurm"]);
    p.moves(ME, &["cast Illusionist's Gambit"]);
    p.run(1);
    assert_eq!(p.life(ME), 20, "{}", p.log());
}

#[test]
fn a_shrine_of_limitless_power_remembers_its_counters() {
    let mut p = with_lands();
    let shrine = p.field(ME, &["Shrine of Limitless Power"])[0];
    p.game.card_mut(shrine).counters = vec![(forge_engine::rules::CounterKind::Named("CHARGE".into()), 2)];
    p.hand(YOU, &["Shock", "Shock", "Shock", "Shock"]);
    p.moves(ME, &["main2", "use Shrine of Limitless Power", "you"]);
    p.run(1);
    assert_eq!(p.game.player(YOU).hand.len(), 1, "{}", p.log());
}

#[test]
fn a_fatespinner_takes_one_of_three() {
    let mut p = with_lands();
    p.field(ME, &["Fatespinner"]);
    p.run(2);
    // the draw step, which is named first
    assert_eq!(p.game.player(YOU).hand.len(), 0, "{}", p.log());
}

#[test]
fn a_daughter_of_autumn_shields_the_white() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Daughter of Autumn", "Serra Angel"]);
    p.hand(YOU, &["Lightning Bolt"]);
    p.moves(ME, &["use Daughter of Autumn", "main1"]);
    p.moves(YOU, &["main2", "cast Lightning Bolt", "Serra Angel"]);
    p.run(1);
    assert!(p.log().contains("deals 1 damage to Daughter of Autumn"), "{}", p.log());
    assert_eq!(p.zone(ids[1]), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_shadow_of_the_grave_returns_what_was_discarded() {
    let mut p = with_lands();
    p.field(ME, &["Doctor Doom, King of Latveria"]);
    let shock = p.hand(ME, &["Shock", "Shadow of the Grave"])[0];
    p.put(ME, Zone::Graveyard, &["Craw Wurm"]);
    p.moves(ME, &["main2", "cast Shadow of the Grave"]);
    p.run(1);
    assert!(p.zone(shock) == Zone::Hand && p.game.player(ME).graveyard.len() == 2, "{}", p.log());
}

#[test]
fn a_satsuki_turns_the_pages() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Satsuki, the Living Lore", "Maximum Carnage"]);
    p.game.card_mut(ids[1]).counters = vec![(forge_engine::rules::CounterKind::Lore, 1)];
    p.moves(ME, &["use Satsuki, the Living Lore"]);
    p.run(1);
    assert_eq!((p.zone(ids[1]), p.life(YOU)), (Zone::Graveyard, 15), "{}", p.log());
}

#[test]
fn a_stilt_man_borrows_without_letting_go() {
    let mut p = with_lands();
    p.field(ME, &["Stilt-Man, Towering Terror"]);
    let crown = p.field(YOU, &["Crown of Doom"])[0];
    p.moves(ME, &["attack Stilt-Man, Towering Terror"]);
    p.run(2);
    assert_eq!(p.game.card(crown).controller, ME, "{}", p.log());
    p.run(2);
    assert_eq!(p.game.card(crown).controller, YOU, "{}", p.log());
}

#[test]
fn a_nicol_bolas_destroys_what_is_no_creature() {
    let mut p = with_lands();
    let bolas = p.field(ME, &["Nicol Bolas, Planeswalker"])[0];
    p.game.card_mut(bolas).counters = vec![(forge_engine::rules::CounterKind::Loyalty, 5)];
    p.field(YOU, &["Craw Wurm"]);
    p.moves(ME, &["use Nicol Bolas, Planeswalker", "Forest"]);
    p.run(1);
    let loyalty: i32 = p.game.card(bolas).counters.iter().map(|(_, n)| n).sum();
    assert_eq!((loyalty, p.log().matches("is destroyed").count()), (8, 1), "{}", p.log());
}

#[test]
fn a_dust_of_moments_reaches_the_suspended() {
    let mut p = with_lands();
    let kraken = p.hand(ME, &["Deep-Sea Kraken"])[0];
    p.hand(ME, &["Dust of Moments"]);
    p.moves(ME, &["special Suspend Deep-Sea Kraken", "cast Dust of Moments"]);
    p.run(1);
    let left: i32 = p.game.card(kraken).counters.iter().map(|(_, n)| n).sum();
    assert_eq!(left, 7, "{}", p.log());
}

#[test]
fn an_optimization_annex_adds_one_more() {
    let mut p = with_lands();
    let shrine = p.field(ME, &["Optimization Annex", "Shrine of Limitless Power", "Lt. Cmdr. Geordi La Forge"])[1];
    p.run(1);
    let charge = p.game.card(shrine).counters[0].1;
    assert!([3, 4].contains(&charge), "{charge} {}", p.log());
}

#[test]
fn a_xyru_specter_leaves_a_choice() {
    let mut p = with_lands();
    p.field(ME, &["Xyru Specter"]);
    p.hand(YOU, &["Shock", "Shock", "Shock"]);
    p.moves(ME, &["attack Xyru Specter"]);
    p.run(1);
    assert_eq!(p.game.player(YOU).hand.len(), 2, "{}", p.log());
}

#[test]
fn a_storyweave_remembers_who_came_next() {
    let mut p = with_lands();
    let saga = p.field(ME, &["Maximum Carnage"])[0];
    p.game.card_mut(saga).counters = vec![(forge_engine::rules::CounterKind::Lore, 1)];
    p.hand(ME, &["Storyweave"]);
    p.moves(ME, &["main2", "cast Storyweave"]);
    p.run(1);
    assert!(p.log().contains("Maximum Carnage"), "{}", p.log());
}

#[test]
fn a_secret_invasion_wears_the_exiled_face() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Secret Invasion"]);
    p.hand(YOU, &["Vindicate"]);
    p.moves(ME, &["cast Secret Invasion", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.game.name(bears)), (Zone::Exile, "Craw Wurm"), "{}", p.log());
    p.moves(YOU, &["cast Vindicate", "Secret Invasion"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.game.name(bears)), (Zone::Battlefield, "Grizzly Bears"), "{}", p.log());
}

#[test]
fn a_plargg_and_nassari_offer_what_was_not_chosen() {
    let mut p = with_lands();
    p.field(ME, &["Plargg and Nassari"]);
    for (who, card) in [(ME, "Shock"), (YOU, "Craw Wurm")] {
        p.put(who, Zone::Library, &[card]);
        p.game.player_mut(who).library.rotate_right(1);
    }
    p.moves(ME, &["Craw Wurm", "cast Craw Wurm"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Craw Wurm"), "{}", p.log());
}

#[test]
fn the_creation_of_avacyn_brings_back_what_it_hid() {
    let mut p = with_lands();
    let wurm = p.put(ME, Zone::Library, &["Craw Wurm"])[0];
    p.hand(ME, &["The Creation of Avacyn"]);
    p.moves(ME, &["cast The Creation of Avacyn", "Craw Wurm"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Exile, "{}", p.log());
    p.run(2);
    assert_eq!(p.life(ME), 14, "{}", p.log());
    p.moves(ME, &["yes"]);
    p.run(2);
    assert_eq!(p.zone(wurm), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_teferi_untaps_what_is_mine_and_taps_the_rest() {
    let mut p = with_lands();
    let teferi = p.field(ME, &["Teferi, Who Slows the Sunset"])[0];
    p.game.card_mut(teferi).counters = vec![(forge_engine::rules::CounterKind::Loyalty, 4)];
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Teferi, Who Slows the Sunset", "Grizzly Bears", "Forest"]);
    p.run(1);
    assert_eq!((p.game.card(bears).tapped, p.life(ME)), (true, 22), "{}", p.log());
}

#[test]
fn a_hallowed_respite_taps_what_belongs_to_others() {
    for (who, power, tapped) in [(ME, 3, false), (YOU, 2, true)] {
        let mut p = with_lands();
        let bears = p.field(who, &["Grizzly Bears"])[0];
        p.hand(ME, &["Hallowed Respite"]);
        p.moves(ME, &["cast Hallowed Respite"]);
        p.run(1);
        let card = p.game.card(bears);
        assert_eq!((card.now.power, card.tapped), (power, tapped), "{}", p.log());
    }
}

#[test]
fn a_tamiyo_stuns_who_attacks_the_monarch() {
    let mut p = with_lands();
    p.hand(ME, &["Tamiyo, Upriser Crowned"]);
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.moves(ME, &["cast Tamiyo, Upriser Crowned"]);
    p.moves(YOU, &["attack Craw Wurm"]);
    p.run(2);
    assert_eq!(p.game.card(wurm).counters.len(), 1, "{}", p.log());
}

#[test]
fn a_putrid_hexhag_curses_for_counters() {
    let mut p = with_lands();
    p.field(ME, &["Putrid Hexhag"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.field(ME, &["Nesting Grounds", "Craw Wurm"]);
    let wurm = p.game.battlefield.iter().find(|id| p.game.name(**id) == "Craw Wurm").copied().expect("it is there");
    p.game.card_mut(wurm).counters = vec![(forge_engine::rules::CounterKind::P1P1, 1)];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["use Nesting Grounds", "Craw Wurm", "Putrid Hexhag", "main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn a_barreling_attack_grows_for_each_blocker() {
    let mut p = with_lands();
    p.field(ME, &["Craw Wurm"]);
    p.field(YOU, &["Grizzly Bears", "Goblin Piker"]);
    p.hand(ME, &["Barreling Attack"]);
    p.moves(ME, &["cast Barreling Attack", "Craw Wurm", "attack Craw Wurm"]);
    p.moves(YOU, &["Grizzly Bears blocks Craw Wurm", "Goblin Piker blocks Craw Wurm"]);
    p.run(1);
    // eight damage, and three of it are enough for the two
    assert_eq!(p.life(YOU), 15, "{}", p.log());
}

#[test]
fn a_geth_takes_and_mills() {
    let mut p = with_lands();
    p.field(ME, &["Geth, Lord of the Vault"]);
    let bears = p.put(YOU, Zone::Graveyard, &["Grizzly Bears", "Craw Wurm"])[0];
    p.moves(ME, &["use Geth, Lord of the Vault", "2"]);
    p.run(1);
    assert_eq!((p.game.card(bears).controller, p.game.card(bears).tapped), (ME, true), "{}", p.log());
    assert_eq!(p.game.player(YOU).graveyard.len(), 3, "{}", p.log());
}

#[test]
fn a_draco_is_cheap_with_all_basic_lands() {
    let mut p = with_lands();
    let draco = p.hand(ME, &["Draco"])[0];
    p.moves(ME, &["cast Draco"]);
    p.run(1);
    assert_eq!((p.zone(draco), tapped_lands(&p, ME)), (Zone::Battlefield, 6), "{}", p.log());
    p.run(2);
    assert_eq!(p.zone(draco), Zone::Battlefield, "{}", p.log());
}

#[test]
fn the_beamtown_bullies_lend_a_creature() {
    let mut p = with_lands();
    p.field(ME, &["The Beamtown Bullies"]);
    let wurm = p.put(ME, Zone::Graveyard, &["Craw Wurm"])[0];
    p.moves(ME, &["use The Beamtown Bullies"]);
    p.run(2);
    assert_eq!(p.zone(wurm), Zone::Exile, "{}", p.log());
    assert!(p.log().contains("Craw Wurm (6/4) attacks"), "{}", p.log());
}

#[test]
fn a_cosmic_intervention_brings_the_fallen_back() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Cosmic Intervention", "Pyroclasm"]);
    p.moves(ME, &["cast Cosmic Intervention", "main2", "cast Pyroclasm"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.log().contains("Grizzly Bears is exiled")), (Zone::Battlefield, true), "{}", p.log());
}

#[test]
fn a_spellweaver_volute_copies_and_moves_on() {
    let mut p = with_lands();
    let ids = p.put(ME, Zone::Graveyard, &["Lightning Bolt", "Shock"]);
    p.hand(ME, &["Spellweaver Volute", "Pyroclasm"]);
    p.moves(ME, &["cast Spellweaver Volute", "Lightning Bolt", "main2", "cast Pyroclasm"]);
    p.moves(ME, &["cast Lightning Bolt", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(ids[0])), (17, Zone::Exile), "{}", p.log());
    assert!(p.board(ME).contains(&"Spellweaver Volute"), "{}", p.log());
}

/// What has entered the battlefield is the same object to Java as the card in the graveyard.
#[test]
fn who_is_presumed_dead_comes_back_suspected() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Presumed Dead", "Murder"]);
    p.moves(ME, &["cast Presumed Dead", "Grizzly Bears", "main2", "cast Murder", "Grizzly Bears"]);
    p.run(1);
    let card = p.game.card(bears);
    assert!(card.zone == Zone::Battlefield && card.now.kws.has(forge_engine::rules::Kw::Menace), "{}", p.log());
}

/// `AbilityUtils.resolve` settles what a cost triggered before the effect moves anything.
#[test]
fn what_is_sacrificed_for_a_triggered_ability_notices_its_death() {
    let mut p = with_lands();
    p.field(ME, &["Sokenzan Smelter", "Solemn Simulacrum"]);
    p.moves(ME, &["yes", "yes"]);
    p.run(1);
    assert!(p.log().contains("me sacrifices Solemn Simulacrum"), "{}", p.log());
    assert!(p.log().contains("Solemn Simulacrum triggers"), "{}", p.log());
}

// --- what the costs, zones and casting batches brought ---

#[test]
fn a_reconfigured_creature_is_no_creature() {
    let mut p = with_lands();
    let boar = p.field(ME, &["Bronzeplate Boar", "Grizzly Bears"])[0];
    p.moves(ME, &["use Bronzeplate Boar", "Grizzly Bears", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 15, "{}", p.log());
    assert!(!p.game.card(boar).rules.is(forge_cards::CoreType::Creature), "{}", p.log());
}

#[test]
fn an_akiri_takes_equipment_off_to_protect() {
    let mut p = with_lands();
    let kor = p.field(ME, &["Akiri, Fearless Voyager", "Bonesplitter"])[0];
    p.hand(YOU, &["Murder"]);
    p.moves(ME, &["use Bonesplitter", "main2"]);
    p.moves(YOU, &["main2", "cast Murder", "Grizzly Bears"]);
    p.moves(ME, &["respond", "use Akiri, Fearless Voyager", "respond", "Akiri, Fearless Voyager", "Bonesplitter"]);
    p.run(1);
    assert_eq!((p.zone(kor), p.game.card(kor).tapped), (Zone::Battlefield, true), "{}", p.log());
}

#[test]
fn a_deep_water_makes_all_lands_blue() {
    let mut p = Position::new();
    p.field(ME, &["Deep Water", "Island", "Mountain", "Mountain"]);
    p.hand(ME, &["Counsel of the Soratami"]);
    p.field(ME, &["Mountain"]);
    p.moves(ME, &["use Deep Water", "main2", "cast Counsel of the Soratami"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 2, "{}", p.log());
}

#[test]
fn an_infernal_darkness_leaves_only_black() {
    for (card, cast) in [("Murder", true), ("Shock", false)] {
        let mut p = Position::new();
        p.field(ME, &["Infernal Darkness", "Mountain", "Mountain", "Mountain", "Mountain"]);
        p.field(YOU, &["Grizzly Bears"]);
        p.hand(ME, &[card]);
        p.moves(ME, &["yes"]);
        if cast {
            p.moves(ME, &["cast Murder"]);
        }
        p.run(1);
        assert_eq!(p.game.player(ME).graveyard.len(), usize::from(cast), "{}", p.log());
    }
}

#[test]
fn a_naked_singularity_mixes_the_colours_up() {
    let mut p = Position::new();
    p.field(ME, &["Naked Singularity", "Plains", "Plains", "Plains", "Plains"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["yes", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn a_burrog_barrage_wants_another_spell_before_it() {
    for (shock, power) in [(true, 7), (false, 6)] {
        let mut p = with_lands();
        p.field(ME, &["Craw Wurm"]);
        let spider = p.field(YOU, &["Giant Spider"])[0];
        p.hand(ME, &["Burrog Barrage"]);
        if shock {
            p.hand(ME, &["Shock"]);
            p.moves(ME, &["cast Shock", "you", "main2"]);
        }
        p.moves(ME, &["cast Burrog Barrage", "Giant Spider"]);
        p.run(1);
        assert_eq!(p.zone(spider), Zone::Graveyard, "{}", p.log());
        assert!(p.log().contains(&format!("deals {power} damage to Giant Spider")), "{}", p.log());
    }
}

#[test]
fn a_hotheaded_giant_likes_red_company() {
    for (shock, power) in [(true, 4), (false, 2)] {
        let mut p = with_lands();
        let giant = p.hand(ME, &["Hotheaded Giant"])[0];
        if shock {
            p.field(ME, &["Mountain", "Mountain"]);
            p.hand(ME, &["Shock"]);
            p.moves(ME, &["cast Shock", "you", "main2"]);
        }
        p.moves(ME, &["cast Hotheaded Giant"]);
        p.run(1);
        assert_eq!(p.game.card(giant).now.power, power, "{}", p.log());
    }
}

#[test]
fn a_black_dragon_gate_makes_black_or_what_was_chosen() {
    for card in ["Shock", "Murder"] {
        let mut p = Position::new();
        // black mana for the rest of it
        p.field(ME, &["Swamp", "Wastes"]);
        p.hand(ME, &["Black Dragon Gate"]);
        p.field(YOU, &["Grizzly Bears"]);
        p.moves(ME, &["play Black Dragon Gate", "red"]);
        p.run(2);
        p.hand(ME, &[card]);
        p.moves(ME, &[&format!("cast {card}"), "Grizzly Bears"]);
        p.run(1);
        assert!(!p.board(YOU).contains(&"Grizzly Bears"), "{}", p.log());
    }
}

#[test]
fn teamwork_makes_an_alliance_crueller() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears"]);
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Cruel Alliance"]);
    p.moves(ME, &["cast Cruel Alliance", "yes", "Craw Wurm"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.life(ME)), (Zone::Exile, 23), "{}", p.log());
}

#[test]
fn a_zenith_flare_counts_cards_with_cycling() {
    let mut p = with_lands();
    p.put(ME, Zone::Graveyard, &["Rooting Moloch", "Complicate", "Shock"]);
    p.hand(ME, &["Zenith Flare"]);
    p.moves(ME, &["cast Zenith Flare", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (22, 18), "{}", p.log());
}

#[test]
fn a_moonsilver_key_finds_an_artifact_for_mana() {
    let mut p = with_lands();
    p.field(ME, &["Moonsilver Key"]);
    let ids = p.put(ME, Zone::Library, &["Ornithopter", "Lavabrink Floodgates"]);
    p.moves(ME, &["use Moonsilver Key", "Ornithopter", "Lavabrink Floodgates"]);
    p.run(1);
    assert_eq!(p.zone(ids[0]), Zone::Library, "{}", p.log());
}

#[test]
fn a_tsabos_web_holds_lands_that_do_more() {
    let mut p = with_lands();
    p.field(ME, &["Tsabo's Web"]);
    let ids = p.field(YOU, &["Nesting Grounds", "Forest"]);
    for id in &ids {
        p.game.card_mut(*id).tapped = true;
    }
    p.run(2);
    assert_eq!((p.game.card(ids[0]).tapped, p.game.card(ids[1]).tapped), (true, false), "{}", p.log());
}

#[test]
fn a_kazuul_is_paid_or_gets_an_ogre() {
    for (answer, more) in [("yes", 0), ("no", 1)] {
        let mut p = with_lands();
        p.field(ME, &["Kazuul, Tyrant of the Cliffs"]);
        p.field(YOU, &["Craw Wurm"]);
        p.run(1);
        p.moves(YOU, &["attack Craw Wurm", answer]);
        p.run(1);
        assert_eq!(p.board(ME).len(), 16 + more, "{}", p.log());
    }
}

#[test]
fn an_omnath_keeps_what_is_left_without_its_colour() {
    let mut p = with_lands();
    let omnath = p.field(ME, &["Omnath, Locus of the Void"])[0];
    p.hand(ME, &["Forest"]);
    p.moves(ME, &["play Forest"]);
    p.run(1);
    assert_eq!(p.game.card(omnath).now.power, 8, "{}", p.log());
    p.run(1);
    assert_eq!(p.game.card(omnath).now.power, 8, "{}", p.log());
}

#[test]
fn a_break_the_ice_wants_snow_or_colourless() {
    let mut p = with_lands();
    let ids = p.field(YOU, &["Nesting Grounds", "Forest"]);
    p.hand(ME, &["Break the Ice"]);
    p.moves(ME, &["cast Break the Ice"]);
    p.run(1);
    assert_eq!((p.zone(ids[0]), p.zone(ids[1])), (Zone::Graveyard, Zone::Battlefield), "{}", p.log());
}

#[test]
fn a_fishing_pole_is_baited_and_catches() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Fishing Pole", "Grizzly Bears"]);
    p.moves(ME, &["use Fishing Pole", "Grizzly Bears", "main2", "use Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.card(ids[0]).counters.len(), 1, "{}", p.log());
    p.run(2);
    assert_eq!((p.game.card(ids[0]).counters.len(), p.board(ME).len()), (0, 18), "{}", p.log());
}

#[test]
fn a_rakdos_riteknife_grows_with_each_rite() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Rakdos Riteknife", "Grizzly Bears", "Raging Goblin"]);
    p.game.card_mut(ids[0]).attached_to = Some(ids[1]);
    p.moves(ME, &["use Grizzly Bears", "Raging Goblin"]);
    p.run(1);
    assert_eq!(p.game.card(ids[1]).now.power, 3, "{}", p.log());
}

#[test]
fn katabatic_winds_stop_what_flies_from_tapping() {
    let mut p = with_lands();
    p.field(ME, &["Katabatic Winds", "Maddening Imp", "Serra Angel"]);
    p.field(YOU, &["Craw Wurm"]);
    p.run(2);
    assert!(!p.log().contains("activates"), "{}", p.log());
}

#[test]
fn who_is_carried_away_lets_go() {
    let mut p = with_lands();
    let ids = p.field(YOU, &["Bonesplitter", "Grizzly Bears"]);
    p.hand(ME, &["Carry Away"]);
    p.moves(YOU, &["use Bonesplitter"]);
    p.run(2);
    assert_eq!(p.game.card(ids[1]).now.power, 4, "{}", p.log());
    p.moves(ME, &["cast Carry Away"]);
    p.run(1);
    assert_eq!((p.game.card(ids[0]).controller, p.game.card(ids[1]).now.power), (ME, 2), "{}", p.log());
}

#[test]
fn a_stolen_uniform_goes_back_at_the_end() {
    let mut p = with_lands();
    let splitter = p.field(YOU, &["Bonesplitter"])[0];
    p.field(ME, &["Craw Wurm"]);
    p.hand(ME, &["Stolen Uniform"]);
    p.moves(ME, &["cast Stolen Uniform", "attack Craw Wurm"]);
    p.run(1);
    assert_eq!(p.life(YOU), 12, "{}", p.log());
    assert_eq!((p.game.card(splitter).controller, p.game.card(splitter).attached_to), (YOU, None), "{}", p.log());
}

#[test]
fn a_ransom_is_paid_by_the_prisoner() {
    let mut p = with_lands();
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Hold for Ransom"]);
    p.moves(ME, &["cast Hold for Ransom"]);
    p.run(1);
    let hand = p.game.player(ME).hand.len();
    p.moves(YOU, &["use Craw Wurm", "main2", "attack Craw Wurm"]);
    p.moves(YOU, &[]);
    p.run(3);
    assert_eq!(p.game.player(ME).hand.len(), hand + 2, "{}", p.log());
    assert!(!p.board(ME).contains(&"Hold for Ransom") && p.zone(wurm) == Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_heliods_punishment_is_worked_off() {
    let mut p = with_lands();
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Heliod's Punishment"]);
    p.moves(ME, &["cast Heliod's Punishment"]);
    p.run(1);
    for _ in 0..4 {
        assert!(p.board(ME).contains(&"Heliod's Punishment"), "{}", p.log());
        p.moves(YOU, &["main1", "use Craw Wurm"]);
        p.run(2);
    }
    assert!(!p.board(ME).contains(&"Heliod's Punishment"), "{}", p.log());
}

#[test]
fn a_sage_of_hours_wants_five_counters_for_a_turn() {
    for (counters, whose) in [(5, ME), (4, YOU)] {
        let mut p = with_lands();
        let sage = p.field(ME, &["Sage of Hours"])[0];
        p.game.card_mut(sage).counters = vec![(forge_engine::rules::CounterKind::P1P1, counters)];
        p.moves(ME, &["use Sage of Hours"]);
        p.run(2);
        assert!(p.log().contains(if whose == ME { "Turn 2, me's turn" } else { "Turn 2, you's turn" }), "{}", p.log());
    }
}

#[test]
fn a_pulse_of_llanowar_makes_basic_lands_do_anything() {
    let mut p = Position::new();
    p.field(ME, &["Pulse of Llanowar", "Forest"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn a_hall_of_gemstone_has_one_colour_a_turn() {
    let mut p = Position::new();
    p.field(ME, &["Hall of Gemstone", "Forest"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["red", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

/// `PlayEffect` without `Optional`: who has to cast a spell is not asked, unless it costs a certain kind of card
/// (CR 118.8c).
#[test]
fn an_omen_machine_makes_people_cast() {
    for (card, answer, life) in
        [("Shock", "me", 18), ("Tithe of Land", "", 20), ("Tithe of Land", "cast Tithe of Land", 20)]
    {
        let mut p = with_lands();
        p.field(ME, &["Omen Machine"]);
        let id = p.put(YOU, Zone::Library, &[card])[0];
        p.game.player_mut(YOU).library.rotate_right(1);
        p.hand(YOU, &["Forest"]);
        p.run(1);
        p.moves(YOU, &[answer]);
        p.run(1);
        let cast = !answer.is_empty();
        assert_eq!(p.zone(id), if cast { Zone::Graveyard } else { Zone::Exile }, "{card}: {}", p.log());
        assert_eq!(p.life(ME), life, "{}", p.log());
        assert_eq!(p.life(YOU), if cast && card != "Shock" { 23 } else { 20 }, "{}", p.log());
    }
}

#[test]
fn what_cannot_be_cast_is_not_cast_for_free_either() {
    let mut p = with_lands();
    p.field(ME, &["Omen Machine", "Soulless Jailer"]);
    let ids = p.put(YOU, Zone::Library, &["Shock"]);
    p.game.player_mut(YOU).library.rotate_right(1);
    p.run(2);
    assert_eq!((p.zone(ids[0]), p.life(ME)), (Zone::Exile, 20), "{}", p.log());
}

#[test]
fn a_corrosive_ooze_eats_the_equipment_it_met() {
    let mut p = with_lands();
    p.field(ME, &["Corrosive Ooze"]);
    let ids = p.field(YOU, &["Bonesplitter", "Goblin Piker"]);
    p.game.card_mut(ids[0]).attached_to = Some(ids[1]);
    p.moves(ME, &["attack Corrosive Ooze"]);
    p.moves(YOU, &["Goblin Piker blocks Corrosive Ooze"]);
    p.run(1);
    assert_eq!(p.zone(ids[0]), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_light_up_the_night_burns_creatures_more() {
    for (target, gone) in [("you", 1), ("Grizzly Bears", 0)] {
        let mut p = with_lands();
        let bears = p.field(YOU, &["Grizzly Bears"])[0];
        p.hand(ME, &["Light Up the Night"]);
        p.moves(ME, &["cast Light Up the Night", "1", target]);
        p.run(1);
        assert_eq!(20 - p.life(YOU), gone, "{}", p.log());
        assert_eq!(p.zone(bears) == Zone::Battlefield, target == "you", "{}", p.log());
    }
}

#[test]
fn a_thieving_varmint_pays_for_what_others_own() {
    let mut p = Position::new();
    p.field(ME, &["Thieving Varmint", "Swamp"]);
    p.hand(ME, &["Grizzly Bears"]);
    p.run(1);
    assert!(!p.log().contains("casts"), "{}", p.log());
}

#[test]
fn a_marvo_clashes_with_the_defender() {
    let mut p = with_lands();
    p.field(ME, &["Marvo, Deep Operative"]);
    p.put(ME, Zone::Library, &["Craw Wurm"]);
    p.game.player_mut(ME).library.rotate_right(1);
    p.hand(ME, &["Giant Spider"]);
    p.moves(ME, &["attack Marvo, Deep Operative", "yes", "cast Giant Spider"]);
    p.run(1);
    assert!(p.log().contains("you reveals Forest"), "{}", p.log());
    assert!(p.board(ME).contains(&"Giant Spider"), "{}", p.log());
}

#[test]
fn a_requiem_monolith_asks_the_creatures_controller() {
    for (answer, drawn) in [("yes", 1), ("no", 0)] {
        let mut p = with_lands();
        p.field(ME, &["Requiem Monolith"]);
        p.field(YOU, &["Craw Wurm"]);
        p.moves(ME, &["use Requiem Monolith"]);
        p.moves(YOU, &[answer]);
        p.run(1);
        // whoever controls the creature gets the card
        assert_eq!(p.game.player(YOU).hand.len(), drawn, "{}", p.log());
    }
}

#[test]
fn an_ixhel_takes_from_the_corrupted() {
    for (poison, taken) in [(3, 1), (2, 0)] {
        let mut p = with_lands();
        p.field(ME, &["Ixhel, Scion of Atraxa"]);
        p.game.player_mut(YOU).counters = vec![(forge_engine::rules::CounterKind::Named("POISON".into()), poison)];
        p.run(1);
        assert_eq!(p.game.player(YOU).exile.len(), taken, "{}", p.log());
    }
}

#[test]
fn bartz_and_boko_let_the_birds_strike() {
    let mut p = with_lands();
    p.field(ME, &["Storm Crow", "Storm Crow", "Grizzly Bears"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Bartz and Boko"]);
    p.moves(ME, &["cast Bartz and Boko"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Graveyard, "{}", p.log());
    // one less for each Bird
    assert_eq!(tapped_lands(&p, ME), 3, "{}", p.log());
}

#[test]
fn a_hordewing_skaab_draws_for_each_player_hit() {
    let mut p = with_lands();
    p.field(ME, &["Hordewing Skaab"]);
    p.moves(ME, &["attack Hordewing Skaab", "yes"]);
    p.run(1);
    assert!(p.log().contains("me draws a card") && p.log().contains("me discards"), "{}", p.log());
}

#[test]
fn a_profane_transfusion_makes_a_horror_of_the_difference() {
    let mut p = with_lands();
    p.game.player_mut(ME).life = 13;
    p.hand(ME, &["Profane Transfusion"]);
    p.moves(ME, &["cast Profane Transfusion"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 13), "{}", p.log());
    assert!(p.game.battlefield.iter().any(|id| p.game.card(*id).now.power == 7), "{}", p.log());
}

#[test]
fn a_mister_negative_draws_for_what_he_lost() {
    let mut p = with_lands();
    p.game.player_mut(YOU).life = 18;
    p.hand(ME, &["Mister Negative"]);
    p.moves(ME, &["cast Mister Negative", "yes"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU), p.game.player(ME).hand.len()), (18, 20, 2), "{}", p.log());
}

#[test]
fn a_kogla_and_yidaro_goes_back_into_the_library() {
    let mut p = with_lands();
    let ape = p.hand(ME, &["Kogla and Yidaro"])[0];
    let crown = p.field(YOU, &["Crown of Doom"])[0];
    p.moves(ME, &["use Kogla and Yidaro", "Crown of Doom"]);
    p.run(1);
    assert_eq!((p.zone(crown), p.zone(ape) != Zone::Graveyard), (Zone::Graveyard, true), "{}", p.log());
    assert_eq!(p.log().matches("me draws a card").count(), 1, "{}", p.log());
}

#[test]
fn a_master_hypnotises_the_weak() {
    let mut p = with_lands();
    p.field(ME, &["The Master, Mesmerist"]);
    let bears = p.field(YOU, &["Grizzly Bears", "Craw Wurm"])[0];
    p.moves(ME, &["use The Master, Mesmerist"]);
    p.run(1);
    p.run(1);
    assert!(p.log().contains("Grizzly Bears (2/2) attacks me"), "{}", p.log());
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_borborygmos_throws_lands_twice_as_hard() {
    let mut p = with_lands();
    p.field(ME, &["Borborygmos and Fblthp"]);
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.hand(ME, &["Forest", "Forest"]);
    p.moves(ME, &["attack Borborygmos and Fblthp", "respond", "Forest", "Forest", "Craw Wurm"]);
    p.run(1);
    assert!(p.log().contains("deals 4 damage to Craw Wurm"), "{}", p.log());
    assert_eq!(p.zone(wurm), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_zack_fair_hands_everything_on() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Zack Fair", "Bonesplitter", "Grizzly Bears"]);
    p.game.card_mut(ids[0]).counters = vec![(forge_engine::rules::CounterKind::P1P1, 2)];
    p.game.card_mut(ids[1]).attached_to = Some(ids[0]);
    p.moves(ME, &["use Zack Fair", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.card(ids[2]).now.power, 6, "{}", p.log());
}

#[test]
fn an_expedited_inheritance_pays_for_wounds() {
    let mut p = with_lands();
    p.field(ME, &["Expedited Inheritance"]);
    p.field(YOU, &["Craw Wurm"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Craw Wurm"]);
    p.moves(YOU, &["yes"]);
    p.run(1);
    assert_eq!(p.game.player(YOU).exile.len(), 2, "{}", p.log());
}

#[test]
fn distant_memories_are_given_or_paid_for() {
    for (answer, hand) in [(0, 1), (1, 3)] {
        let mut p = with_lands();
        let wurm = p.put(ME, Zone::Library, &["Craw Wurm"])[0];
        p.hand(ME, &["Distant Memories"]);
        p.moves(ME, &["cast Distant Memories", "Craw Wurm"]);
        if answer == 1 {
            p.moves(YOU, &["DoNothing"]);
        }
        p.run(1);
        let kept = p.zone(wurm) == Zone::Hand;
        let drawn = p.game.player(ME).hand.len();
        assert!(kept && drawn == 1 || !kept && drawn == 3, "{hand}: {}", p.log());
    }
}

#[test]
fn a_dont_blink_shuffles_what_was_not_cast() {
    let mut p = with_lands();
    let wurm = p.put(ME, Zone::Graveyard, &["Craw Wurm"])[0];
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Don't Blink", "Hallowed Respite", "Raging Goblin"]);
    p.moves(ME, &["cast Don't Blink", "main2", "cast Hallowed Respite", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(wurm), p.zone(bears)), (Zone::Graveyard, Zone::Library), "{}", p.log());
}

#[test]
fn fangs_of_kalonia_double_what_they_gave() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Fangs of Kalonia"]);
    p.moves(ME, &["cast Fangs of Kalonia"]);
    p.run(1);
    assert_eq!(p.game.card(bears).now.power, 4, "{}", p.log());
}

#[test]
fn an_apple_of_eden_borrows_a_hand() {
    let mut p = with_lands();
    p.field(ME, &["Apple of Eden, Isu Relic"]);
    p.hand(YOU, &["Shock", "Craw Wurm"]);
    p.moves(ME, &["use Apple of Eden, Isu Relic", "cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (16, 18), "{}", p.log());
    // the other one is back, and they drew for the one that was cast
    assert_eq!(p.game.player(YOU).hand.len(), 2, "{}", p.log());
}

#[test]
fn a_gandalf_copies_when_the_kind_is_the_same() {
    for (top, wurms) in [("Giant Spider", 2), ("Shock", 1)] {
        let mut p = with_lands();
        p.field(ME, &["Gandalf, Westward Voyager"]);
        p.put(YOU, Zone::Library, &[top]);
        p.game.player_mut(YOU).library.rotate_right(1);
        p.hand(ME, &["Craw Wurm"]);
        p.moves(ME, &["cast Craw Wurm"]);
        p.run(1);
        assert_eq!(p.board(ME).iter().filter(|n| **n == "Craw Wurm").count(), wurms, "{}", p.log());
        let drawn = (p.game.player(ME).hand.len(), p.game.player(YOU).hand.len());
        assert_eq!(drawn, if wurms == 2 { (0, 1) } else { (1, 0) }, "{}", p.log());
    }
}

#[test]
fn a_timestream_navigator_wants_the_blessing() {
    let mut p = with_lands();
    let pirate = p.field(ME, &["Timestream Navigator"])[0];
    p.moves(ME, &["use Timestream Navigator"]);
    p.run(2);
    assert!(p.log().contains("Turn 2, me's turn"), "{}", p.log());
    assert_ne!(p.zone(pirate), Zone::Battlefield, "{}", p.log());
}

#[test]
fn a_smugglers_share_counts_what_others_did() {
    let mut p = with_lands();
    p.field(ME, &["Smuggler's Share"]);
    p.hand(YOU, &["Counsel of the Soratami"]);
    p.run(1);
    p.moves(YOU, &["cast Counsel of the Soratami"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 1, "{}", p.log());
}

#[test]
fn a_rescue_from_the_underworld_brings_both_back() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let wurm = p.put(ME, Zone::Graveyard, &["Craw Wurm"])[0];
    let spell = p.hand(ME, &["Rescue from the Underworld"])[0];
    p.moves(ME, &["cast Rescue from the Underworld"]);
    p.run(2);
    assert_eq!((p.zone(bears), p.zone(wurm)), (Zone::Graveyard, Zone::Graveyard), "{}", p.log());
    p.run(1);
    assert_eq!((p.zone(bears), p.zone(wurm)), (Zone::Battlefield, Zone::Battlefield), "{}", p.log());
    assert_eq!(p.zone(spell), Zone::Exile, "{}", p.log());
}

#[test]
fn a_sword_of_the_ages_exiles_what_it_took() {
    let mut p = with_lands();
    let ids = p.field(ME, &["Sword of the Ages", "Craw Wurm", "Grizzly Bears", "Raging Goblin"]);
    p.moves(ME, &["use Sword of the Ages", "2", "you", "Craw Wurm", "Grizzly Bears"]);
    p.run(1);
    let zones: Vec<_> = ids.iter().map(|id| p.zone(*id)).collect();
    assert_eq!(zones, [Zone::Exile, Zone::Exile, Zone::Exile, Zone::Battlefield], "{}", p.log());
    assert_eq!(p.life(YOU), 12, "{}", p.log());
}

#[test]
fn a_guardian_of_forever_gives_back_what_it_was_given() {
    let mut p = with_lands();
    let wurm = p.field(ME, &["Craw Wurm", "The Guardian of Forever"])[0];
    p.moves(ME, &["attack Craw Wurm", "main2", "use The Guardian of Forever"]);
    p.run(1);
    assert!(p.log().contains("me sacrifices Craw Wurm"), "{}", p.log());
    assert_eq!((p.zone(wurm), p.game.card(wurm).tapped), (Zone::Battlefield, false), "{}", p.log());
}

/// `Player.playLand`: what watches a land being played runs before the land is forgotten for having moved.
#[test]
fn an_unlucky_witness_lets_one_card_be_played() {
    let mut p = with_lands();
    p.field(ME, &["Unlucky Witness"]);
    p.hand(ME, &["Murder"]);
    p.moves(ME, &["cast Murder", "play Forest"]);
    p.run(1);
    assert_eq!(p.game.player(ME).exile.len(), 1, "{}", p.log());
    assert!(p.game.player(ME).command.is_empty(), "{}", p.log());
}

/// `CardProperty`: an ability that was lent asks what its first card exiled, not the one that has it now.
#[test]
fn a_myr_welder_with_a_soul_foundry_copies_nothing() {
    let mut p = with_lands();
    p.field(ME, &["Soul Foundry", "Myr Welder"]);
    p.hand(ME, &["Shatter"]);
    p.moves(ME, &["cast Shatter", "Soul Foundry", "use Myr Welder", "Soul Foundry"]);
    p.run(2);
    p.moves(ME, &["use Myr Welder"]);
    p.run(1);
    assert!(p.log().matches("me activates Myr Welder").count() == 2, "{}", p.log());
    assert!(!p.log().contains("me creates"), "{}", p.log());
}

/// `CardFactory.getCloneStates`: what is copied of something face down is all that the copy is.
#[test]
fn a_copy_of_a_spell_that_is_face_down_is_not_face_down() {
    let mut p = with_lands();
    p.hand(ME, &["Battering Craghorn", "Double Major"]);
    p.moves(ME, &["cast Battering Craghorn with FaceDown", "respond", "cast Double Major"]);
    p.run(1);
    let here: Vec<_> = p.game.battlefield.iter().map(|id| p.game.card(*id)).collect();
    let mut faces: Vec<_> = here.iter().filter(|c| c.rules.name.is_empty()).map(|c| (c.token, c.rules.face)).collect();
    faces.sort_by_key(|f| f.0);
    assert_eq!(faces, [(false, Face::FaceDown), (true, Face::Original)], "{}", p.log());
}

/// `ChangeZoneEffect`: a card that is being made can be put somewhere else, although it is in no zone yet.
#[test]
fn a_yawgmoths_testament_finds_what_is_conjured() {
    let mut p = with_lands();
    p.hand(ME, &["Yawgmoth's Testament", "Shellfish Scholar"]);
    p.moves(ME, &["cast Yawgmoth's Testament", "cast Shellfish Scholar"]);
    let before = p.game.player(ME).library.len();
    p.run(1);
    let library = &p.game.player(ME).library;
    assert_eq!(library.len(), before + 2, "{}", p.log());
    assert_eq!(p.game.name(library[before + 1]), "Think Twice", "{}", p.log());
}

#[test]
fn a_nicol_bolas_makes_a_player_sacrifice_seven() {
    let mut p = Position::new();
    let bolas = p.field(ME, &["Nicol Bolas, Planeswalker"])[0];
    p.game.card_mut(bolas).counters = vec![(forge_engine::rules::CounterKind::Loyalty, 9)];
    let scouts = p.field(YOU, &["Gladecover Scout"; 9]);
    p.hand(YOU, &["Shock", "Murder"]);
    p.moves(ME, &["use Nicol Bolas, Planeswalker #1", "you"]);
    p.run(1);
    let left = scouts.iter().filter(|id| p.zone(**id) == Zone::Battlefield).count();
    assert_eq!((p.life(YOU), p.game.player(YOU).hand.len(), left), (13, 0, 2), "{}", p.log());
}

#[test]
fn a_guile_charges_up_and_lets_go() {
    let mut p = with_lands();
    let guile = p.hand(ME, &["Guile, Sonic Soldier"])[0];
    p.moves(ME, &["cast Guile, Sonic Soldier"]);
    p.run(1);
    let charges = |p: &Position| p.game.card(guile).counters.iter().map(|(_, n)| n).sum::<i32>();
    assert_eq!((charges(&p), p.life(YOU)), (1, 20), "{}", p.log());
    p.run(1);
    p.moves(ME, &["attack Guile, Sonic Soldier", "remove", "you"]);
    p.run(1);
    assert_eq!((charges(&p), p.life(YOU)), (0, 12), "{}", p.log());
}

#[test]
fn a_garth_casts_a_copy_of_each_card_once() {
    let mut p = with_lands();
    p.field(ME, &["Garth One-Eye"]);
    p.field(YOU, &["Craw Wurm"]);
    p.moves(ME, &["use Garth One-Eye", "Terror", "cast Terror", "Craw Wurm"]);
    p.run(2);
    assert!(p.log().contains("Craw Wurm is destroyed"), "{}", p.log());
    p.moves(ME, &["use Garth One-Eye", "Shivan Dragon", "cast Shivan Dragon"]);
    p.run(1);
    let dragon = p.game.battlefield.iter().find(|id| p.game.name(**id) == "Shivan Dragon");
    assert!(dragon.is_some_and(|id| p.game.card(*id).token), "{}", p.log());
}

#[test]
fn an_illuna_that_mutated_finds_a_permanent() {
    for (place, answer) in [("Battlefield", "then yes"), ("Hand", "then no")] {
        let mut p = with_lands();
        p.field(ME, &["Craw Wurm"]);
        p.hand(ME, &["Illuna, Apex of Wishes"]);
        let cards = p.put(ME, Zone::Library, &["Forest", "Shock", "Grizzly Bears"]);
        p.game.player_mut(ME).library.rotate_right(3);
        p.moves(ME, &["cast Illuna, Apex of Wishes with Mutate", "Illuna, Apex of Wishes", answer]);
        p.run(1);
        let zones: Vec<_> = cards.iter().map(|id| format!("{:?}", p.zone(*id))).collect();
        assert_eq!(zones, ["Exile", "Exile", place], "{}", p.log());
    }
}

#[test]
fn a_mr_house_rolls_a_die_for_each_treasure() {
    let mut p = Position::new();
    p.field(ME, &["Mr. House, President and CEO"]);
    p.field(ME, &["Treasure Token"; 4]);
    p.moves(ME, &["use Mr. House, President and CEO"]);
    p.run(1);
    let rolls = p.log().lines().find_map(|l| {
        Some(l.strip_prefix("me rolls ")?.split([',', ' ']).filter(|n| n.parse::<i32>().is_ok()).count())
    });
    assert_eq!(rolls, Some(5), "{}", p.log());
}

#[test]
fn a_kros_shields_and_taps_and_goads() {
    let mut p = with_lands();
    let kros = p.field(ME, &["Kros, Defense Contractor"])[0];
    let wurm = p.field(YOU, &["Craw Wurm"])[0];
    p.run(1);
    let card = p.game.card(wurm);
    assert!(card.tapped && card.counters.len() == 1, "{}", p.log());
    assert_eq!(p.zone(kros), Zone::Battlefield);
}

#[test]
fn an_ever_changing_dane_becomes_what_was_sacrificed() {
    let mut p = with_lands();
    let ids = p.field(ME, &["The Ever-Changing 'Dane", "Craw Wurm"]);
    p.moves(ME, &["use The Ever-Changing 'Dane"]);
    p.run(1);
    let dane = p.game.card(ids[0]);
    assert_eq!((dane.rules.name.as_str(), dane.now.power), ("Craw Wurm", 6), "{}", p.log());
    assert_eq!(p.zone(ids[1]), Zone::Graveyard);
    assert_eq!(dane.rules.activated.len(), 1);
}

#[test]
fn a_vexyr_makes_a_golem_for_seeking() {
    let mut p = with_lands();
    p.field(ME, &["Vexyr, Ich-Tekik's Heir"]);
    p.hand(ME, &["Lukamina, Moon Druid"]);
    p.moves(ME, &["cast Lukamina, Moon Druid"]);
    p.run(1);
    assert_eq!(p.game.battlefield.iter().filter(|id| p.game.card(**id).token).count(), 1, "{}", p.log());
}

#[test]
fn a_shieldmage_advocates_effect_ends_with_what_it_protects() {
    let mut p = with_lands();
    p.field(ME, &["Shieldmage Advocate"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.put(YOU, Zone::Graveyard, &["Shock"]);
    p.hand(ME, &["Murder"]);
    let moves = ["use Shieldmage Advocate", "Grizzly Bears", "main2", "cast Murder", "Grizzly Bears"];
    p.moves(ME, &moves);
    p.run(1);
    // it ends at once, and not only with the turn
    let effect =
        p.game.cards.iter().find(|c| c.rules.name.ends_with("'s Effect") || c.whole.name.ends_with("'s Effect"));
    assert!(effect.is_some_and(|c| c.remembered.is_empty()), "{:?} {}", effect.map(|c| &c.remembered), p.log());
}

#[test]
fn a_person_need_not_pay_for_what_an_omen_machine_casts() {
    let mut p = with_lands();
    p.field(ME, &["Omen Machine", "Thorn of Amethyst"]);
    let id = p.put(YOU, Zone::Library, &["Shock"])[0];
    p.game.player_mut(YOU).library.rotate_right(1);
    p.run(2);
    assert_eq!((p.zone(id), p.life(ME)), (Zone::Exile, 20), "{}", p.log());
}

#[test]
fn a_glen_elendra_guardian_lets_who_copied_a_spell_draw() {
    let mut p = with_lands();
    let guardian = p.field(ME, &["Glen Elendra Guardian"])[0];
    p.game.card_mut(guardian).counters = vec![(forge_engine::rules::CounterKind::M1M1, 1)];
    p.hand(ME, &["Shock"]);
    p.hand(YOU, &["Reverberate"]);
    p.moves(ME, &["cast Shock", "you", "respond", "respond", "respond", "use Glen Elendra Guardian", "Shock #1"]);
    p.moves(YOU, &["respond", "cast Reverberate"]);
    p.run(1);
    assert!(p.log().contains("you draws a card") && !p.log().contains("me draws a card"), "{}", p.log());
}

#[test]
fn an_eleventh_doctor_suspends_a_card_from_the_hand() {
    let mut p = with_lands();
    p.field(ME, &["The Eleventh Doctor"]);
    let bears = p.hand(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &["attack The Eleventh Doctor", "then Grizzly Bears"]);
    p.run(2);
    let time = |p: &Position| p.game.card(bears).counters.iter().map(|(_, n)| n).sum::<i32>();
    assert_eq!((p.zone(bears), time(&p)), (Zone::Exile, 2), "{}", p.log());
    p.run(1);
    assert_eq!((p.zone(bears), time(&p)), (Zone::Exile, 1), "{}", p.log());
    p.run(1);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

/// `Game.getPlayersInTurnOrder` does not start with whose turn it is, and nobody here chooses anything but the first.
#[test]
fn a_cirdan_offers_players_as_they_sit() {
    let mut p = with_lands();
    p.hand(YOU, &["Círdan the Shipwright"]);
    p.run(1);
    p.moves(YOU, &["cast Círdan the Shipwright"]);
    p.run(1);
    assert_eq!(p.log().matches("me draws a card").count(), 2, "{}", p.log());
}

/// Java: `CardFactoryUtil` describes the trigger of replicate, which is how recordings tell it from casualty.
#[test]
fn the_replicate_trigger_says_what_it_does() {
    let mut p = with_lands();
    p.field(ME, &["Hill Giant"]);
    p.field(YOU, &["Grizzly Bears", "Craw Wurm", "Serra Angel", "Hill Giant"]);
    p.hand(ME, &["Twin Drowse"]);
    p.moves(
        ME,
        &["cast Twin Drowse", "2", "yes", "Hill Giant", "Grizzly Bears", "Craw Wurm", "Serra Angel", "Hill Giant"],
    );
    p.run(1);
    assert!(p.log().contains("triggers: Copy Twin Drowse for each time you paid its replicate cost"), "{}", p.log());
    assert_eq!(p.log().matches("me copies Twin Drowse").count(), 3, "{}", p.log());
}
