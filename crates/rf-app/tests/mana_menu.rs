//! Which mana to make, asked together with the click: what the window gets for a mana ability, and the seat that
//! answers the engine's question with the kind that came with the pick.

#[path = "support/mod.rs"]
mod support;

use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use rf_app::decks::Deck;
use rf_app::formats::Kind;
use rf_app::online::runner::{Entry, Person, Plan, Who, play};
use rf_app::online::table::Table;
use rf_app::seat::{Answer, Ctl, Line, Over, Reply, Seat, Wiring};
use rf_app::setup::Settings;
use rf_app::stops::GameStops;
use rf_app::undo::{Kept, Undo, Verdict};
use rf_app::view;
use rf_app::world::World;
use rf_engine::decide::{Choice, FOR_MANA, Wanted};
use rf_engine::rules::Zone;
use rf_engine::state::CardId;
use rf_engine::{Agent, Decision, Game, PlayerId, Question};
use serde_json::{Value, json};

const ME: PlayerId = PlayerId(0);

fn table_with(world: &World, names: &[&str]) -> (Game, Vec<CardId>) {
    let rules = |name: &str| world.library.find(name).expect(name);
    let forests = vec![rules("Forest"); 10];
    let decks = vec![("Me".into(), forests.clone()), ("Them".into(), forests)];
    let mut game = Game::new(world.library.clone(), decks, 3, true);
    let cards = names.iter().map(|n| game.place(rules(n), ME, Zone::Battlefield)).collect();
    (game, cards)
}

fn decision(question: Question, source: CardId, choices: Vec<Choice>) -> Decision {
    Decision { player: ME, question, source: Some(source), choices, min: 1, max: 1, about: None }
}

#[test]
fn a_mana_choice_says_which_kinds_it_offers() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let names =
        ["Hinterland Harbor", "Forest", "Shivan Reef", "Watery Grave", "Mana Confluence", "Mystic Gate", "Sol Ring"];
    let (game, cards) = table_with(&world, &names);
    let asked = |card: usize, abilities: usize| {
        let choices = (0..abilities).map(|i| Choice::MakeMana(cards[card], i)).collect();
        view::ask(&game, &decision(Question::PayMana(cards[card]), cards[card], choices), None)["choices"].clone()
    };
    let lines = |c: &Value| -> Option<Vec<String>> {
        Some(c["makes"].as_array()?.iter().map(|m| m["way"].as_str().unwrap_or("").to_owned()).collect())
    };
    let harbor = asked(0, 1);
    assert_eq!(lines(&harbor[0]).unwrap(), ["Add {U}", "Add {G}"], "{harbor}");
    assert_eq!(harbor[0]["makes"][1]["kind"], 4);
    assert_eq!(harbor[0]["also"], Value::Null);
    let forest = asked(1, 1);
    assert_eq!(lines(&forest[0]), None, "{forest}");
    // a painland: colorless for nothing, the colors hurt
    let reef = asked(2, 2);
    assert_eq!(lines(&reef[0]), None, "{reef}");
    assert_eq!(reef[0]["also"], Value::Null, "{reef}");
    assert_eq!(reef[0]["way"], "Add {C}", "{reef}");
    assert_eq!(lines(&reef[1]).unwrap(), ["Add {U}", "Add {R}"], "{reef}");
    assert_eq!(reef[1]["also"], "1 damage", "{reef}");
    // two abilities of one kind each stay as they are
    let grave = asked(3, 2);
    assert_eq!((lines(&grave[0]), lines(&grave[1])), (None, None), "{grave}");
    let confluence = asked(4, 1);
    assert_eq!(lines(&confluence[0]).unwrap().len(), 5, "{confluence}");
    assert_eq!(confluence[0]["also"], "pay 1 life", "{confluence}");
    // a filter land asks for its own mana first, and then for more than one: one line
    let gate = asked(5, 2);
    assert_eq!(lines(&gate[1]), None, "{gate}");
    assert_eq!(gate[1]["way"], "Add {W}{W}, {W}{U}, or {U}{U}", "{gate}");
    assert_eq!(gate[1]["also"], "pay {W/U}", "{gate}");
    let ring = asked(6, 1);
    assert_eq!(lines(&ring[0]), None, "{ring}");
}

#[test]
fn the_other_questions_that_make_mana_say_so() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let (game, cards) = table_with(&world, &["Hinterland Harbor"]);
    let harbor = cards[0];
    let colors = || vec![Choice::Text("white".into()), Choice::Text("green".into())];
    let asked = |about: Option<&str>| {
        let mut d = decision(Question::Choose(Wanted::Colors), harbor, colors());
        d.about = about.map(str::to_owned);
        view::ask(&game, &d, None)
    };
    assert_eq!(asked(Some(FOR_MANA))["mana"], true);
    // what the color is for is not the words of the question
    assert_eq!(asked(Some(FOR_MANA))["question"], "Choose a color (Hinterland Harbor)");
    assert_eq!(asked(None)["mana"], Value::Null);
    // an effect that has the player of a land use it: the abilities of one land, with their lines
    let d = decision(Question::Choose(Wanted::Ability), harbor, vec![Choice::MakeMana(harbor, 0)]);
    let ask = view::ask(&game, &d, None);
    assert_eq!(ask["choices"][0]["makes"].as_array().map(Vec::len), Some(2), "{ask}");
}

/// Plays a Rhystic Cave and uses it, and plays a land that chooses a color as it enters.
struct Chooser {
    tx: mpsc::Sender<Answer>,
    /// The `mana` flag of each color question, by the card that asked.
    colors: Mutex<Vec<(String, bool)>>,
    stop: Arc<AtomicBool>,
}

impl Line for Chooser {
    fn ask(&self, ask: Value) {
        let q = ask["q"].as_u64().unwrap_or(0);
        let cs = ask["choices"].as_array().cloned().unwrap_or_default();
        let at = |f: &dyn Fn(&Value) -> bool| cs.iter().position(f);
        let reply = if ask["wanted"] == "Colors" {
            let mut colors = self.colors.lock().unwrap();
            colors.push((ask["source"]["name"].as_str().unwrap_or("").to_owned(), ask["mana"] == true));
            let both = |mana: bool| colors.iter().any(|(_, m)| *m == mana);
            if (both(true) && both(false)) || colors.len() > 40 {
                self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            Reply::Pick(vec![0])
        } else if ask["asks"] == "Mulligan" {
            Reply::Pick(vec![at(&|c| c["text"] == "No").unwrap_or(0)])
        } else if ask["priority"] == true {
            let i = at(&|c| c["kind"] == "play").or_else(|| at(&|c| c["kind"] == "mana"));
            Reply::Pick(vec![i.or_else(|| at(&|c| c["kind"] == "pass")).unwrap_or(0)])
        } else if ask["asks"] == "PayUnless" {
            Reply::Pick(vec![at(&|c| c["text"] == "No").unwrap_or(0)])
        } else {
            Reply::Pick((0..ask["min"].as_u64().unwrap_or(0) as usize).collect())
        };
        let _ = self.tx.send(Answer { q, reply });
    }
    fn watch(&self, _: Value) {}
    fn over(&self, _: Over) {}
}

#[test]
fn in_a_game_only_the_color_of_a_mana_ability_is_about_mana() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let line = Arc::new(Chooser { tx, colors: Mutex::default(), stop: stop.clone() });
    play_lands(&world, "30 Rhystic Cave\n30 Thriving Heath", line.clone(), rx, stop);
    let colors = line.colors.lock().unwrap();
    for (card, mana) in colors.iter() {
        assert_eq!(*mana, card == "Rhystic Cave", "{colors:?}");
    }
    assert!(colors.iter().any(|(_, m)| *m) && colors.iter().any(|(_, m)| !*m), "{colors:?}");
}

#[test]
fn a_reply_without_a_kind_is_read_as_before() {
    assert_eq!(serde_json::from_value::<Reply>(json!({ "pick": [1] })).unwrap(), Reply::Pick(vec![1]));
    let made = Reply::Make { pick: 1, kind: 4 };
    assert_eq!(serde_json::from_value::<Reply>(serde_json::to_value(&made).unwrap()).unwrap(), made);
}

/// Answers each question that is shown with the next reply of a list.
struct Scripted {
    tx: mpsc::Sender<Answer>,
    replies: Mutex<VecDeque<Reply>>,
    shown: Mutex<Vec<Value>>,
}

impl Line for Scripted {
    fn ask(&self, ask: Value) {
        let q = ask["q"].as_u64().unwrap_or(0);
        self.shown.lock().unwrap().push(ask);
        let reply = self.replies.lock().unwrap().pop_front().expect("a reply for each question that is shown");
        let _ = self.tx.send(Answer { q, reply });
    }
    fn watch(&self, _: Value) {}
    fn over(&self, _: Over) {}
}

fn seated(replies: &[Reply]) -> (Kept, Arc<Scripted>, Arc<Undo>) {
    let (tx, answers) = mpsc::channel();
    let line = Arc::new(Scripted { tx, replies: Mutex::new(replies.to_vec().into()), shown: Mutex::default() });
    let ctl = Arc::new(Ctl::default());
    let person = Some((line.clone() as Arc<dyn Line>, ctl.clone(), Arc::default()));
    let table = Arc::new(Table::local(vec!["Me".into(), "Them".into()], vec![person, None], &Default::default()));
    let undo = Arc::new(Undo::default());
    let settings = Settings::default();
    let seat = Seat::new(Wiring {
        line: line.clone(),
        answers,
        stop: Arc::new(AtomicBool::new(false)),
        me: ME,
        table: table.clone(),
        ctl,
        online: false,
        stops: Arc::new(Mutex::new(GameStops::start(2, &settings))),
        settings: Arc::new(Mutex::new(settings)),
        undo: undo.clone(),
    });
    (Kept { inner: Box::new(seat), undo: undo.clone(), table, me: ME, person: true }, line, undo)
}

fn paying(land: CardId) -> Decision {
    let choices = vec![Choice::MakeMana(land, 0), Choice::Text("Auto".into()), Choice::Text("Cancel".into())];
    decision(Question::PayMana(land), land, choices)
}

fn which(land: CardId) -> Decision {
    let choices = vec![Choice::Text("blue".into()), Choice::Text("green".into())];
    decision(Question::ManaColor, land, choices)
}

#[test]
fn the_kind_that_came_with_the_pick_answers_and_one_undo_takes_back_both() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let (game, cards) = table_with(&world, &["Hinterland Harbor"]);
    let harbor = cards[0];
    let (mut me, line, undo) = seated(&[Reply::Make { pick: 0, kind: 4 }]);
    assert_eq!(me.decide(&game, &paying(harbor)), [0]);
    assert_eq!(me.decide(&game, &which(harbor)), [1], "green");
    assert_eq!(line.shown.lock().unwrap().len(), 1, "the second question is not shown");
    assert_eq!(undo.verdict(&game, ME, false), Verdict::Free);
    undo.take_back(ME);
    assert_eq!(undo.rewind(), Some(0), "back to before the land was picked");
}

#[test]
fn a_kept_kind_answers_only_the_next_question_of_its_own_card() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let (game, cards) = table_with(&world, &["Hinterland Harbor", "Shivan Reef"]);
    let (harbor, other) = (cards[0], cards[1]);
    let green = Reply::Make { pick: 0, kind: 4 };
    let blue = Reply::Pick(vec![0]);
    // each: the questions after the pick, all of which are shown
    let cases: [(Reply, Vec<Decision>); 4] = [
        (green.clone(), vec![which(other), which(harbor)]),
        (green.clone(), vec![paying(harbor), which(harbor)]),
        // white is not offered
        (Reply::Make { pick: 0, kind: 0 }, vec![which(harbor)]),
        // a reply without a kind
        (blue.clone(), vec![which(harbor)]),
    ];
    for (first, then) in cases {
        let mut replies = vec![first.clone()];
        replies.extend(then.iter().map(|_| blue.clone()));
        let (mut me, line, _) = seated(&replies);
        me.decide(&game, &paying(harbor));
        for d in &then {
            assert_eq!(me.decide(&game, d), [0]);
        }
        assert_eq!(line.shown.lock().unwrap().len(), 1 + then.len(), "{first:?}");
    }
}

/// A duel of these lands against the computer, with this person at the window, until it is stopped.
fn play_lands(
    world: &Arc<World>,
    lands: &str,
    line: Arc<dyn Line>,
    answers: mpsc::Receiver<Answer>,
    stop: Arc<AtomicBool>,
) {
    let settings = Settings { try_first: false, pace: "at once".into(), ..Settings::default() };
    let person = Person {
        line,
        answers,
        stops: Arc::new(Mutex::new(GameStops::start(2, &settings))),
        settings: Arc::new(Mutex::new(settings.clone())),
        ctl: Arc::new(Ctl::default()),
        book: Arc::default(),
    };
    let deck = Deck::parse(&format!("[Main]\n{lands}\n"), "lands");
    let entries = vec![
        Entry { name: "You".into(), deck: deck.clone(), who: Who::Person(person) },
        Entry { name: "Ada".into(), deck, who: Who::Computer("Simple".into()) },
    ];
    let plan = Plan {
        kind: Kind::Duel,
        entries,
        seed: 5,
        online: false,
        planning: false,
        planechase: false.into(),
        live: Arc::new(Mutex::new(settings)),
        stop,
        spy: None,
        key: None,
        mulligan: None,
        puzzle: None,
        claude: None,
        open_lists: false,
    };
    let w = Arc::clone(world);
    let big = std::thread::Builder::new().stack_size(64 << 20).spawn(move || play(&w, plan).map(|_| ()));
    big.unwrap().join().unwrap().unwrap();
}

/// Plays lands, and makes green with each Harbor it can; takes the first of them back once.
#[derive(Default)]
struct Played {
    made: u32,
    undone: bool,
    /// The question at which the Harbor was picked.
    before: Option<Value>,
    wrong: Vec<String>,
}

struct Player {
    tx: mpsc::Sender<Answer>,
    seen: Mutex<Played>,
    stop: Arc<AtomicBool>,
}

fn bare(ask: &Value) -> Value {
    let mut ask = ask.clone();
    for k in ["q", "undo", "stops", "refusal"] {
        ask.as_object_mut().map(|a| a.remove(k));
    }
    ask["board"].as_object_mut().map(|b| b.remove("log_len"));
    ask
}

impl Line for Player {
    fn ask(&self, ask: Value) {
        let q = ask["q"].as_u64().unwrap_or(0);
        let cs = ask["choices"].as_array().cloned().unwrap_or_default();
        let mut s = self.seen.lock().unwrap();
        if ask["asks"] == "ManaColor" {
            s.wrong.push(format!("asked which mana: {ask}"));
        }
        let at = |f: &dyn Fn(&Value) -> bool| cs.iter().position(f);
        let reply = if s.made == 1 && !s.undone {
            // the Harbor was just tapped: take that back
            s.undone = true;
            if ask["undo"] != "free" {
                s.wrong.push("the tap can't be taken back".into());
            }
            Reply::Undo
        } else if s.undone && s.before.is_some() {
            let before = s.before.take().unwrap_or_default();
            if bare(&before) != bare(&ask) {
                s.wrong.push(format!("one undo: wanted {}\ngot {}", bare(&before), bare(&ask)));
            }
            make(&mut s, &ask, &cs).unwrap_or(Reply::Pick(vec![0]))
        } else if ask["asks"] == "Mulligan" {
            Reply::Pick(vec![at(&|c| c["text"] == "No").unwrap_or(0)])
        } else if ask["priority"] == true {
            match (at(&|c| c["kind"] == "play"), make(&mut s, &ask, &cs)) {
                (Some(i), _) => Reply::Pick(vec![i]),
                (None, Some(reply)) => reply,
                (None, None) => Reply::Pick(vec![at(&|c| c["kind"] == "pass").unwrap_or(0)]),
            }
        } else {
            Reply::Pick((0..ask["min"].as_u64().unwrap_or(0) as usize).collect())
        };
        if s.made >= 3 || !s.wrong.is_empty() {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        drop(s);
        let _ = self.tx.send(Answer { q, reply });
    }
    fn watch(&self, _: Value) {}
    fn over(&self, _: Over) {}
}

fn make(s: &mut Played, ask: &Value, cs: &[Value]) -> Option<Reply> {
    let pick = cs.iter().position(|c| c["makes"].is_array())?;
    if s.made == 0 {
        s.before = Some(ask.clone());
    }
    s.made += 1;
    Some(Reply::Make { pick, kind: 4 })
}

#[test]
fn in_a_game_the_land_taps_for_the_kind_that_was_picked() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let line = Arc::new(Player { tx, seen: Mutex::default(), stop: stop.clone() });
    play_lands(&world, "30 Forest\n30 Hinterland Harbor", line.clone(), rx, stop);
    let s = line.seen.lock().unwrap();
    assert!(s.wrong.is_empty(), "{}", s.wrong.join("\n\n"));
    assert!(s.undone && s.made >= 3, "made {}", s.made);
}
