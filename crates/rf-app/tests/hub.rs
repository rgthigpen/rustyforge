//! The draft and sealed screens' side: an event goes from its first pick to its three rounds, is kept in every state,
//! and the matches between computers are played in the background. They need Forge's `res` folder (`FORGE_RES`, else the
//! checkout next to this one); without it they pass without checking anything.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use rf_app::builder::Draft;
use rf_app::limited::Limited;
use rf_app::limited::events;
use rf_app::limited::hub::{self, Hub};
use rf_app::limited::rounds::ROUNDS;
use rf_app::world::World;
use serde_json::Value;

fn limited() -> Option<Arc<Limited>> {
    static L: OnceLock<Option<Arc<Limited>>> = OnceLock::new();
    L.get_or_init(|| {
        let res = std::env::var_os("FORGE_RES").map(PathBuf::from).unwrap_or_else(|| {
            let above = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors();
            above.map(|d| d.join("forge/forge-gui/res")).find(|p| p.is_dir()).unwrap_or_default()
        });
        if !res.join("cardsfolder").is_dir() {
            eprintln!("no Forge res at {}: nothing checked", res.display());
            return None;
        }
        let world = Arc::new(World::load(&res).expect("Forge's cards"));
        let l = Limited::load(world, &res);
        // the person's own cubes are not read here, whatever is in the home folder
        l.set_cubes_dir(std::env::temp_dir().join("rustyforge-hub-tests-no-cubes"));
        Some(Arc::new(l))
    })
    .clone()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rustyforge-hub-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("folder");
    dir
}

fn hub_in(dir: &Path, told: Arc<AtomicUsize>) -> Option<Arc<Hub>> {
    let l = limited()?;
    Some(Hub::new(
        l,
        dir.to_owned(),
        Box::new(move || {
            told.fetch_add(1, Ordering::SeqCst);
        }),
    ))
}

fn draft_of(view: &Value) -> Draft {
    serde_json::from_value(view["draft"].clone()).expect("a deck being built")
}

/// A sealed event for `pod` players with the deck the computers would build: ready for rounds.
fn sealed_ready(hub: &Arc<Hub>, pod: usize) -> Value {
    let view = hub.start(false, "set:BLB", None, pod, 7).expect("sealed");
    assert_eq!(view["phase"], "build");
    let id = view["id"].as_str().expect("an id").to_owned();
    let deck = hub.suggest(&id).expect("a deck");
    let count: usize = deck.main.iter().map(|l| l.count).sum();
    assert!(count >= hub::MIN_DECK, "{count} cards");
    hub.ready(&id, &deck).expect("ready")
}

#[test]
fn a_draft_is_kept_at_every_pick_and_goes_to_the_rounds() {
    let dir = scratch("draft");
    let Some(hub) = hub_in(&dir, Arc::default()) else { return };
    let mut view = hub.start(true, "set:BLB", None, 4, 11).expect("a draft");
    let id = view["id"].as_str().expect("an id").to_owned();
    let mut picks = 0;
    while view["phase"] == "draft" {
        let pack = view["pack"].as_array().expect("a pack");
        assert!(!pack.is_empty());
        assert_eq!(view["picks"].as_array().map(Vec::len), Some(picks));
        // kept as it is now: taking it up again shows the same
        let again = hub.open(&id).expect("kept");
        assert_eq!(again["pack"], view["pack"]);
        assert_eq!(again["pick"], view["pick"]);
        // the last card of a pack, then the first, then any
        let at = [pack.len() - 1, 0, pack.len() / 2][picks % 3];
        let coming: Vec<Value> = view["coming"].as_array().expect("what comes").clone();
        view = hub.pick(&id, at).expect("a pick");
        // the pictures that are fetched early are those of the next pack
        if view["phase"] == "draft" {
            let next = view["pack"].as_array().expect("a pack");
            assert!(next.iter().all(|c| coming.contains(&c["img"])), "pick {picks}: the next pack was not foreseen");
        }
        picks += 1;
    }
    assert_eq!(picks, 42, "three packs of 14");
    assert_eq!(view["phase"], "build");
    // the deck: the pool is 42 cards, nothing in the deck yet
    let built = hub.build(&id).expect("the deck");
    let d = draft_of(&built);
    assert!(d.limited && d.main.is_empty());
    assert_eq!(d.side.iter().map(|l| l.count).sum::<usize>(), 42);
    // a deck of fewer than 40 cards is not ready; more is fine, and lands are free
    let mut deck = hub.suggest(&id).expect("a deck");
    let mut short = deck.clone();
    short.main.truncate(2);
    assert!(hub.ready(&id, &short).is_err());
    deck.main.push(rf_app::decks::Line::new(30, "Mountain"));
    let kept = hub.save_deck(&id, &deck);
    assert!(kept.is_ok());
    let rebuilt = draft_of(&hub.build(&id).expect("again"));
    assert_eq!(rebuilt.main.iter().map(|l| l.count).sum::<usize>(), deck.main.iter().map(|l| l.count).sum::<usize>());
    // the cards left out stay in the pool
    let pool_after = rebuilt.side.iter().map(|l| l.count).sum::<usize>();
    let pool_before = d.side.iter().map(|l| l.count).sum::<usize>();
    let taken = rebuilt.main.iter().filter(|l| l.name != "Mountain").map(|l| l.count).sum::<usize>();
    assert!(pool_after + taken >= pool_before - 1, "{pool_after} + {taken} of {pool_before}");
    let rounds = hub.ready(&id, &deck).expect("ready");
    assert_eq!(rounds["phase"], "rounds");
    assert_eq!(rounds["round"], 1);
    assert_eq!(rounds["seats"].as_array().map(Vec::len), Some(4));
    assert_eq!(hub.open(&id).expect("open")["phase"], "rounds");
    hub.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_event_is_kept_in_every_state() {
    let dir = scratch("states");
    let Some(hub) = hub_in(&dir, Arc::default()) else { return };
    let draft = hub.start(true, "set:BLB", None, 3, 5).expect("a draft");
    let sealed = hub.start(false, "set:BLB", None, 3, 5).expect("sealed");
    // a draft not over, a sealed pool with no deck, and (after Ready) one with rounds: all are listed as open
    let ready = {
        let id = sealed["id"].as_str().expect("id").to_owned();
        let deck = hub.suggest(&id).expect("deck");
        hub.ready(&id, &deck).expect("ready")
    };
    hub.stop();
    let home = hub.home();
    let open = home["events"].as_array().expect("events");
    assert_eq!(open.len(), 2, "{open:?}");
    let phases: Vec<&str> = open.iter().filter_map(|e| e["phase"].as_str()).collect();
    assert!(phases.contains(&"draft") && phases.contains(&"rounds"), "{phases:?}");
    for e in events::list(&dir) {
        let ev = events::load(&dir, &e.id).expect("loads");
        ev.save(&dir).expect("saves again");
        assert_eq!(events::load(&dir, &e.id).expect("again").seats.len(), ev.seats.len());
    }
    assert_eq!(hub.open(draft["id"].as_str().expect("id")).expect("open")["phase"], "draft");
    assert_eq!(hub.open(ready["id"].as_str().expect("id")).expect("open")["phase"], "rounds");
    let _ = std::fs::remove_dir_all(&dir);
}

// the Commander tab lists what says that it is a Commander draft
#[test]
fn the_start_says_which_sets_are_drafted_for_commander() {
    let dir = scratch("commander-tab");
    let Some(hub) = hub_in(&dir, Arc::default()) else { return };
    let home = hub.home();
    let products = home["products"].as_array().expect("products");
    let mut sets: Vec<&str> = products
        .iter()
        .filter(|p| p["commander"] == true && p["draft"] == true)
        .filter_map(|p| p["id"].as_str())
        .collect();
    sets.sort_unstable();
    assert_eq!(sets, ["set:CLB", "set:CMM", "set:CMR", "set:MBC"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_result_of_a_match_reaches_the_event_and_the_rounds_go_on() {
    let dir = scratch("result");
    let told = Arc::new(AtomicUsize::new(0));
    let Some(hub) = hub_in(&dir, Arc::clone(&told)) else { return };
    // two players: the person plays the other one all three rounds
    let view = sealed_ready(&hub, 2);
    hub.stop();
    let id = view["id"].as_str().expect("id").to_owned();
    assert_eq!(view["mine"]["foe"], 1);
    assert_eq!(view["allDone"], false);
    assert!(hub.next_round(&id).is_err(), "the round is not over");
    for round in 0..ROUNDS {
        let setup = hub.match_setup(&id).expect("a match");
        assert_eq!((setup.round, setup.pairing), (round, 0));
        assert!(setup.you.1.main.iter().map(|l| l.count).sum::<usize>() >= 40);
        hub.record(&id, round, 0, [2, round as u8 % 2]).expect("recorded");
        let view = hub.rounds(&id).expect("rounds");
        assert_eq!(view["mine"]["done"], true);
        assert_eq!(view["mine"]["wins"][0], 2);
        assert_eq!(view["allDone"], true);
        if round + 1 < ROUNDS {
            assert!(hub.match_setup(&id).is_err(), "played");
            let next = hub.next_round(&id).expect("next round");
            assert_eq!(next["round"], round + 2);
        } else {
            assert_eq!(view["over"], true);
            assert!(hub.next_round(&id).is_err());
        }
    }
    let end = hub.rounds(&id).expect("rounds");
    let first = &end["standings"][0];
    assert_eq!((first["name"].as_str(), first["won"].as_u64()), (Some("You"), Some(3)));
    assert!(told.load(Ordering::SeqCst) >= 3);
    // an event that is over is not offered to go on with
    assert!(hub.home()["events"].as_array().is_some_and(Vec::is_empty));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Between two games the deck is laid out anew from the pool, for this match only: the event keeps its own.
#[test]
fn a_sideboarded_deck_is_for_its_match_and_the_event_keeps_its_own() {
    let dir = scratch("sideboard");
    let Some(hub) = hub_in(&dir, Arc::default()) else { return };
    let view = sealed_ready(&hub, 2);
    let id = view["id"].as_str().expect("id").to_owned();
    let main = |d: &Draft| d.main.iter().map(|l| (l.name.clone(), l.count)).collect::<Vec<_>>();
    let own = draft_of(&hub.build(&id).expect("the event's deck"));
    let played = hub.match_setup(&id).expect("a match").you.1;
    // the screen has the deck as it was played last, and the rest of the pool beside it
    let mut draft = draft_of(&hub.sideboard(&id, &played).expect("the screen"));
    assert_eq!((main(&draft), draft.side.len()), (main(&own), own.side.len()));
    // a card of the pool comes in
    let mut card = draft.side[0].clone();
    card.count = 1;
    draft.main.push(card.clone());
    let deck = hub.sideboarded(&id, &draft, &played.name).expect("a deck");
    assert_eq!((deck.main_count(), &deck.name), (played.main_count() + 1, &played.name));
    let again = draft_of(&hub.sideboard(&id, &deck).expect("the screen again"));
    assert_eq!(again.main.iter().map(|l| l.count).sum::<usize>(), deck.main_count());
    assert!(again.main.iter().any(|l| l.name == card.name));
    // neither a card of nobody's nor a deck that is too small
    let mut foreign = draft.clone();
    foreign.main[0].name = "Black Lotus".into();
    assert!(hub.sideboarded(&id, &foreign, "").is_err());
    draft.main.truncate(1);
    assert!(hub.sideboarded(&id, &draft, "").is_err());
    // and the next match begins with the event's own deck
    assert_eq!(main(&draft_of(&hub.build(&id).expect("the event's deck"))), main(&own));
    assert_eq!(hub.match_setup(&id).expect("a match").you.1.main, played.main);
    hub.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn computers_play_the_other_matches_of_a_small_pod_in_the_background() {
    let Some(l) = limited() else { return };
    let dir = scratch("sim");
    let told = Arc::new(AtomicUsize::new(0));
    let hub = Hub::new(l, dir.clone(), {
        let told = Arc::clone(&told);
        Box::new(move || {
            told.fetch_add(1, Ordering::SeqCst);
        })
    });
    // four players: the person plays one, two computers play each other
    let view = sealed_ready(&hub, 4);
    let id = view["id"].as_str().expect("id").to_owned();
    assert_eq!(view["waiting"], 1);
    let started = Instant::now();
    let mut waiting = 1;
    while waiting > 0 && started.elapsed() < Duration::from_secs(300) {
        std::thread::sleep(Duration::from_millis(200));
        waiting = hub.rounds(&id).expect("rounds")["waiting"].as_u64().unwrap_or(1);
    }
    eprintln!("the computers' match took {:?}", started.elapsed());
    assert_eq!(waiting, 0, "the match between computers was played");
    let view = hub.rounds(&id).expect("rounds");
    let round = view["rounds"][0]["matches"].as_array().expect("matches");
    let played = round.iter().find(|m| m["a"] != 0 && m["b"] != 0).expect("a match between computers");
    assert_eq!(played["done"], true);
    let wins = [played["wins"][0].as_u64().unwrap_or(0), played["wins"][1].as_u64().unwrap_or(0)];
    assert!(wins.contains(&2) && wins[0] != wins[1], "{wins:?}");
    assert!(told.load(Ordering::SeqCst) >= 1, "the window is told");
    hub.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn matches_that_the_app_was_closed_on_go_on_when_the_event_is_opened_again() {
    let Some(l) = limited() else { return };
    let dir = scratch("again");
    let closed = Hub::new(Arc::clone(&l), dir.clone(), Box::new(|| {}));
    closed.stop();
    let view = sealed_ready(&closed, 4);
    let id = view["id"].as_str().expect("id").to_owned();
    assert_eq!(view["waiting"], 1);
    let hub = Hub::new(l, dir.clone(), Box::new(|| {}));
    hub.open(&id).expect("the event");
    let started = Instant::now();
    while hub.rounds(&id).expect("rounds")["waiting"] != 0 {
        assert!(started.elapsed() < Duration::from_secs(300), "the match was not played");
        std::thread::sleep(Duration::from_millis(100));
    }
    hub.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_mix_opens_the_chosen_set_in_each_round_for_everybody() {
    let dir = scratch("mix");
    let Some(hub) = hub_in(&dir, Arc::default()) else { return };
    let set = |c: &str| Some(c.to_owned());
    let mut view = hub.start(true, "mix", Some(&[set("BLB"), set("ISD"), None]), 8, 5).expect("a mix");
    assert_eq!(view["name"], "BLB \u{b7} ISD \u{b7} ?");
    let id = view["id"].as_str().expect("an id").to_owned();
    let total = view["total"].as_u64().expect("a total");
    let mut sets: [std::collections::BTreeSet<String>; 3] = Default::default();
    let mut picks = 0;
    while view["phase"] == "draft" {
        assert_eq!(view["total"], total, "pick {picks}");
        let round = view["round"].as_u64().expect("a round") as usize;
        for c in view["pack"].as_array().expect("a pack") {
            sets[round - 1].insert(c["set"].as_str().unwrap_or_default().to_owned());
        }
        view = hub.pick(&id, 0).expect("a pick");
        picks += 1;
    }
    assert_eq!(picks, total);
    assert!(sets[0].contains("BLB") && sets[1].contains("ISD"), "{sets:?}");
    assert!(!sets[2].contains("BLB") && !sets[2].contains("ISD"), "{sets:?}");
    assert!(sets.iter().all(|s| s.len() <= 3), "one set a round, with its special sheets: {sets:?}");
    let deck = hub.suggest(&id).expect("a deck");
    assert_eq!(deck.main.iter().map(|l| l.count).sum::<usize>(), 40);

    // the same set all along is that set; six packs of sealed; a set that does not exist
    let same = hub.start(false, "mix", Some(&vec![set("BLB"); 6]), 2, 5).expect("sealed");
    assert_eq!(same["name"], "Bloomburrow");
    let any = hub.start(false, "mix", Some(&vec![None; 6]), 2, 5).expect("sealed");
    assert_eq!(any["name"], "Random");
    assert!(hub.start(true, "mix", Some(&[set("NOPE"), None, None]), 2, 5).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "plays a whole match of the AI against itself"]
fn a_match_between_computers_is_played() {
    let Some(l) = limited() else { return };
    let sealed = l
        .start_sealed(
            &l.product("set:BLB").expect("BLB"),
            &vec![rf_app::limited::products::PackSource::Set("BLB".into()); 6],
            2,
            true,
            3,
        )
        .expect("sealed");
    let stop = AtomicBool::new(false);
    let started = Instant::now();
    let wins =
        hub::simulate(&l.world, ["Ada", "Ben"], [&sealed.opponents[0].deck, &sealed.opponents[1].deck], 9, &stop)
            .expect("a match");
    eprintln!("{wins:?} in {:?}", started.elapsed());
    assert!(wins.contains(&2));
}

/// A Commander draft for `pod` drafters, picked to its end, the person leading with the first card that may.
fn commander_ready(hub: &Arc<Hub>, pod: usize) -> Value {
    let mut view = hub.start(true, "set:CMM", None, pod, 5).expect("a draft");
    let id = view["id"].as_str().expect("an id").to_owned();
    assert_eq!(view["phase"], "draft");
    assert!(view["commander"]["free"].is_null() || view["commander"]["free"]["name"].is_string());
    let mut picked = 0;
    let mut crowned = false;
    while view["phase"] == "draft" {
        // two cards from a pack each time it comes
        assert_eq!(
            view["twice"],
            view["pick"].as_u64().unwrap_or(0) % 2 == 1 && view["pack"].as_array().map_or(0, Vec::len) > 1
        );
        if !crowned
            && let Some(first) = view["commander"]["leads"].as_array().and_then(|l| l.first()).and_then(Value::as_str)
        {
            let first = first.to_owned();
            view = hub.lead(&id, &first, None).expect("a crown");
            assert_eq!(view["commander"]["lead"][0]["name"], first.as_str());
            crowned = true;
        }
        view = hub.pick(&id, 0).expect("a pick");
        picked += 1;
    }
    assert_eq!(picked, 3 * 20, "three packs of twenty");
    assert_eq!(view["phase"], "build");
    view
}

#[test]
fn a_commander_draft_goes_from_the_first_pick_through_three_rounds_at_tables() {
    let dir = scratch("cmd");
    let Some(hub) = hub_in(&dir, Arc::new(AtomicUsize::new(0))) else { return };
    let built = commander_ready(&hub, 8);
    let id = built["id"].as_str().expect("id").to_owned();
    // the deck: the commander chosen in the draft is in the slots, and the computer builds round it
    let data = hub.build(&id).expect("the pool");
    assert_eq!(data["commander"], true);
    let mine = draft_of(&data);
    assert!(mine.main.is_empty());
    let deck = hub.suggest(&id).expect("a deck");
    assert!(!deck.commander.is_empty() && deck.commander.len() <= 2);
    let checked = hub.check(&id, &deck).expect("a check");
    assert_eq!(checked["lead"]["problem"], Value::Null, "{checked}");
    assert!(checked["lead"]["outside"].as_array().is_some_and(Vec::is_empty));
    // a deck without a commander is not ready, and one that is has its first round at two tables of four
    let mut none = deck.clone();
    none.commander.clear();
    assert!(hub.ready(&id, &none).is_err());
    let view = hub.ready(&id, &deck).expect("ready");
    assert_eq!(view["pods"], true);
    assert_eq!(view["round"], 1);
    assert_eq!(view["rounds"][0]["tables"].as_array().map(Vec::len), Some(2));
    assert_eq!(view["rounds"][0]["tables"][0]["seats"].as_array().map(Vec::len), Some(4));
    assert_eq!(view["waiting"], 1);
    assert_eq!(hub.open(&id).expect("open")["phase"], "rounds");
    for round in 0..ROUNDS {
        // the person's table: the person wins
        let setup = hub.table_setup(&id).expect("a table");
        assert_eq!(setup.players.len(), 4);
        assert_eq!(setup.players[0].0, "You");
        assert!(!setup.players[0].1.commander.is_empty());
        hub.record_table(&id, setup.round, setup.table, &[3, 0, 1, 2]).expect("a result");
        // the other table is played by the computers
        let started = Instant::now();
        while hub.rounds(&id).expect("rounds")["waiting"] != 0 && started.elapsed() < Duration::from_secs(600) {
            std::thread::sleep(Duration::from_millis(200));
        }
        let view = hub.rounds(&id).expect("rounds");
        assert_eq!(view["waiting"], 0, "the computers' table was played");
        assert_eq!(view["allDone"], true);
        let other = view["rounds"][round]["tables"]
            .as_array()
            .expect("tables")
            .iter()
            .find(|t| t["seats"].as_array().is_some_and(|s| !s.iter().any(|x| x == 0)))
            .expect("a table without the person")
            .clone();
        let points: u64 = other["points"].as_array().expect("points").iter().filter_map(Value::as_u64).sum();
        assert!(points <= 6, "a game of four gives at most 0 + 1 + 2 + 3: {other}");
        if round + 1 < ROUNDS {
            let next = hub.next_round(&id).expect("the next round");
            assert_eq!(next["round"].as_u64(), Some(round as u64 + 2));
            // everybody is reseated by points: the person won, so they sit at the first table
            assert_eq!(next["rounds"][round + 1]["tables"][0]["seats"][0], 0);
        } else {
            assert_eq!(view["over"], true);
        }
    }
    hub.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
