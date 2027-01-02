//! Claude as a computer player, against stand-ins: whole games, what is sent, every trouble, leaving the game while it
//! thinks, taking back, and the real sender against a server on this computer. Only the ignored test at the end asks
//! the real API.

#[path = "support/mod.rs"]
mod support;

use std::collections::{HashSet, VecDeque};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use regex::Regex;
use rf_app::claude::api::{Https, Talk, Trouble};
use rf_app::claude::seat::{ClaudeSeat, Wiring};
use rf_app::claude::{self, Access, words};
use rf_app::decks::Deck;
use rf_app::formats::Kind;
use rf_app::online::runner::{Entry, Person, Plan, Who, play};
use rf_app::online::table::{Seated, Table};
use rf_app::seat::{Answer, Ctl, Line, Over, Reply};
use rf_app::setup::{self, Settings};
use rf_app::stops::GameStops;
use rf_app::undo::{Kept, Undo};
use rf_app::world::World;
use rf_engine::agents::Simple;
use rf_engine::decide::Then;
use rf_engine::log::Part;
use rf_engine::rules::Zone;
use rf_engine::state::CardId;
use rf_engine::{Agent, Choice, Decision, Game, PlayerId, Question};
use serde_json::{Value, json};

// --- stand-ins ---

/// What the stand-in does at one request; with nothing more in its script it answers at random.
#[derive(Clone)]
enum Do {
    Trouble(Trouble),
    /// A message with this `stop_reason` and text.
    Say(&'static str, String),
    /// A number that is no choice.
    Wrong,
    /// An answer that fits, with this note.
    Right(&'static str),
}

#[derive(Default)]
struct Stand {
    state: Mutex<u64>,
    script: Mutex<VecDeque<Do>>,
    requests: Mutex<Vec<Value>>,
    /// Sometimes there is no answer, or a wrong one.
    rough: bool,
    /// Every answer has this many tokens.
    tokens: u64,
}

/// The text of the last message of a request.
fn last_text(request: &Value) -> &str {
    let messages = request["messages"].as_array().expect("messages");
    messages.last().and_then(|m| m["content"][0]["text"].as_str()).expect("a text")
}

fn message(reason: &str, text: &str, tokens: u64) -> Value {
    json!({
        "stop_reason": reason,
        "content": [{ "type": "thinking", "thinking": "", "signature": "s" }, { "type": "text", "text": text }],
        "usage": { "input_tokens": 100, "output_tokens": tokens },
    })
}

impl Stand {
    fn new(seed: u64) -> Arc<Self> {
        Arc::new(Self { state: Mutex::new(seed | 1), ..Self::default() })
    }

    fn rough(seed: u64) -> Arc<Self> {
        Arc::new(Self { state: Mutex::new(seed | 1), rough: true, ..Self::default() })
    }

    fn scripted(script: impl IntoIterator<Item = Do>) -> Arc<Self> {
        let stand = Self::new(5);
        stand.script.lock().unwrap().extend(script);
        stand
    }

    fn calls(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    fn below(&self, n: usize) -> usize {
        let mut x = self.state.lock().unwrap();
        *x ^= *x << 13;
        *x ^= *x >> 7;
        *x ^= *x << 17;
        (*x >> 11) as usize % n.max(1)
    }

    /// An answer that the question allows, from its words alone.
    fn answer(&self, text: &str, note: &str) -> String {
        let mut picks: Vec<u64> = Vec::new();
        let mut blocks = Vec::new();
        let blockers = Regex::new(r"Blocker (\d+): .*; may block attackers ([\d, ]+) \(at most (\d+)").unwrap();
        let range = Regex::new(r"Pick from (\d+) to (\d+) of these").unwrap();
        for c in blockers.captures_iter(text) {
            if self.below(2) == 0 {
                let may: Vec<u64> = c[2].split(", ").map(|a| a.parse().unwrap()).collect();
                let blocker: u64 = c[1].parse().unwrap();
                blocks.push(json!({ "blocker": blocker, "attacker": may[self.below(may.len())] }));
            }
        }
        if let Some(c) = range.captures(text) {
            let (min, max): (usize, usize) = (c[1].parse().unwrap(), c[2].parse().unwrap());
            let after = &text[c.get(0).unwrap().end()..];
            let line = Regex::new(r"(?m)^(\d+): .*?(?:\(\d+ the same; the others are ([\d, ]+)\))?$").unwrap();
            let mut numbers: Vec<u64> = Vec::new();
            for c in line.captures_iter(after) {
                numbers.push(c[1].parse().unwrap());
                if let Some(more) = c.get(2) {
                    numbers.extend(more.as_str().split(", ").map(|n| n.parse::<u64>().unwrap()));
                }
            }
            let most = max.min(numbers.len());
            // often as many as may be: attacks end games
            let count = if self.below(2) == 0 { most } else { min + self.below(most.saturating_sub(min) + 1) };
            // with priority mostly something is done
            if max == 1 && min == 1 && numbers.len() > 1 && self.below(4) > 0 {
                numbers.remove(0);
            }
            for _ in 0..count.min(numbers.len()) {
                picks.push(numbers.remove(self.below(numbers.len())));
            }
        }
        json!({ "picks": picks, "blocks": blocks, "note": note }).to_string()
    }
}

impl Talk for Stand {
    fn send(&self, body: &Value, _most: Duration) -> Result<Value, Trouble> {
        self.requests.lock().unwrap().push(body.clone());
        // after a complaint the question is still the one before it
        let users = body["messages"].as_array().expect("messages").iter().rev().filter(|m| m["role"] == "user");
        let question = users.filter_map(|m| m["content"][0]["text"].as_str()).find(|t| !t.starts_with("That does not"));
        let text = question.expect("a question").to_owned();
        let next = self.script.lock().unwrap().pop_front();
        let tokens = if self.tokens == 0 { 10 } else { self.tokens };
        let wrong = json!({ "picks": [99_999], "blocks": [{ "blocker": 99, "attacker": 99 }], "note": "" }).to_string();
        match next {
            Some(Do::Trouble(t)) => Err(t),
            Some(Do::Say(reason, said)) => Ok(message(reason, &said, tokens)),
            Some(Do::Wrong) => Ok(message("end_turn", &wrong, tokens)),
            Some(Do::Right(note)) => Ok(message("end_turn", &self.answer(&text, note), tokens)),
            None if self.rough && self.below(100) < 8 => match self.below(5) {
                0 => Err(Trouble::Bad("no".into())),
                1 => Ok(message("refusal", "", tokens)),
                2 => Ok(message("max_tokens", "{", tokens)),
                _ => Ok(message("end_turn", &wrong, tokens)),
            },
            None => Ok(message("end_turn", &self.answer(&text, ""), tokens)),
        }
    }
}

/// Answers when it is let go.
#[derive(Default)]
struct Stuck {
    asked: AtomicBool,
    done: AtomicBool,
}

impl Talk for Stuck {
    fn send(&self, _: &Value, _: Duration) -> Result<Value, Trouble> {
        self.asked.store(true, Ordering::SeqCst);
        while !self.done.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(Trouble::Offline)
    }
}

fn access(talk: Arc<dyn Talk>, dollars: Option<f64>) -> Arc<Access> {
    Arc::new(Access { talk, model: claude::MODEL.to_owned(), dollars })
}

fn world() -> Option<Arc<World>> {
    let world = support::world();
    if world.is_none() {
        eprintln!("no cards here");
    }
    world
}

/// On a thread with the stack that a game needs.
fn big<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> std::thread::JoinHandle<T> {
    std::thread::Builder::new().stack_size(64 << 20).spawn(work).expect("a thread")
}

// --- whole games ---

fn plan(entries: Vec<Entry>, kind: Kind, seed: i64, claude: Arc<Access>, stop: Arc<AtomicBool>) -> Plan {
    let live = Arc::new(Mutex::new(Settings { pace: "at once".into(), ..Settings::default() }));
    Plan {
        kind,
        entries,
        seed,
        online: false,
        planning: false,
        planechase: false.into(),
        live,
        stop,
        spy: None,
        key: None,
        mulligan: None,
        puzzle: None,
        claude: Some(claude),
        open_lists: seed % 2 == 0,
    }
}

#[test]
fn whole_games_with_claude_seats_finish() {
    let Some(world) = world() else { return };
    for (kind, names, seed) in [
        (Kind::Duel, vec!["A", "B"], 1),
        (Kind::Duel, vec!["A", "B"], 2),
        (Kind::Commander, vec!["A", "B", "C", "D"], 3),
    ] {
        let stand = Stand::rough(seed as u64 * 977);
        let entries = names
            .iter()
            .enumerate()
            .map(|(i, n)| Entry {
                name: (*n).to_owned(),
                deck: support::deck(&world, kind, seed * 100 + i as i64),
                who: Who::Computer(claude::NAME.to_owned()),
            })
            .collect();
        let stop = Arc::new(AtomicBool::new(false));
        let plan = plan(entries, kind, seed, access(stand.clone(), None), stop.clone());
        let w = Arc::clone(&world);
        let began = Instant::now();
        let game = big(move || play(&w, plan).map(|f| f.map(|f| f.text)));
        while !game.is_finished() && began.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let late = !game.is_finished();
        stop.store(late, Ordering::SeqCst);
        let result = game.join().expect("no panic").expect("a game");
        assert!(!late, "{kind:?} {seed} did not end, {} requests", stand.calls());
        let text = result.expect("it ended by itself");
        eprintln!("{kind:?} {seed}: {text} {} requests in {:?}", stand.calls(), began.elapsed());
        assert!(!text.starts_with("The game cannot go on"), "{text}");
        assert!(stand.calls() > 10);
    }
}

// --- what is sent ---

/// The names a card goes by.
fn names_of(game: &Game, id: CardId) -> Vec<String> {
    let c = game.card(id);
    let faces = c.whole.faces.iter().map(|f| f.name.clone());
    [c.whole.name.clone(), c.rules.name.clone(), c.printed.name.clone()].into_iter().chain(faces).collect()
}

/// What a seat has seen, by what is true in the game.
fn see(game: &Game, me: PlayerId, seen: &mut HashSet<String>) {
    let shown = game.shown_to(me);
    for i in 0..game.cards.len() {
        let id = CardId(i as u32);
        let c = game.card(id);
        let down = c.face.is_down() || c.rules.name.is_empty();
        let sh = shown.binary_search(&id).is_ok();
        let known = match c.zone {
            Zone::Hand => c.owner == me || sh || game.knows_card(me, id),
            Zone::Library => sh || game.knows_card(me, id),
            Zone::Exile => !down || sh,
            Zone::Battlefield | Zone::Stack | Zone::PhasedOut => !down || c.controller == me || sh,
            Zone::Graveyard | Zone::Command => true,
            _ => false,
        };
        if known {
            seen.extend(names_of(game, id));
        }
    }
    for entry in game.log.iter().flatten() {
        for part in entry.parts_for(me) {
            if let Part::Card(_, name) = part {
                seen.insert(name.clone());
            }
        }
    }
}

/// The rules text as the requests give it.
fn one_line(oracle: &str) -> String {
    oracle.replace("\\n", " / ").replace('\n', " / ")
}

/// A Claude seat whose every request is checked against the game.
struct Checked {
    inner: ClaudeSeat,
    me: PlayerId,
    stand: Arc<Stand>,
    world: Arc<World>,
    /// The cards of the other decks and not of this one.
    theirs: Vec<String>,
    seen: HashSet<String>,
    checked: usize,
    fixed: Option<String>,
    bad: Arc<Mutex<Vec<String>>>,
}

const REAL_NAMES: [&str; 4] = ["Qorvathe", "Melisande", "Thaddeus", "Wilhelmina"];
const DECK_NAME: &str = "Zyzzyva Secret Pile";

impl Checked {
    fn check(&mut self, game: &Game) {
        see(game, self.me, &mut self.seen);
        let requests = self.stand.requests.lock().unwrap().clone();
        for request in &requests[self.checked..] {
            let mut bad = Vec::new();
            let mut keys: Vec<&str> = request.as_object().unwrap().keys().map(String::as_str).collect();
            keys.sort_unstable();
            if keys != ["max_tokens", "messages", "model", "output_config", "system"] {
                bad.push(format!("fields {keys:?}"));
            }
            let wanted = json!({ "effort": "medium", "format": { "type": "json_schema", "schema": words::schema() } });
            if request["output_config"] != wanted || request["max_tokens"] != 16_000 {
                bad.push("not the settings".into());
            }
            let system = &request["system"];
            if system[0] != json!({ "type": "text", "text": words::PRIMER })
                || system[1]["cache_control"] != json!({ "type": "ephemeral", "ttl": "1h" })
            {
                bad.push("not the system blocks".into());
            }
            let fixed = system[1]["text"].as_str().unwrap();
            if self.fixed.get_or_insert_with(|| fixed.to_owned()) != fixed {
                bad.push("what never changes has changed".into());
            }
            let all = request.to_string();
            for name in REAL_NAMES.iter().chain([&DECK_NAME]) {
                if all.contains(name) {
                    bad.push(format!("{name} is said: {all}"));
                }
            }
            let messages = request["messages"].as_array().unwrap();
            let marked = messages.iter().filter(|m| m["content"][0]["cache_control"].is_object());
            if marked.count() != 1 || !messages.last().unwrap()["content"][0]["cache_control"].is_object() {
                bad.push("the marks for the cache".into());
            }
            let users = messages.iter().filter(|m| m["role"] == "user");
            let mut text: String = users.filter_map(|m| m["content"][0]["text"].as_str()).collect();
            text.push_str(fixed);
            // what cards that were seen say may name other cards
            for name in &self.seen {
                if let Ok(rules) = self.world.library.find(name) {
                    for face in std::iter::once(&*rules).chain(rules.faces.iter().map(|f| &**f)) {
                        if !face.oracle.is_empty() {
                            text = text.replace(&one_line(&face.oracle), " ");
                        }
                    }
                }
            }
            for i in 0..game.cards.len() {
                let c = game.card(CardId(i as u32));
                if self.seen.contains(&c.rules.name) && !c.rules.oracle.is_empty() {
                    text = text.replace(&one_line(&c.rules.oracle), " ");
                }
            }
            let mut known: Vec<&String> = self.seen.iter().filter(|n| !n.is_empty()).collect();
            known.sort_by_key(|n| std::cmp::Reverse(n.len()));
            for name in known {
                text = text.replace(name.as_str(), " ");
            }
            for name in &self.theirs {
                // short single words are words of the game as well
                if (name.contains(' ') || name.len() >= 9)
                    && !self.seen.contains(name)
                    && Regex::new(&format!(r"\b{}\b", regex::escape(name))).unwrap().is_match(&text)
                {
                    bad.push(format!("{name} was not seen and is in: {}", last_text(request)));
                }
            }
            self.bad.lock().unwrap().extend(bad);
        }
        self.checked = requests.len();
    }
}

impl Agent for Checked {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        see(game, self.me, &mut self.seen);
        // what is offered is shown to who chooses
        for c in &d.choices {
            if let Choice::Card(id) = c
                && d.player == self.me
            {
                self.seen.extend(names_of(game, *id));
            }
        }
        let answer = self.inner.decide(game, d);
        self.check(game);
        assert!(d.allows(&answer), "{d:?} {answer:?}");
        answer
    }

    fn ahead(&mut self, game: &Game, d: &Decision, before: usize) {
        self.inner.ahead(game, d, before);
    }

    fn has_priority(&mut self, game: &Game, player: PlayerId, choices: &[Choice]) -> bool {
        see(game, self.me, &mut self.seen);
        self.inner.has_priority(game, player, choices)
    }

    fn settled(&mut self, game: &Game, d: &Decision, answer: &[usize]) {
        see(game, self.me, &mut self.seen);
        self.inner.settled(game, d, answer);
    }

    fn refused(&mut self, game: &Game, why: &rf_engine::decide::Refusal) -> Then {
        self.inner.refused(game, why)
    }
}

/// A game and the table and journal for its seats.
struct Setting {
    game: Game,
    players: Vec<(String, Deck)>,
    table: Arc<Table>,
    undo: Arc<Undo>,
    arts: rf_app::view::Arts,
    spent: Arc<Mutex<f64>>,
    stop: Arc<AtomicBool>,
}

fn setting(world: &World, kind: Kind, names: &[&str], seed: i64, persons: Vec<Option<Seated>>) -> Setting {
    let players: Vec<(String, Deck)> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let mut deck = support::deck(world, kind, seed * 100 + i as i64);
            deck.name = format!("{DECK_NAME} {i}");
            ((*n).to_owned(), deck)
        })
        .collect();
    let mut game = setup::game(&world.library, kind, players.clone(), &world.cards, seed, true, false).expect("a game");
    game.mulligan = Default::default();
    let arts = rf_app::view::arts(&game, players.iter().map(|(_, d)| d));
    let seats = names.iter().map(|n| (*n).to_owned()).collect();
    let persons = if persons.is_empty() { names.iter().map(|_| None).collect() } else { persons };
    let table = Arc::new(Table::local(seats, persons, &arts));
    table.seats_claude();
    Setting { game, players, table, undo: Arc::default(), arts, spent: Arc::default(), stop: Arc::default() }
}

impl Setting {
    fn seat(&self, me: u8, access: Arc<Access>, open: bool) -> ClaudeSeat {
        ClaudeSeat::new(Wiring {
            access,
            me: PlayerId(me),
            decks: self.players.clone(),
            open,
            table: Arc::clone(&self.table),
            undo: Arc::clone(&self.undo),
            stop: Arc::clone(&self.stop),
            arts: Arc::clone(&self.arts),
            spent: Arc::clone(&self.spent),
            helper: Box::new(Simple::default()),
        })
    }

    /// Why the built-in AI stands in for this seat, if it does.
    fn note(&self, seat: u8) -> Option<String> {
        let said = self.table.claude_said(&self.game).expect("Claude sits here");
        let stepped = said["steppedIn"].as_array().unwrap();
        stepped.iter().find(|s| s[0] == seat).and_then(|s| s[1].as_str()).map(str::to_owned)
    }
}

#[test]
fn what_is_sent_holds_nothing_hidden() {
    let Some(world) = world() else { return };
    big(move || hidden(&world)).join().expect("nothing hidden is sent");
}

fn hidden(world: &Arc<World>) {
    let mut total = 0;
    for (kind, seats, seed, turns) in
        [(Kind::Duel, 2, 11, 30), (Kind::Duel, 2, 12, 30), (Kind::Duel, 2, 13, 30), (Kind::Commander, 4, 14, 24)]
    {
        let setting = setting(world, kind, &REAL_NAMES[..seats], seed, Vec::new());
        let bad: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut stands = Vec::new();
        let mut agents: Vec<Box<dyn Agent>> = Vec::new();
        let cards = |i: usize| -> HashSet<String> {
            let d = &setting.players[i].1;
            d.main.iter().chain(&d.commander).map(|l| l.name.clone()).collect()
        };
        for i in 0..seats {
            let stand = Stand::new(seed as u64 * 31 + i as u64);
            stands.push(stand.clone());
            let mine = cards(i);
            let theirs = (0..seats).filter(|k| *k != i).flat_map(cards).filter(|n| !mine.contains(n)).collect();
            agents.push(Box::new(Checked {
                inner: setting.seat(i as u8, access(stand.clone(), None), false),
                me: PlayerId(i as u8),
                stand,
                world: Arc::clone(world),
                theirs,
                seen: HashSet::new(),
                checked: 0,
                fixed: None,
                bad: Arc::clone(&bad),
            }));
        }
        let mut game = setting.game;
        let _ = game.play(&mut agents, turns);
        let calls: usize = stands.iter().map(|s| s.calls()).sum();
        eprintln!("{kind:?} {seed}: turn {}, {calls} requests", game.turn);
        total += calls;
        let bad = bad.lock().unwrap();
        assert!(bad.is_empty(), "{} problems, first:\n{}", bad.len(), bad[0]);
    }
    assert!(total > 100);
}

// --- troubles ---

fn may() -> Decision {
    Decision {
        player: PlayerId(0),
        question: Question::May("do it".into()),
        source: None,
        choices: vec![Choice::Yes, Choice::No],
        min: 1,
        max: 1,
        about: None,
    }
}

/// Asks one seat one question after the other.
struct Asked<'a> {
    setting: &'a Setting,
    seat: ClaudeSeat,
}

impl Asked<'_> {
    /// The note at the seat after one more question.
    fn ask(&mut self) -> Option<String> {
        let d = may();
        let answer = self.seat.decide(&self.setting.game, &d);
        assert!(d.allows(&answer), "{answer:?}");
        self.setting.note(0)
    }
}

#[test]
fn every_trouble_lets_the_built_in_ai_step_in_and_claude_goes_on() {
    let Some(world) = world() else { return };
    let setting = setting(&world, Kind::Duel, &REAL_NAMES[..2], 21, Vec::new());
    let run = |stand: &Arc<Stand>, dollars: Option<f64>| Asked {
        setting: &setting,
        seat: setting.seat(0, access(stand.clone(), dollars), false),
    };
    // trouble that passes is tried three times
    for trouble in [Trouble::Offline, Trouble::Late, Trouble::Busy(Some(Duration::from_secs(1)))] {
        let stand = Stand::scripted(vec![Do::Trouble(trouble.clone()); 3]);
        let mut seat = run(&stand, None);
        assert_eq!(seat.ask().as_deref(), Some(trouble.text()));
        assert_eq!(stand.calls(), 3);
        assert_eq!(seat.ask(), None, "Claude goes on");
        assert_eq!(stand.calls(), 4);
    }
    let stand = Stand::scripted([Do::Trouble(Trouble::Offline)]);
    assert_eq!(run(&stand, None).ask(), None);
    assert_eq!(stand.calls(), 2);
    // a key or an account that does not work: tried again at every tenth decision
    for trouble in [Trouble::Key, Trouble::Credit] {
        let stand = Stand::scripted([Do::Trouble(trouble.clone())]);
        let mut seat = run(&stand, None);
        for k in 0..10 {
            assert_eq!(seat.ask().as_deref(), Some(trouble.text()), "decision {k}");
            assert_eq!(stand.calls(), 1);
        }
        assert_eq!(seat.ask(), None);
        assert_eq!(stand.calls(), 2);
    }
    // no answer, each said in its words and not tried again
    let say = |reason, text: &str| Do::Say(reason, text.to_owned());
    for (what, note) in [
        (Do::Trouble(Trouble::Bad("x".into())), "Claude didn't understand the question."),
        (say("refusal", ""), "Claude declined to answer."),
        (say("max_tokens", "{"), "Claude's answer was cut off."),
        (say("schema_enforcement_failed", "{}"), "Claude's answer couldn't be read."),
        (say("end_turn", "I take the first."), "Claude's answer couldn't be read."),
    ] {
        let stand = Stand::scripted([what]);
        let mut seat = run(&stand, None);
        assert_eq!(seat.ask().as_deref(), Some(note));
        assert_eq!(stand.calls(), 1);
        assert_eq!(seat.ask(), None);
    }
    // a wrong answer is said to be wrong once
    let stand = Stand::scripted([Do::Wrong, Do::Right("")]);
    assert_eq!(run(&stand, None).ask(), None);
    assert_eq!(stand.calls(), 2);
    {
        let requests = stand.requests.lock().unwrap();
        let messages = requests[1]["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(messages[1]["content"][0]["type"], "thinking");
        assert!(last_text(&requests[1]).starts_with("That does not fit"));
    }
    let stand = Stand::scripted([Do::Wrong, Do::Wrong]);
    let mut seat = run(&stand, None);
    assert_eq!(seat.ask().as_deref(), Some("Claude's answer didn't fit."));
    assert_eq!(stand.calls(), 2);
    assert_eq!(seat.ask(), None);
    // the limit of the game
    let stand = Arc::new(Stand { tokens: 1_000_000, state: Mutex::new(3), ..Stand::default() });
    let mut seat = run(&stand, Some(1.0));
    assert_eq!(seat.ask(), None);
    for _ in 0..3 {
        assert_eq!(seat.ask().as_deref(), Some("The limit for this game is reached."));
    }
    assert_eq!(stand.calls(), 1);
    // which all seats of the game have together
    let mut other = setting.seat(1, access(stand.clone(), Some(1.0)), false);
    let d = Decision { player: PlayerId(1), ..may() };
    assert!(d.allows(&other.decide(&setting.game, &d)));
    assert_eq!(setting.note(1).as_deref(), Some("The limit for this game is reached."));
    assert_eq!(stand.calls(), 1);
}

/// An attack that the rules refuse is declared again, with the reason, twice; then the built-in AI declares.
#[test]
fn a_refused_attack_is_declared_again() {
    let Some(world) = world() else { return };
    let setting = setting(&world, Kind::Duel, &REAL_NAMES[..2], 22, Vec::new());
    let stand = Stand::new(9);
    let mut seat = setting.seat(0, access(stand.clone(), None), false);
    let (one, two) = (setting.game.player(PlayerId(0)).library[0], setting.game.player(PlayerId(0)).library[1]);
    let whom = rf_engine::state::Target::Player(PlayerId(1));
    let d = Decision {
        question: Question::Attack,
        choices: vec![Choice::Attack(one, whom), Choice::Attack(two, whom)],
        min: 0,
        max: 2,
        ..may()
    };
    let why = rf_engine::decide::Refusal::MayNotAttack(one);
    assert!(d.allows(&seat.decide(&setting.game, &d)));
    for k in 2..=3 {
        assert_eq!(seat.refused(&setting.game, &why), Then::AskAgain);
        assert!(d.allows(&seat.decide(&setting.game, &d)));
        assert_eq!(stand.calls(), k);
        assert!(last_text(stand.requests.lock().unwrap().last().unwrap()).contains("The rules refused"));
        assert_eq!(setting.note(0), None);
    }
    // the built-in AI's turn, whose refusals are its own
    assert_eq!(seat.refused(&setting.game, &why), Then::AskAgain);
    assert!(d.allows(&seat.decide(&setting.game, &d)));
    assert!(setting.note(0).is_some());
    assert_eq!(seat.refused(&setting.game, &why), Then::Change);
    assert_eq!(stand.calls(), 3);
}

// --- a room on the internet ---

/// People and Claude in a room: the people are sent nothing hidden, take answers back, and their check of the host's
/// record finds the match fine.
#[test]
fn a_room_with_claude_is_found_fine() {
    use support::watchdog::Watchdog;
    let Some(world) = world() else { return };
    for (kind, people, seed) in
        [(Kind::Duel, vec!["Ann"], 1), (Kind::Duel, vec!["Ann"], 2), (Kind::Commander, vec!["Ann", "Bo"], 3)]
    {
        let stand = Stand::rough(seed as u64 * 613);
        let dog = Arc::new(Watchdog::new(&world, vec![true; people.len()]));
        let cfg = rf_app::online::room::Config {
            claude: Some(access(stand.clone(), None)),
            open_lists: seed == 3,
            ..support::config(kind, people.len(), &[claude::NAME], 1, Some(dog.clone()))
        };
        let (reports, _server) = support::play(
            &world,
            cfg,
            &people,
            seed,
            |_, o| {
                o.world = Some(Arc::clone(&world));
                o.undo_every = Some(9);
            },
            |_, _| {},
        );
        eprintln!("{kind:?} {seed}: {} requests", stand.calls());
        assert!(stand.calls() > 0);
        assert!(dog.bad().is_empty(), "{:#?}", dog.bad());
        for r in &reports {
            let c = r.checked.first().unwrap_or_else(|| panic!("{}: {}", r.name, r.ended));
            assert!(c.fine == 1 && c.wrong.is_empty() && c.unknown == 0, "{kind:?} {seed} {}: {c:?}", r.name);
        }
    }
}

// --- leaving the game while Claude thinks ---

#[test]
fn a_stop_ends_the_wait_at_once() {
    let Some(world) = world() else { return };
    let setting = setting(&world, Kind::Duel, &REAL_NAMES[..2], 31, Vec::new());
    let stuck = Arc::new(Stuck::default());
    let mut seat = setting.seat(0, access(stuck.clone(), None), false);
    let (stop, asked) = (Arc::clone(&setting.stop), stuck.clone());
    let stopper = std::thread::spawn(move || {
        while !asked.asked.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        stop.store(true, Ordering::SeqCst);
        Instant::now()
    });
    let d = may();
    let answer = seat.decide(&setting.game, &d);
    let stopped = stopper.join().unwrap();
    assert!(stopped.elapsed() < Duration::from_secs(1), "{:?}", stopped.elapsed());
    assert!(d.allows(&answer));
    assert_eq!(setting.note(0), None);
    stuck.done.store(true, Ordering::SeqCst);
}

/// A person who takes the fewest and the first of everything.
struct Plain {
    tx: Mutex<mpsc::Sender<Answer>>,
}

impl Line for Plain {
    fn ask(&self, ask: Value) {
        let (q, min) = (ask["q"].as_u64().unwrap_or(0), ask["min"].as_u64().unwrap_or(0) as usize);
        let picks = (0..min).map(|i| ask["choices"][i]["i"].as_u64().unwrap_or(0) as usize).collect();
        let _ = self.tx.lock().unwrap().send(Answer { q, reply: Reply::Pick(picks) });
    }
    fn watch(&self, _: Value) {}
    fn over(&self, _: Over) {}
}

#[test]
fn giving_up_or_leaving_while_claude_thinks_ends_the_game() {
    let Some(world) = world() else { return };
    for concedes in [true, false] {
        let settings = Settings { try_first: false, pace: "at once".into(), ..Settings::default() };
        let (tx, answers) = mpsc::channel();
        let ctl = Arc::new(Ctl::default());
        let person = Person {
            line: Arc::new(Plain { tx: Mutex::new(tx) }),
            answers,
            stops: Arc::new(Mutex::new(GameStops::start(2, &settings))),
            settings: Arc::new(Mutex::new(settings)),
            ctl: Arc::clone(&ctl),
            book: Arc::default(),
        };
        let entries = vec![
            Entry { name: "You".into(), deck: support::deck(&world, Kind::Duel, 41), who: Who::Person(person) },
            Entry {
                name: "Ada".into(),
                deck: support::deck(&world, Kind::Duel, 42),
                who: Who::Computer(claude::NAME.to_owned()),
            },
        ];
        let stuck = Arc::new(Stuck::default());
        let stop = Arc::new(AtomicBool::new(false));
        let plan = plan(entries, Kind::Duel, 7, access(stuck.clone(), None), stop.clone());
        let w = Arc::clone(&world);
        let game = big(move || play(&w, plan).map(|f| f.map(|f| f.text)));
        let began = Instant::now();
        while !stuck.asked.load(Ordering::SeqCst) {
            assert!(began.elapsed() < Duration::from_secs(30), "Claude was not asked");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(300));
        let at = Instant::now();
        if concedes {
            ctl.conceded.store(true, Ordering::SeqCst);
        } else {
            stop.store(true, Ordering::SeqCst);
        }
        let result = game.join().expect("no panic").expect("a game");
        assert!(at.elapsed() < Duration::from_secs(2), "{:?}", at.elapsed());
        assert_eq!(result.is_some(), concedes, "{result:?}");
        stuck.done.store(true, Ordering::SeqCst);
    }
}

// --- taking back ---

/// A person for the journal: asked by hand, takes the first.
struct Hand(Arc<Undo>);

impl Agent for Hand {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        self.0.asked(game, d.player);
        vec![0]
    }
}

#[test]
fn taking_back_asks_nothing_twice_and_notes_go_back() {
    let Some(world) = world() else { return };
    let setting = setting(&world, Kind::Duel, &REAL_NAMES[..2], 51, Vec::new());
    let stand = Stand::scripted([Do::Right("NOTE-BEFORE"), Do::Right("NOTE-AFTER")]);
    let kept = |inner: Box<dyn Agent>, me: u8, person| Kept {
        inner,
        undo: Arc::clone(&setting.undo),
        table: Arc::clone(&setting.table),
        me: PlayerId(me),
        person,
    };
    let mut seat = kept(Box::new(setting.seat(0, access(stand.clone(), None), false)), 0, false);
    let mut person = kept(Box::new(Hand(Arc::clone(&setting.undo))), 1, true);
    let claudes = Decision { question: Question::Mulligan, ..may() };
    let theirs = Decision { player: PlayerId(1), ..may() };
    let game = &setting.game;
    let first = seat.decide(game, &claudes);
    person.decide(game, &theirs);
    seat.decide(game, &claudes);
    assert_eq!(stand.calls(), 2);
    assert!(last_text(&stand.requests.lock().unwrap()[1]).contains("NOTE-BEFORE"));
    setting.undo.take_back(PlayerId(1));
    assert_eq!(setting.undo.rewind(), Some(1));
    assert_eq!(seat.decide(game, &claudes), first, "the same answer again");
    assert_eq!(stand.calls(), 2, "without a request");
    person.decide(game, &theirs);
    seat.decide(game, &claudes);
    assert_eq!(stand.calls(), 3);
    let requests = stand.requests.lock().unwrap();
    let text = last_text(&requests[2]);
    assert!(text.contains("NOTE-BEFORE") && !text.contains("NOTE-AFTER"), "{text}");
    assert_eq!(requests[2]["messages"].as_array().unwrap().len(), 1);
}

// --- the real sender, against this computer ---

/// Answers one connection after the other with these, and keeps what it was sent. With an empty status it says nothing.
fn server(answers: Vec<(String, String)>) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().unwrap().port();
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let keep = Arc::clone(&got);
    std::thread::spawn(move || {
        for (head, body) in answers {
            let Ok((mut conn, _)) = listener.accept() else { return };
            let mut sent = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let text = String::from_utf8_lossy(&sent);
                let whole = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    let length = head.lines().find_map(|l| {
                        l.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse::<usize>().ok()
                    });
                    body.len() >= length.unwrap_or(0)
                });
                if whole {
                    break;
                }
                match conn.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => sent.extend_from_slice(&chunk[..n]),
                }
            }
            keep.lock().unwrap().push(String::from_utf8_lossy(&sent).into_owned());
            if head.is_empty() {
                std::thread::sleep(Duration::from_secs(3));
                continue;
            }
            let reply = format!("HTTP/1.1 {head}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}", body.len());
            let _ = conn.write_all(reply.as_bytes());
        }
    });
    (port, got)
}

const KEY: &str = "sk-ant-not-a-real-key-7Q";

#[test]
fn the_real_sender() {
    let error = |message: &str, code: &str| {
        json!({ "type": "error", "error": { "type": "x", "message": message, "details": { "error_code": code } } })
            .to_string()
    };
    let (elsewhere, reached) = server(vec![("200 OK".into(), "{}".into())]);
    let redirect = format!("302 Found\r\nlocation: http://127.0.0.1:{elsewhere}/v1/messages");
    let wait = Trouble::Busy(Some(Duration::from_secs(12)));
    let bad = |words: &str| Some(Trouble::Bad(words.to_owned()));
    let cases: Vec<(String, String, Option<Trouble>)> = [
        ("200 OK", json!({ "stop_reason": "end_turn" }).to_string(), None),
        ("401 Unauthorized", error(KEY, ""), Some(Trouble::Key)),
        ("403 Forbidden", error("no", ""), Some(Trouble::Key)),
        ("402 Payment Required", error("no", ""), Some(Trouble::Credit)),
        ("400 Bad Request", error("You have reached your specified API usage limits.", ""), Some(Trouble::Credit)),
        ("429 Too Many Requests", error("no", "enforced_spend_limit_reached"), Some(Trouble::Credit)),
        ("429 Too Many Requests\r\nretry-after: 12", error("no", ""), Some(wait)),
        ("529 Overloaded", error("no", ""), Some(Trouble::Busy(None))),
        ("500 Internal Server Error", "<html>".into(), Some(Trouble::Busy(None))),
        ("404 Not Found", error(&format!("no model for {KEY}"), ""), bad("no model for …")),
        (redirect.as_str(), String::new(), bad("status 302")),
        ("200 OK", "not json".into(), bad("an answer that is no JSON")),
        ("200 OK", " ".repeat(5 << 20), bad("an answer that is too long")),
        ("", String::new(), Some(Trouble::Late)),
    ]
    .into_iter()
    .map(|(head, body, trouble)| (head.to_owned(), body, trouble))
    .collect();
    let (port, got) = server(cases.iter().map(|(h, b, _)| (h.clone(), b.clone())).collect());
    let talk = Https::on_this_computer(KEY.into(), port);
    for (head, _, trouble) in &cases {
        let result = talk.send(&json!({ "model": "m" }), Duration::from_secs(2));
        assert!(!format!("{result:?}").contains(KEY));
        assert_eq!(result.err(), *trouble, "{head}");
    }
    assert!(reached.lock().unwrap().is_empty(), "a redirect was followed");
    let first = got.lock().unwrap()[0].to_ascii_lowercase();
    for wanted in [
        "post /v1/messages http/1.1".to_owned(),
        format!("x-api-key: {}", KEY.to_ascii_lowercase()),
        "anthropic-version: 2026-10-21".to_owned(),
        "content-type: application/json".to_owned(),
        r#"{"model":"m"}"#.to_owned(),
    ] {
        assert!(first.contains(&wanted), "{wanted} is not in {first}");
    }
    assert!(!format!("{talk:?}").contains(KEY));
    // nobody listens
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let talk = Https::on_this_computer(KEY.into(), closed);
    assert_eq!(talk.send(&json!({}), Duration::from_secs(5)).err(), Some(Trouble::Offline));
}

#[test]
fn a_key_file_is_taken_when_its_model_is_listed() {
    let file = std::env::temp_dir().join(format!("rustyforge-claude-test-{}.json", std::process::id()));
    let write = |text: &str| {
        std::fs::write(&file, text).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
    };
    let page = |id: &str, more: bool| json!({ "data": [{ "id": id }], "has_more": more, "last_id": id }).to_string();
    let ok = |body: String| ("200 OK".to_owned(), body);
    let open = |port| claude::key::open_with(&file, |key| Https::on_this_computer(key, port));
    write(&json!({ "key": KEY, "dollars": 3 }).to_string());
    let (port, got) = server(vec![ok(page("claude-other", true)), ok(page(claude::MODEL, false))]);
    let access = open(port).expect("it works");
    assert_eq!((access.model.as_str(), access.dollars), (claude::MODEL, Some(3.0)));
    assert!(!format!("{access:?}").contains(KEY));
    let got = got.lock().unwrap();
    assert!(got[0].starts_with("GET /v1/models?limit=1000 HTTP"), "{}", got[0]);
    assert!(got[1].starts_with("GET /v1/models?limit=1000&after_id=claude-other HTTP"), "{}", got[1]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let (port, _) = server(vec![ok(page("claude-other", false))]);
    assert!(open(port).is_none(), "the model is not there");
    let (port, _) = server(vec![("401 Unauthorized".into(), "{}".into())]);
    assert!(open(port).is_none());
    std::fs::remove_file(&file).unwrap();
    assert!(claude::key::open(&file).is_none());
    assert!(!file.exists(), "it is never made");
}

// --- the one check with the real API ---

/// Prints what each request cost and was answered with, and ends the asking after a few.
struct Counted {
    inner: Arc<dyn Talk>,
    model: String,
    left: Mutex<u32>,
}

impl Talk for Counted {
    fn send(&self, body: &Value, most: Duration) -> Result<Value, Trouble> {
        {
            let mut left = self.left.lock().unwrap();
            if *left == 0 {
                return Err(Trouble::Credit);
            }
            *left -= 1;
        }
        let began = Instant::now();
        let result = self.inner.send(body, most);
        match &result {
            Ok(message) => {
                let said = words::read(message).map(|a| (a.picks, a.blocks));
                let cost = words::cost(&self.model, &message["usage"]);
                println!("answer {said:?} after {:.1?}, ${cost:.4}", began.elapsed());
            }
            Err(trouble) => println!("{trouble:?} after {:.1?}", began.elapsed()),
        }
        result
    }
}

/// Says what kind of question is asked.
struct Named(ClaudeSeat);

impl Agent for Named {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        let kind: String = format!("{:?}", d.question).chars().take_while(char::is_ascii_alphanumeric).collect();
        println!("asked: {kind}");
        self.0.decide(game, d)
    }

    fn has_priority(&mut self, game: &Game, player: PlayerId, choices: &[Choice]) -> bool {
        self.0.has_priority(game, player, choices)
    }
}

/// `cargo test -p rf-app --no-default-features --test claude -- --ignored --nocapture`, with a key file. It costs
/// money: a few cents. The questions that are printed include those that are not sent.
#[test]
#[ignore = "asks the real API, which costs money"]
fn the_real_claude_answers() {
    let Some(world) = world() else { return };
    let real = claude::key::open(&claude::key::file()).expect("a key file that works");
    let counted = Counted { inner: real.talk.clone(), model: real.model.clone(), left: Mutex::new(6) };
    let real = Arc::new(Access { talk: Arc::new(counted), ..real });
    big(move || {
        let setting = setting(&world, Kind::Duel, &["One", "Two"], 61, Vec::new());
        let seat = Named(setting.seat(0, real, false));
        let mut game = setting.game;
        let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(seat), Box::new(Simple::default())];
        let _ = game.play(&mut agents, 8);
    })
    .join()
    .expect("no panic");
}
