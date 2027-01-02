//! Claude's advice on a deck, against a stand-in: what is sent, how the answer is held to the app's rules, and what is
//! said when none comes. Nothing here asks the real API.

#[path = "support/mod.rs"]
mod support;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rf_app::builder::Draft;
use rf_app::claude::advice::{advise, promises};
use rf_app::claude::api::{Talk, Trouble};
use rf_app::claude::{self, Access};
use rf_app::decks::Line;
use rf_app::formats::Kind;
use rf_app::world::World;
use serde_json::{Value, json};

// --- the stand-in ---

#[derive(Default)]
struct Stand {
    script: Mutex<VecDeque<Result<Value, Trouble>>>,
    requests: Mutex<Vec<Value>>,
}

impl Talk for Stand {
    fn send(&self, body: &Value, _: Duration) -> Result<Value, Trouble> {
        self.requests.lock().unwrap().push(body.clone());
        self.script.lock().unwrap().pop_front().unwrap_or(Err(Trouble::Key))
    }
}

fn stand(script: Vec<Result<Value, Trouble>>) -> (Arc<Stand>, Access) {
    let stand = Arc::new(Stand { script: Mutex::new(script.into()), ..Stand::default() });
    let access = Access { talk: stand.clone(), model: claude::MODEL.to_owned(), dollars: None };
    (stand, access)
}

impl Stand {
    /// The text of the last message of one request.
    fn told(&self, n: usize) -> String {
        let requests = self.requests.lock().unwrap();
        let messages = requests[n]["messages"].as_array().unwrap();
        messages.last().unwrap()["content"][0]["text"].as_str().unwrap().to_owned()
    }

    fn asked(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

fn message(stop: &str, text: &str) -> Value {
    json!({ "stop_reason": stop, "content": [{ "type": "text", "text": text }] })
}

fn said(keep: bool, says: &[&str], changes: Vec<Value>) -> Result<Value, Trouble> {
    Ok(message("end_turn", &json!({ "keep": keep, "says": says, "changes": changes }).to_string()))
}

fn first(changes: Vec<Value>) -> Result<Value, Trouble> {
    said(false, &["A fine start."], changes)
}

fn keep() -> Result<Value, Trouble> {
    said(true, &[], Vec::new())
}

fn cards(list: &[(&str, usize, &str)]) -> Vec<Value> {
    list.iter().map(|(name, count, place)| json!({ "name": name, "count": count, "place": place })).collect()
}

fn change(out: &[(&str, usize, &str)], into: &[(&str, usize, &str)]) -> Value {
    json!({ "title": "Better cards", "why": "They do more here.", "out": cards(out), "in": cards(into) })
}

// --- decks ---

fn lines(list: &[(usize, &str)]) -> Vec<Line> {
    list.iter().map(|(n, name)| Line::new(*n, name)).collect()
}

fn burn() -> Draft {
    let mut d = Draft::new(Kind::Duel, "Modern");
    d.name = "Zorglub".to_owned();
    d.id = Some("own:Modern/Zorglub.dck".to_owned());
    d.meta = vec![("Description".to_owned(), "Quibblish notes".to_owned())];
    d.main = lines(&[
        (36, "Mountain"),
        (4, "Lightning Bolt"),
        (4, "Shock"),
        (4, "Goblin Guide"),
        (4, "Monastery Swiftspear"),
        (4, "Lava Spike"),
        (4, "Rift Bolt"),
    ]);
    d
}

fn goblins() -> Draft {
    let mut d = Draft::new(Kind::Commander, "");
    d.commander = lines(&[(1, "Krenko, Mob Boss")]);
    d.main = lines(&[(99, "Mountain")]);
    d
}

/// Asks, and holds the answer to the promises.
fn ask(world: &World, draft: &Draft, script: Vec<Result<Value, Trouble>>) -> (Result<Value, String>, Arc<Stand>) {
    let (stand, access) = stand(script);
    let result = advise(world, world.index(), &access, draft);
    if let Ok(answer) = &result {
        promises(world, world.index(), draft, answer).unwrap_or_else(|e| panic!("{e}: {answer}"));
    }
    (result, stand)
}

/// The cards that go out or come in, over all changes.
fn total(answer: &Value, key: &str) -> Vec<(String, u64)> {
    let mut all: Vec<(String, u64)> = Vec::new();
    for c in answer["changes"].as_array().unwrap() {
        for e in c[key].as_array().unwrap() {
            all.push((e["name"].as_str().unwrap().to_owned(), e["count"].as_u64().unwrap()));
        }
    }
    all.sort();
    all
}

fn of(list: &[(&str, u64)]) -> Vec<(String, u64)> {
    list.iter().map(|(n, c)| ((*n).to_owned(), *c)).collect()
}

// --- tests ---

#[test]
fn a_good_answer_comes_out_as_promised_and_the_name_is_never_sent() {
    let Some(w) = support::world() else { return };
    let swap = change(
        &[("shock", 4, "main"), ("Mountain", 2, "main"), ("mountain", 1, "main")],
        &[("SKEWER THE CRITICS", 4, "main"), ("urza\u{2019}s tower", 3, "main")],
    );
    let (result, stand) = ask(&w, &burn(), vec![first(vec![swap]), keep()]);
    let answer = result.unwrap();
    assert_eq!(answer["says"], json!(["A fine start."]));
    assert_eq!(total(&answer, "out"), of(&[("Mountain", 3), ("Shock", 4)]));
    assert_eq!(total(&answer, "in"), of(&[("Skewer the Critics", 4), ("Urza's Tower", 3)]));
    assert_eq!(answer["cards"]["Urza's Tower"]["name"], "Urza's Tower");
    assert_eq!(stand.asked(), 2);
    let all = serde_json::to_string(&*stand.requests.lock().unwrap()).unwrap();
    for secret in ["Zorglub", "zorglub", "Quibblish"] {
        assert!(!all.contains(secret), "{secret}");
    }
    let opening = stand.told(0);
    assert!(opening.contains("the Modern format") && opening.contains("has 60 cards and needs 60"), "{opening}");
    assert!(opening.contains("4 Lightning Bolt") && opening.contains("Lightning Bolt {R} | Instant | "), "{opening}");
    let checking = stand.told(1);
    assert!(
        checking.contains("Skewer the Critics {2}{R} | Sorcery") && checking.contains("nothing wrong"),
        "{checking}"
    );
    let requests = stand.requests.lock().unwrap();
    let turn = &requests[1]["messages"][1];
    assert!(turn["role"] == "assistant" && turn["content"][0]["text"].as_str().unwrap().contains("SKEWER THE CRITICS"));
    assert_eq!(requests[0]["output_config"]["effort"], "medium");
    assert!(requests[0].get("thinking").is_none() && requests[0].get("temperature").is_none());
}

#[test]
fn faces_are_names_too() {
    let Some(w) = support::world() else { return };
    let mut draft = burn();
    draft.format = "Legacy".to_owned();
    let swap = change(&[("Shock", 2, "main")], &[("insectile aberration", 1, "main"), ("Ice", 1, "main")]);
    let answer = ask(&w, &draft, vec![first(vec![swap]), keep()]).0.unwrap();
    assert_eq!(total(&answer, "in"), of(&[("Delver of Secrets", 1), ("Fire // Ice", 1)]));
    // and the page is told of a line that has only one
    draft.main.push(Line::new(1, "Fire"));
    let gone = change(&[("Fire // Ice", 1, "main")], &[]);
    let answer = ask(&w, &draft, vec![first(vec![gone]), keep()]).0.unwrap();
    assert_eq!(total(&answer, "out"), of(&[("Fire // Ice", 1)]));
    assert_eq!(answer["cards"]["Fire // Ice"]["also"], json!(["Fire"]));
}

#[test]
fn each_wrong_card_is_named_and_left_out_when_it_comes_again() {
    let Some(w) = support::world() else { return };
    let unplayable = w.index().items.iter().find(|i| !i.playable).map(|i| i.name.clone());
    let good = ("Skewer the Critics", 4, "main");
    let mut wrong: Vec<(&str, usize, &str)> = vec![
        ("Blorptastic Wyrm", 4, "main"),
        ("Black Lotus", 4, "main"),
        ("Lightning Bolt", 4, "main"),
        ("Krenko, Mob Boss", 1, "commander"),
    ];
    if let Some(name) = &unplayable {
        wrong.push((name, 4, "main"));
    }
    for bad in wrong {
        let swap = change(&[("Shock", 4, "main")], &[good]);
        let extra = change(&[("Lava Spike", bad.1, "main")], &[bad]);
        let answers = vec![first(vec![swap.clone(), extra.clone()]), first(vec![swap, extra])];
        let (result, stand) = ask(&w, &burn(), answers);
        let answer = result.unwrap();
        assert!(stand.told(1).contains("found this wrong") && stand.told(1).contains(bad.0), "{}", stand.told(1));
        assert_eq!(total(&answer, "in"), of(&[("Skewer the Critics", 4)]), "{bad:?}: {answer}");
        // what lost its cards takes none out: the deck keeps its size
        assert_eq!(total(&answer, "out"), of(&[("Shock", 4)]), "{bad:?}: {answer}");
    }
    // more out than there are
    let swap = change(&[("Shock", 9, "main"), ("Opt", 1, "main")], &[("Skewer the Critics", 4, "main")]);
    let (result, stand) = ask(&w, &burn(), vec![first(vec![swap.clone()]), first(vec![swap])]);
    assert!(stand.told(1).contains("only 4 Shock") && stand.told(1).contains("only 0 Opt"), "{}", stand.told(1));
    assert_eq!(total(&result.unwrap(), "out"), of(&[("Shock", 4)]));
    // a fifth copy is left out, the others come
    let swap = change(&[("Shock", 2, "main")], &[("Lightning Bolt", 2, "main")]);
    let mut draft = burn();
    draft.main[1].count = 3;
    draft.main[0].count = 37;
    let answer = ask(&w, &draft, vec![first(vec![swap]), keep()]).0.unwrap();
    assert_eq!(total(&answer, "in"), of(&[("Lightning Bolt", 1)]));
    assert_eq!(total(&answer, "out"), of(&[("Shock", 1)]));
}

#[test]
fn a_correction_is_taken_and_nothing_left_is_said() {
    let Some(w) = support::world() else { return };
    let bad = change(&[("Shock", 4, "main")], &[("Black Lotus", 4, "main")]);
    let fixed = change(&[("Shock", 4, "main")], &[("Skewer the Critics", 4, "main")]);
    let answer = ask(&w, &burn(), vec![first(vec![bad.clone()]), said(false, &["Corrected."], vec![fixed])]).0.unwrap();
    assert_eq!(answer["says"], json!(["Corrected."]));
    assert_eq!(total(&answer, "in"), of(&[("Skewer the Critics", 4)]));
    for second in [first(vec![bad.clone()]), keep(), Err(Trouble::Key)] {
        let result = ask(&w, &burn(), vec![first(vec![bad.clone()]), second]).0;
        assert_eq!(result.unwrap_err(), "Claude's advice didn't fit this deck.");
    }
}

#[test]
fn the_words_are_written_anew_when_something_is_left_out() {
    let Some(w) = support::world() else { return };
    let titled = |title: &str, mut c: Value| {
        c["title"] = json!(title);
        c
    };
    let good = change(&[("Shock", 4, "main")], &[("Skewer the Critics", 4, "main")]);
    let bad = change(&[("Lava Spike", 4, "main")], &[("Black Lotus", 4, "main")]);
    let both = || said(false, &["The Lotus is fast."], vec![good.clone(), bad.clone()]);
    let words = |changes| said(false, &["Skewer hits hard."], changes);
    let (result, stand) = ask(&w, &burn(), vec![both(), both(), words(vec![titled("More burn", good.clone())])]);
    let answer = result.unwrap();
    assert_eq!((&answer["says"], &answer["changes"][0]["title"]), (&json!(["Skewer hits hard."]), &json!("More burn")));
    assert!(stand.told(2).contains("Out: 4 Shock (main). In: 4 Skewer the Critics (main)."), "{}", stand.told(2));
    assert!(!stand.told(2).contains("Lotus"), "{}", stand.told(2));
    // words for other changes, or none: the old ones stay
    for third in [words(vec![good.clone(), bad.clone()]), keep(), Err(Trouble::Busy(None)), Err(Trouble::Key)] {
        let answer = ask(&w, &burn(), vec![both(), both(), third]).0.unwrap();
        assert_eq!(answer["says"], json!(["The Lotus is fast."]));
        assert_eq!(total(&answer, "in"), of(&[("Skewer the Critics", 4)]));
    }
    // and nothing more is asked when all of it fits
    let (_, stand) = ask(&w, &burn(), vec![first(vec![good]), keep()]);
    assert_eq!(stand.asked(), 2);
}

#[test]
fn the_first_answer_stands_if_the_second_request_fails() {
    let Some(w) = support::world() else { return };
    let swap = change(&[("Shock", 4, "main")], &[("Skewer the Critics", 4, "main")]);
    let seconds = [
        Err(Trouble::Credit),
        Ok(message("refusal", "")),
        Ok(message("max_tokens", "{")),
        Ok(message("end_turn", "what?")),
    ];
    for second in seconds {
        let answer = ask(&w, &burn(), vec![first(vec![swap.clone()]), second]).0.unwrap();
        assert_eq!(total(&answer, "in"), of(&[("Skewer the Critics", 4)]));
    }
}

#[test]
fn every_trouble_has_its_sentence() {
    let Some(w) = support::world() else { return };
    let cases = [
        (Err(Trouble::Key), "The key for Claude was refused.", 1),
        (Err(Trouble::Credit), "There is no credit left for Claude.", 1),
        (Err(Trouble::Busy(None)), "Claude is busy.", 3),
        (Err(Trouble::Offline), "Claude can't be reached.", 3),
        (Err(Trouble::Late), "Claude took too long.", 3),
        (Err(Trouble::Bad("x".to_owned())), "Claude didn't understand the question.", 1),
        (Ok(message("refusal", "")), "Claude declined to answer.", 1),
        (Ok(message("max_tokens", "{")), "Claude's answer was cut off.", 1),
        (Ok(message("end_turn", "{}")), "Claude's answer couldn't be read.", 1),
    ];
    std::thread::scope(|s| {
        for (answer, sentence, tries) in &cases {
            let w = &w;
            s.spawn(move || {
                let (result, stand) = ask(w, &burn(), vec![answer.clone(); *tries]);
                assert_eq!(result.unwrap_err(), *sentence);
                assert_eq!(stand.asked(), *tries, "{sentence}");
            });
        }
    });
}

#[test]
fn a_short_deck_and_an_empty_one_are_filled() {
    let Some(w) = support::world() else { return };
    let mut short = burn();
    short.main.truncate(3);
    let fill = change(&[], &[("Mountain", 12, "main"), ("Skewer the Critics", 4, "main")]);
    let (result, stand) = ask(&w, &short, vec![first(vec![fill.clone()]), keep()]);
    assert_eq!(total(&result.unwrap(), "in"), of(&[("Mountain", 12), ("Skewer the Critics", 4)]));
    assert!(stand.told(0).contains("has 44 cards and needs 60"), "{}", stand.told(0));
    // more is needed than it gave: it is told, and what it gave is kept
    let little = change(&[], &[("Skewer the Critics", 4, "main")]);
    let (result, stand) = ask(&w, &short, vec![first(vec![little]), keep()]);
    assert!(stand.told(1).contains("48 cards; it should have 60"), "{}", stand.told(1));
    assert_eq!(total(&result.unwrap(), "in"), of(&[("Skewer the Critics", 4)]));

    let empty = Draft::new(Kind::Duel, "Modern");
    let all = change(&[], &[("Mountain", 56, "main"), ("Lightning Bolt", 4, "main")]);
    let (result, stand) = ask(&w, &empty, vec![first(vec![all]), keep()]);
    assert!(stand.told(0).contains("The deck is empty."));
    assert_eq!(total(&result.unwrap(), "in"), of(&[("Lightning Bolt", 4), ("Mountain", 56)]));
    // nothing to change in a deck that is fine
    let answer = ask(&w, &burn(), vec![said(false, &["It is fine."], Vec::new()), keep()]).0.unwrap();
    assert_eq!(answer["changes"], json!([]));
}

#[test]
fn a_commander_deck_keeps_its_size_and_its_commander() {
    let Some(w) = support::world() else { return };
    let swap = change(&[("Mountain", 2, "main")], &[("Sol Ring", 1, "main"), ("Mana Crypt", 1, "main")]);
    let leader = change(&[("Krenko, Mob Boss", 1, "commander")], &[("Purphoros, God of the Forge", 1, "commander")]);
    let (result, stand) = ask(&w, &goblins(), vec![first(vec![swap, leader]), keep()]);
    let answer = result.unwrap();
    assert!(stand.told(0).contains("The commander's colors: R.") && stand.told(0).contains("bracket"));
    assert!(stand.told(1).contains("Mana Crypt") && stand.told(1).contains("commander stays"), "{}", stand.told(1));
    assert_eq!(total(&answer, "in"), of(&[("Sol Ring", 1)]));
    assert_eq!(total(&answer, "out"), of(&[("Mountain", 1)]));
    // two of a card in a deck of one of each, and more cards than the deck takes
    let many = change(&[("Mountain", 1, "main")], &[("Sol Ring", 2, "main"), ("Skullclamp", 1, "main")]);
    let answer = ask(&w, &goblins(), vec![first(vec![many]), keep()]).0.unwrap();
    assert_eq!(total(&answer, "in").iter().map(|(_, n)| n).sum::<u64>(), 1, "{answer}");
}

#[test]
fn a_commander_may_be_suggested_where_there_is_none() {
    let Some(w) = support::world() else { return };
    let mut draft = goblins();
    draft.commander.clear();
    let lead = change(&[], &[("Krenko, Mob Boss", 1, "commander")]);
    let (result, stand) = ask(&w, &draft, vec![first(vec![lead]), keep()]);
    assert!(stand.told(0).contains("There is no commander yet."));
    assert_eq!(total(&result.unwrap(), "in"), of(&[("Krenko, Mob Boss", 1)]));
    // one that can't lead is left out, and so is a card that only its colors would have allowed
    let instant = change(&[], &[("Lightning Bolt", 1, "commander")]);
    let other = change(&[("Mountain", 1, "main")], &[("Sol Ring", 1, "main")]);
    let answer = ask(&w, &draft, vec![first(vec![instant, other]), keep()]).0.unwrap();
    assert_eq!(total(&answer, "in"), of(&[("Sol Ring", 1)]));
    // a commander of other colors would make the deck's cards wrong
    let blue = change(&[], &[("Talrand, Sky Summoner", 1, "commander")]);
    let result = ask(&w, &draft, vec![first(vec![blue]), keep()]).0;
    assert_eq!(result.unwrap_err(), "Claude's advice didn't fit this deck.");
}

#[test]
fn nothing_is_cut_however_much_it_is() {
    let Some(w) = support::world() else { return };
    let names = ["Skullclamp", "Sol Ring", "Goblin Chieftain", "Goblin Warchief", "Impact Tremors", "Goblin Matron"];
    let six: Vec<Value> = names.iter().map(|n| change(&[("Mountain", 1, "main")], &[(n, 1, "main")])).collect();
    let mut six = six;
    let text = "This sentence is one of very many. ".repeat(200).trim_end().to_owned();
    six[0]["title"] = json!(text);
    six[0]["why"] = json!(text);
    let says = vec![text.as_str(); 9];
    let (result, stand) = ask(&w, &goblins(), vec![said(false, &says, six), keep()]);
    let answer = result.unwrap();
    assert_eq!(answer["changes"].as_array().unwrap().len(), 6);
    assert_eq!((&answer["changes"][0]["title"], &answer["changes"][0]["why"]), (&json!(text), &json!(text)));
    assert_eq!(answer["says"], json!(says));
    assert_eq!(stand.asked(), 2);
}

#[test]
fn pools_and_cubes_get_no_advice() {
    let Some(w) = support::world() else { return };
    for (limited, cube) in [(true, false), (false, true)] {
        let draft = Draft { limited, cube, ..burn() };
        let (result, stand) = ask(&w, &draft, Vec::new());
        assert!(result.is_err());
        assert_eq!(stand.asked(), 0);
    }
}
