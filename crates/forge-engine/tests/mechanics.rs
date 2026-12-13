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
