//! Named mechanics, each with a real card.

#[allow(dead_code)]
mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::{CounterKind, Kw, Zone};
use forge_engine::state::CardId;

fn p1p1(p: &Position, id: CardId) -> i32 {
    p.game.snap(id).counters(&CounterKind::P1P1)
}

fn poison(p: &Position, who: forge_engine::PlayerId) -> i32 {
    p.game.player(who).counters.iter().map(|(_, n)| *n).sum()
}

#[test]
fn infect_and_toxic_give_poison_counters() {
    let mut p = Position::new();
    p.field(ME, &["Glistener Elf", "Pestilent Syphoner"]);
    p.moves(ME, &["attack Glistener Elf", "attack Pestilent Syphoner"]);
    p.run(1);
    // infect costs no life, toxic comes on top of it
    assert_eq!((p.life(YOU), poison(&p, YOU)), (19, 2));
}

#[test]
fn ten_poison_counters_lose_the_game() {
    let mut p = Position::new();
    p.field(ME, &["Glistener Elf"]);
    p.game.player_mut(YOU).counters.push((CounterKind::Named("POISON".into()), 9));
    p.moves(ME, &["attack Glistener Elf"]);
    p.run(1);
    assert_eq!(p.game.winner, Some(Some(ME)));
}

#[test]
fn infect_and_wither_shrink_creatures() {
    let mut p = Position::new();
    let blocker = p.field(YOU, &["Gorger Wurm"])[0];
    p.field(ME, &["Boggart Ram-Gang"]);
    p.moves(ME, &["attack Boggart Ram-Gang"]);
    p.moves(YOU, &["Gorger Wurm blocks Boggart Ram-Gang"]);
    p.run(1);
    assert_eq!(p.game.snap(blocker).counters(&CounterKind::M1M1), 3);
    assert_eq!((p.game.card(blocker).now.power, p.game.card(blocker).damage), (2, 0));
}

#[test]
fn riot_is_a_counter_or_haste() {
    for (answer, counters) in [("yes", 1), ("no", 0)] {
        let mut p = Position::new();
        p.field(ME, &["Mountain", "Forest"]);
        let goblin = p.hand(ME, &["Zhur-Taa Goblin"])[0];
        p.moves(ME, &["cast Zhur-Taa Goblin", answer]);
        p.run(1);
        assert_eq!(p1p1(&p, goblin), counters);
        assert_eq!(p.game.has(goblin, Kw::Haste), counters == 0, "{}", p.log());
    }
}

#[test]
fn an_opponent_decides_about_tribute() {
    for (answer, counters, power) in [("yes", 1, 4), ("no", 0, 4)] {
        let mut p = Position::new();
        p.field(ME, &["Mountain", "Forest", "Forest"]);
        let fanatic = p.hand(ME, &["Fanatic of Xenagos"])[0];
        p.moves(ME, &["cast Fanatic of Xenagos"]);
        p.moves(YOU, &[answer]);
        if counters == 0 {
            p.moves(ME, &["attack Fanatic of Xenagos"]);
        }
        p.run(1);
        assert_eq!((p1p1(&p, fanatic), 20 - p.life(YOU)), (counters, if counters == 0 { power } else { 0 }));
    }
}

#[test]
fn devour_counts_what_was_sacrificed() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Forest", "Forest", "Forest", "Forest", "Grizzly Bears", "Glistener Elf"]);
    let wurm = p.hand(ME, &["Gorger Wurm"])[0];
    p.moves(ME, &["cast Gorger Wurm", "yes", "Grizzly Bears", "Glistener Elf"]);
    p.run(1);
    assert_eq!(p1p1(&p, wurm), 2);
    assert_eq!(p.game.player(ME).graveyard.len(), 2);
}

#[test]
fn exploit_triggers_even_if_it_sacrifices_itself() {
    let mut p = Position::new();
    p.field(ME, &["Island"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    let snake = p.hand(ME, &["Sidisi's Faithful"])[0];
    p.moves(ME, &["cast Sidisi's Faithful", "yes", "Sidisi's Faithful", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(snake), p.zone(bears)), (Zone::Graveyard, Zone::Hand));
}

#[test]
fn extort_is_paid_for_when_it_resolves() {
    for (lands, life) in [(&["Forest", "Swamp"][..], (21, 19)), (&["Forest"][..], (20, 20))] {
        let mut p = Position::new();
        p.field(ME, &["Syndic of Tithes"]);
        p.field(ME, lands);
        p.hand(ME, &["Glistener Elf"]);
        p.moves(ME, &["cast Glistener Elf", "yes"]);
        p.run(1);
        assert_eq!((p.life(ME), p.life(YOU)), life);
    }
}

#[test]
fn graft_gives_its_counters_away() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Forest"]);
    let [spider, elf] = p.hand(ME, &["Aquastrand Spider", "Glistener Elf"])[..] else { panic!() };
    p.moves(ME, &["cast Aquastrand Spider", "cast Glistener Elf", "yes"]);
    p.run(1);
    assert_eq!((p1p1(&p, spider), p1p1(&p, elf)), (1, 1));
}

#[test]
fn for_mirrodin_brings_its_own_creature() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain"]);
    let fist = p.hand(ME, &["Barbed Batterfist"])[0];
    p.moves(ME, &["cast Barbed Batterfist"]);
    p.run(1);
    let rebel = p.game.card(fist).attached_to.expect("attached");
    assert_eq!((p.game.name(rebel), p.game.card(rebel).now.power), ("Rebel Token", 3));
}

#[test]
fn melee_counts_the_players_attacked() {
    let mut p = Position::new();
    p.field(ME, &["Wings of the Guard"]);
    p.moves(ME, &["attack Wings of the Guard"]);
    p.run(1);
    assert_eq!(p.life(YOU), 18);
}

#[test]
fn the_monarch_draws_until_hit() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Plains", "Plains"]);
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Palace Sentinels"]);
    p.moves(ME, &["cast Palace Sentinels"]);
    p.run(1);
    assert_eq!((p.game.monarch, p.game.player(ME).hand.len()), (Some(ME), 1));
    p.moves(YOU, &["attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.monarch, Some(YOU), "{}", p.log());
    // one for the turn and one for being the monarch
    assert_eq!(p.game.player(YOU).hand.len(), 2);
    assert_eq!(p.game.player(ME).command.len(), 0);
}

#[test]
fn the_ring_makes_its_bearer_legendary_and_hard_to_block() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp", "Glistener Elf"]);
    let bears = p.field(YOU, &["Grizzly Bears", "Grizzly Bears"]);
    p.hand(ME, &["Claim the Precious"]);
    p.moves(ME, &["cast Claim the Precious", "Grizzly Bears", "attack Glistener Elf"]);
    p.run(1);
    let elf = p.game.battlefield.iter().copied().find(|id| p.game.name(*id) == "Glistener Elf").unwrap();
    assert!(p.game.card(elf).marks.ring_bearer);
    let left = bears.into_iter().find(|b| p.zone(*b) == Zone::Battlefield).unwrap();
    assert!(!p.game.can_block(left, elf));
    assert_eq!(poison(&p, YOU), 1);
}

#[test]
fn the_ring_gains_abilities_each_time_it_tempts() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 9]);
    p.field(ME, &["Boggart Ram-Gang"]);
    p.field(YOU, &["Gorger Wurm", "Gorger Wurm", "Gorger Wurm", "Aquastrand Spider", "Glistener Elf"]);
    let wurm = p.field(YOU, &["Zhur-Taa Goblin"])[0];
    p.hand(ME, &["Claim the Precious", "Claim the Precious", "Claim the Precious"]);
    p.moves(ME, &["cast Claim the Precious", "Gorger Wurm"]);
    p.moves(ME, &["cast Claim the Precious", "Gorger Wurm"]);
    p.moves(ME, &["cast Claim the Precious", "Gorger Wurm", "attack Boggart Ram-Gang"]);
    p.moves(YOU, &["Zhur-Taa Goblin blocks Boggart Ram-Gang"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Graveyard);
    assert_eq!(p.game.player(ME).standing.tempted, 3);
}

#[test]
fn ten_permanents_bring_the_citys_blessing() {
    let mut p = Position::new();
    p.field(ME, &["Plains"; 8]);
    let sentry = p.field(ME, &["Snubhorn Sentry"])[0];
    p.hand(ME, &["Plains"]);
    p.run(1);
    assert_eq!(p.game.card(sentry).now.power, 0);
    p.run(1);
    p.moves(ME, &["play Plains"]);
    p.run(1);
    assert!(p.game.player(ME).standing.blessed);
    assert_eq!(p.game.card(sentry).now.power, 3);
}

#[test]
fn a_creature_can_lose_flying() {
    let mut p = Position::new();
    p.field(ME, &["Radjan Spirit", "Glistener Elf"]);
    let flyer = p.field(YOU, &["Pestilent Syphoner"])[0];
    p.run(1);
    // an elf cannot block something that still flies
    p.moves(ME, &["main1", "use Radjan Spirit", "Pestilent Syphoner", "Glistener Elf blocks Pestilent Syphoner"]);
    p.moves(YOU, &["attack Pestilent Syphoner"]);
    p.run(1);
    assert_eq!(p.zone(flyer), Zone::Graveyard);
}

#[test]
fn what_is_attached_phases_out_too() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Plains", "Plains"]);
    let [dog, robe] = p.field(ME, &["Blink Dog", "Robe of Stars"])[..] else { panic!() };
    p.game.card_mut(robe).attached_to = Some(dog);
    p.moves(ME, &["use Blink Dog"]);
    p.run(1);
    assert_eq!((p.zone(dog), p.zone(robe)), (Zone::PhasedOut, Zone::PhasedOut));
    p.run(2);
    assert_eq!((p.zone(dog), p.zone(robe)), (Zone::Battlefield, Zone::Battlefield));
    assert_eq!(p.game.card(robe).attached_to, Some(dog));
}

#[test]
fn phasing_goes_out_every_other_turn() {
    let mut p = Position::new();
    let crocodile = p.field(ME, &["Sandbar Crocodile"])[0];
    let mut seen = Vec::new();
    for _ in 0..5 {
        p.run(1);
        seen.push(p.zone(crocodile) == Zone::Battlefield);
    }
    assert_eq!(seen, [false, false, true, true, false]);
}

#[test]
fn a_creature_that_must_block_does() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Rampant Elephant"]);
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Rampant Elephant", "Grizzly Bears", "attack Rampant Elephant"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(bears)), (20, Zone::Graveyard));
}

#[test]
fn nothing_answers_split_second() {
    for spell in ["Sudden Shock", "Shock"] {
        let mut p = Position::new();
        p.field(ME, &["Mountain", "Mountain"]);
        p.field(YOU, &["Mountain"]);
        p.hand(ME, &[spell]);
        p.hand(YOU, &["Shock"]);
        p.moves(ME, &[&format!("cast {spell}"), "you"]);
        // after a split second spell the first chance is when it is gone
        p.moves(YOU, &["cast Shock", "me"]);
        p.run(1);
        let log = p.log();
        assert_eq!(log.find("you casts Shock") < log.find("deals 2 damage to you"), spell == "Shock", "{log}");
    }
}

#[test]
fn learning_swaps_a_card() {
    let mut p = Position::new();
    p.field(ME, &["Eyetwitch", "Mountain"]);
    let [shock, other] = p.hand(ME, &["Shock", "Grizzly Bears"])[..] else { panic!() };
    p.moves(ME, &["cast Shock", "Eyetwitch", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.zone(shock), p.zone(other)), (Zone::Graveyard, Zone::Graveyard));
    assert_eq!(p.game.player(ME).hand.len(), 1);
}

#[test]
fn a_class_gains_abilities_with_its_levels() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 12]);
    p.field(ME, &["Mountain"]);
    let talent = p.field(ME, &["Stormchaser's Talent"])[0];
    p.put(ME, Zone::Graveyard, &["Shock"]);
    // a spell makes no Otter before level 3
    p.moves(ME, &["use Stormchaser's Talent", "use Stormchaser's Talent", "main2", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.game.card(talent).marks.levels_gained, 2);
    assert_eq!(p.board(ME).iter().filter(|n| n.starts_with("Otter")).count(), 1, "{}", p.log());
}

#[test]
fn paired_creatures_stay_paired_while_both_are_there() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 5]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let wolf = p.hand(ME, &["Wolfir Silverheart"])[0];
    p.moves(ME, &["cast Wolfir Silverheart", "Grizzly Bears"]);
    p.run(1);
    assert_eq!([wolf, bears].map(|id| p.game.card(id).now.power), [8, 6]);
    p.game.card_mut(bears).damage = 0;
    p.game.card_mut(wolf).marks.paired = None;
    p.run(1);
    assert_eq!([wolf, bears].map(|id| p.game.card(id).now.power), [4, 2]);
}

#[test]
fn speed_grows_once_each_of_your_turns() {
    let mut p = Position::new();
    p.field(ME, &["The Speed Demon", "Grizzly Bears"]);
    p.moves(ME, &["attack Grizzly Bears", "attack The Speed Demon"]);
    p.run(1);
    // started at one, then both creatures count once; the demon draws two and costs two
    assert_eq!((p.game.player(ME).standing.speed, p.life(ME)), (2, 18));

    let mut p = Position::new();
    p.field(ME, &["Point the Way", "Grizzly Bears"]);
    for speed in 2..=4 {
        p.moves(ME, &["attack Grizzly Bears"]);
        p.run(1);
        assert_eq!(p.game.player(ME).standing.speed, speed);
        p.run(1);
    }
    let names: Vec<_> = p.game.player(ME).command.iter().map(|id| p.game.name(*id)).collect();
    assert_eq!(names, ["Max Speed!"]);
}

#[test]
fn a_curse_stays_with_the_player() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 5]);
    let curse = p.hand(ME, &["Curse of Thirst"])[0];
    p.moves(ME, &["cast Curse of Thirst", "you"]);
    p.run(2);
    assert_eq!((p.zone(curse), p.life(YOU), p.life(ME)), (Zone::Battlefield, 19, 20));
}

#[test]
fn rad_counters_mill_and_hurt() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Swamp"]);
    p.field(ME, &["Swamp"; 4]);
    p.put(ME, Zone::Library, &["Shock"]);
    p.hand(ME, &["Contaminated Drink"]);
    p.moves(ME, &["main2", "cast Contaminated Drink", "4"]);
    p.run(1);
    assert_eq!(poison(&p, ME), 2);
    // the Forests on top of the library cost nothing and take no counter away
    p.run(2);
    assert_eq!((p.game.player(ME).graveyard.len(), p.life(ME), poison(&p, ME)), (3, 20, 2));
    let names: Vec<_> = p.game.player(ME).command.iter().map(|id| p.game.name(*id)).collect();
    assert_eq!(names, ["Radiation"]);
}

#[test]
fn a_promised_gift_is_given_first() {
    for (answer, life, food) in [("you", 20, 1), ("nothing", 18, 0)] {
        let mut p = Position::new();
        p.field(ME, &["Swamp"; 3]);
        let bears = p.field(YOU, &["Grizzly Bears"])[0];
        p.hand(ME, &["Nocturnal Hunger"]);
        p.moves(ME, &["cast Nocturnal Hunger", answer, "Grizzly Bears"]);
        p.run(1);
        assert_eq!((p.zone(bears), p.life(ME), p.board(YOU).len()), (Zone::Graveyard, life, food));
    }
}

#[test]
fn a_spliced_card_stays_in_hand() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Mountain", "Mountain"]);
    let ray = p.hand(ME, &["Glacial Ray", "Reach Through Mists"])[0];
    p.moves(ME, &["cast Reach Through Mists", "Glacial Ray", "you"]);
    p.run(1);
    assert_eq!((p.zone(ray), p.life(YOU), p.game.player(ME).hand.len()), (Zone::Hand, 18, 2));
}

#[test]
fn attacking_can_cost_mana() {
    for (lands, life) in [(2, 18), (1, 20)] {
        let mut p = Position::new();
        p.field(ME, &vec!["Forest"; lands]);
        p.field(ME, &["Grizzly Bears"]);
        p.field(YOU, &["Propaganda"]);
        p.moves(ME, &["attack Grizzly Bears", "yes"]);
        p.run(1);
        assert_eq!(p.life(YOU), life);
    }
}

#[test]
fn enlisting_adds_the_power_of_another_creature() {
    let mut p = Position::new();
    let bears = p.field(ME, &["Benalish Faithbonder", "Grizzly Bears"])[1];
    p.moves(ME, &["attack Benalish Faithbonder", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.card(bears).tapped), (17, true));
}

#[test]
fn a_spell_can_be_turned_around() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"]);
    p.field(YOU, &["Island"; 4]);
    p.hand(ME, &["Shock"]);
    p.hand(YOU, &["Deflection"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.moves(YOU, &["respond", "cast Deflection", "me"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (18, 20), "{}", p.log());
}

#[test]
fn a_champion_gives_back_what_it_exiled() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 5]);
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Shock"]);
    let elemental = p.field(ME, &["Elemental Token"])[0];
    let chaser = p.hand(ME, &["Nova Chaser"])[0];
    p.moves(ME, &["cast Nova Chaser", "Elemental Token"]);
    p.run(1);
    assert_eq!((p.zone(chaser), p.zone(elemental)), (Zone::Battlefield, Zone::Exile));
    p.moves(YOU, &["cast Shock", "Nova Chaser"]);
    p.run(1);
    assert_eq!((p.zone(chaser), p.zone(elemental)), (Zone::Graveyard, Zone::Battlefield));
}

#[test]
fn a_creature_that_blocks_if_able_does() {
    let mut p = Position::new();
    p.field(ME, &["Grizzly Bears"]);
    p.field(YOU, &["Iron Golem"]);
    p.moves(ME, &["attack Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.life(YOU), 20);
}

#[test]
fn blocking_can_cost_mana() {
    for (lands, life) in [(3, 20), (2, 18)] {
        let mut p = Position::new();
        let bears = p.field(ME, &["Grizzly Bears"])[0];
        let aura = p.field(ME, &["Awesome Presence"])[0];
        p.game.card_mut(aura).attached_to = Some(bears);
        p.field(YOU, &vec!["Forest"; lands]);
        p.field(YOU, &["Gorger Wurm"]);
        p.moves(ME, &["attack Grizzly Bears"]);
        p.moves(YOU, &["Gorger Wurm blocks Grizzly Bears", "yes"]);
        p.run(1);
        assert_eq!(p.life(YOU), life);
    }
}

#[test]
fn a_card_notices_where_it_came_from() {
    let mut p = Position::new();
    p.field(ME, &["Island"]);
    p.field(ME, &["Swamp"; 5]);
    p.hand(ME, &["Contaminated Drink"]);
    let blessing = p.put(ME, Zone::Library, &["Gaea's Blessing"])[0];
    p.moves(ME, &["main2", "cast Contaminated Drink", "4"]);
    p.run(2);
    // second from the top, so that it is milled after the next draw
    let library = p.game.zone_list(ME, Zone::Library).unwrap();
    library.retain(|id| *id != blessing);
    library.insert(1, blessing);
    p.run(1);
    assert_eq!(p.zone(blessing), Zone::Library, "{}", p.log());
    assert_eq!(p.game.player(ME).graveyard.len(), 0);
}

#[test]
fn phasing_out_parts_a_pair_for_good() {
    let mut p = Position::new();
    p.field(ME, &["Plains"; 4]);
    let [wolf, dog] = p.field(ME, &["Wolfir Silverheart", "Blink Dog"])[..] else { panic!() };
    let (a, b) = (p.game.obj(wolf), p.game.obj(dog));
    p.game.card_mut(wolf).marks.paired = Some(b);
    p.game.card_mut(dog).marks.paired = Some(a);
    p.game.card_mut(dog).damage = 1;
    p.moves(ME, &["use Blink Dog"]);
    p.run(1);
    // damage wears off wherever it is
    assert_eq!((p.zone(dog), p.game.card(dog).damage), (Zone::PhasedOut, 0));
    p.run(2);
    assert_eq!(p.zone(dog), Zone::Battlefield);
    assert_eq!([wolf, dog].map(|id| p.game.card(id).now.power), [4, 1]);
}

#[test]
fn night_falls_after_a_turn_without_spells() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 3]);
    p.hand(ME, &["Brimstone Vandal"]);
    p.moves(ME, &["cast Brimstone Vandal"]);
    p.run(1);
    assert_eq!(p.game.night, Some(false));
    // I cast a spell in my turn, so it stays day in yours
    p.run(1);
    assert_eq!((p.game.night, p.life(YOU)), (Some(false), 20));
    p.run(1);
    assert_eq!((p.game.night, p.life(YOU)), (Some(true), 19));
}

/// As in Java, where the modes replace everything that follows the spell.
#[test]
fn what_is_spliced_onto_a_modal_spell_is_lost() {
    for (spell, golems) in [("Thraben Charm", 0), ("Reach Through Mists", 1)] {
        let mut p = Position::new();
        p.field(ME, &["Plains"; 6]);
        p.field(ME, &["Island"]);
        p.field(YOU, &["Curse of Thirst"]);
        p.hand(ME, &[spell, "Splicer's Skill"]);
        p.moves(ME, &[&format!("cast {spell}"), "Splicer's Skill"]);
        p.run(1);
        assert_eq!(p.board(ME).iter().filter(|n| n.contains("Golem")).count(), golems, "{}", p.log());
        let tapped = p.game.battlefield.iter().filter(|id| p.game.card(**id).tapped).count();
        assert_eq!(tapped, if golems == 0 { 6 } else { 5 });
    }
}

#[test]
fn a_bearer_that_is_phased_out_can_be_replaced() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 6]);
    p.field(YOU, &["Grizzly Bears"]);
    let [dog, _] = p.field(ME, &["Blink Dog", "Glistener Elf"])[..] else { panic!() };
    p.field(ME, &["Plains"; 4]);
    p.game.card_mut(dog).marks.ring_bearer = true;
    p.hand(ME, &["Claim the Precious"]);
    p.moves(ME, &["use Blink Dog", "main2", "cast Claim the Precious", "Grizzly Bears"]);
    p.run(3);
    assert_eq!(p.zone(dog), Zone::Battlefield);
    assert!(!p.game.card(dog).marks.ring_bearer, "{}", p.log());
}

#[test]
fn speed_grows_only_once_even_if_life_is_lost_twice() {
    let mut p = Position::new();
    p.field(ME, &["Point the Way", "Grizzly Bears", "Mountain"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["attack Grizzly Bears", "main2", "cast Shock", "you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.game.player(ME).standing.speed), (16, 2));
}

#[test]
fn protection_from_a_chosen_color_stops_a_spell() {
    for (color, left) in [("red", Zone::Battlefield), ("blue", Zone::Graveyard)] {
        let mut p = Position::new();
        p.field(ME, &["Mountain"]);
        p.field(YOU, &["Plains"]);
        let bears = p.field(YOU, &["Grizzly Bears"])[0];
        p.hand(ME, &["Shock"]);
        p.hand(YOU, &["Stave Off"]);
        p.moves(ME, &["cast Shock", "Grizzly Bears"]);
        p.moves(YOU, &["respond", "cast Stave Off", color]);
        p.run(1);
        assert_eq!(p.zone(bears), left, "{}", p.log());
    }
}

#[test]
fn an_earthbent_land_comes_back() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 4]);
    let island = p.field(ME, &["Island"])[0];
    p.field(YOU, &["Mountain"; 2]);
    p.hand(ME, &["Earthbending Lesson"]);
    p.hand(YOU, &["Shock", "Shock"]);
    p.moves(ME, &["cast Earthbending Lesson", "Island", "attack Island"]);
    p.run(1);
    let card = p.game.card(island);
    assert_eq!((card.now.power, card.rules.is(forge_cards::CoreType::Land), p.life(YOU)), (4, true, 16));
    p.moves(YOU, &["cast Shock", "Island", "cast Shock", "Island"]);
    p.run(1);
    // it is a plain land again, and tapped
    let card = p.game.card(island);
    assert_eq!((card.zone, card.tapped), (Zone::Battlefield, true), "{}", p.log());
    assert!(!card.rules.is(forge_cards::CoreType::Creature));
}

#[test]
fn control_is_exchanged_for_good() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 5]);
    let elf = p.field(ME, &["Glistener Elf"])[0];
    let wurm = p.field(YOU, &["Gorger Wurm"])[0];
    p.hand(ME, &["Switcheroo"]);
    p.moves(ME, &["cast Switcheroo", "Glistener Elf", "Gorger Wurm"]);
    p.run(2);
    assert_eq!([elf, wurm].map(|id| p.game.card(id).controller), [YOU, ME]);
}

#[test]
fn backup_shares_its_ability_with_another_creature() {
    for (target, shared) in [("Grizzly Bears", true), ("Consuming Aetherborn", false)] {
        let mut p = Position::new();
        p.field(ME, &["Swamp"; 4]);
        let bears = p.field(ME, &["Grizzly Bears"])[0];
        let vampire = p.hand(ME, &["Consuming Aetherborn"])[0];
        p.moves(ME, &["cast Consuming Aetherborn", target, "attack Grizzly Bears"]);
        p.run(1);
        assert_eq!((p1p1(&p, bears), p1p1(&p, vampire)), if shared { (1, 0) } else { (0, 1) });
        assert_eq!(p.life(ME), if shared { 23 } else { 20 }, "{}", p.log());
    }
}

#[test]
fn x_is_asked_for_if_only_life_is_paid_with_it() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 3]);
    let wurm = p.field(YOU, &["Gorger Wurm"])[0];
    let elf = p.field(YOU, &["Glistener Elf"])[0];
    p.hand(ME, &["Toxic Deluge"]);
    p.moves(ME, &["cast Toxic Deluge", "2"]);
    p.run(1);
    assert_eq!((p.life(ME), p.zone(elf), p.zone(wurm)), (18, Zone::Graveyard, Zone::Battlefield), "{}", p.log());
}

#[test]
fn cycling_discards_the_card_before_anything_is_sacrificed() {
    let mut p = Position::new();
    let forest = p.field(ME, &["Forest"])[0];
    let edge = p.hand(ME, &["Edge of Autumn"])[0];
    p.moves(ME, &["main2", "use Edge of Autumn"]);
    p.run(1);
    assert_eq!(p.game.player(ME).graveyard, [edge, forest], "{}", p.log());
}

#[test]
fn hone_counters_make_the_equipped_creature_stronger() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 4]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.field(ME, &["Cobbled Wings"]);
    p.hand(ME, &["Dwalin, Weaponmaster"]);
    p.moves(ME, &["cast Dwalin, Weaponmaster", "use Cobbled Wings", "Grizzly Bears"]);
    p.run(1);
    let now = p.game.card(bears).now;
    assert_eq!((now.power, now.toughness), (3, 2), "{}", p.log());
}

#[test]
fn anybody_may_pay_even_if_somebody_has() {
    let mut p = Position::new();
    let prison = p.field(ME, &["Icy Prison"])[0];
    p.field(ME, &["Island"; 3]);
    let theirs = p.field(YOU, &["Forest"; 3]);
    p.moves(ME, &["yes"]);
    p.moves(YOU, &["yes"]);
    p.run(1);
    assert_eq!(p.zone(prison), Zone::Battlefield, "{}", p.log());
    assert!(theirs.iter().all(|id| p.game.card(*id).tapped), "{}", p.log());
}

#[test]
fn manabond_counters_turn_creatures_into_lands() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Forest", "Forest"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Wrath of Sod"]);
    p.moves(ME, &["cast Wrath of Sod"]);
    p.run(1);
    let types = |p: &Position, t| p.game.card(bears).rules.is(t);
    assert!(types(&p, forge_cards::CoreType::Land) && !types(&p, forge_cards::CoreType::Creature), "{}", p.log());
}

#[test]
fn a_creature_with_a_manabond_counter_makes_mana_of_its_color() {
    let mut p = Position::new();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.game.card_mut(bears).counters.push((CounterKind::Named("MANABOND".into()), 1));
    let elf = p.hand(ME, &["Glistener Elf"])[0];
    p.moves(ME, &["main2", "cast Glistener Elf"]);
    p.run(1);
    assert_eq!((p.zone(elf), p.game.card(bears).tapped), (Zone::Battlefield, true), "{}", p.log());
}

#[test]
fn a_card_exiled_to_pay_for_its_own_ability_stays_there() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 4]);
    let bears = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
    p.hand(ME, &["Assemble from Parts"]);
    p.moves(ME, &["cast Assemble from Parts", "use Grizzly Bears"]);
    p.run(1);
    // Java loses track of it, but still makes the token
    assert_eq!(p.zone(bears), Zone::Exile, "{}", p.log());
    assert_eq!(p.game.battlefield.len(), 5, "{}", p.log());
}

#[test]
fn what_can_be_sacrificed_can_depend_on_the_target() {
    let mut p = Position::new();
    p.field(ME, &["Sidisi, Regent of the Mire"]);
    let [wurm, elf] = p.field(ME, &["Gorger Wurm", "Glistener Elf"])[..] else { unreachable!() };
    let bears = p.put(ME, Zone::Graveyard, &["Grizzly Bears"])[0];
    p.moves(ME, &["use Sidisi, Regent of the Mire"]);
    p.run(1);
    let zones = [wurm, elf, bears].map(|id| p.zone(id));
    assert_eq!(zones, [Zone::Battlefield, Zone::Graveyard, Zone::Battlefield], "{}", p.log());
}

#[test]
fn a_card_without_a_mana_cost_can_be_spliced() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 3]);
    let evermind = p.hand(ME, &["Reach Through Mists", "Evermind"])[1];
    p.moves(ME, &["main2", "cast Reach Through Mists", "Evermind"]);
    p.run(1);
    assert_eq!(p.zone(evermind), Zone::Hand);
    // one from each, as nothing is drawn on the first turn
    assert_eq!(p.game.player(ME).hand.len(), 3, "{}", p.log());
}

#[test]
fn a_shield_for_the_next_damage_is_used_up() {
    let mut p = Position::new();
    p.field(YOU, &["Plains"]);
    p.field(ME, &["Sami, Wildcat Captain"]);
    p.hand(YOU, &["Healing Grace"]);
    p.moves(ME, &["attack Sami, Wildcat Captain"]);
    p.moves(YOU, &["main1", "cast Healing Grace", "you", "Sami, Wildcat Captain"]);
    p.run(1);
    // 3 life gained, and 3 of the 8 damage from its two strikes prevented
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn nothing_is_added_to_what_was_not_paid() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 5]);
    p.field(ME, &["Grizzly Bears"]);
    p.hand(ME, &["Devouring Rage"]);
    p.moves(ME, &["cast Devouring Rage", "0", "Grizzly Bears", "attack Grizzly Bears"]);
    p.run(1);
    // by its text it gets +3/+0 even without a Spirit, but Java stops at a list that is not there
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

#[test]
fn spells_can_get_affinity_from_something_else() {
    let mut p = Position::new();
    p.field(ME, &["Sami, Wildcat Captain", "Barbed Wire", "Barbed Wire", "Forest"]);
    let elf = p.hand(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &["cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(elf), Zone::Battlefield, "{}", p.log());
}

#[test]
fn an_effect_can_let_cards_be_played_from_exile() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 3]);
    p.hand(ME, &["Act on Impulse"]);
    p.moves(ME, &["main1", "cast Act on Impulse", "play Forest"]);
    p.run(1);
    assert_eq!(p.game.battlefield.iter().filter(|id| p.game.name(**id) == "Forest").count(), 1, "{}", p.log());
}

#[test]
fn what_enters_with_counters_for_a_price_needs_the_price() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 6]);
    let despoiler = p.hand(ME, &["Ulamog's Despoiler"])[0];
    p.moves(ME, &["cast Ulamog's Despoiler", "yes"]);
    p.run(1);
    // nobody has anything in exile
    assert_eq!((p.zone(despoiler), p1p1(&p, despoiler)), (Zone::Battlefield, 0), "{}", p.log());
}

#[test]
fn mana_with_a_card_is_no_mana_ability() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Sungrass Egg"]);
    p.moves(ME, &["main2", "use Sungrass Egg"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 1, "{}", p.log());
    assert!(p.log().contains("activates Sungrass Egg"), "{}", p.log());
}

#[test]
fn as_many_cards_are_drawn_as_were_discarded_to_pay() {
    let mut p = Position::new();
    p.field(ME, &["Forgotten Creation"]);
    let old = p.hand(ME, &["Grizzly Bears", "Grizzly Bears"]);
    p.moves(ME, &["yes"]);
    p.run(1);
    assert!(old.iter().all(|id| p.zone(*id) == Zone::Graveyard), "{}", p.log());
    assert_eq!(p.game.player(ME).hand.len(), 2, "{}", p.log());
}

#[test]
fn a_card_named_twice_gets_counters_twice() {
    let mut p = Position::new();
    let golem = p.field(ME, &["Serrated Biskelion"])[0];
    p.moves(ME, &["use Serrated Biskelion", "Serrated Biskelion"]);
    p.run(1);
    assert_eq!(p.zone(golem), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_name_that_java_does_not_know_for_players_is_everyone() {
    let mut p = Position::new();
    let aura = p.field(ME, &["Krasis Incubation"])[0];
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    p.game.card_mut(aura).attached_to = Some(bear);
    p.field(ME, &["Forest", "Forest", "Island"]);
    p.moves(ME, &["use Krasis Incubation"]);
    p.run(1);
    assert_eq!((poison(&p, ME), poison(&p, YOU), p1p1(&p, bear)), (2, 2, 2), "{}", p.log());
}

#[test]
fn the_next_creature_spell_is_only_one() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 5]);
    let bears = p.hand(ME, &["Grizzly Bears", "Grizzly Bears"]);
    p.hand(ME, &["Savage Summoning"]);
    p.moves(ME, &["cast Savage Summoning", "cast Grizzly Bears", "cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(bears.iter().map(|id| p1p1(&p, *id)).sum::<i32>(), 1, "{}", p.log());
}

#[test]
fn a_mana_ability_can_have_targets_after_the_mana() {
    let mut p = Position::new();
    let engine = p.field(ME, &["Witch Engine"])[0];
    let spell = p.hand(ME, &["Serrated Biskelion"])[0];
    p.moves(ME, &["cast Serrated Biskelion"]);
    p.run(1);
    assert_eq!((p.zone(spell), p.game.card(engine).controller), (Zone::Battlefield, YOU), "{}", p.log());
}

#[test]
fn a_creature_can_return_as_an_aura() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"]);
    let rogue = p.field(ME, &["Vengeful Strangler"])[0];
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Vengeful Strangler"]);
    p.run(1);
    assert_eq!((p.zone(rogue), p.game.card(rogue).attached_to), (Zone::Battlefield, Some(bear)), "{}", p.log());
}

#[test]
fn what_is_phased_out_has_not_left_the_battlefield() {
    let mut p = Position::new();
    p.field(ME, &["Plains"; 4]);
    // only with the ability that exiles until the Angel leaves
    let mut angel = common::rules("Angel of Condemnation");
    std::sync::Arc::make_mut(&mut angel).activated.remove(0);
    p.game.place(angel, ME, Zone::Battlefield);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Galadriel's Dismissal"]);
    p.moves(ME, &["use Angel of Condemnation", "Grizzly Bears", "cast Galadriel's Dismissal", "Angel of Condemnation"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Exile, "{}", p.log());
}

#[test]
fn a_permanent_can_phase_out_itself_without_a_target() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains"]);
    let ship = p.hand(ME, &["U.S.S. Defiant, Mirror Migrant"])[0];
    p.moves(ME, &["cast U.S.S. Defiant, Mirror Migrant"]);
    p.run(1);
    assert_eq!(p.zone(ship), Zone::PhasedOut, "{}", p.log());
}

#[test]
fn a_saga_that_cannot_be_sacrificed_stays() {
    let mut p = Position::new();
    let saga = p.field(ME, &["Summon: Brynhildr"])[0];
    let suit = p.field(ME, &["Assault Suit"])[0];
    p.game.card_mut(suit).attached_to = Some(saga);
    p.game.card_mut(saga).counters.push((CounterKind::Lore, 3));
    p.run(1);
    assert_eq!(p.zone(saga), Zone::Battlefield, "{}", p.log());
}

#[test]
fn equipment_can_enter_attached() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 3]);
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    let blade = p.hand(ME, &["Grifter's Blade"])[0];
    p.moves(ME, &["cast Grifter's Blade", "Grizzly Bears", "attack Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.game.card(blade).attached_to, p.life(YOU)), (Some(bear), 17), "{}", p.log());
}

#[test]
fn equip_goes_by_what_it_can_target() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 3]);
    let walker = p.hand(ME, &["Domri, Anarch of Bolas"])[0];
    p.field(ME, &["Mountain"; 2]);
    let gift = p.field(ME, &["Luxior, Giada's Gift"])[0];
    p.moves(ME, &["cast Domri, Anarch of Bolas", "use Luxior, Giada's Gift", "Domri, Anarch of Bolas"]);
    p.run(1);
    assert_eq!(p.game.card(gift).attached_to, Some(walker), "{}", p.log());
}

#[test]
fn what_follows_knows_what_was_sacrificed_to_make_it_happen() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Swamp", "Swamp", "Grizzly Bears"]);
    p.hand(ME, &["Vraska, Golgari Queen"]);
    p.moves(ME, &["cast Vraska, Golgari Queen", "use Vraska, Golgari Queen", "yes", "Grizzly Bears"]);
    p.run(1);
    assert_eq!((p.life(ME), p.game.player(ME).hand.len()), (21, 1), "{}", p.log());
}

#[test]
fn a_filter_can_be_about_what_an_earlier_part_targets() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Swamp", "Grizzly Bears"]);
    p.field(YOU, &["Goblin Token"]);
    p.hand(ME, &["Intruder's Inquisition"]);
    let [land, bear] = p.hand(YOU, &["Forest", "Grizzly Bears"])[..] else { panic!("two cards") };
    p.moves(ME, &["cast Intruder's Inquisition", "Grizzly Bears", "Goblin Token"]);
    p.run(1);
    assert_eq!((p.zone(land), p.zone(bear)), (Zone::Hand, Zone::Graveyard), "{}", p.log());
}

#[test]
fn an_aura_can_enchant_a_card_in_a_graveyard() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp"]);
    let bear = p.put(YOU, Zone::Graveyard, &["Grizzly Bears"])[0];
    let aura = p.hand(ME, &["Animate Dead"])[0];
    p.moves(ME, &["cast Animate Dead", "Grizzly Bears"]);
    p.run(1);
    let c = p.game.card(bear);
    assert_eq!((c.zone, c.controller, c.now.power), (Zone::Battlefield, ME, 1), "{}", p.log());
    assert_eq!(p.game.card(aura).attached_to, Some(bear), "{}", p.log());
}

#[test]
fn targets_are_remembered_whatever_the_conditions_say() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Sami, Wildcat Captain"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Sylvan Smite"]);
    p.moves(ME, &["cast Sylvan Smite", "Sami, Wildcat Captain", "Grizzly Bears"]);
    p.run(1);
    // no counter for the starting player, but the creature still deals its damage
    assert_eq!(p.zone(bear), Zone::Graveyard, "{}", p.log());
}

#[test]
fn a_part_without_a_target_is_passed_over() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains"]);
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    p.hand(ME, &["Stunning Shot"]);
    p.moves(ME, &["cast Stunning Shot", "Grizzly Bears"]);
    p.run(1);
    // Java: `getParentTargetingCard`. Nothing of an opponent is there, so the creature that got the +1/+1
    // counters also gets the one that stuns
    let counters = p.game.snap(bear);
    assert_eq!((counters.counters(&CounterKind::P1P1), counters.counters(&CounterKind::Stun)), (2, 1), "{}", p.log());
}

#[test]
fn an_aura_that_falls_off_still_knows_what_it_was_on() {
    let mut p = Position::new();
    p.field(ME, &["Plains"]);
    let bear = p.field(ME, &["Grizzly Bears"])[0];
    let aura = p.field(ME, &["Parallax Dementia"])[0];
    p.game.card_mut(aura).attached_to = Some(bear);
    p.game.card_mut(aura).counters.push((CounterKind::Named("FADE".into()), 3));
    p.hand(ME, &["Black Ward"]);
    p.moves(ME, &["main1", "cast Black Ward", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Graveyard, "{}", p.log());
}

#[test]
fn an_aura_can_move_from_one_card_in_a_graveyard_to_another() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island", "Island", "Island", "Island", "Plains", "Plains", "Grizzly Bears"]);
    let [shock, grace] = p.put(ME, Zone::Graveyard, &["Shock", "Healing Grace"])[..] else { panic!("two cards") };
    let volute = p.hand(ME, &["Spellweaver Volute"])[0];
    p.hand(ME, &["Stunning Shot"]);
    p.moves(ME, &["cast Spellweaver Volute", "Shock", "cast Stunning Shot", "Grizzly Bears"]);
    p.moves(ME, &["then cast Shock", "then you"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(shock)), (18, Zone::Exile), "{}", p.log());
    assert_eq!(p.game.card(volute).attached_to, Some(grace), "{}", p.log());
}

#[test]
fn what_returns_as_an_aura_chooses_what_it_enchants() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Forest"]);
    let treefolk = p.field(ME, &["Harold and Bob, First Numens"])[0];
    p.game.card_mut(treefolk).damage = 1;
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Harold and Bob, First Numens"]);
    p.run(1);
    let c = p.game.card(treefolk);
    assert_eq!(c.zone, Zone::Battlefield, "{}", p.log());
    assert_eq!(c.attached_to.map(|h| p.game.name(h)), Some("Forest"), "{}", p.log());
    let forest = c.attached_to.map(|h| p.game.card(h).rules.activated.len());
    assert_eq!(forest, Some(2), "the Forest has its own ability and the one for three mana");
}

#[test]
fn sunburst_from_something_else_goes_by_what_has_it() {
    let mut p = Position::new();
    p.field(ME, &["Lux Artillery", "Forest", "Mountain", "Plains"]);
    let golem = p.hand(ME, &["Serrated Biskelion"])[0];
    p.moves(ME, &["cast Serrated Biskelion"]);
    p.run(1);
    assert_eq!(p1p1(&p, golem), 3, "{}", p.log());
}

#[test]
fn the_blessing_comes_between_the_parts_of_an_effect() {
    let mut p = Position::new();
    p.field(ME, &["Plains"; 8]);
    p.field(ME, &["Ocelot Pride"]);
    p.moves(ME, &["attack Ocelot Pride"]);
    p.run(1);
    // the first Cat is the tenth permanent, so that it is copied at once
    assert_eq!(p.log().matches("Cat Token").count(), 2, "{}", p.log());
}

#[test]
fn equipment_that_was_a_creature_stays_none_when_it_is_moved() {
    let mut p = Position::new();
    p.field(ME, &["Forest", "Forest", "Grizzly Bears"]);
    let rhuk = p.field(ME, &["Rhuk, Hexgold Nabber"])[0];
    let octopus = p.field(ME, &["Acquisition Octopus"])[0];
    p.moves(ME, &["use Acquisition Octopus", "Grizzly Bears", "attack Grizzly Bears", "then yes"]);
    p.run(1);
    let c = p.game.card(octopus);
    assert_eq!(c.attached_to, Some(rhuk), "{}", p.log());
    assert!(!c.rules.is(forge_cards::CoreType::Creature), "{}", p.log());
}

#[test]
fn what_changed_sides_was_still_blocked() {
    let mut p = Position::new();
    let cadets = p.field(ME, &["Goblin Cadets"])[0];
    p.field(YOU, &["Wall of Nets"]);
    p.moves(ME, &["attack Goblin Cadets"]);
    p.moves(YOU, &["Wall of Nets blocks Goblin Cadets"]);
    p.run(1);
    assert_eq!(p.zone(cadets), Zone::Exile, "{}", p.log());
}

#[test]
fn attractions_are_visited_and_end_in_the_junkyard() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 4]);
    p.field(YOU, &["Mountain"]);
    let booths = p.put(ME, Zone::AttractionDeck, &["Test Booth"; 3]);
    p.hand(ME, &["Step Right Up"]);
    p.hand(YOU, &["Vandalblast"]);
    p.moves(ME, &["cast Step Right Up"]);
    p.moves(YOU, &["cast Vandalblast", "Test Booth"]);
    p.run(2);
    let zones: Vec<_> = booths.iter().map(|b| p.zone(*b)).collect();
    assert_eq!(zones.iter().filter(|z| **z == Zone::Junkyard).count(), 1, "{}", p.log());
    assert_eq!(zones[2], Zone::AttractionDeck, "{}", p.log());
    // the one that is left is visited, whatever the die shows
    let before = p.game.player(ME).hand.len();
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), before + 2, "{}", p.log());
    assert_eq!(p.game.player(ME).attractions_visited, 1);
}

#[test]
fn contraptions_are_cranked_when_the_counter_gets_to_them() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 4]);
    let tables = p.put(ME, Zone::ContraptionDeck, &["Division Table"; 3]);
    p.hand(ME, &["Work a Double"]);
    // the counter gets to the second sprocket in the second upkeep with a Contraption
    p.moves(ME, &["cast Work a Double", "1", "2"]);
    p.run(1);
    assert_eq!(p.zone(tables[2]), Zone::ContraptionDeck, "{}", p.log());
    for left in [18, 16] {
        p.moves(ME, &["then Division Table", "then you"]);
        p.run(2);
        assert_eq!(p.life(YOU), left, "{}", p.log());
    }
    p.run(2);
    assert_eq!(p.life(YOU), 16, "nothing is on the third one\n{}", p.log());
}

#[test]
fn reassembled_contraptions_change_sides_and_sprockets() {
    let mut p = Position::new();
    p.field(YOU, &["Mountain"; 4]);
    p.put(YOU, Zone::ContraptionDeck, &["Division Table"; 2]);
    p.hand(YOU, &["Work a Double"]);
    p.field(ME, &["Suspicious Nanny"]);
    p.run(1);
    p.moves(YOU, &["cast Work a Double", "1", "1"]);
    p.run(1);
    p.moves(ME, &["attack Suspicious Nanny", "then Division Table", "3"]);
    p.run(1);
    assert!(p.board(ME).contains(&"Division Table"), "{}", p.log());
    assert_eq!(p.board(YOU).iter().filter(|n| **n == "Division Table").count(), 1, "{}", p.log());
}

#[test]
fn another_rigger_assembles_two_contraptions() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Steamflogger Boss"]);
    p.put(ME, Zone::ContraptionDeck, &["Division Table"; 4]);
    p.hand(ME, &["Wrench-Rigger"]);
    p.moves(ME, &["cast Wrench-Rigger", "1", "3"]);
    p.run(1);
    assert_eq!(p.board(ME).iter().filter(|n| **n == "Division Table").count(), 2, "{}", p.log());
}

#[test]
fn dice_are_counted_and_added_up() {
    let mut p = Position::new();
    let king = p.field(ME, &["Chicken à la King"; 4])[0];
    let (saur, puzzle) = (p.field(ME, &["Resolute Veggiesaur"])[0], p.field(ME, &["Vexing Puzzlebox"])[0]);
    p.moves(ME, &["use Chicken à la King"; 4]);
    p.run(1);
    let rolled: Vec<i32> = p
        .game
        .log
        .iter()
        .flatten()
        .filter_map(|l| l.split_once("rolls [")?.1.strip_suffix(']')?.parse().ok())
        .collect();
    assert_eq!(rolled.len(), 4, "{}", p.log());
    assert_eq!(p1p1(&p, saur), 1, "only for the third one\n{}", p.log());
    assert_eq!(p1p1(&p, king), rolled.iter().filter(|r| **r == 6).count() as i32, "{}", p.log());
    let charge = p.game.snap(puzzle).counters(&forge_engine::rules::CounterKind::Named("CHARGE".into()));
    assert_eq!(charge, rolled.iter().sum::<i32>(), "{}", p.log());
}

#[test]
fn a_name_sticker_fills_the_blank() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 3]);
    p.put(ME, Zone::StickerSheets, &["Unsanctioned Ancient Juggler"]);
    let goblin = p.hand(ME, &["_____ Goblin"])[0];
    p.moves(ME, &["cast _____ Goblin", "then yes", "then Unsanctioned Ancient Juggler STK2: Ancient"]);
    p.run(1);
    assert_eq!(p.game.name(goblin), "Ancient Goblin", "{}", p.log());
}

#[test]
fn stickers_cost_tickets_and_stay_on_the_card_in_the_graveyard() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 4]);
    p.put(ME, Zone::StickerSheets, &["Unsanctioned Ancient Juggler"]);
    p.hand(ME, &["Ticketomaton"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let tickets = forge_engine::rules::CounterKind::Named("TICKET".into());
    p.game.player_mut(ME).counters.push((tickets.clone(), 1));
    let size = "Unsanctioned Ancient Juggler STK9: 3/2";
    p.moves(ME, &["cast Ticketomaton", "then Grizzly Bears", &format!("then {size}")]);
    p.run(1);
    assert_eq!((p.game.card(bears).now.power, p.game.card(bears).now.toughness), (3, 2), "{}", p.log());
    assert!(p.game.player(ME).counters.iter().all(|(k, n)| *k != tickets || *n == 0), "{}", p.log());
    p.hand(YOU, &["Shock"]);
    p.field(YOU, &["Mountain"]);
    p.moves(YOU, &["cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.game.card(bears).stickers.len(), 1);
    assert_eq!(p.game.card(bears).now.power, 3, "{}", p.log());
}

#[test]
fn the_lowest_die_does_not_count() {
    let mut p = Position::new();
    p.field(ME, &["Pixie Guide"]);
    let puzzle = p.field(ME, &["Vexing Puzzlebox"])[0];
    p.field(ME, &["Chicken à la King"]);
    p.moves(ME, &["use Chicken à la King"]);
    p.run(1);
    let rolls =
        p.game.log.iter().flatten().find_map(|l| l.split_once("rolls [")?.1.strip_suffix(']').map(str::to_owned));
    let rolls: Vec<i32> = rolls.iter().flat_map(|r| r.split(", ")).map(|n| n.parse().unwrap()).collect();
    assert_eq!(rolls.len(), 2, "{}", p.log());
    let charge = p.game.snap(puzzle).counters(&forge_engine::rules::CounterKind::Named("CHARGE".into()));
    assert_eq!(Some(&charge), rolls.iter().max(), "{}", p.log());
}

#[test]
fn creatures_that_died_had_the_power_others_gave_them() {
    let mut p = Position::new();
    let domri = p.field(ME, &["Domri, Anarch of Bolas"])[0];
    p.game.card_mut(domri).counters.push((forge_engine::rules::CounterKind::Loyalty, 4));
    p.field(ME, &["The Skullspore Nexus", "Mountain", "Grizzly Bears"]);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Grizzly Bears"]);
    p.run(1);
    let token = p.game.battlefield.iter().find(|id| p.game.name(**id) == "Fungus Dinosaur Token").copied().unwrap();
    let now = &p.game.card(token).now;
    assert_eq!((now.power, now.toughness), (4, 3), "{}", p.log());
}

#[test]
fn a_creature_under_the_control_of_an_opponent_exiles_itself() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 2]);
    let anafenza = p.field(YOU, &["Anafenza, the Foremost"])[0];
    let card = p.game.card_mut(anafenza);
    card.damage = 2;
    (card.controller, card.own_controller, card.side) = (ME, ME, ME);
    p.hand(ME, &["Shock"]);
    p.moves(ME, &["cast Shock", "Anafenza, the Foremost"]);
    p.run(1);
    assert_eq!(p.zone(anafenza), Zone::Exile, "{}", p.log());
}

#[test]
fn warp_from_the_graveyard() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"]);
    let culler = p.put(ME, Zone::Graveyard, &["Timeline Culler"])[0];
    p.moves(ME, &["cast Timeline Culler with Warp"]);
    p.run(1);
    assert_eq!(p.zone(culler), Zone::Exile, "{}", p.log());
    assert_eq!(p.life(ME), 18);
}

#[test]
fn a_card_that_left_the_graveyard_has_no_size_of_its_own_making() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp", "Swamp", "Swamp", "Forest"]);
    p.put(YOU, Zone::Graveyard, &["Umbra Stalker"]);
    p.hand(ME, &["Morbid Bloom"]);
    p.moves(ME, &["cast Morbid Bloom", "Umbra Stalker"]);
    p.run(1);
    assert!(!p.board(ME).contains(&"Goblin Token"), "{}", p.log());
}

#[test]
fn one_card_of_a_merged_permanent_keeps_its_stickers() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 8]);
    p.put(ME, Zone::StickerSheets, &["Unsanctioned Ancient Juggler"]);
    let heron = p.hand(ME, &["Ticketomaton", "Dreamtail Heron"])[1];
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let tickets = forge_engine::rules::CounterKind::Named("TICKET".into());
    p.game.player_mut(ME).counters.push((tickets, 1));
    p.moves(ME, &["cast Ticketomaton", "then Grizzly Bears", "then Unsanctioned Ancient Juggler STK9: 3/2"]);
    p.moves(ME, &["cast Dreamtail Heron with Mutate", "Grizzly Bears", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.game.card(bears).now.power, 3, "{}", p.log());
    p.game.card_mut(bears).damage = 9;
    p.moves(ME, &["then Dreamtail Heron"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.zone(heron)), (Zone::Graveyard, Zone::Graveyard), "{}", p.log());
    let stickers = |id| p.game.card(id).stickers.len();
    assert_eq!((stickers(bears), stickers(heron)), (0, 1), "{}", p.log());
}

#[test]
fn what_was_sacrificed_is_lost_once_it_has_moved_again() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 5]);
    p.field(ME, &["The Guardian of Forever", "Mimic Vat"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &["use The Guardian of Forever"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Exile, "{}", p.log());
}

#[test]
fn battle_cry_with_a_capital_letter_does_nothing_as_in_java() {
    let mut p = Position::new();
    p.field(ME, &["Syr Joshua and Syr Saxon"; 2]);
    p.moves(ME, &["attack Syr Joshua and Syr Saxon"]);
    p.run(1);
    assert!(!p.log().contains("triggers: Battle"), "{}", p.log());
}

#[test]
fn increment_looks_again_as_it_resolves() {
    let mut p = Position::new();
    p.field(ME, &["Forest"; 3]);
    let lecturer = p.field(ME, &["Topiary Lecturer"])[0];
    p.hand(ME, &["Grizzly Bears", "Giant Growth"]);
    p.moves(ME, &["cast Grizzly Bears", "respond", "cast Giant Growth", "Topiary Lecturer"]);
    p.run(1);
    assert!(p.log().contains("Topiary Lecturer triggers"), "{}", p.log());
    assert_eq!(p.game.card(lecturer).counters.len(), 0, "{}", p.log());
}

#[test]
fn a_curse_can_be_attached_to_another_player() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 5]);
    p.hand(ME, &["Maddening Hex", "Shock", "Shock"]);
    p.moves(ME, &["cast Maddening Hex", "me", "main2", "cast Shock", "you", "end", "cast Shock", "you"]);
    p.run(1);
    // it triggers for the first one only, as it enchants the opponent by then
    assert_eq!(p.log().matches("Maddening Hex triggers").count(), 1, "{}", p.log());
}

#[test]
fn brazen_bluff_exiles_without_asking_as_in_java() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 3]);
    p.field(YOU, &["Mountain"; 2]);
    let shock = p.hand(ME, &["Shock"])[0];
    p.hand(YOU, &["Brazen Bluff", "Craw Wurm"]);
    p.moves(ME, &["cast Shock", "you"]);
    p.moves(YOU, &["respond", "cast Brazen Bluff"]);
    p.run(1);
    assert_eq!(p.zone(shock), Zone::Exile, "{}", p.log());
}

#[test]
fn mimic_vat_keeps_its_card_if_the_next_one_is_gone() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 2]);
    p.field(ME, &["Mimic Vat", "Mimic Vat"]);
    let [bears, wurm] = [0, 1].map(|i| p.field(ME, &[["Grizzly Bears", "Craw Wurm"][i]])[0]);
    p.game.card_mut(wurm).damage = 9;
    // the Vat whose trigger resolves last has the Wurm
    p.moves(ME, &["then no", "then yes"]);
    p.run(1);
    assert_eq!(p.zone(wurm), Zone::Exile, "{}", p.log());
    p.game.card_mut(bears).damage = 9;
    p.moves(ME, &["then yes", "then yes"]);
    p.run(1);
    assert_eq!((p.zone(bears), p.zone(wurm)), (Zone::Exile, Zone::Exile), "{}", p.log());
}

#[test]
fn what_is_discarded_for_its_own_ability_is_in_the_graveyard_by_then() {
    let mut p = Position::new();
    p.field(ME, &["Island"; 3]);
    p.field(ME, &["Mountain"]);
    let diver = p.field(ME, &["Neerdiv, Devious Diver"])[0];
    p.hand(ME, &["Mirrorshell Crab", "Shock"]);
    p.moves(ME, &["cast Shock", "you", "respond", "use Mirrorshell Crab", "Shock"]);
    p.run(1);
    assert_eq!(p.game.card(diver).now.power, 3, "{}", p.log());
}

#[test]
fn a_case_counts_the_sources_of_damage_and_not_how_often_they_dealt_any() {
    for solved in [false, true] {
        let mut p = Position::new();
        p.field(ME, &["Mountain"; 6]);
        p.field(YOU, &["Craw Wurm", "Craw Wurm"]);
        p.hand(ME, &["Case of the Burning Masks", "Pyroclasm", "Shock"]);
        // that makes three times already, but only two sources
        let moves = ["cast Case of the Burning Masks", "Craw Wurm", "main2", "cast Pyroclasm", "cast Shock", "you"];
        p.moves(ME, &moves[..if solved { 6 } else { 4 }]);
        p.run(1);
        let case = p.log().contains("Case of the Burning Masks triggers: To solve");
        assert_eq!(case, solved, "{}", p.log());
    }
}

#[test]
fn a_sticker_is_free_again_while_its_card_is_somebody_elses() {
    let mut p = Position::new();
    p.field(ME, &["Swamp"; 4]);
    p.put(ME, Zone::StickerSheets, &["Unsanctioned Ancient Juggler"]);
    p.hand(ME, &["Ticketomaton", "Ticketomaton"]);
    let [bears, wurm] = [0, 1].map(|i| p.field(ME, &[["Grizzly Bears", "Craw Wurm"][i]])[0]);
    let word = "then Unsanctioned Ancient Juggler STK2: Ancient";
    p.moves(ME, &["cast Ticketomaton", "then Grizzly Bears", word]);
    p.run(1);
    let card = p.game.card_mut(bears);
    (card.own_controller, card.side, card.controller) = (YOU, YOU, YOU);
    p.moves(ME, &["cast Ticketomaton", "then Craw Wurm", word]);
    p.run(2);
    let word = |id| p.game.card(id).stickers[0].sticker.word.clone();
    assert_eq!((word(bears), word(wurm)), ("Ancient".to_owned(), "Ancient".to_owned()), "{}", p.log());
}

#[test]
fn mana_for_a_spell_also_does_something_to_the_source_of_an_ability() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain", "Biophagus"]);
    p.field(ME, &["Dragonborn Immolator"]);
    p.moves(ME, &["use Dragonborn Immolator"]);
    p.run(1);
    let effects = p.game.cards_in(Zone::Command);
    assert!(effects.iter().any(|id| p.game.name(*id) == "Biophagus's Effect"), "{}", p.log());
}

#[test]
fn mana_that_copies_what_it_is_spent_on_copies_abilities() {
    let mut p = Position::new();
    p.field(ME, &["Sunken Palace", "Island", "Island", "Mountain", "Mountain"]);
    p.put(ME, Zone::Graveyard, &["Grizzly Bears"; 7]);
    p.field(ME, &["Dragonborn Immolator"]);
    p.moves(ME, &["mana 1 Sunken Palace", "use Dragonborn Immolator"]);
    p.run(1);
    assert!(p.log().contains("copies Dragonborn Immolator"), "{}", p.log());
}

#[test]
fn face_down_cards_share_no_name() {
    let mut p = Position::new();
    p.field(ME, &["Eye of Singularity"]);
    p.field(ME, &["Mountain"; 6]);
    let down = p.hand(ME, &["Battering Craghorn", "Battering Craghorn"]);
    let cast = "cast Battering Craghorn with FaceDown";
    p.moves(ME, &[cast, "main2", cast]);
    p.run(1);
    assert!(down.iter().all(|id| p.zone(*id) == Zone::Battlefield), "{}", p.log());
}
