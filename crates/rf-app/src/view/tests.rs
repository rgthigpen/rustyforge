//! The window never gets what its player may not know.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use rf_cards::CoreType;
use rf_cards::compile::compile;
use rf_cards::db::{CardDb, Entry};
use rf_cards::script::RawCard;
use rf_cards::types::{TypeLine, TypeLists};
use rf_engine::library::Library;
use rf_engine::rules::{CardRules, Face, Zone};
use rf_engine::state::{CardId, Unrevealed};
use rf_engine::{Game, PlayerId};
use serde_json::json;

use rf_engine::decide::{Agent, Choice};
use rf_engine::state::{Attack, Combat, Target};
use rf_engine::{Decision, Question};

use rf_engine::log::{Entry as Line, Kind, Own, Part};
use rf_engine::rules::{Phase, Way};

use super::{ask, board, log_entries};

const TYPES: &str = "[BasicTypes]\nForest\n[CreatureTypes]\nBeast\nBear\n";

/// Vanilla creatures, each with a name that is only ever in one place, and two cards that show the top of a library.
const SCRIPTS: &str = "\
Name:Bear In My Hand
ManaCost:1 G
Types:Creature Bear
PT:2/2
Oracle:

Name:Beast In My Library
ManaCost:1 G
Types:Creature Beast
PT:2/2
Oracle:

Name:Beast In Their Library
ManaCost:1 G
Types:Creature Beast
PT:2/2
Oracle:

Name:Beast In Their Hand
ManaCost:1 G
Types:Creature Beast
PT:2/2
Oracle:

Name:Beast Exiled Face Up
ManaCost:1 G
Types:Creature Beast
PT:2/2
Oracle:

Name:Beast Only They Saw
ManaCost:1 G
Types:Creature Beast
PT:2/2
Oracle:

Name:Beast We Both Saw
ManaCost:1 G
Types:Creature Beast
PT:2/2
Oracle:

Name:Beast Face Down On Their Side
ManaCost:1 G
Types:Creature Beast
PT:2/2
Oracle:

Name:Top Peeker
ManaCost:1
Types:Artifact
S:Mode$ Continuous | Affected$ Card.TopLibrary+YouCtrl | AffectedZone$ Library | MayLookAt$ You | Description$ You may look at the top card of your library any time.
Oracle:You may look at the top card of your library any time.

Name:Top Revealer
ManaCost:1
Types:Artifact
S:Mode$ Continuous | Affected$ Card.TopLibrary+YouCtrl | AffectedZone$ Library | MayLookAt$ Player | Description$ Play with the top card of your library revealed.
Oracle:Play with the top card of your library revealed.

Name:Draw Watcher
ManaCost:1
Types:Artifact
T:Mode$ Drawn | ValidCard$ Card | TriggerZones$ Battlefield | OptionalDecider$ You | Execute$ TrigGain | TriggerDescription$ Whenever a player draws a card, you may gain 1 life.
SVar:TrigGain:DB$ GainLife | Defined$ You | LifeAmount$ 1
Oracle:Whenever a player draws a card, you may gain 1 life.

Name:Bear That Stands
ManaCost:3 G G
Types:Legendary Creature Bear
PT:5/5
K:More Than Meets the Eye:1 G
AlternateMode:DoubleFaced
Oracle:More Than Meets the Eye {1}{G}
ALTERNATE
Name:Bear That Rolls
ManaCost:no cost
Colors:green
Types:Legendary Creature Bear
PT:3/3
Oracle:
";

const ME: PlayerId = PlayerId(0);
const THEM: PlayerId = PlayerId(1);

fn library() -> Library {
    let types = TypeLists::parse(TYPES);
    let entries = SCRIPTS
        .split("\n\n")
        .map(|script| {
            let (raw, problems) = RawCard::parse(script);
            assert!(problems.is_empty(), "{problems:?}");
            let (card, problems) = compile(&raw, &types, |_| None);
            assert!(problems.is_empty(), "{problems:?}");
            Entry { path: std::path::PathBuf::new(), raw, card, problems, printed: Default::default() }
        })
        .collect();
    Library::of(CardDb::of(entries, types), Default::default())
}

fn rules(library: &Library, name: &str) -> Arc<CardRules> {
    library.find(name).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

/// Takes the first card with this name out of its owner's library and puts it into `zone`.
fn put(game: &mut Game, name: &str, zone: Zone) -> CardId {
    let id = (0..game.cards.len() as u32)
        .map(CardId)
        .find(|id| game.card(*id).zone == Zone::Library && game.card(*id).rules.name == name)
        .unwrap_or_else(|| panic!("no {name} in a library"));
    let owner = game.card(id).owner;
    game.player_mut(owner).library.retain(|c| *c != id);
    match zone {
        Zone::Hand => game.player_mut(owner).hand.push(id),
        Zone::Exile => game.player_mut(owner).exile.push(id),
        Zone::Graveyard => game.player_mut(owner).graveyard.push(id),
        Zone::Battlefield => game.battlefield.push(id),
        _ => panic!("not here"),
    }
    game.card_mut(id).zone = zone;
    id
}

/// Turns a card face down, as a 2/2 creature without a name.
fn face_down(game: &mut Game, id: CardId) {
    let types = Arc::new(TypeLine { core: vec![CoreType::Creature], ..TypeLine::default() });
    let down = Arc::new(CardRules { types, power: 2, toughness: 2, face: Face::FaceDown, ..CardRules::default() });
    let c = game.card_mut(id);
    c.face = Face::FaceDown;
    c.rules = down;
}

fn game() -> Game {
    let library = library();
    let n = |name: &str, k: usize| vec![rules(&library, name); k];
    let mine = [n("Bear In My Hand", 1), n("Beast In My Library", 6), n("Top Peeker", 1)].concat();
    let theirs = [
        n("Beast In Their Library", 6),
        n("Beast In Their Hand", 2),
        n("Beast Exiled Face Up", 1),
        n("Beast Only They Saw", 1),
        n("Beast We Both Saw", 1),
        n("Beast Face Down On Their Side", 1),
    ]
    .concat();
    let mut game = Game::new(library, vec![("Me".into(), mine), ("Them".into(), theirs)], 7, true);
    put(&mut game, "Bear In My Hand", Zone::Hand);
    put(&mut game, "Beast In Their Hand", Zone::Hand);
    put(&mut game, "Beast In Their Hand", Zone::Hand);
    put(&mut game, "Beast Exiled Face Up", Zone::Exile);
    let only_they = put(&mut game, "Beast Only They Saw", Zone::Exile);
    face_down(&mut game, only_they);
    game.card_mut(only_they).seen_by = vec![THEM];
    let both = put(&mut game, "Beast We Both Saw", Zone::Exile);
    face_down(&mut game, both);
    game.card_mut(both).seen_by = vec![THEM, ME];
    let morph = put(&mut game, "Beast Face Down On Their Side", Zone::Battlefield);
    face_down(&mut game, morph);
    game
}

#[test]
fn no_card_of_another_hand_or_of_a_library() {
    let game = game();
    let mine = board(&game, ME, None).to_string();
    assert!(mine.contains("Bear In My Hand"), "{mine}");
    assert!(!mine.contains("Beast In Their Hand"), "{mine}");
    assert!(!mine.contains("Beast In Their Library"), "{mine}");
    // nobody looks at a library, not even its owner
    assert!(!mine.contains("Beast In My Library"), "{mine}");
    let theirs = board(&game, THEM, None).to_string();
    assert!(theirs.contains("Beast In Their Hand"), "{theirs}");
    assert!(!theirs.contains("Bear In My Hand"), "{theirs}");
    assert!(!theirs.contains("Beast In My Library"), "{theirs}");
    let view = board(&game, ME, None);
    assert_eq!(view["players"][1]["hand"], 2);
    assert_eq!(view["players"][1]["hand_cards"].as_array().map(Vec::len), Some(0));
}

/// While the opening hands are chosen the others are as they were when the first hands were dealt.
#[test]
fn what_others_do_with_their_opening_hands_is_not_seen() {
    let mut game = game();
    let before = board(&game, ME, None)["players"][1].clone();
    let of = |p: &rf_engine::state::Player| Unrevealed {
        hand: p.hand.len(),
        library: p.library.len(),
        exile: p.exile.len(),
    };
    game.opening = Some(game.players.iter().map(of).collect());
    put(&mut game, "Beast In Their Library", Zone::Exile);
    let hand = game.player(THEM).hand[0];
    game.player_mut(THEM).hand.remove(0);
    game.player_mut(THEM).library.push(hand);
    assert_eq!(board(&game, ME, Some(THEM))["players"][1], before);
    assert_eq!(board(&game, ME, Some(THEM))["priority"], serde_json::Value::Null);
    assert_eq!(board(&game, THEM, None)["players"][1]["hand"], 1);
    game.opening = None;
    assert_eq!(board(&game, ME, None)["players"][1]["hand"], 1);
}

#[test]
fn face_down_cards_only_for_those_who_may_look() {
    let game = game();
    let mine = board(&game, ME, None).to_string();
    assert!(mine.contains("Beast Exiled Face Up"), "{mine}");
    assert!(!mine.contains("Beast Only They Saw"), "{mine}");
    assert!(mine.contains("Beast We Both Saw"), "{mine}");
    assert!(!mine.contains("Beast Face Down On Their Side"), "{mine}");
    let theirs = board(&game, THEM, None).to_string();
    assert!(theirs.contains("Beast Only They Saw"), "{theirs}");
    assert!(theirs.contains("Beast Face Down On Their Side"), "{theirs}");
    // a face-down permanent is a 2/2 creature without a name for whoever may not look at it
    let view = board(&game, ME, None);
    let morph = &view["players"][1]["battlefield"][0];
    assert_eq!(morph["hidden"], true);
    assert_eq!(morph["face_down"], true);
    assert_eq!(morph["now"], serde_json::json!([2, 2]));
    assert!(morph.get("img").is_none());
}

#[test]
fn the_top_of_a_library_for_whoever_may_look_at_it() {
    let mut game = game();
    let peeker = (0..game.cards.len() as u32).map(CardId).find(|id| game.card(*id).rules.name == "Top Peeker");
    let peeker = peeker.expect("in my deck");
    game.player_mut(ME).library.retain(|c| *c != peeker);
    game.battlefield.push(peeker);
    game.card_mut(peeker).zone = Zone::Battlefield;
    let view = board(&game, ME, None);
    assert_eq!(view["players"][0]["top"]["name"], "Beast In My Library");
    assert_eq!(view["players"][0]["top"]["to"], "you");
    let theirs = board(&game, THEM, None).to_string();
    assert!(!theirs.contains("Beast In My Library"), "{theirs}");
    assert_eq!(board(&game, THEM, None)["players"][0]["top"], serde_json::Value::Null);
}

#[test]
fn the_top_of_a_library_played_revealed_is_for_everybody() {
    let library = library();
    let mine = [vec![rules(&library, "Beast In My Library"); 3], vec![rules(&library, "Top Revealer")]].concat();
    let theirs = vec![rules(&library, "Beast In Their Library"); 3];
    let mut game = Game::new(library, vec![("Me".into(), mine), ("Them".into(), theirs)], 7, false);
    put(&mut game, "Top Revealer", Zone::Battlefield);
    for p in [ME, THEM] {
        let view = board(&game, p, None);
        assert_eq!(view["players"][0]["top"]["name"], "Beast In My Library");
        assert_eq!(view["players"][0]["top"]["to"], "all");
        assert!(!view.to_string().contains("Beast In Their Library"));
    }
}

#[test]
fn commanders_carry_their_tax() {
    let mut game = game();
    let library = game.library.clone();
    game.add_commanders(THEM, vec![rules(&library, "Bear In My Hand")]);
    let commander = game.player(THEM).command[0];
    game.card_mut(commander).commander_casts = 2;
    let view = board(&game, ME, None);
    let card = &view["players"][1]["command"][0];
    assert_eq!(card["name"], "Bear In My Hand");
    assert_eq!(card["tax"], 4);
}

#[test]
fn a_card_cast_converted_goes_by_its_other_side() {
    let mut game = game();
    let library = game.library.clone();
    game.add_commanders(ME, vec![rules(&library, "Bear That Stands")]);
    let id = game.player(ME).command[0];
    let converted = Way { alt: Some(0), ..Way::default() };
    let choices = vec![Choice::Pass, Choice::Cast(id), Choice::CastAs(id, converted)];
    let d = Decision { player: ME, question: Question::Priority, source: None, choices, min: 1, max: 1, about: None };
    let asked = ask(&game, &d, None);
    assert_eq!(asked["choices"][1]["way"], "Cast {3}{G}{G}");
    assert_eq!(asked["choices"][2]["way"], "Bear That Rolls {1}{G}");
    assert_eq!(asked["choices"][2]["text"], "Cast Bear That Rolls {1}{G}");
}

#[test]
fn blocks_name_no_face_down_attacker() {
    let mut game = game();
    let blocker = put(&mut game, "Beast In My Library", Zone::Battlefield);
    let morph = game.battlefield.iter().copied().find(|id| game.card(*id).controller == THEM).expect("their morph");
    game.card_mut(morph).tapped = true;
    let attack = Attack {
        attacker: game.obj(morph),
        defender: Target::Player(ME),
        band: 0,
        blocked: false,
        blockers: Vec::new(),
    };
    game.combat = Some(Combat { attacks: vec![attack], ..Combat::default() });
    let d = Decision {
        player: ME,
        question: Question::Block(blocker),
        source: None,
        choices: vec![Choice::Card(morph)],
        min: 0,
        max: 1,
        about: None,
    };
    let asked = ask(&game, &d, None);
    // what each creature could block, by number only
    assert_eq!(asked["blocks"], serde_json::json!([{ "blocker": blocker.0, "attackers": [morph.0], "most": 1 }]));
    let text = asked.to_string();
    assert!(!text.contains("Beast Face Down On Their Side"), "{text}");
    // once blocked, the attacker says by what, which everybody sees
    let o = game.obj(blocker);
    if let Some(c) = &mut game.combat {
        c.attacks[0].blockers.push(o);
    }
    let view = board(&game, ME, None);
    let attacker = &view["players"][1]["battlefield"][0];
    assert_eq!(attacker["attacking"], serde_json::json!({ "player": 0 }));
    assert_eq!(attacker["blocked_by"], serde_json::json!([blocker.0]));
    assert!(!view.to_string().contains("Beast Face Down On Their Side"));
}

/// A question that offers cards of a library: the scry of my top cards, as `ME` would be asked.
fn offering(game: &Game, player: PlayerId, question: Question, cards: &[CardId]) -> serde_json::Value {
    let choices = cards.iter().map(|id| Choice::Card(*id)).collect();
    let d = Decision { player, question, source: None, choices, min: 0, max: cards.len(), about: None };
    ask(game, &d, None)
}

#[test]
fn scry_shows_the_top_cards_only_to_the_scrying_player() {
    let game = game();
    let top: Vec<CardId> = game.player(ME).library.iter().take(2).copied().collect();
    let asked = offering(&game, ME, Question::ScryBottom, &top);
    // the scrying player sees what the cards are, as Java shows them while they choose
    for (i, id) in top.iter().enumerate() {
        assert_eq!(asked["choices"][i]["face"]["name"], "Beast In My Library");
        assert_eq!(asked["choices"][i]["face"]["id"], id.0);
        assert_eq!(asked["choices"][i]["zone"], "Library");
    }
    assert_eq!(asked["away"], "bottom");
    // nobody else does, nor does the board of the scrying player outside the question
    assert!(!board(&game, THEM, None).to_string().contains("Beast In My Library"));
    assert!(!board(&game, ME, None).to_string().contains("Beast In My Library"));
}

#[test]
fn a_search_shows_the_library_only_to_the_searcher() {
    let game = game();
    let theirs: Vec<CardId> = game.player(THEM).library.clone();
    let asked = offering(&game, THEM, Question::Find("cards to put into Hand".into()), &theirs);
    let text = asked.to_string();
    assert!(text.contains("Beast In Their Library"), "{text}");
    // the question goes to the searcher only; what I see of the game has none of it
    let mine = board(&game, ME, None).to_string();
    assert!(!mine.contains("Beast In Their Library"), "{mine}");
    // and nothing of my own library is in their question
    assert!(!text.contains("Beast In My Library"), "{text}");
}

#[test]
fn an_offered_card_face_down_stays_down() {
    let game = game();
    let exiled = game.player(THEM).exile.clone();
    // I may not look at "Beast Only They Saw", which is face down in exile
    let asked = offering(&game, ME, Question::Choose(rf_engine::decide::Wanted::Objects), &exiled);
    let text = asked.to_string();
    assert!(!text.contains("Beast Only They Saw"), "{text}");
    assert!(text.contains("Beast Exiled Face Up"), "{text}");
    // the one we both saw is shown to me
    assert!(text.contains("Beast We Both Saw"), "{text}");
}

#[test]
fn the_cards_of_their_hand_offered_to_them_only() {
    let game = game();
    let hand = game.player(THEM).hand.clone();
    let theirs = offering(&game, THEM, Question::Discard, &hand).to_string();
    assert!(theirs.contains("Beast In Their Hand"), "{theirs}");
    assert!(!board(&game, ME, None).to_string().contains("Beast In Their Hand"));
}

/// An entry made of these parts, for the turn and step that it is.
fn said(kind: Kind, parts: Vec<Part>) -> Line {
    Line { kind, parts, detail: None, item: 0, during: 0, turn: 1, phase: Phase::Main1, own: None }
}

fn person(p: PlayerId, name: &str) -> Part {
    Part::Player(p, name.to_owned())
}

fn text(t: &str) -> Part {
    Part::Text(t.to_owned())
}

/// What a person reads of an entry, as words.
fn read(entry: &serde_json::Value) -> String {
    let parts = entry["p"].as_array().cloned().unwrap_or_default();
    parts.iter().map(|p| p.as_str().or_else(|| p["p"].as_str()).or_else(|| p["c"].as_str()).unwrap_or("?")).collect()
}

#[test]
fn the_log_speaks_to_you() {
    let library = library();
    let deck = vec![rules(&library, "Beast In My Library"); 3];
    let mut game = Game::new(library, vec![("Me".into(), deck.clone()), ("Them".into(), deck)], 7, false);
    let verb = |v: &str| Part::Verb(v.to_owned());
    game.log = Some(vec![
        said(Kind::Zone, vec![person(ME, "Me"), text(" "), verb("plays"), text(" Island")]),
        said(Kind::Life, vec![person(ME, "Me"), text(" "), verb("loses"), text(" 3 life (17)")]),
        said(
            Kind::Other,
            vec![person(ME, "Me"), text(" "), verb("has"), text(" no cards in "), Part::Their(ME), text(" hand")],
        ),
        said(Kind::Damage, vec![text("Lightning Bolt deals 3 damage to "), person(ME, "Me")]),
        said(Kind::Other, vec![Part::Of(ME, "Me's".into()), text(" library is empty")]),
        said(Kind::Zone, vec![person(THEM, "Them"), text(" "), verb("plays"), text(" Island")]),
    ]);
    let mine: Vec<String> = log_entries(&game, ME, &[]).iter().map(read).collect();
    assert_eq!(
        mine,
        [
            "You play Island",
            "You lose 3 life (17)",
            "You have no cards in your hand",
            "Lightning Bolt deals 3 damage to you",
            "Your library is empty",
            "Them plays Island",
        ]
    );
    // the other player reads the same of the others, and of this player by name
    let theirs: Vec<String> = log_entries(&game, THEM, &[]).iter().map(read).collect();
    assert_eq!(theirs[0], "Me plays Island");
    assert_eq!(theirs[5], "You play Island");
    assert_eq!(theirs[2], "Me has no cards in their hand");
}

/// What only some players know is read by them, and only by them.
#[test]
fn a_private_line_is_read_by_those_it_is_for() {
    let library = library();
    let deck = vec![rules(&library, "Beast In My Library"); 3];
    let mut game = Game::new(library, vec![("Me".into(), deck.clone()), ("Them".into(), deck)], 7, false);
    let hidden = game.player(THEM).library[0];
    let mut draw = said(Kind::Draw, vec![person(THEM, "Them"), text(" "), Part::Verb("draws".into()), text(" a card")]);
    draw.own = Some(Own {
        who: vec![THEM],
        parts: vec![
            person(THEM, "Them"),
            text(" "),
            Part::Verb("draws".into()),
            text(" "),
            Part::Card(hidden, "Beast In Their Hand".into()),
        ],
    });
    game.log = Some(vec![draw]);
    let mine = serde_json::to_string(&log_entries(&game, ME, &[])).unwrap();
    assert!(mine.contains("Them draws a card") || mine.contains("draws"), "{mine}");
    assert!(!mine.contains("Beast In Their Hand"), "{mine}");
    let theirs = serde_json::to_string(&log_entries(&game, THEM, &[])).unwrap();
    assert!(theirs.contains("Beast In Their Hand"), "{theirs}");
}

#[test]
fn piles_are_named_card_by_card() {
    let game = game();
    let choices = vec![Choice::Text("[Beast In Their Hand, Bear In My Hand]".into()), Choice::Text("[]".into())];
    let d = Decision {
        player: ME,
        question: Question::Choose(rf_engine::decide::Wanted::Either),
        source: None,
        choices,
        min: 1,
        max: 1,
        about: None,
    };
    let asked = ask(&game, &d, None);
    assert_eq!(asked["choices"][0]["pile"], serde_json::json!(["Beast In Their Hand", "Bear In My Hand"]));
    assert_eq!(asked["choices"][1]["pile"], serde_json::json!([]));
}

/// The creatures that go into the left pile of Raging River are asked for as such.
#[test]
fn the_left_pile_is_asked_for_by_name() {
    let game = game();
    let d = Decision {
        player: ME,
        question: Question::Choose(rf_engine::decide::Wanted::Objects),
        source: None,
        choices: vec![Choice::Player(ME)],
        min: 0,
        max: 1,
        about: Some("Choose the left pile".into()),
    };
    assert_eq!(ask(&game, &d, None)["question"], serde_json::json!("Choose the left pile"));
    let plain = Decision { about: None, ..d };
    assert_eq!(ask(&game, &plain, None)["question"], serde_json::json!("Choose"));
}

/// A card in the log has its name and its picture, and no number of the engine.
#[test]
fn the_log_names_a_card_with_its_picture_and_no_number() {
    let library = library();
    let deck = vec![rules(&library, "Beast In My Library"); 3];
    let mut game = Game::new(library, vec![("Me".into(), deck.clone()), ("Them".into(), deck)], 7, false);
    let theirs = game.player(THEM).library.clone();
    game.player_mut(THEM).library.retain(|c| !theirs[..1].contains(c));
    game.battlefield.push(theirs[0]);
    game.card_mut(theirs[0]).zone = Zone::Battlefield;
    game.log = Some(vec![said(
        Kind::Zone,
        vec![
            person(THEM, "Them"),
            text(" "),
            Part::Verb("plays".into()),
            text(" "),
            Part::Card(theirs[0], "Beast In My Library".into()),
        ],
    )]);
    let log = log_entries(&game, ME, &[]);
    assert_eq!(read(&log[0]), "Them plays Beast In My Library");
    assert_eq!(log[0]["p"][1], serde_json::json!(" plays "));
    assert_eq!(log[0]["p"][2]["img"], "c|Beast In My Library|");
    assert!(!log[0].to_string().contains("\"id\""), "{}", log[0]);
}

#[test]
fn cards_seen_in_a_hand_only_for_those_who_saw_them() {
    let mut game = game();
    // nobody has seen anything yet
    assert_eq!(board(&game, ME, None)["players"][1]["seen"], json!([]));
    let theirs = game.player(THEM).hand.clone();
    let mine = game.player(ME).hand[0];
    // I looked at one of their cards, they looked at mine, and they looked at the other one of theirs as well
    game.card_mut(theirs[0]).known = 1;
    game.card_mut(mine).known = 2;
    let view = board(&game, ME, None);
    let seen = view["players"][1]["seen"].as_array().expect("a list");
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(seen[0]["name"], "Beast In Their Hand");
    assert_eq!(seen[0]["id"], theirs[0].0);
    // the count of the hand stays the same, and my own hand is not "seen"
    assert_eq!(view["players"][1]["hand"], 2);
    assert_eq!(view["players"][0]["seen"], json!([]));
    let view = board(&game, THEM, None);
    let seen = view["players"][0]["seen"].as_array().expect("a list");
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(seen[0]["name"], "Bear In My Hand");
    assert_eq!(view["players"][1]["seen"], json!([]));
    // it shows nothing of a library
    let top = game.player(THEM).library[0];
    game.card_mut(top).known = 1;
    assert!(!board(&game, ME, None).to_string().contains("Beast In Their Library"));
}

fn trigger(source: CardId, text: &str) -> Choice {
    Choice::Trigger { source, about: Vec::new(), amount: 0, text: text.to_owned() }
}

/// What `OrderTriggers` shows `player`, for these triggers.
fn ordering(game: &Game, player: PlayerId, question: Question, list: Vec<Choice>) -> serde_json::Value {
    let n = list.len();
    ask(game, &Decision { player, question, source: None, choices: list, min: n, max: n, about: None }, None)
}

#[test]
fn triggers_that_are_the_same_ability_need_no_order() {
    let mut game = game();
    let a = put(&mut game, "Beast In My Library", Zone::Battlefield);
    let b = put(&mut game, "Beast In My Library", Zone::Battlefield);
    let c = put(&mut game, "Top Peeker", Zone::Battlefield);
    let same = |list| ordering(&game, ME, Question::OrderTriggers, list)["same"].clone();
    let t = "Draw a card.";
    assert_eq!(same(vec![trigger(a, t), trigger(b, t), trigger(a, t)]), true);
    // another text, or another card, is another trigger
    assert_eq!(same(vec![trigger(a, t), trigger(b, "Scry 1.")]), false);
    assert_eq!(same(vec![trigger(a, t), trigger(c, t)]), false);
    // one alone is nothing to order
    assert_eq!(same(vec![trigger(a, t)]), false);
    // copies are told apart by their targets
    let copies = ordering(&game, ME, Question::OrderCopies, vec![Choice::Card(a), Choice::Card(b)]);
    assert_eq!(copies["same"], false);
}

#[test]
fn hidden_triggers_are_never_known_to_be_the_same() {
    let game = game();
    // the face-down permanent of theirs, twice: I may not know that they are one card, nor what they do
    let morph = game.battlefield.iter().copied().find(|id| game.card(*id).controller == THEM).expect("the morph");
    let t = "Draw a card.";
    let view = ordering(&game, ME, Question::OrderTriggers, vec![trigger(morph, t), trigger(morph, t)]);
    assert_eq!(view["same"], false);
    let text = view.to_string();
    assert!(!text.contains("Beast Face Down On Their Side"));
    assert!(!text.contains(t), "what a hidden card does is not told");
    for c in view["choices"].as_array().expect("choices") {
        assert_eq!(c["face"]["hidden"], true);
        assert!(c["what"].is_null());
    }
}

#[test]
fn what_the_replacement_effects_say_comes_with_their_cards() {
    let mut game = game();
    let a = put(&mut game, "Top Peeker", Zone::Battlefield);
    let list = vec![
        Choice::Replacement { source: a, text: "If damage would be dealt, prevent it.".to_owned() },
        Choice::Replacement { source: a, text: "If it would die, exile it instead.".to_owned() },
    ];
    let view = ordering(&game, ME, Question::Replacement, list);
    assert_eq!(view["asks"], "Replacement");
    assert_eq!(view["choices"][1]["what"], "If it would die, exile it instead");
    assert_eq!(view["choices"][1]["face"]["name"], "Top Peeker");
    assert!(view.get("same").is_none());
}

#[test]
fn the_event_a_replacement_is_about_is_told_and_a_hidden_card_is_not_named() {
    let mut game = game();
    let a = put(&mut game, "Top Peeker", Zone::Battlefield);
    let list = vec![Choice::Replacement { source: a, text: "If it would die, exile it instead.".to_owned() }];
    let decision = |about: &str| Decision {
        player: ME,
        question: Question::Replacement,
        source: None,
        choices: list.clone(),
        min: 1,
        max: 1,
        about: Some(about.to_owned()),
    };
    let told = ask(&game, &decision("Grizzly Bears would be dealt 5 damage"), None);
    assert_eq!(told["about"], "Grizzly Bears would be dealt 5 damage");
    // what the engine words for a card nobody may see is only "a card", and that is all the window gets
    let hidden = ask(&game, &decision("a card would be put into your hand"), None);
    assert_eq!(hidden["about"], "a card would be put into your hand");
    assert!(!hidden.to_string().contains("Grizzly"));
    // no words, no line
    let mut none = decision("");
    none.about = None;
    assert!(ask(&game, &none, None).get("about").is_none());
}

/// Answers as little as it can, and keeps what the window gets with each "may" question.
struct Watches(Rc<RefCell<Vec<(PlayerId, serde_json::Value)>>>);

impl Agent for Watches {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        if matches!(d.question, Question::May(_)) {
            self.0.borrow_mut().push((game.active, ask(game, d, None)["board"]["resolving"].clone()));
        }
        (0..d.min).collect()
    }
}

/// Whoever is asked whether to use a triggered ability sees whose ability it is and the card that it is about, unless
/// that card is hidden from them: what somebody else drew stays unknown.
#[test]
fn a_trigger_shows_what_it_is_about_only_to_those_who_may_know() {
    let library = library();
    let n = |name: &str, k: usize| vec![rules(&library, name); k];
    let mine = [n("Beast In My Library", 6), n("Draw Watcher", 1)].concat();
    let players = vec![("Me".into(), mine), ("Them".into(), n("Beast In Their Library", 6))];
    let mut game = Game::new(library.clone(), players, 7, true);
    put(&mut game, "Draw Watcher", Zone::Battlefield);
    (game.turn, game.phase, game.active) = (1, Phase::Cleanup, THEM);
    let seen = Rc::default();
    let agent = || Box::new(Watches(Rc::clone(&seen))) as Box<dyn Agent>;
    let _ = game.resume(&mut [agent(), agent()], 3);
    let seen = seen.borrow();
    let of = |p: PlayerId| &seen.iter().find(|(active, _)| *active == p).expect("somebody drew").1;
    assert_eq!(of(ME)["card"]["name"], "Draw Watcher");
    assert_eq!(of(ME)["about"]["name"], "Beast In My Library");
    assert_eq!(of(THEM)["card"]["name"], "Draw Watcher");
    assert_eq!(of(THEM)["about"], json!(null));
    assert!(!of(THEM).to_string().contains("Beast In Their Library"));
}

#[test]
fn commander_damage_says_whose_commander_dealt_it() {
    let mut game = game();
    let by = [ME, THEM].map(|p| (0..game.cards.len() as u32).map(CardId).find(|id| game.card(*id).owner == p).unwrap());
    // theirs hit me, and mine hit them, also while somebody else controls it
    game.card_mut(by[0]).controller = THEM;
    game.player_mut(ME).commander_damage.push((by[1], 6));
    game.player_mut(THEM).commander_damage.push((by[0], 14));
    let view = board(&game, ME, None);
    let damage = |p: usize| view["players"][p]["commander_damage"][0].clone();
    assert_eq!((&damage(0)["by"], &damage(0)["n"]), (&json!(1), &json!(6)));
    assert_eq!((&damage(1)["by"], &damage(1)["n"]), (&json!(0), &json!(14)));
}

/// An effect is no card: the window gets what it does and the art of what made it, but not what is face down.
#[test]
fn an_effect_comes_with_its_words_and_the_art_of_its_maker() {
    let mut game = game();
    let bear = game.player(ME).hand[0];
    let morph = game.battlefield[0];
    let words = "Bears can't be blocked.";
    for maker in [bear, morph] {
        let rules = CardRules { name: "An Effect".into(), says: vec![words.into()], ..CardRules::default() };
        let id = game.place(Arc::new(rules), ME, Zone::Command);
        let from = game.snap(maker);
        game.card_mut(id).effect_of = Some(from);
    }
    for who in [ME, THEM] {
        let view = board(&game, who, None);
        let me = view["players"].as_array().expect("players").iter().find(|p| p["id"] == json!(ME.0)).expect("me");
        let [known, hidden] = [0, 1].map(|n| &me["command"][n]);
        assert_eq!((&known["effect"], &known["says"]), (&json!(true), &json!([words])), "{known}");
        assert_eq!((&known["img"], &known["art"]), (&json!(null), &json!("a|Bear In My Hand|")), "{known}");
        assert_eq!((&hidden["img"], &hidden["art"]), (&json!(null), &json!(null)), "{hidden}");
    }
}
