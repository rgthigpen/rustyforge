//! Where Forge's code breaks the Magic rules and the engine does not (see "Java bugs we fixed" in `docs/PORTING.md`).
//! Each test is of what the rules and the card say; each one failed while the engine still did as Java does.

#[allow(dead_code)]
mod common;

use common::{ME, Position, YOU, like_forge_ai};
use forge_engine::rules::{CounterKind, Zone};

fn with_lands() -> Position {
    let mut p = Position::new();
    for who in [ME, YOU] {
        for land in ["Plains", "Island", "Swamp", "Mountain", "Forest"] {
            p.field(who, &[land, land, land]);
        }
    }
    p
}

/// "Remove any number of counters" removes each counter once. Three counters of one kind cannot be chosen as three,
/// and then as two more (rule 122.1); Java asks for the kind again and counts what is said.
#[test]
fn counters_that_are_removed_are_counted_once() {
    let mut p = with_lands();
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.game.card_mut(bears).counters = vec![(CounterKind::P1P1, 3)];
    p.hand(ME, &["Eventide's Shadow"]);
    // the last number would be asked for if the kind could be chosen again
    p.moves(ME, &["cast Eventide's Shadow", "Grizzly Bears", "3", "2"]);
    p.run(1);
    assert_eq!((p.life(ME), p.game.player(ME).hand.len()), (17, 3), "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("offered again")), "{}", p.log());
}

/// Forge's AI leaves what triggers from phasing in for later, so that the second use of The Moment sends the creature that
/// the first one gave back away again for good (rules 603.2 and 603.3b: it triggers at once). Here everybody comes back,
/// and it is noted where Java's code does something else.
#[test]
fn a_moment_gives_everybody_back_whoever_decides() {
    like_forge_ai();
    let mut p = with_lands();
    let ids = p.field(ME, &["Grizzly Bears", "Craw Wurm", "The Moment"]);
    p.moves(ME, &["use The Moment", "Grizzly Bears"]);
    p.run(2);
    p.moves(ME, &["use The Moment"]);
    p.run(1);
    p.hand(YOU, &["Naturalize"]);
    p.moves(YOU, &["cast Naturalize", "The Moment"]);
    p.run(1);
    assert_eq!([p.zone(ids[0]), p.zone(ids[1])], [Zone::Battlefield; 2], "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|what| what.starts_with("The Moment")), "{}", p.log());
}

/// Rule 702.91a: "Battle Cry" gives the ability, however Forge's code spells it. Two of Syr Joshua and Syr Saxon each give
/// the other battle cry, and attack as 3/3 together.
#[test]
fn battle_cry_with_a_capital_letter_triggers() {
    let mut p = with_lands();
    p.field(ME, &["Syr Joshua and Syr Saxon", "Syr Joshua and Syr Saxon"]);
    p.moves(ME, &["attack Syr Joshua and Syr Saxon", "attack Syr Joshua and Syr Saxon"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("Battle Cry")), "{}", p.log());
}

/// "That player may exile it": its controller can say no, and the spell is not exiled. Java's `removeFromStack` never asks.
#[test]
fn brazen_bluff_lets_its_target_say_no() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"; 3]);
    p.field(YOU, &["Mountain"; 2]);
    let shock = p.hand(ME, &["Shock"])[0];
    p.hand(YOU, &["Brazen Bluff", "Craw Wurm"]);
    p.moves(ME, &["cast Shock", "you", "then no"]);
    p.moves(YOU, &["respond", "cast Brazen Bluff"]);
    p.run(1);
    assert_eq!((p.life(YOU), p.zone(shock)), (18, Zone::Graveyard), "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("may exile")), "{}", p.log());
}

/// A discovered card that cannot be cast is offered anyway, and whoever says yes casts nothing: the rule for discover puts it into
/// the hand then. Java leaves it in exile.
#[test]
fn a_discovered_card_that_cannot_be_cast_goes_into_the_hand() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    p.field(YOU, &["Drannith Magistrate"]);
    p.put(ME, Zone::Library, &["Grizzly Bears"]);
    p.hand(ME, &["Find Three"]);
    p.moves(ME, &["cast Find Three", "then cast Grizzly Bears"]);
    p.run(1);
    let in_hand = p.game.player(ME).hand.iter().any(|id| p.game.name(*id) == "Grizzly Bears");
    assert!(in_hand, "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("discovered")), "{}", p.log());
}

/// A token that is a copy stores what it notes on itself and finds it there. Java reads what the card that was copied has
/// stored, so that a copy of Bell Borca does not note what is exiled after it was made.
#[test]
fn a_token_copy_reads_what_it_stored() {
    let mut p = with_lands();
    p.field(YOU, &["Craw Wurm", "Grizzly Bears"]);
    p.field(ME, &["Bell Borca, Spectral Sergeant"]);
    p.hand(ME, &["Swords to Plowshares", "Swords to Plowshares", "Cackling Counterpart"]);
    // the Wurm goes first, then the copy is made, and the Bears go last. The legend rule keeps the token
    p.moves(ME, &["cast Swords to Plowshares", "Grizzly Bears", "cast Cackling Counterpart"]);
    p.moves(ME, &["Bell Borca, Spectral Sergeant", "cast Swords to Plowshares", "Craw Wurm"]);
    p.moves(ME, &["then Bell Borca, Spectral Sergeant #1"]);
    p.run(1);
    let all: Vec<_> = p.game.battlefield.iter().filter(|id| p.game.name(**id).starts_with("Bell")).collect();
    let power = |id: &&forge_engine::state::CardId| p.game.card(**id).now.power;
    assert_eq!(all.iter().map(power).collect::<Vec<_>>(), [2], "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("token that is a copy")), "{}", p.log());
}

/// CR 111.1: every token is an object of its own, so what lasts until one of them leaves does not end when another one
/// that was made together with it leaves. (Java shares their list of `getLeavesPlayCommands`.) Two cards are made twins
/// here by hand, the way two tokens of one effect are.
#[test]
fn a_twin_that_leaves_does_not_end_what_lasts_until_the_other_does() {
    let mut p = with_lands();
    let bears = p.field(YOU, &["Grizzly Bears"])[0];
    let priest = p.hand(ME, &["Banisher Priest"])[0];
    p.moves(ME, &["cast Banisher Priest", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Exile, "{}", p.log());
    let giant = p.field(ME, &["Llanowar Elves"])[0];
    p.game.card_mut(priest).batch = Some(7);
    p.game.card_mut(giant).batch = Some(7);
    p.hand(YOU, &["Shock"]);
    p.moves(YOU, &["cast Shock", "Llanowar Elves"]);
    p.run(1);
    assert_eq!((p.zone(giant), p.zone(bears)), (Zone::Graveyard, Zone::Exile), "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("made together")), "{}", p.log());
}

/// A word is changed where it is a word. Changing the creature type Bat leaves the zone "Battlefield" of Wingnut's
/// triggers alone; Java's pattern only asks where a word begins and makes it "Elftlefield".
#[test]
fn a_changed_creature_type_does_not_change_the_battlefield() {
    let mut p = with_lands();
    let wingnut = p.field(ME, &["Wingnut, Bat on the Belfry"])[0];
    p.game.library = common::library(&["Wingnut, Bat on the Belfry"]);
    p.hand(ME, &["Other Creatures"]);
    p.moves(ME, &["cast Other Creatures", "Wingnut, Bat on the Belfry", "then Bat", "then Elf"]);
    p.run(1);
    let card = p.game.card(wingnut);
    assert!(card.rules.types.subtypes.contains(&"Elf".to_owned()), "{}", p.log());
    assert!(card.rules.triggers.iter().all(|t| t.works_in(Zone::Battlefield)), "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("Battlefield for Bat")), "{}", p.log());
}

/// CR 601.2b: a card that is cast from exile is face up on the stack when it asks for its additional costs, so a
/// Disruption Protocol that was exiled face down still wants an artifact tapped or {1}. Java asks it face down.
#[test]
fn a_face_down_card_in_exile_asks_for_its_additional_costs() {
    let mut p = with_lands();
    let card = p.put(ME, Zone::Exile, &["Disruption Protocol"])[0];
    p.game.show_face(card, forge_engine::rules::Face::FaceDown);
    let up = p.game.as_face(card, forge_engine::rules::Face::Original);
    assert!(!up.rules.one_of.is_empty(), "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("face-down card in exile")), "{}", p.log());
}

/// CR 708.2: a creature that is cast face down has no additional costs. Java asks the card in the hand, so that a
/// Surtland Elementalist needs a Giant to reveal or {2} more, and is not cast with the seven that the Mask asks for.
#[test]
fn a_face_down_creature_asks_for_no_additional_costs() {
    let mut p = Position::new();
    p.field(ME, &["Illusionary Mask"]);
    p.field(ME, &["Island"; 7]);
    let card = p.hand(ME, &["Surtland Elementalist"])[0];
    p.moves(ME, &["use Illusionary Mask", "7", "cast "]);
    p.run(1);
    assert_eq!((p.zone(card), p.game.card(card).face.is_down()), (Zone::Battlefield, true), "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("cast face down")), "{}", p.log());
}

/// What a Masterwork of Ingenuity that is a Shuriken gives says "Shuriken" about itself, and a creature that has it
/// unattaches the Masterwork (CR 707.2). Java's `getOriginalHost` is the Shuriken that was copied.
#[test]
fn a_copy_of_an_equipment_gives_an_ability_about_itself() {
    let mut p = with_lands();
    p.field(YOU, &["Shuriken"]);
    let giant = p.field(ME, &["Hill Giant"])[0];
    let masterwork = p.hand(ME, &["Masterwork of Ingenuity"])[0];
    p.moves(ME, &["cast Masterwork of Ingenuity", "then yes", "use Shuriken", "Hill Giant"]);
    p.run(1);
    let unattaches = format!("UnattachThis({masterwork:?})");
    let rules = &p.game.card(giant).rules;
    assert!(rules.activated.iter().any(|a| format!("{:?}", a.cost).contains(&unattaches)), "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("original host")), "{}", p.log());
}
