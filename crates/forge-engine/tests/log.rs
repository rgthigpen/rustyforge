//! The log of a game (`log.rs` of the engine): what is said about spells, abilities, combat and cards that move, and
//! who may read what.

#[allow(dead_code, reason = "shared with the other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::PlayerId;
use forge_engine::log::{Entry, Kind, Part};
use forge_engine::rules::Zone;

const THIRD: PlayerId = PlayerId(2);

const LANDS: &[&str] = &["Mountain", "Mountain", "Forest", "Forest", "Plains", "Island", "Swamp", "Swamp"];

fn with_lands() -> Position {
    let mut p = Position::new();
    p.field(ME, LANDS);
    p.field(YOU, LANDS);
    p
}

fn entries(p: &Position) -> &[Entry] {
    p.game.log.as_deref().unwrap_or_default()
}

fn lines(p: &Position) -> Vec<String> {
    entries(p).iter().map(ToString::to_string).collect()
}

fn at(p: &Position, text: &str) -> usize {
    lines(p).iter().position(|l| l == text).unwrap_or_else(|| panic!("no \"{text}\"\n{}", p.log()))
}

/// What this player reads of an entry.
fn read(e: &Entry, who: PlayerId) -> String {
    e.parts_for(who)
        .iter()
        .map(|part| match part {
            Part::Text(t) | Part::Player(_, t) | Part::Card(_, t) | Part::Verb(t) | Part::Of(_, t) => t.as_str(),
            Part::Their(_) => "their",
        })
        .collect()
}

#[test]
fn a_spell_is_cast_with_its_target_and_resolves() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Lightning Bolt"]);
    p.moves(ME, &["cast Lightning Bolt", "Grizzly Bears"]);
    p.run(1);
    let (cast, resolve) =
        (at(&p, "me casts Lightning Bolt targeting Grizzly Bears"), at(&p, "Lightning Bolt resolves"));
    let log = entries(&p);
    assert_eq!((log[cast].kind, log[resolve].kind), (Kind::Cast, Kind::Resolve), "{}", p.log());
    assert!(cast < resolve && log[cast].item != 0 && log[cast].item == log[resolve].item, "{}", p.log());
    // what it does is said while it resolves, and belongs to it
    let hit = at(&p, "Lightning Bolt deals 3 damage to Grizzly Bears");
    assert_eq!((log[hit].kind, log[hit].during), (Kind::Damage, log[cast].item), "{}", p.log());
    // a creature that dies has one line, whatever it died of
    let dies = lines(&p).iter().filter(|l| l.ends_with("dies") || l.contains("destroyed")).count();
    assert_eq!((p.zone(bear), dies), (Zone::Graveyard, 1), "{}", p.log());
    assert!(at(&p, "Grizzly Bears dies") > hit, "{}", p.log());
}

#[test]
fn a_countered_spell_says_by_what() {
    let mut p = with_lands();
    p.field(YOU, &["Island"]);
    p.hand(ME, &["Grizzly Bears"]);
    p.hand(YOU, &["Counterspell"]);
    p.moves(ME, &["cast Grizzly Bears"]);
    p.moves(YOU, &["cast Counterspell", "Grizzly Bears"]);
    p.run(1);
    let log = entries(&p);
    let (cast, countered) = (at(&p, "me casts Grizzly Bears"), at(&p, "Grizzly Bears is countered by Counterspell"));
    assert_eq!(log[countered].kind, Kind::Counter, "{}", p.log());
    assert_eq!(log[cast].item, log[countered].item, "{}", p.log());
    assert!(lines(&p).contains(&"you casts Counterspell targeting Grizzly Bears".to_owned()), "{}", p.log());
    assert!(!lines(&p).iter().any(|l| l == "Grizzly Bears resolves"), "{}", p.log());
}

#[test]
fn a_spell_without_a_target_left_fizzles() {
    let mut p = with_lands();
    p.field(YOU, &["Grizzly Bears"]);
    p.hand(ME, &["Shock", "Murder"]);
    p.moves(ME, &["cast Murder", "Grizzly Bears", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    let (cast, fizzle) = (at(&p, "me casts Murder targeting Grizzly Bears"), at(&p, "Murder has no legal target left"));
    let log = entries(&p);
    assert_eq!((log[fizzle].kind, log[fizzle].item), (Kind::Fizzle, log[cast].item), "{}", p.log());
    assert!(!lines(&p).contains(&"Murder resolves".to_owned()), "{}", p.log());
}

#[test]
fn an_ability_and_a_trigger_come_with_their_text() {
    let mut p = with_lands();
    p.field(ME, &["Prodigal Sorcerer"]);
    p.hand(ME, &["Elvish Visionary"]);
    p.moves(ME, &["use Prodigal Sorcerer", "you", "cast Elvish Visionary"]);
    p.run(1);
    let log = entries(&p);
    let used = at(&p, "me activates Prodigal Sorcerer targeting you");
    assert_eq!(log[used].kind, Kind::Activate, "{}", p.log());
    assert!(log[used].detail.as_deref().is_some_and(|t| t.contains("1 damage")), "{}", p.log());
    let triggered = at(&p, "Elvish Visionary triggers");
    assert_eq!(log[triggered].kind, Kind::Trigger, "{}", p.log());
    assert!(log[triggered].detail.is_some(), "{}", p.log());
    // the ability, and then what it did
    let hit = at(&p, "Prodigal Sorcerer deals 1 damage to you (19 life left)");
    assert_eq!(log[hit].during, log[used].item, "{}", p.log());
    let drew = at(&p, "me draws a card");
    assert_eq!(log[drew].during, log[triggered].item, "{}", p.log());
}

#[test]
fn combat_says_who_attacks_and_who_blocks() {
    let mut p = with_lands();
    p.field(ME, &["Grizzly Bears", "Hill Giant"]);
    p.field(YOU, &["Wall of Wood"]);
    p.moves(ME, &["attack Grizzly Bears", "attack Hill Giant"]);
    p.moves(YOU, &["Wall of Wood blocks Grizzly Bears"]);
    p.run(1);
    let log = entries(&p);
    let attack = at(&p, "Grizzly Bears (2/2) attacks you");
    let block = at(&p, "Wall of Wood (0/3) blocks Grizzly Bears");
    let open = at(&p, "Hill Giant is not blocked");
    let hit = at(&p, "Hill Giant deals 3 damage to you (17 life left)");
    assert_eq!(
        (log[attack].kind, log[block].kind, log[open].kind, log[hit].kind),
        (Kind::Attack, Kind::Block, Kind::Block, Kind::Damage),
        "{}",
        p.log()
    );
    assert!(attack < block && block < open && open < hit, "{}", p.log());
    assert!(lines(&p).contains(&"Grizzly Bears deals 2 damage to Wall of Wood".to_owned()), "{}", p.log());
    // damage that a player takes is not said twice
    assert!(!lines(&p).iter().any(|l| l.starts_with("you loses")), "{}", p.log());
}

#[test]
fn a_draw_is_named_to_the_one_who_draws_it() {
    let mut p = Position::new();
    p.run(2);
    let draw = entries(&p).iter().find(|e| e.kind == Kind::Draw && e.own.is_some()).expect("a draw");
    assert_eq!(read(draw, ME), "you draws a card", "{}", p.log());
    assert_eq!(draw.to_string(), "you draws a card");
    assert_eq!(read(draw, YOU), "you draws Forest", "{}", p.log());
}

#[test]
fn what_a_tutor_finds_is_named_to_nobody_else() {
    let mut p = with_lands();
    p.put(ME, Zone::Library, &["Grizzly Bears"]);
    p.hand(ME, &["Demonic Tutor"]);
    p.moves(ME, &["cast Demonic Tutor", "Grizzly Bears"]);
    p.run(1);
    let found = entries(&p).iter().find(|e| e.kind == Kind::Zone && e.own.is_some()).expect("a private line");
    assert_eq!(read(found, YOU), "me puts a card into their hand", "{}", p.log());
    assert_eq!(read(found, ME), "me puts Grizzly Bears into their hand", "{}", p.log());
    assert!(!lines(&p).iter().any(|l| l.contains("Grizzly Bears") && l.contains("hand")), "{}", p.log());
}

#[test]
fn nobody_but_the_one_who_knows_reads_a_private_line_at_a_table_of_three() {
    let mut p = Position::with_players(3);
    p.run(2);
    let own = |e: &&Entry| e.kind == Kind::Draw && e.own.as_ref().is_some_and(|o| o.who == [YOU]);
    let draw = entries(&p).iter().find(own);
    let draw =
        draw.unwrap_or_else(|| panic!("{:?}\n{}", entries(&p).iter().map(|e| &e.own).collect::<Vec<_>>(), p.log()));
    let plain = draw.to_string();
    assert_eq!([read(draw, ME), read(draw, THIRD)], [plain.clone(), plain]);
    assert!(read(draw, YOU).contains("Forest"), "{}", p.log());
}

#[test]
fn the_turn_has_a_line_and_the_log_is_off_when_the_game_does_not_keep_it() {
    let mut p = Position::new();
    p.run(2);
    assert!(lines(&p).iter().any(|l| l.starts_with("Turn 2, ")), "{}", p.log());
    let mut off = Position::new();
    off.game.log = None;
    off.run(2);
    assert!(off.game.log.is_none());
}

#[test]
fn only_creatures_die_and_only_in_a_graveyard() {
    let mut p = with_lands();
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Pacifism", "Lightning Bolt"]);
    p.moves(ME, &["cast Pacifism", "Grizzly Bears"]);
    p.run(1);
    p.moves(ME, &["cast Lightning Bolt", "Grizzly Bears"]);
    p.run(3);
    assert_eq!(p.zone(bear), Zone::Graveyard, "{}", p.log());
    assert!(at(&p, "Pacifism is put into me's graveyard") > at(&p, "Grizzly Bears dies"), "{}", p.log());

    // exiled instead: it does not die
    let mut p = with_lands();
    p.field(ME, &["Rest in Peace"]);
    let bear = p.field(YOU, &["Grizzly Bears"])[0];
    p.hand(ME, &["Lightning Bolt"]);
    p.moves(ME, &["cast Lightning Bolt", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bear), Zone::Exile, "{}", p.log());
    at(&p, "Grizzly Bears is exiled");
    assert!(!p.log().contains("dies"), "{}", p.log());
}

#[test]
fn the_text_of_a_trigger_has_no_placeholder() {
    let text = |name: &str| common::rules(name).triggers[0].text.clone();
    assert_eq!(text("Sylvan Shepherd"), "Whenever Sylvan Shepherd attacks, roll a d20");
    let retreat = text("Retreat to Kazandu");
    assert!(retreat.contains("enters, choose one \u{2014} Put a +1/+1 counter on target creature; or"), "{retreat}");
}

#[test]
fn what_was_chosen_is_said() {
    // a mode (the first is taken), with its spell
    let mut p = with_lands();
    p.field(ME, &["Mountain", "Plains"]);
    p.hand(ME, &["Boros Charm"]);
    p.moves(ME, &["cast Boros Charm", "you"]);
    p.run(1);
    let cast = &entries(&p)[at(&p, "me casts Boros Charm targeting you")];
    let text = cast.detail.as_deref().unwrap_or_default();
    assert_eq!(text, "Boros Charm deals 4 damage to target player or planeswalker", "{}", p.log());

    // a creature type, as it enters
    let mut p = with_lands();
    p.hand(ME, &["Adaptive Automaton"]);
    p.moves(ME, &["cast Adaptive Automaton", "Elf"]);
    p.run(1);
    at(&p, "me chooses Elf");
}
