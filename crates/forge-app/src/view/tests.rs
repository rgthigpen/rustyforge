//! The window never gets what its player may not know.

use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::compile::compile;
use forge_cards::db::{CardDb, Entry};
use forge_cards::script::RawCard;
use forge_cards::types::{TypeLine, TypeLists};
use forge_engine::library::Library;
use forge_engine::rules::{CardRules, Face, Zone};
use forge_engine::state::CardId;
use forge_engine::{Game, PlayerId};

use forge_engine::decide::Choice;
use forge_engine::state::{Attack, Combat, Target};
use forge_engine::{Decision, Question};

use super::{ask, board};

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
    // the log is written for everybody
    game.log = Some(vec![
        "Them takes Beast In Their Hand into the hand".to_owned(),
        "Me draws a card".to_owned(),
        "Beast Face Down On Their Side is turned face up".to_owned(),
    ]);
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
    assert!(mine.contains("Me draws a card"), "{mine}");
    let theirs = board(&game, THEM, None).to_string();
    assert!(theirs.contains("Beast In Their Hand"), "{theirs}");
    assert!(!theirs.contains("Bear In My Hand"), "{theirs}");
    assert!(!theirs.contains("Beast In My Library"), "{theirs}");
    let view = board(&game, ME, None);
    assert_eq!(view["players"][1]["hand"], 2);
    assert_eq!(view["players"][1]["hand_cards"].as_array().map(Vec::len), Some(0));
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
