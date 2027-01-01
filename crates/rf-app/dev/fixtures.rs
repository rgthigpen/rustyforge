//! Writes boards of automatic games as the window gets them, to look at the page without the app:
//!
//! ```text
//! FORGE_RES=…/forge-gui/res cargo run -j 4 -p rf-app --example fixtures -- crates/rf-app/dev/fixtures
//! python3 -m http.server -d crates/rf-app 8723   # then open http://127.0.0.1:8723/dev/dev.html
//! ```
//!
//! One game of two players and one Commander game of four. Every player is the simple automatic one; the questions
//! of the first player are written as the window would get them, a few of each turn. Then a position made by hand in
//! which cards are played by clicking (`play-*`): a card with several ways to play it, a spell that is choosing its
//! target, and what spells and abilities will tap and trigger before they are done. And positions for combat
//! (`fight-*`): a crowd that attacks a player and a planeswalker, four players, blocking a crowd, a refusal, exerting,
//! and dividing damage among blockers. And one of each kind of question that is answered on the table (`ask-*`): a
//! mulligan, cards from a library, a graveyard or a hand, scry and surveil, orders, modes, numbers, colors, types,
//! names, piles, dice, yes or no, and the end of a game. And what the menus get from the app, with Forge's own decks
//! (`dev/menus`; `--menus` writes only those). And what draft and sealed get from the app (`dev/limited`, from the
//! real code: `--limited` writes only those).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rf_app::limited::events;
use rf_app::{trial, view};
use rf_cards::{CoreType, Supertype};
use rf_engine::agents::Simple;
use rf_engine::decide::Choice;
use rf_engine::decide::{Refusal, Then, Wanted};
use rf_engine::rules::{CardRules, CounterKind, Phase, Zone};
use rf_engine::state::Target;
use rf_engine::{Agent, Decision, Game, Library, PlayerId, Question};
use serde_json::{Value, json};

/// The automatic player, whose questions are also written down.
struct Watched {
    simple: Simple,
    /// Where to, and the name of the game.
    out: PathBuf,
    game: &'static str,
    written: Vec<String>,
    /// What has been written already: one question of each kind in each step.
    seen: HashSet<(u32, String, usize, String)>,
}

impl Watched {
    fn note(&mut self, game: &Game, d: &Decision) {
        if d.player != PlayerId(0) || self.written.len() >= 40 {
            return;
        }
        let kind = format!("{:?}", d.question).chars().take_while(|c| c.is_alphanumeric()).collect::<String>();
        let quiet = d.question == Question::Priority
            && game.stack.is_empty()
            && !matches!(game.phase, Phase::Main1 | Phase::Main2 | Phase::DeclareAttackers | Phase::DeclareBlockers);
        if quiet || !self.seen.insert((game.turn, format!("{:?}", game.phase), game.stack.len(), kind.clone())) {
            return;
        }
        let name = format!("{}-{:03}-t{}-{}", self.game, self.written.len() + 1, game.turn, kind.to_lowercase());
        let ask = view::ask(game, d, None);
        match std::fs::write(self.out.join(format!("{name}.json")), ask.to_string()) {
            Ok(()) => self.written.push(name),
            Err(e) => eprintln!("{}: {e}", self.out.display()),
        }
    }
}

impl Agent for Watched {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        self.note(game, d);
        self.simple.decide(game, d)
    }

    fn refused(&mut self, game: &Game, why: &Refusal) -> Then {
        self.simple.refused(game, why)
    }
}

fn deck(library: &Library, res: &Path, name: &str) -> Option<Vec<Arc<CardRules>>> {
    let text = std::fs::read_to_string(res.join("geneticaidecks").join(format!("{name}.dck"))).ok()?;
    library.deck(&text).ok()
}

/// Decks that the engine can play, the first ones whose name has one of these words.
fn decks(library: &Library, res: &Path, words: &[&str]) -> Vec<(String, Vec<Arc<CardRules>>)> {
    let mut names: Vec<String> = std::fs::read_dir(res.join("geneticaidecks"))
        .map(|dir| dir.flatten().filter_map(|e| e.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    names.sort();
    let mut out = Vec::new();
    for word in words {
        let found = names.iter().filter(|n| n.contains(word)).find_map(|n| {
            let name = n.strip_suffix(".dck")?;
            deck(library, res, name).map(|d| (name.to_owned(), d))
        });
        out.extend(found);
    }
    // any others that the engine can play, if too few were found
    for n in &names {
        if out.len() >= words.len() {
            break;
        }
        let Some(name) = n.strip_suffix(".dck") else { continue };
        if out.iter().all(|(o, _)| o != name)
            && let Some(d) = deck(library, res, name)
        {
            out.push((name.to_owned(), d));
        }
    }
    out
}

/// A legendary creature to lead a deck: one of these if the engine plays it, else one in the deck.
fn leader(library: &Library, wanted: &str, deck: &[Arc<CardRules>]) -> Option<Arc<CardRules>> {
    let legend = |c: &CardRules| c.is(CoreType::Creature) && c.types.supertypes.contains(&Supertype::Legendary);
    library.find(wanted).ok().or_else(|| deck.iter().find(|c| legend(c)).cloned())
}

fn play(game: &mut Game, out: &Path, name: &'static str, players: usize, turns: u32) {
    let watched = Watched {
        simple: Simple::default(),
        out: out.to_owned(),
        game: name,
        written: Vec::new(),
        seen: HashSet::new(),
    };
    let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(watched)];
    agents.extend((1..players).map(|_| Box::new(Simple::default()) as Box<dyn Agent>));
    match game.play(&mut agents, turns) {
        Ok(outcome) => eprintln!("{name}: {outcome:?} on turn {}", game.turn),
        Err(e) => eprintln!("{name}: stopped, {e:?}"),
    }
    // the board at the end, as the first player sees it, without a question
    let board = serde_json::json!({ "board": view::board(game, PlayerId(0), None), "choices": [] });
    if let Err(e) = std::fs::write(out.join(format!("{name}-end.json")), board.to_string()) {
        eprintln!("{}: {e}", out.display());
    }
}

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "crates/rf-app/dev/fixtures".to_owned()));
    let res = PathBuf::from(std::env::var_os("FORGE_RES").expect("FORGE_RES names Forge's res folder"));
    std::fs::create_dir_all(&out).expect("the fixture folder");
    // `--mana` writes only the positions for the menu that asks which mana to make, and lists them
    if std::env::args().any(|a| a == "--mana") {
        let library = Library::load(&res).expect("Forge's cards");
        let names = mana(&library, &out);
        let file = out.join("index.json");
        let mut list: Vec<String> =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap_or_default()).unwrap_or_default();
        list.extend(names.into_iter().filter(|n| !list.contains(n)).collect::<Vec<_>>());
        std::fs::write(file, serde_json::to_string_pretty(&list).expect("names")).expect("the index");
        return;
    }
    // `--about` writes only the questions of triggered abilities that are about another card, and lists them
    if std::env::args().any(|a| a == "--about") {
        let library = Library::load(&res).expect("Forge's cards");
        let names = about(&library, &out);
        let file = out.join("index.json");
        let mut list: Vec<String> =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap_or_default()).unwrap_or_default();
        list.extend(names.into_iter().filter(|n| !list.contains(n)).collect::<Vec<_>>());
        std::fs::write(file, serde_json::to_string_pretty(&list).expect("names")).expect("the index");
        return;
    }
    // `--vote` writes only the votes, and lists them
    if std::env::args().any(|a| a == "--vote") {
        let library = Library::load(&res).expect("Forge's cards");
        let names = vote(&library, &out);
        let file = out.join("index.json");
        let mut list: Vec<String> =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap_or_default()).unwrap_or_default();
        list.extend(names.into_iter().filter(|n| !list.contains(n)).collect::<Vec<_>>());
        std::fs::write(file, serde_json::to_string_pretty(&list).expect("names")).expect("the index");
        return;
    }
    // `--effects` writes only the effects in the command zone, and lists them
    if std::env::args().any(|a| a == "--effects") {
        let library = Library::load(&res).expect("Forge's cards");
        let names = effects(&library, &out);
        let file = out.join("index.json");
        let mut list: Vec<String> =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap_or_default()).unwrap_or_default();
        list.extend(names.into_iter().filter(|n| !list.contains(n)).collect::<Vec<_>>());
        std::fs::write(file, serde_json::to_string_pretty(&list).expect("names")).expect("the index");
        return;
    }
    // `--many` writes only the attacks of many different creatures, and lists them
    if std::env::args().any(|a| a == "--many") {
        let library = Library::load(&res).expect("Forge's cards");
        let names = fighting(&library, &out, true);
        let file = out.join("index.json");
        let mut list: Vec<String> =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap_or_default()).unwrap_or_default();
        list.extend(names.into_iter().filter(|n| !list.contains(n)).collect::<Vec<_>>());
        std::fs::write(file, serde_json::to_string_pretty(&list).expect("names")).expect("the index");
        return;
    }
    // `--commander` writes only the Commander draft's
    if std::env::args().any(|a| a == "--commander") {
        commander(&res, &out.with_file_name("limited"));
        return;
    }
    // `--limited` writes only draft and sealed
    if !std::env::args().any(|a| a == "--limited") {
        menus(&res, &out.with_file_name("menus"));
    }
    limited(&res, &out.with_file_name("limited"));
    // `--planes` writes only a game of Planechase, and adds it to the list
    if std::env::args().any(|a| a == "--planes") {
        let library = Library::load(&res).expect("Forge's cards");
        let name = planes(&library, &out);
        let file = out.join("index.json");
        let mut list: Vec<String> =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap_or_default()).unwrap_or_default();
        if !list.contains(&name) {
            list.push(name);
        }
        std::fs::write(file, serde_json::to_string_pretty(&list).expect("names")).expect("the index");
        return;
    }
    // `--menus` and `--limited` write only those
    if std::env::args().any(|a| a == "--menus" || a == "--limited") {
        return;
    }
    let library = Library::load(&res).expect("Forge's cards");
    let mut index = Vec::new();

    let two = decks(&library, &res, &["Elves", "Burn"]);
    assert!(two.len() == 2, "two decks to play with");
    let names = ["You", "Opponent"];
    let mut game =
        Game::new(library.clone(), two.into_iter().zip(names).map(|((_, d), n)| (n.to_owned(), d)).collect(), 11, true);
    let written = run(&mut game, &out, "two", 2, 12);
    index.extend(written);

    let four = decks(&library, &res, &["Goblin", "Merfolk", "Zombie", "White"]);
    assert!(four.len() == 4, "four decks to play with");
    let names = ["You", "Ada", "Ben", "Cleo"];
    let leaders = ["Brago, King Eternal", "Krenko, Mob Boss", "Meren of Clan Nel Toth", "Talrand, Sky Summoner"];
    let decks: Vec<_> = four.into_iter().zip(names).map(|((_, d), n)| (n.to_owned(), d)).collect();
    let chosen: Vec<_> = decks.iter().zip(leaders).map(|((_, d), l)| leader(&library, l, d)).collect();
    let mut game = Game::new(library.clone(), decks, 5, true);
    for (p, leader) in game.player_ids().zip(chosen).collect::<Vec<_>>() {
        game.add_commanders(p, leader.into_iter().collect());
    }
    let written = run(&mut game, &out, "four", 4, 14);
    index.extend(written);

    for old in listed(&out, "play") {
        let _ = std::fs::remove_file(out.join(format!("{old}.json")));
    }
    index.extend(clicking(&library, &out));
    for old in listed(&out, "fight") {
        let _ = std::fs::remove_file(out.join(format!("{old}.json")));
    }
    index.extend(fighting(&library, &out, false));
    for old in listed(&out, "ask") {
        let _ = std::fs::remove_file(out.join(format!("{old}.json")));
    }
    index.extend(choosing(&library, &out));
    index.extend(mana(&library, &out));
    index.extend(about(&library, &out));
    index.extend(vote(&library, &out));
    index.extend(effects(&library, &out));

    // boards made by hand, such as `info-four`, which shows every kind of thing a player may know, stay listed
    let mut kept: Vec<String> = std::fs::read_dir(&out)
        .map(|dir| {
            dir.flatten()
                .filter_map(|e| e.file_name().into_string().ok()?.strip_suffix(".json").map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    kept.retain(|n| n != "index" && !index.contains(n));
    kept.sort();
    index.extend(kept);
    let list = serde_json::to_string_pretty(&index).expect("names");
    std::fs::write(out.join("index.json"), list).expect("the index");
    eprintln!("{} boards in {}", index.len(), out.display());
}

/// Plays, and lists what was written: the questions in order, then the end.
fn run(game: &mut Game, out: &Path, name: &'static str, players: usize, turns: u32) -> Vec<String> {
    for old in listed(out, name) {
        let _ = std::fs::remove_file(out.join(format!("{old}.json")));
    }
    play(game, out, name, players, turns);
    let mut new: Vec<String> = listed(out, name).into_iter().collect();
    // "-end" sorts after the numbered ones
    new.sort();
    new
}

fn listed(out: &Path, name: &str) -> Vec<String> {
    std::fs::read_dir(out)
        .map(|dir| {
            dir.flatten()
                .filter_map(|e| e.file_name().into_string().ok()?.strip_suffix(".json").map(str::to_owned))
                .filter(|n| n.starts_with(&format!("{name}-")))
                .collect()
        })
        .unwrap_or_default()
}

/// Writes a question while something is tried, and answers it as `aim` says: the first choice that is that player,
/// else what it must.
struct Writer<'a> {
    out: &'a Path,
    name: String,
    picked: Choice,
    aim: PlayerId,
    written: &'a mut Vec<String>,
}

impl Agent for Writer<'_> {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        // only the first question
        if !self.written.contains(&self.name) {
            let mut ask = view::ask(game, d, None);
            ask["trying"] = view::trying(game, PlayerId(0), &self.picked, &[]);
            if std::fs::write(self.out.join(format!("{}.json", self.name)), ask.to_string()).is_ok() {
                self.written.push(self.name.clone());
            }
        }
        let at = d.choices.iter().position(|c| *c == Choice::Player(self.aim));
        match at {
            Some(i) => vec![i],
            None => (0..d.min.max(1).min(d.choices.len())).collect(),
        }
    }
}

/// A game of Planechase in my first main phase: a plane face up, the planar die as something to do, and a roll that was made.
fn planes(library: &Library, out: &Path) -> String {
    let me = PlayerId(0);
    let Ok(mountain) = library.find("Mountain") else { panic!("Mountain") };
    let deck = vec![mountain; 20];
    let mut game = Game::new(library.clone(), vec![("You".into(), deck.clone()), ("Opponent".into(), deck)], 3, true);
    game.planechase = true;
    for (p, names) in [(me, ["Akoum", "Shiv", "Naya"]), (PlayerId(1), ["Kessig", "Llanowar", "Tazeem"])] {
        for name in names {
            if let Ok(rules) = library.find(name) {
                game.place(rules, p, Zone::PlanarDeck);
            }
        }
    }
    (game.turn, game.phase, game.active) = (5, Phase::Main1, me);
    game.start_planechase();
    for name in ["Mountain", "Mountain", "Mountain"] {
        if let Ok(rules) = library.find(name) {
            game.place(rules, me, Zone::Battlefield);
        }
    }
    game.planar_rolls = 1;
    game.last_planar = Some((me, rf_engine::planechase::PlanarDie::Blank, 1));
    let choices = game.priority_choices(me, true);
    let d = Decision { player: me, question: Question::Priority, source: None, choices, min: 1, max: 1, about: None };
    let name = "plane-1-die";
    std::fs::write(out.join(format!("{name}.json")), view::ask(&game, &d, None).to_string()).expect("the fixture");
    name.to_owned()
}

/// A position for playing by clicking: my first main phase, with creatures that trigger on spells, mana, a burn spell,
/// a card with an adventure, one with flashback in the graveyard and a creature with a targeted ability.
fn clicking(library: &Library, out: &Path) -> Vec<String> {
    let me = PlayerId(0);
    let them = PlayerId(1);
    let Ok(mountain) = library.find("Mountain") else { return Vec::new() };
    let deck = vec![mountain; 20];
    let mut game = Game::new(library.clone(), vec![("You".into(), deck.clone()), ("Opponent".into(), deck)], 3, true);
    (game.turn, game.phase, game.active) = (5, Phase::Main1, me);
    let mut placed = std::collections::HashMap::new();
    let mut put = |game: &mut Game, who: PlayerId, name: &str, zone: Zone| match library.find(name) {
        Ok(rules) => {
            let id = game.place(rules, who, zone);
            placed.entry(name.to_owned()).or_insert(id);
            Some(id)
        }
        Err(e) => {
            eprintln!("{name}: {e:?}");
            None
        }
    };
    for name in ["Mountain", "Mountain", "Mountain", "Mountain", "Forest"] {
        put(&mut game, me, name, Zone::Battlefield);
    }
    for name in ["Monastery Swiftspear", "Young Pyromancer", "Prodigal Pyromancer", "Llanowar Elves"] {
        put(&mut game, me, name, Zone::Battlefield);
    }
    for name in ["Lightning Bolt", "Bonecrusher Giant", "Mountain", "Shock", "Grizzly Bears"] {
        put(&mut game, me, name, Zone::Hand);
    }
    put(&mut game, me, "Faithless Looting", Zone::Graveyard);
    for name in ["Plains", "Plains", "Swamp", "Swamp", "Kambal, Consul of Allocation", "Serra Angel", "Grizzly Bears"] {
        put(&mut game, them, name, Zone::Battlefield);
    }
    for name in ["Mountain", "Mountain", "Mountain"] {
        put(&mut game, them, name, Zone::Hand);
    }
    let choices = game.priority_choices(me, true);
    let d = Decision { player: me, question: Question::Priority, source: None, choices, min: 1, max: 1, about: None };
    let mut written = Vec::new();
    let write = |name: &str, ask: serde_json::Value, written: &mut Vec<String>| {
        if std::fs::write(out.join(format!("{name}.json")), ask.to_string()).is_ok() {
            written.push(name.to_owned());
        }
    };
    write("play-1-ways", view::ask(&game, &d, None), &mut written);
    // tried, with the question about the target written as the window gets it, and then what it will do
    let tries = [
        ("Lightning Bolt", "play-2-target", "play-3-bolt", them),
        ("Prodigal Pyromancer", "play-4-target", "play-5-ping", them),
        ("Bonecrusher Giant", "play-6-target", "play-7-stomp", them),
        ("Grizzly Bears", "play-8-none", "play-9-bears", them),
    ];
    for (card, asking, done, aim) in tries {
        let Some(id) = placed.get(card).copied() else { continue };
        // Bonecrusher Giant as Stomp, its adventure
        let mut found = d.choices.iter().enumerate().filter(|(_, c)| match c {
            Choice::Cast(c) | Choice::Activate(c, _) => *c == id,
            Choice::CastAs(c, way) => *c == id && way.face != rf_engine::rules::Face::Original,
            _ => false,
        });
        let Some((i, picked)) = found.next_back() else {
            eprintln!("{card} cannot be played");
            continue;
        };
        let writer = Writer { out, name: asking.to_owned(), picked: picked.clone(), aim, written: &mut written };
        match trial::try_choice(&game, me, picked, Box::new(writer), 1) {
            Ok((copy, true)) => {
                let mut ask = view::ask(&game, &d, None);
                ask["trying"] = serde_json::json!({ "confirm": true, "choice": i, "preview": view::preview(&game, &copy, me, picked) });
                write(done, ask, &mut written);
            }
            Ok((_, false)) => eprintln!("{card} could not be done"),
            Err(e) => eprintln!("{card}: {e:?}"),
        }
    }
    written.sort();
    written
}

/// A position for combat, played from the start of a turn by agents that attack with everything, block with
/// everything and pass; the first question of one kind to the first player is written, changed by `edit`, and the
/// game ends there.
struct Fight<'a> {
    out: &'a Path,
    name: &'static str,
    kind: &'static str,
    edit: &'a dyn Fn(&Game, &Decision, &mut Value),
    written: &'a mut Vec<String>,
    /// The last attack, to show while it is exerted.
    attacked: Vec<Choice>,
}

impl Agent for Fight<'_> {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        let kind = format!("{:?}", d.question).chars().take_while(|c| c.is_alphanumeric()).collect::<String>();
        if d.player == PlayerId(0) && kind == self.kind {
            let mut ask = view::ask(game, d, None);
            if d.question == Question::Exert {
                let declared: Vec<Value> = self
                    .attacked
                    .iter()
                    .filter_map(|c| match c {
                        Choice::Attack(id, t) => Some(json!({ "card": id.0, "at": view::target(game, d.player, *t) })),
                        _ => None,
                    })
                    .collect();
                ask["declared"] = json!(declared);
            }
            (self.edit)(game, d, &mut ask);
            if std::fs::write(self.out.join(format!("{}.json", self.name)), ask.to_string()).is_ok() {
                self.written.push(self.name.to_owned());
            }
            // the game ends here
            return vec![usize::MAX];
        }
        let answer = fight(d);
        if d.question == Question::Attack {
            self.attacked = answer.iter().map(|i| d.choices[*i].clone()).collect();
        }
        answer
    }

    fn refused(&mut self, _: &Game, _: &Refusal) -> Then {
        Then::Change
    }
}

/// Attack with everything at the first it may attack, block the first attacker with everything, yes to all else.
fn fight(d: &Decision) -> Vec<usize> {
    match d.question {
        Question::Priority => vec![0],
        Question::Attack => {
            let mut seen = Vec::new();
            (0..d.choices.len())
                .filter(|i| match &d.choices[*i] {
                    Choice::Attack(id, _) if !seen.contains(id) => {
                        seen.push(*id);
                        true
                    }
                    _ => false,
                })
                .collect()
        }
        Question::Block(_) => (0..d.max.min(1).min(d.choices.len())).collect(),
        _ => (0..d.min.max(1).min(d.choices.len())).collect(),
    }
}

fn fighting(library: &Library, out: &Path, many: bool) -> Vec<String> {
    let me = PlayerId(0);
    let mut written = Vec::new();
    let Ok(mountain) = library.find("Mountain") else { return written };
    let goblin = library.token("r_1_1_goblin").ok();
    let soldier = library.token("w_1_1_soldier").ok();
    let new_game = |players: &[&str]| {
        let decks = players.iter().map(|n| ((*n).to_owned(), vec![mountain.clone(); 30])).collect();
        let mut game = Game::new(library.clone(), decks, 7, true);
        game.turn = 6;
        game
    };
    let put = |game: &mut Game, who: PlayerId, name: &str, n: usize| -> Vec<rf_engine::state::CardId> {
        let (rules, token) = match name.strip_prefix("token:") {
            Some(t) => (if t == "goblin" { goblin.clone() } else { soldier.clone() }, true),
            None => (library.find(name).ok(), false),
        };
        let Some(rules) = rules else {
            eprintln!("{name}: not found");
            return Vec::new();
        };
        (0..n)
            .map(|_| {
                let id = game.place(rules.clone(), who, Zone::Battlefield);
                game.card_mut(id).token = token;
                if rules.is(CoreType::Planeswalker) {
                    game.card_mut(id).counters.push((CounterKind::Loyalty, 4));
                }
                id
            })
            .collect()
    };
    let lands = |game: &mut Game, who: PlayerId, n: usize| {
        put(game, who, "Mountain", n);
    };
    let mut run = |game: &mut Game,
                   active: PlayerId,
                   name: &'static str,
                   kind: &'static str,
                   edit: &dyn Fn(&Game, &Decision, &mut Value)| {
        let n = game.player_ids().count();
        game.active = active;
        let before = written.len();
        {
            let fight0 = Fight { out, name, kind, edit, written: &mut written, attacked: Vec::new() };
            let mut agents: Vec<Box<dyn Agent + '_>> = vec![Box::new(fight0)];
            for _ in 1..n {
                agents.push(Box::new(Plain));
            }
            // it ends with the answer that is not allowed, once the question is written
            let _ = game.resume(&mut agents, game.turn + 1);
        }
        if written.len() == before {
            eprintln!("{name}: no {kind} question");
        }
    };
    let none = |_: &Game, _: &Decision, _: &mut Value| {};
    // which choices attack whom: every `step`th creature of a kind at the target named
    let send = |who: &'static [(&'static str, usize, Option<&'static str>)]| {
        move |game: &Game, d: &Decision, ask: &mut Value| {
            let mut picked = Vec::new();
            let mut done: Vec<rf_engine::state::CardId> = Vec::new();
            for (name, n, at) in who {
                let mut left = *n;
                for (i, c) in d.choices.iter().enumerate() {
                    let Choice::Attack(id, t) = c else { continue };
                    let named = match t {
                        Target::Player(p) => game.player(*p).name.clone(),
                        Target::Card(o) => game.card(o.id).rules.name.clone(),
                        Target::Ability(_) => String::new(),
                    };
                    if left > 0
                        && game.card(*id).rules.name == *name
                        && !done.contains(id)
                        && at.is_none_or(|a| a == named)
                    {
                        picked.push(i);
                        done.push(*id);
                        left -= 1;
                    }
                }
            }
            ask["picked"] = json!(picked);
        }
    };

    // many different creatures that attack one of three opponents, and one that attacks another; and those that attack you
    if many {
        const CROWD: [&str; 10] = [
            "Serra Angel",
            "Grizzly Bears",
            "Llanowar Elves",
            "Goblin Guide",
            "Savannah Lions",
            "Monastery Swiftspear",
            "Shivan Dragon",
            "Hill Giant",
            "Air Elemental",
            "Juggernaut",
        ];
        for (name, from, kind) in [("fight-many-1-sent", me, "Attack"), ("fight-many-2-block", PlayerId(1), "Block")] {
            let players = if from == me { &["You", "Ada", "Ben", "Cleo"][..] } else { &["You", "Opponent"] };
            let mut game = new_game(players);
            for p in 0..players.len() as u8 {
                lands(&mut game, PlayerId(p), 4);
                put(&mut game, PlayerId(p), "Wall of Wood", 1);
            }
            for c in CROWD {
                put(&mut game, from, c, 1);
            }
            put(&mut game, from, "token:goblin", 4);
            let sent = send(&[
                ("Serra Angel", 1, Some("Cleo")),
                ("Grizzly Bears", 1, Some("Ada")),
                ("Llanowar Elves", 1, Some("Ada")),
                ("Goblin Guide", 1, Some("Ada")),
                ("Savannah Lions", 1, Some("Ada")),
                ("Monastery Swiftspear", 1, Some("Ada")),
                ("Shivan Dragon", 1, Some("Ada")),
                ("Hill Giant", 1, Some("Ada")),
                ("Air Elemental", 1, Some("Ada")),
                ("Juggernaut", 1, Some("Ada")),
                ("Goblin Token", 4, Some("Ada")),
            ]);
            run(&mut game, from, name, kind, if kind == "Attack" { &sent } else { &none });
        }
        return written;
    }

    // a crowd of Goblins and a few others, against a player with a planeswalker
    let mut game = new_game(&["You", "Opponent"]);
    lands(&mut game, me, 5);
    put(&mut game, me, "token:goblin", 34);
    put(&mut game, me, "Krenko, Mob Boss", 1);
    put(&mut game, me, "Serra Angel", 1);
    put(&mut game, me, "Grizzly Bears", 2);
    lands(&mut game, PlayerId(1), 4);
    put(&mut game, PlayerId(1), "Chandra, Torch of Defiance", 1);
    put(&mut game, PlayerId(1), "Grizzly Bears", 1);
    let crowd = game.clone();
    run(&mut game, me, "fight-1-crowd", "Attack", &none);
    let mut game = crowd.clone();
    let sent = send(&[
        ("Goblin Token", 20, Some("Opponent")),
        ("Goblin Token", 8, Some("Chandra, Torch of Defiance")),
        ("Serra Angel", 1, Some("Opponent")),
        ("Grizzly Bears", 2, Some("Chandra, Torch of Defiance")),
    ]);
    run(&mut game, me, "fight-2-crowd-sent", "Attack", &sent);

    // four players: attacking two of them
    let mut game = new_game(&["You", "Ada", "Ben", "Cleo"]);
    lands(&mut game, me, 5);
    put(&mut game, me, "token:goblin", 12);
    put(&mut game, me, "Serra Angel", 1);
    put(&mut game, me, "Grizzly Bears", 3);
    for p in 1..4u8 {
        lands(&mut game, PlayerId(p), 3);
        put(&mut game, PlayerId(p), "Grizzly Bears", p as usize);
    }
    put(&mut game, PlayerId(2), "Chandra, Torch of Defiance", 1);
    let sent = send(&[
        ("Goblin Token", 8, Some("Ada")),
        ("Serra Angel", 1, Some("Cleo")),
        ("Grizzly Bears", 2, Some("Cleo")),
        ("Goblin Token", 3, Some("Cleo")),
    ]);
    run(&mut game, me, "fight-3-four", "Attack", &sent);

    // blocking a crowd: Soldiers, a Palace Guard that blocks any number, and others
    let mut game = new_game(&["You", "Opponent"]);
    lands(&mut game, me, 5);
    put(&mut game, me, "token:soldier", 7);
    put(&mut game, me, "Palace Guard", 1);
    put(&mut game, me, "Serra Angel", 1);
    put(&mut game, me, "Grizzly Bears", 1);
    lands(&mut game, PlayerId(1), 4);
    put(&mut game, PlayerId(1), "token:goblin", 24);
    put(&mut game, PlayerId(1), "Krenko, Mob Boss", 1);
    let horde = game.clone();
    run(&mut game, PlayerId(1), "fight-4-block", "Block", &none);
    // the same with blocks declared: the Guard takes four Goblins, five Soldiers one each, the Angel Krenko
    let planned = |game: &Game, d: &Decision, ask: &mut Value| {
        let Question::Block(_) = d.question else { return };
        let mine = |name: &str| -> Vec<u32> {
            game.battlefield
                .iter()
                .filter(|id| game.card(**id).controller == PlayerId(0) && game.card(**id).rules.name == name)
                .map(|id| id.0)
                .collect()
        };
        let theirs = |name: &str| -> Vec<u32> {
            game.battlefield
                .iter()
                .filter(|id| game.card(**id).controller == PlayerId(1) && game.card(**id).rules.name == name)
                .map(|id| id.0)
                .collect()
        };
        let (goblins, krenko) = (theirs("Goblin Token"), theirs("Krenko, Mob Boss"));
        let mut plan = Vec::new();
        for (i, s) in mine("Soldier Token").into_iter().take(5).enumerate() {
            plan.extend(goblins.get(i).map(|g| [s, *g]));
        }
        for g in goblins.iter().skip(5).take(4) {
            plan.extend(mine("Palace Guard").first().map(|b| [*b, *g]));
        }
        plan.extend(mine("Serra Angel").first().zip(krenko.first()).map(|(b, a)| [*b, *a]));
        ask["planned"] = json!(plan);
    };
    let mut game = horde.clone();
    run(&mut game, PlayerId(1), "fight-5-blocked", "Block", &planned);

    // has to attack: Juggernaut was left home
    let mut game = new_game(&["You", "Opponent"]);
    lands(&mut game, me, 4);
    put(&mut game, me, "Juggernaut", 1);
    put(&mut game, me, "Grizzly Bears", 2);
    let refused = |game: &Game, d: &Decision, ask: &mut Value| {
        let found = d.choices.iter().find_map(|c| match c {
            Choice::Attack(id, t) if game.card(*id).rules.name == "Juggernaut" => Some((*id, *t)),
            _ => None,
        });
        if let Some((id, t)) = found {
            ask["refused"] = json!({ "card": id.0, "text": Refusal::MustAttack(id, t).text(game) });
        }
        let bears: Vec<usize> = (0..d.choices.len())
            .filter(|i| matches!(d.choices[*i], Choice::Attack(id, _) if game.card(id).rules.name == "Grizzly Bears"))
            .collect();
        ask["picked"] = json!(bears);
    };
    run(&mut game, me, "fight-6-refused", "Attack", &refused);

    // exerting as it attacks
    let mut game = new_game(&["You", "Opponent"]);
    lands(&mut game, me, 5);
    put(&mut game, me, "Glorybringer", 1);
    put(&mut game, me, "Grizzly Bears", 2);
    lands(&mut game, PlayerId(1), 3);
    put(&mut game, PlayerId(1), "Grizzly Bears", 2);
    run(&mut game, me, "fight-7-exert", "Exert", &none);

    // dividing a trampler's damage among three blockers
    let mut game = new_game(&["You", "Opponent"]);
    lands(&mut game, me, 6);
    put(&mut game, me, "Colossal Dreadmaw", 1);
    lands(&mut game, PlayerId(1), 3);
    put(&mut game, PlayerId(1), "Grizzly Bears", 2);
    put(&mut game, PlayerId(1), "Llanowar Elves", 1);
    run(&mut game, me, "fight-8-damage", "CombatDamage", &none);

    written.sort();
    written
}

/// Another player in a combat position: blocks each attacker it can with everything, else as `fight`.
struct Plain;

impl Agent for Plain {
    fn decide(&mut self, _: &Game, d: &Decision) -> Vec<usize> {
        fight(d)
    }
}

/// Positions for the menu that asks which mana to make: paying with lands of every sort on the table (`pay-2-*`), and
/// the engine's own question which kind, of a land on the table and of a card that has left it (`mana-*`).
fn mana(library: &Library, out: &Path) -> Vec<String> {
    let me = PlayerId(0);
    let find = |name: &str| library.find(name).map_err(|e| eprintln!("{name}: {e:?}")).ok();
    let forests: Vec<Arc<CardRules>> = std::iter::repeat_n(find("Forest"), 10).flatten().collect();
    let decks = vec![("You".into(), forests.clone()), ("Opponent".into(), forests)];
    let mut game = Game::new(library.clone(), decks, 3, true);
    (game.turn, game.phase, game.active) = (7, Phase::Main1, me);
    let mut put = |name: &str, zone: Zone| find(name).map(|r| game.place(r, me, zone));
    let lands: Vec<_> = [
        "Forest",
        "Sol Ring",
        "Hinterland Harbor",
        "Watery Grave",
        "Shivan Reef",
        "Mystic Gate",
        "Island",
        "Swamp",
        "Mountain",
        "Plains",
        "City of Brass",
        "Mana Confluence",
    ]
    .iter()
    .filter_map(|n| put(n, Zone::Battlefield))
    .collect();
    let treasure = put("Black Lotus", Zone::Graveyard);
    let spell = put("Cultivate", Zone::Hand);
    let spell = spell.expect("Cultivate");
    let mut choices: Vec<Choice> = lands
        .iter()
        .flat_map(|id| {
            (0..game.card(*id).rules.activated.len())
                .filter(|i| game.card(*id).rules.activated[*i].is_mana)
                .map(|i| Choice::MakeMana(*id, i))
                .collect::<Vec<_>>()
        })
        .collect();
    choices.extend(["Auto", "Cancel"].map(|t| Choice::Text(t.to_owned())));
    let mut written = Vec::new();
    let mut write = |name: &str, question, source, choices: Vec<Choice>, about: Option<&str>| {
        let about = about.map(str::to_owned);
        let d = Decision { player: me, question, source, choices, min: 1, max: 1, about };
        let ask = view::ask(&game, &d, None);
        if std::fs::write(out.join(format!("{name}.json")), ask.to_string()).is_ok() {
            written.push(name.to_owned());
        }
    };
    write("pay-2-lands", Question::PayMana(spell), Some(spell), choices, Some("{2}{G}"));
    let kinds = |list: &[&str]| list.iter().map(|t| Choice::Text((*t).to_owned())).collect::<Vec<_>>();
    let gate = lands.get(5).copied();
    write("mana-1-filter", Question::ManaColor, gate, kinds(&["white", "blue"]), None);
    let five = ["white", "blue", "black", "red", "green"];
    write("mana-2-gone", Question::ManaColor, treasure, kinds(&five), None);
    // a mana ability that chooses a color first (Nykthos), and a land whose abilities an effect has its player use
    write("mana-3-color", Question::Choose(Wanted::Colors), lands.get(7).copied(), kinds(&five), Some("mana"));
    if let Some(grave) = lands.get(3).copied() {
        let abilities = (0..2).map(|i| Choice::MakeMana(grave, i)).collect();
        write("mana-4-ability", Question::Choose(Wanted::Ability), spell.into(), abilities, None);
    }
    written
}

/// Casts what it can at the next player, and writes down the first "may" question.
struct Asked(PathBuf);

impl Agent for Asked {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        if d.player == PlayerId(0) && matches!(d.question, Question::May(_)) && !self.0.exists() {
            std::fs::write(&self.0, view::ask(game, d, None).to_string()).expect("the fixture");
        }
        let wanted = |c: &Choice| matches!(c, Choice::Cast(_) | Choice::Player(PlayerId(1)));
        d.choices.iter().position(wanted).map_or_else(|| (0..d.min).collect(), |i| vec![i])
    }
}

/// Tergrid asks about the creature that was sacrificed: one opponent (`about-1-duel`) and three (`about-2-four`).
fn about(library: &Library, out: &Path) -> Vec<String> {
    let me = PlayerId(0);
    let find = |name: &str| library.find(name).map_err(|e| eprintln!("{name}: {e:?}")).ok();
    let mut written = Vec::new();
    for (name, players) in [("about-1-duel", 2), ("about-2-four", 4)] {
        let forests: Vec<Arc<CardRules>> = std::iter::repeat_n(find("Forest"), 10).flatten().collect();
        let names = ["You", "Ada", "Ben", "Cleo"].into_iter().take(players);
        let mut game = Game::new(library.clone(), names.map(|n| (n.to_owned(), forests.clone())).collect(), 3, true);
        (game.turn, game.phase, game.active) = (5, Phase::Main1, me);
        for p in game.player_ids().collect::<Vec<_>>() {
            let creatures: &[&str] =
                if p == me { &["Tergrid, God of Fright", "Vampire Nighthawk"] } else { &["Serra Angel"] };
            for card in ["Swamp"; 5].iter().chain(creatures) {
                find(card).map(|r| game.place(r, p, Zone::Battlefield));
            }
        }
        find("Diabolic Edict").map(|r| game.place(r, me, Zone::Hand));
        let file = out.join(format!("{name}.json"));
        let _ = std::fs::remove_file(&file);
        let mut agents: Vec<_> = (0..players).map(|_| Box::new(Asked(file.clone())) as Box<dyn Agent>).collect();
        let _ = game.resume(&mut agents, 6);
        if file.exists() {
            written.push(name.to_owned());
        }
    }
    written
}

/// Does what it has listed in its first main phase, and writes down its next attack.
struct Effects(PathBuf, Vec<&'static str>);

impl Agent for Effects {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        if d.player == PlayerId(0) && matches!(d.question, Question::Attack) && !self.0.exists() {
            std::fs::write(&self.0, view::ask(game, d, None).to_string()).expect("the fixture");
        }
        if d.player == PlayerId(0) && d.question == Question::Priority && game.stack.is_empty() {
            let text = |c: &Choice| rf_engine::describe::choice(game, c);
            let next = self.1.first().and_then(|t| d.choices.iter().position(|c| text(c).contains(t)));
            if let Some(i) = next {
                self.1.remove(0);
                return vec![i];
            }
        }
        (0..d.min).collect()
    }
}

/// Effects and emblems in the command zone, and among many Goblins one that has to attack: one opponent
/// (`effects-1-duel`) and three (`effects-2-four`).
fn effects(library: &Library, out: &Path) -> Vec<String> {
    let me = PlayerId(0);
    let find = |name: &str| library.find(name).map_err(|e| eprintln!("{name}: {e:?}")).ok();
    let mut written = Vec::new();
    for (name, players) in [("effects-1-duel", 2), ("effects-2-four", 4)] {
        let forests: Vec<Arc<CardRules>> = std::iter::repeat_n(find("Forest"), 10).flatten().collect();
        let names = ["You", "Ada", "Ben", "Cleo"].into_iter().take(players);
        let mut game = Game::new(library.clone(), names.map(|n| (n.to_owned(), forests.clone())).collect(), 3, true);
        (game.turn, game.phase, game.active) = (5, Phase::Main1, me);
        game.add_commanders(me, find("Krenko, Mob Boss").into_iter().collect());
        for p in game.player_ids().collect::<Vec<_>>() {
            let cards: &[&str] = if p == me {
                &["Howlsquad Heavy", "Elminster", "Chandra, Torch of Defiance", "Island", "Island", "Mountain"]
            } else {
                &["Forest", "Forest", "Grizzly Bears"]
            };
            for card in cards {
                let Some(rules) = find(card) else { continue };
                let walks = rules.is(CoreType::Planeswalker);
                let id = game.place(rules, p, Zone::Battlefield);
                if walks {
                    game.card_mut(id).counters.push((CounterKind::Loyalty, 8));
                }
            }
        }
        for _ in 0..24 {
            let Ok(goblin) = library.token("r_1_1_goblin") else { continue };
            let id = game.place(goblin, me, Zone::Battlefield);
            (game.card_mut(id).token, game.card_mut(id).settled) = (true, true);
        }
        find("Birthday Escape").map(|r| game.place(r, me, Zone::Hand));
        let file = out.join(format!("{name}.json"));
        let _ = std::fs::remove_file(&file);
        let list = vec!["Birthday Escape", "scry 2", "emblem"];
        let mut agents: Vec<_> =
            (0..players).map(|_| Box::new(Effects(file.clone(), list.clone())) as Box<dyn Agent>).collect();
        let _ = game.resume(&mut agents, 6);
        if file.exists() {
            written.push(name.to_owned());
        }
    }
    written
}

/// Writes down the first vote.
struct Voter(PathBuf);

impl Agent for Voter {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        if d.player == PlayerId(0) && d.question == Question::Choose(Wanted::Vote) && !self.0.exists() {
            std::fs::write(&self.0, view::ask(game, d, None).to_string()).expect("the fixture");
        }
        (0..d.min).collect()
    }
}

/// An opponent's Coercive Portal has everybody vote while the table is crowded: one opponent (`vote-1-duel`) and three
/// (`vote-2-four`).
fn vote(library: &Library, out: &Path) -> Vec<String> {
    let find = |name: &str| library.find(name).map_err(|e| eprintln!("{name}: {e:?}")).ok();
    let mut written = Vec::new();
    for (name, players) in [("vote-1-duel", 2), ("vote-2-four", 4)] {
        let forests: Vec<Arc<CardRules>> = std::iter::repeat_n(find("Forest"), 10).flatten().collect();
        let names = ["You", "Ada", "Ben", "Cleo"].into_iter().take(players);
        let mut game = Game::new(library.clone(), names.map(|n| (n.to_owned(), forests.clone())).collect(), 3, true);
        // Ada's turn is about to begin
        (game.turn, game.phase, game.active) = (5, Phase::Untap, PlayerId(1));
        for p in game.player_ids().collect::<Vec<_>>() {
            let creatures = ["Grizzly Bears", "Serra Angel", "Craw Wurm", "Hill Giant", "Llanowar Elves"];
            let artifacts = ["Sol Ring", "Arcane Signet", "Howling Mine", "Mind Stone"];
            let portal = (p == PlayerId(1)).then_some("Coercive Portal");
            for card in ["Forest"; 4].into_iter().chain(creatures).chain(artifacts).chain(portal) {
                find(card).map(|r| game.place(r, p, Zone::Battlefield));
            }
        }
        let file = out.join(format!("{name}.json"));
        let _ = std::fs::remove_file(&file);
        let mut agents: Vec<_> = (0..players).map(|_| Box::new(Voter(file.clone())) as Box<dyn Agent>).collect();
        let _ = game.resume(&mut agents, 6);
        if file.exists() {
            written.push(name.to_owned());
        }
    }
    written
}

/// One question of each kind that is answered on the table, asked in a position made by hand: my first main phase,
/// with a library, a graveyard and a hand of known cards on both sides.
fn choosing(library: &Library, out: &Path) -> Vec<String> {
    let me = PlayerId(0);
    let them = PlayerId(1);
    let find = |name: &str| library.find(name).map_err(|e| eprintln!("{name}: {e:?}")).ok();
    let mine: Vec<Arc<CardRules>> = [
        "Island",
        "Mountain",
        "Thought-Knot Seer",
        "Forest",
        "Reality Smasher",
        "Plains",
        "Kozilek's Command",
        "Swamp",
        "Eldrazi Temple",
        "Prismatic Vista",
        "Island",
        "Nulldrifter",
        "Mountain",
        "Island",
    ]
    .iter()
    .filter_map(|n| find(n))
    .collect();
    let theirs: Vec<Arc<CardRules>> = ["Mountain", "Lightning Bolt", "Goblin Guide", "Mountain", "Lava Spike"]
        .iter()
        .filter_map(|n| find(n))
        .collect();
    let mut game = Game::new(library.clone(), vec![("You".into(), mine), ("Opponent".into(), theirs)], 3, true);
    (game.turn, game.phase, game.active) = (5, Phase::Main1, me);
    let put = |game: &mut Game, who: PlayerId, name: &str, zone: Zone| find(name).map(|r| game.place(r, who, zone));
    for name in ["Island", "Island", "Mountain", "Eldrazi Temple", "Thought-Knot Seer"] {
        put(&mut game, me, name, Zone::Battlefield);
    }
    for name in
        ["Kozilek's Command", "Fabled Passage", "Reality Smasher", "Preordain", "Island", "Cavern of Souls", "Mountain"]
    {
        put(&mut game, me, name, Zone::Hand);
    }
    for name in ["Lightning Bolt", "Thought-Knot Seer", "Fabled Passage", "Counterspell", "Grizzly Bears", "Opt"] {
        put(&mut game, me, name, Zone::Graveyard);
    }
    for name in ["Mountain", "Mountain", "Goblin Guide", "Monastery Swiftspear"] {
        put(&mut game, them, name, Zone::Battlefield);
    }
    for name in ["Lightning Bolt", "Searing Blaze", "Mountain", "Skewer the Critics"] {
        put(&mut game, them, name, Zone::Hand);
    }
    let named = |game: &Game, zone: Zone, who: PlayerId, name: &str| -> Option<rf_engine::state::CardId> {
        let p = game.player(who);
        let list = match zone {
            Zone::Hand => &p.hand,
            Zone::Graveyard => &p.graveyard,
            _ => &game.battlefield,
        };
        list.iter().copied().find(|id| game.card(*id).rules.name == name && game.card(*id).controller == who)
    };
    let hand = |game: &Game, who: PlayerId| game.player(who).hand.clone();
    let cards = |ids: &[rf_engine::state::CardId]| ids.iter().map(|id| Choice::Card(*id)).collect::<Vec<_>>();
    let texts = |list: &[&str]| list.iter().map(|t| Choice::Text((*t).to_owned())).collect::<Vec<_>>();
    let mut written = Vec::new();
    let mut write = |name: &str, ask: Value| {
        if std::fs::write(out.join(format!("{name}.json")), ask.to_string()).is_ok() {
            written.push(name.to_owned());
        }
    };
    let ask = |game: &Game,
               question: Question,
               source: Option<rf_engine::state::CardId>,
               choices: Vec<Choice>,
               min: usize,
               max: usize| {
        view::ask(game, &Decision { player: me, question, source, choices, min, max, about: None }, None)
    };
    let command = named(&game, Zone::Hand, me, "Kozilek's Command");
    let passage = named(&game, Zone::Hand, me, "Fabled Passage");
    let preordain = named(&game, Zone::Hand, me, "Preordain");
    let seer = named(&game, Zone::Battlefield, me, "Thought-Knot Seer");
    let cavern = named(&game, Zone::Hand, me, "Cavern of Souls");

    // the mulligan, and the cards to put on the bottom after one
    let mut opening = game.clone();
    (opening.turn, opening.phase) = (0, Phase::Upkeep);
    write("ask-01-mulligan", ask(&opening, Question::Mulligan, None, vec![Choice::Yes, Choice::No], 1, 1));
    let h = hand(&opening, me);
    write("ask-02-bottom", ask(&opening, Question::Bottom, None, cards(&h), 2, 2));
    // a search of my library for a basic land
    let lands: Vec<_> = game
        .player(me)
        .library
        .iter()
        .copied()
        .filter(|id| game.card(*id).rules.types.supertypes.contains(&Supertype::Basic))
        .collect();
    write("ask-03-search", ask(&game, Question::Find("cards to put into Hand".into()), passage, cards(&lands), 0, 1));
    // a search of a big library for any card: more than are seen at once
    let mut tutor = game.clone();
    let big = [
        "Sol Ring",
        "Demonic Tutor",
        "Grave Titan",
        "Command Tower",
        "Bolas's Citadel",
        "Gutterbones",
        "Hornet Queen",
        "Skullclamp",
        "Mind Stone",
        "Smothering Tithe",
        "Arcane Signet",
        "Phyrexian Arena",
        "Victimize",
        "Damnation",
        "Toxic Deluge",
        "Overgrown Tomb",
        "Godless Shrine",
        "Temple Garden",
        "Birds of Paradise",
        "Llanowar Elves",
        "Eternal Witness",
        "Sun Titan",
        "Swords to Plowshares",
        "Path to Exile",
        "Vindicate",
        "Anguished Unmaking",
        "Assassin's Trophy",
        "Cultivate",
        "Farseek",
        "Reanimate",
        "Animate Dead",
        "Necromancy",
        "Sign in Blood",
        "Night's Whisper",
        "Read the Bones",
        "Solemn Simulacrum",
        "Burnished Hart",
        "Wood Elves",
        "Zulaport Cutthroat",
        "Blood Artist",
        "Viscera Seer",
        "Phyrexian Altar",
        "Bojuka Bog",
        "Reliquary Tower",
        "Exotic Orchard",
        "Thragtusk",
        "Avenger of Zendikar",
        "Craterhoof Behemoth",
    ];
    for name in big {
        put(&mut tutor, me, name, Zone::Library);
    }
    for name in ["Swamp", "Forest", "Plains"].repeat(4) {
        put(&mut tutor, me, name, Zone::Library);
    }
    let whole = cards(&tutor.player(me).library.to_vec());
    let find = || Question::Find("cards to put into Hand".into());
    write("ask-29-tutor", ask(&tutor, find(), preordain, whole.clone(), 0, 1));
    write("ask-30-tutor-three", ask(&tutor, find(), preordain, whole, 0, 3));
    // scry 2, then the order of what stays; surveil 3
    let top: Vec<_> = game.player(me).library.iter().take(3).copied().collect();
    write("ask-04-scry", ask(&game, Question::ScryBottom, preordain, cards(&top[..2]), 0, 2));
    write("ask-05-scry-top", ask(&game, Question::ScryTop, preordain, cards(&top), 3, 3));
    write("ask-06-surveil", ask(&game, Question::Surveil, None, cards(&top), 0, 3));
    // modes, X and the cards of a graveyard
    let modes = [
        "Target player creates a 0/1 colorless Eldrazi Spawn creature token with \"Sacrifice this creature: Add {C}.\"",
        "Target player scries X, then draws a card.",
        "Exile target creature with mana value X or less.",
        "Exile up to X target cards from graveyards.",
    ];
    let mode = modes.iter().map(|t| Choice::Mode((*t).to_owned())).collect();
    write("ask-07-mode", ask(&game, Question::Mode, command, mode, 2, 2));
    write("ask-08-x", ask(&game, Question::X, command, (0..=5).map(Choice::Number).collect(), 1, 1));
    let grave = game.player(me).graveyard.clone();
    write("ask-09-graveyard", ask(&game, Question::Find("cards to put into Hand".into()), None, cards(&grave), 0, 2));
    // a card from their hand, which Thought-Knot Seer shows
    let theirs = hand(&game, them);
    write("ask-10-their-hand", ask(&game, Question::Find("a card to exile".into()), seer, cards(&theirs), 1, 1));
    // colors, a creature type among all of them, and a card to name among all
    let colors = texts(&["white", "blue", "black", "red", "green"]);
    write("ask-11-color", ask(&game, Question::Choose(Wanted::Colors), cavern, colors, 1, 1));
    let types = std::cell::RefCell::new(std::collections::BTreeSet::new());
    library.names(|f| {
        if f.types.core.contains(&CoreType::Creature) {
            types.borrow_mut().extend(f.types.subtypes.iter().cloned());
        }
        false
    });
    let types: Vec<String> = types.into_inner().into_iter().collect();
    let type_choices = types.iter().map(|t| Choice::Text(t.clone())).collect();
    write("ask-12-type", ask(&game, Question::Choose(Wanted::Type), cavern, type_choices, 1, 1));
    let mut names: Vec<&str> = library.fronts(|_| true);
    names.sort_unstable();
    names.dedup();
    // a tenth of them, which is still thousands, to keep the fixture small
    let name_choices = names.iter().step_by(10).map(|n| Choice::Text((*n).to_owned())).collect();
    write("ask-13-name", ask(&game, Question::Choose(Wanted::Name), None, name_choices, 1, 1));
    // yes or no, and paying unless
    write("ask-14-may", ask(&game, Question::May("Draw a card.".into()), seer, vec![Choice::Yes, Choice::No], 1, 1));
    let unless =
        Question::PayUnless { text: "Counter it unless its controller pays {3}.".into(), paid: false, switched: false };
    write("ask-15-pay-unless", ask(&game, unless, None, vec![Choice::Yes, Choice::No], 1, 1));
    // the order of triggers, which shows what resolves first
    let field: Vec<_> = game.battlefield.iter().copied().filter(|id| game.card(*id).controller == me).collect();
    let trigger = |source: rf_engine::state::CardId, text: &str| Choice::Trigger {
        source,
        about: Vec::new(),
        amount: 0,
        text: text.to_owned(),
    };
    let triggers = vec![
        trigger(field[4], "When Thought-Knot Seer leaves the battlefield, target opponent draws a card."),
        trigger(field[3], "Add {C}{C}."),
        trigger(field[0], "Whenever you play a land, scry 1."),
    ];
    write("ask-16-triggers", ask(&game, Question::OrderTriggers, None, triggers, 3, 3));
    // two piles, Fact or Fiction style, and dice
    let piles = texts(&["[Lightning Bolt, Thought-Knot Seer]", "[Counterspell, Grizzly Bears, Opt]"]);
    write("ask-17-piles", ask(&game, Question::Choose(Wanted::Either), command, piles, 1, 1));
    write("ask-18-dice", ask(&game, Question::RollAgain, seer, [3, 5, 1].map(Choice::Number).to_vec(), 0, 3));
    // a draft from a spellbook, a keyword, and whom to choose
    let draft = texts(&["Lightning Bolt", "Counterspell", "Grizzly Bears"]);
    write("ask-19-draft", ask(&game, Question::Draft, command, draft, 1, 1));
    let kws = texts(&["Flying", "First strike", "Vigilance", "Trample", "Haste"]);
    write("ask-20-keyword", ask(&game, Question::Keyword, seer, kws, 1, 1));
    write("ask-21-who", ask(&game, Question::Who, seer, vec![Choice::Player(me), Choice::Player(them)], 1, 1));
    // discarding two from the hand, picked on the table
    let h = hand(&game, me);
    write("ask-22-discard", ask(&game, Question::Discard, None, cards(&h), 2, 2));
    // convoke, which creatures to tap for a spell; the modes of a card that names itself; a question while a trigger
    // resolves, which is no longer on the stack
    let mut convoke = game.clone();
    for name in ["Grizzly Bears", "Grizzly Bears", "Siege Wurm"] {
        put(&mut convoke, me, name, if name == "Siege Wurm" { Zone::Hand } else { Zone::Battlefield });
    }
    let wurm = named(&convoke, Zone::Hand, me, "Siege Wurm");
    let creatures: Vec<_> = convoke
        .battlefield
        .iter()
        .copied()
        .filter(|id| convoke.card(*id).controller == me && convoke.card(*id).rules.is(CoreType::Creature))
        .collect();
    write(
        "ask-26-convoke",
        ask(&convoke, Question::Convoke(wurm.unwrap_or(creatures[0])), wurm, cards(&creatures), 0, 3),
    );
    let mut knight = game.clone();
    let autumn = put(&mut knight, me, "Knight of Autumn", Zone::Battlefield);
    let knight_modes =
        ["Put two +1/+1 counters on Knight of Autumn.", "Destroy target artifact or enchantment.", "You gain 4 life."];
    let mode = knight_modes.iter().map(|t| Choice::Mode((*t).to_owned())).collect();
    write("ask-27-knight-mode", ask(&knight, Question::Mode, autumn, mode, 1, 1));
    let mut resolving = ask(
        &game,
        Question::PayTrigger("You may pay {G/W}. If you do, draw a card.".into()),
        seer,
        vec![Choice::Yes, Choice::No],
        1,
        1,
    );
    let source = resolving["board"]["players"][0]["battlefield"].as_array().and_then(|b| b.last().cloned());
    resolving["board"]["resolving"] = json!({
        "i": 0, "who": 0, "spell": false, "trigger": true, "card": source,
        "text": "Whenever another creature enters under your control, you may pay {G/W}. If you do, draw a card.",
        "targets": [],
    });
    write("ask-28-resolving", resolving);
    // the end of a game, won and lost
    let board = view::board(&game, me, None);
    write("ask-23-won", json!({ "over": "You won on turn 9.", "board": board }));
    write("ask-24-lost", json!({ "over": "Opponent won on turn 7.", "board": board }));
    // a game with a rich log: the board says how many entries there are, and the page asks for them (`game_log`)
    let log = rich_log();
    let mut with_log = board.clone();
    with_log["log_len"] = json!(log.len());
    write("ask-25-log", json!({ "over": "You won on turn 9.", "board": with_log, "log_entries": log }));
    written
}

/// A log as the page gets it (`src/view/log.rs`): a counterspell, a fizzle, a trigger, an ability, a combat with blocks and
/// a table of four.
fn rich_log() -> Vec<Value> {
    let me = |s: &str| json!({ "p": s, "s": 0, "me": true });
    let who = |s: &str, i: u8| json!({ "p": s, "s": i });
    let card = |s: &str| json!({ "c": s, "img": format!("c|{s}|") });
    let mut out: Vec<Value> = Vec::new();
    let mut put = |k: &str, parts: Vec<Value>, i: u32, u: u32, t: u32, f: &str, d: Option<&str>| {
        let mut e = json!({ "k": k, "p": parts, "t": t, "f": f });
        if i != 0 {
            e["i"] = json!(i);
        }
        if u != 0 {
            e["u"] = json!(u);
        }
        if let Some(d) = d {
            e["d"] = json!(d);
        }
        out.push(e);
    };
    let t = |s: &str| json!(s);
    put("turn", vec![t("Turn 7, "), t("Bo's turn")], 0, 0, 7, "Untap", None);
    put("draw", vec![who("Bo", 1), t(" draws a card")], 0, 0, 7, "Draw", None);
    put("zone", vec![who("Bo", 1), t(" plays "), card("Mountain")], 0, 0, 7, "Main1", None);
    put(
        "cast",
        vec![who("Bo", 1), t(" casts "), card("Lightning Bolt"), t(" targeting "), card("Grizzly Bears")],
        1,
        0,
        7,
        "Main1",
        None,
    );
    put(
        "cast",
        vec![me("You"), t(" cast "), card("Counterspell"), t(" targeting "), card("Lightning Bolt")],
        2,
        0,
        7,
        "Main1",
        None,
    );
    put("resolve", vec![card("Counterspell"), t(" resolves")], 2, 0, 7, "Main1", None);
    put("counter", vec![card("Lightning Bolt"), t(" is countered by "), card("Counterspell")], 1, 2, 7, "Main1", None);
    put("cast", vec![who("Bo", 1), t(" casts "), card("Elvish Visionary")], 3, 0, 7, "Main1", None);
    put("resolve", vec![card("Elvish Visionary"), t(" resolves")], 3, 0, 7, "Main1", None);
    put(
        "trigger",
        vec![card("Elvish Visionary"), t(" triggers")],
        4,
        0,
        7,
        "Main1",
        Some("When Elvish Visionary enters the battlefield, draw a card"),
    );
    put("resolve", vec![card("Elvish Visionary"), t("'s trigger resolves")], 4, 0, 7, "Main1", None);
    put("draw", vec![who("Bo", 1), t(" draws a card")], 0, 4, 7, "Main1", None);
    put(
        "activate",
        vec![who("Di", 3), t(" activates "), card("Prodigal Sorcerer"), t(" targeting "), me("you")],
        5,
        0,
        7,
        "Main1",
        Some("Prodigal Sorcerer deals 1 damage to any target"),
    );
    put(
        "cast",
        vec![who("Cy", 2), t(" casts "), card("Murder"), t(" targeting "), card("Wall of Wood")],
        6,
        0,
        7,
        "Main1",
        None,
    );
    put("zone", vec![card("Wall of Wood"), t(" dies")], 0, 0, 7, "Main1", None);
    put("fizzle", vec![card("Murder"), t(" has no legal target left")], 6, 0, 7, "Main1", None);
    put("resolve", vec![card("Prodigal Sorcerer"), t("'s ability resolves")], 5, 0, 7, "Main1", None);
    put(
        "damage",
        vec![card("Prodigal Sorcerer"), t(" deals 1 damage to "), me("you"), t(" (19 life left)")],
        0,
        5,
        7,
        "Main1",
        None,
    );
    for _ in 0..8 {
        put("attack", vec![card("Goblin"), t(" (1/1) attacks "), me("you")], 0, 0, 7, "DeclareAttackers", None);
    }
    put("attack", vec![card("Grizzly Bears"), t(" (2/2) attacks "), me("you")], 0, 0, 7, "DeclareAttackers", None);
    put(
        "block",
        vec![card("Wall of Wood"), t(" (0/3) blocks "), card("Grizzly Bears")],
        0,
        0,
        7,
        "DeclareBlockers",
        None,
    );
    put("block", vec![card("Goblin"), t(" is not blocked")], 0, 0, 7, "DeclareBlockers", None);
    put(
        "damage",
        vec![card("Goblin"), t(" deals 1 damage to "), me("you"), t(" (18 life left)")],
        0,
        0,
        7,
        "CombatDamage",
        None,
    );
    put(
        "damage",
        vec![card("Grizzly Bears"), t(" deals 2 damage to "), card("Wall of Wood")],
        0,
        0,
        7,
        "CombatDamage",
        None,
    );
    put("turn", vec![t("Turn 8, "), t("your turn")], 0, 0, 8, "Untap", None);
    put("draw", vec![me("You"), t(" draw "), card("Island")], 0, 0, 8, "Draw", None);
    put("life", vec![me("You"), t(" gain 3 life (21)")], 0, 0, 8, "Main1", None);
    put("other", vec![t("It becomes night")], 0, 0, 8, "Main1", None);
    out
}

/// What the menus get from the app (`catalog`, `problems`), with Forge's own decks only: `dev/menus`.
fn menus(res: &Path, out: &Path) {
    use rf_app::formats::Kind;
    let world = rf_app::world::World::load(res).expect("Forge's cards");
    std::fs::create_dir_all(out).expect("the menus folder");
    let mut catalog = world.catalog();
    if let Some(decks) = catalog["decks"].as_array_mut() {
        decks.retain(|d| d["yours"] == json!(false));
    }
    catalog["settings"] = json!(rf_app::setup::Settings::default());
    catalog["setup"] = json!(rf_app::setup::Setup::default());
    catalog["own"] = json!("~/Library/Application Support/RustyForge/decks");
    let write = |name: &str, v: &Value| std::fs::write(out.join(name), v.to_string()).expect("a menu fixture");
    write("catalog.json", &catalog);
    builder(&world, &out.with_file_name("decks"));
    for (kind, format) in
        [(Kind::Duel, "Any"), (Kind::Duel, "Modern"), (Kind::Duel, "Standard"), (Kind::FreeForAll, "Any")]
            .into_iter()
            .chain(
                [Kind::Commander, Kind::Brawl, Kind::Oathbreaker, Kind::TinyLeaders, Kind::DuelCommander]
                    .map(|k| (k, "Any")),
            )
    {
        let mut problems = world.problems(kind, format);
        if let Some(all) = problems.as_object_mut() {
            all.retain(|id, _| !id.starts_with("own:") && !id.starts_with("forge-user:"));
        }
        write(&format!("problems-{}-{format}.json", kind.key()), &problems);
    }
}

/// What the deck builder gets from the app for a Modern burn deck and a Commander precon (`dev/decks`).
fn builder(world: &rf_app::world::World, out: &Path) {
    use rf_app::builder::{self, Draft};
    use rf_app::decks::Line;
    use rf_app::formats::Kind;
    std::fs::create_dir_all(out).expect("the decks folder");
    let ix = world.index();
    let write = |name: &str, v: &Value| std::fs::write(out.join(name), v.to_string()).expect("a deck fixture");
    let mut searches = serde_json::Map::new();
    for (q, per) in [
        ("f:modern ", 14),
        ("f:modern bolt", 14),
        ("f:modern c<=rw", 14),
        ("t:creature id:bg mv<=3 -o:sacrifice", 7),
        ("f:commander id:wbr ", 7),
        ("xyz:foo bolt", 14),
    ] {
        let found = ix.search(q);
        let cards: Vec<Value> = found.cards.iter().take(per).map(|i| ix.card_json(&ix.items[*i], None)).collect();
        let pages = found.cards.len().div_ceil(per).max(1);
        searches.insert(
            format!("{q}|{per}"),
            json!({ "count": found.cards.len(), "cards": cards, "bad": found.bad, "order": found.order, "page": 0, "pages": pages, "ms": 0 }),
        );
    }
    write("search.json", &Value::Object(searches));
    let mut details = serde_json::Map::new();
    for name in ["Lightning Bolt", "Goblin Guide", "Edgar Markov"] {
        details.insert(name.to_owned(), builder::detail(ix, name).unwrap_or_default());
    }
    write("detail.json", &Value::Object(details));
    let mut burn = Draft::new(Kind::Duel, "Modern");
    burn.name = "Boros Burn".into();
    let line = |n: usize, name: &str| Line::new(n, name);
    burn.main = vec![
        line(4, "Goblin Guide"),
        line(4, "Monastery Swiftspear"),
        line(4, "Eidolon of the Great Revel"),
        line(2, "Phlage, Titan of Fire's Fury"),
        line(4, "Lightning Bolt"),
        line(4, "Boros Charm"),
        line(4, "Lightning Helix"),
        line(2, "Skullcrack"),
        line(4, "Lava Spike"),
        line(4, "Rift Bolt"),
        line(4, "Skewer the Critics"),
        line(4, "Inspiring Vantage"),
        line(2, "Sacred Foundry"),
        line(4, "Bloodstained Mire"),
        line(6, "Mountain"),
    ];
    burn.side =
        vec![line(3, "Kor Firewalker"), line(3, "Path to Exile"), line(2, "Deflecting Palm"), line(2, "Rest in Peace")];
    let mut cmd = Draft::new(Kind::Commander, "");
    cmd.name = "Vampires".into();
    cmd.commander = vec![line(1, "Edgar Markov")];
    cmd.main = [
        "Sol Ring",
        "Demonic Tutor",
        "Bloodline Keeper",
        "Captivating Vampire",
        "Lightning Helix",
        "Counterspell",
        "Swamp",
    ]
    .iter()
    .map(|n| line(if *n == "Swamp" { 30 } else { 1 }, n))
    .collect();
    write("open.json", &json!({ "duel": burn, "commander": cmd }));
    write(
        "check.json",
        &json!({ "duel": builder::check(world, ix, &burn), "commander": builder::check(world, ix, &cmd) }),
    );
    let arena = "Deck\n4 Goblin Guide (ZEN) 126\n4 Monastery Swiftspear (KTK) 118\n4 Lightening Bolt (M11) 149\n4 Lava Spike (CHK) 178\n\
                 2 Fury (MH2) 126\n4 Inspiring Vantage (KLD) 246\n8 Mountain (ZEN) 242\n\nSideboard\n3 Path to Exile (CMD) 25\n";
    let read = rf_app::deckio::import(arena, ix, false);
    let lines: Vec<Value> =
        read.lines.iter().map(|l| json!({ "text": l.text, "what": l.what, "card": l.card, "fix": l.fix })).collect();
    let d = &read.deck;
    write(
        "import.json",
        &json!({ "text": arena, "style": read.style.key(), "styleName": read.style.name(), "name": read.name, "lines": lines,
                 "main": d.main, "side": d.sideboard, "commander": d.commander }),
    );
    let mut exports = serde_json::Map::new();
    for style in ["dck", "mtgo", "arena", "moxfield"] {
        let st = rf_app::deckio::Style::from_key(style).expect("a style");
        exports.insert(style.to_owned(), json!(rf_app::deckio::export(&burn.deck(), st, ix)));
    }
    write("export.json", &Value::Object(exports));
    write("lists.json", &json!({ "sets": ix.recent_sets(16) }));
}

/// What the draft and sealed screens get from the app: the packs there are, a whole draft, a pool of ninety cards to
/// build from, and the rounds of tables of two, five and eight in each state.
fn limited(res: &Path, out: &Path) {
    use rf_app::limited::Limited;
    use rf_app::limited::hub::Hub;
    use rf_app::world::World;
    std::fs::create_dir_all(out).expect("the folder for draft and sealed");
    let world = Arc::new(World::load(res).expect("Forge's cards"));
    let l = Arc::new(Limited::load(world, res));
    let dir = std::env::temp_dir().join(format!("rustyforge-limited-fixtures-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let hub = Hub::new(Arc::clone(&l), dir.clone(), Box::new(|| {}));
    // no computer plays in the background: what is done is what is written here
    hub.stop();
    let write = |name: &str, v: &Value| std::fs::write(out.join(name), v.to_string()).expect("a fixture");
    let id_of = |v: &Value| v["id"].as_str().expect("an id").to_owned();
    let cards_of = |list: &[rf_app::limited::packs::Card]| {
        let mut all = serde_json::Map::new();
        for (i, c) in list.iter().enumerate() {
            all.entry(c.name.clone()).or_insert_with(|| hub.card_value(c, i));
        }
        Value::Object(all)
    };

    // a whole draft of eight, every pick the first card of the pack: the packs the person sees, by name
    let first = hub.start(true, "set:BLB", None, 8, 3).expect("a draft");
    let id = id_of(&first);
    let mut view = first.clone();
    let mut packs = Vec::new();
    let mut cards = serde_json::Map::new();
    while view["phase"] == "draft" {
        let names: Vec<Value> = view["pack"].as_array().expect("a pack").iter().map(|c| c["name"].clone()).collect();
        for c in view["pack"].as_array().expect("a pack") {
            cards.entry(c["name"].as_str().unwrap_or_default().to_owned()).or_insert_with(|| c.clone());
        }
        packs.push(json!({
            "round": view["round"], "pick": view["pick"], "of": view["of"], "total": view["total"],
            "direction": view["direction"], "pack": names,
        }));
        view = hub.pick(&id, 0).expect("a pick");
    }
    write(
        "draft.json",
        &json!({ "id": id, "name": first["name"], "seats": first["seats"], "cards": cards, "packs": packs }),
    );

    // a draft that was left: the start screen says where
    let waiting = hub.start(true, "set:DSK", None, 8, 5).expect("a draft");
    let wid = id_of(&waiting);
    for _ in 0..19 {
        hub.pick(&wid, 0).expect("a pick");
    }
    let _ = hub.start(false, "set:FDN", None, 6, 8).expect("sealed");
    cubes(&l, out);
    write("home.json", &hub.home());

    // a pool of six packs to build from, and the deck the computer would make of it
    let sealed = hub.start(false, "set:ISD", None, 8, 7).expect("sealed");
    let sid = id_of(&sealed);
    let mut pool = events::load(&dir, &sid).expect("the event").seats[0].pool.clone();
    let build = hub.build(&sid).expect("the pool");
    let suggested = hub.suggest(&sid).expect("a deck");
    // the lands are cards too
    for line in build["lands"].as_array().expect("lands") {
        pool.push(rf_app::limited::packs::Card {
            name: line["name"].as_str().unwrap_or_default().to_owned(),
            set: line["set"].as_str().unwrap_or_default().to_owned(),
            number: line["art"].as_str().unwrap_or_default().trim_matches(['[', ']']).to_owned(),
            foil: false,
            rarity: 'L',
            art: 1,
        });
    }
    write(
        "build.json",
        &json!({ "build": build, "suggested": suggested, "cards": cards_of(&pool), "lands": build["lands"] }),
    );

    // the rounds in their states; the person wins every match 2-1, the computers' go by their seat
    let mut rounds = serde_json::Map::new();
    for (key, pod) in [("8", 8usize), ("5", 5), ("2", 2)] {
        let v = hub.start(false, "set:BLB", None, pod, 11).expect("sealed");
        let id = id_of(&v);
        let deck = hub.suggest(&id).expect("a deck");
        let mut states: Vec<(String, Value)> = Vec::new();
        let r1 = hub.ready(&id, &deck).expect("ready");
        states.push(("1".to_owned(), r1));
        let play_round = |round: usize, upto: usize| {
            // the computers' matches of this round, the first `upto` of them
            let ev = events::load(&dir, &id).expect("the event");
            let mut left = upto;
            for (i, m) in ev.rounds[round].matches.iter().enumerate() {
                if m.done || m.a == 0 || m.b == Some(0) {
                    continue;
                }
                if left == 0 {
                    break;
                }
                left -= 1;
                hub.record_match(&id, round, i, if (i + round).is_multiple_of(2) { [2, 0] } else { [1, 2] })
                    .expect("a result");
            }
        };
        let mine = |round: usize| {
            let ev = events::load(&dir, &id).expect("the event");
            let at = ev.rounds[round].matches.iter().position(|m| m.a == 0 || m.b == Some(0)).expect("a match");
            if !ev.rounds[round].matches[at].done {
                hub.record(&id, round, at, [2, 1]).expect("a result");
            }
        };
        play_round(0, 1);
        states.push(("1b".to_owned(), hub.rounds(&id).expect("rounds")));
        play_round(0, 9);
        mine(0);
        states.push(("1c".to_owned(), hub.rounds(&id).expect("rounds")));
        hub.next_round(&id).expect("round two");
        play_round(1, 1);
        states.push(("2".to_owned(), hub.rounds(&id).expect("rounds")));
        mine(1);
        states.push(("2b".to_owned(), hub.rounds(&id).expect("rounds")));
        play_round(1, 9);
        hub.next_round(&id).expect("round three");
        states.push(("3".to_owned(), hub.rounds(&id).expect("rounds")));
        play_round(2, 9);
        mine(2);
        states.push(("over".to_owned(), hub.rounds(&id).expect("rounds")));
        for (name, v) in states {
            rounds.insert(format!("{key}-{name}"), v);
        }
    }
    write("rounds.json", &Value::Object(rounds));
    let _ = std::fs::remove_dir_all(&dir);
    commander(res, out);
    eprintln!("draft and sealed fixtures in {}", out.display());
}

/// What the Commander draft's screens get from the app (`dev/limited/commander.json`, from the real code): a whole draft
/// of Commander Legends where every pick is the first card (with the choice of commander at one pick, in each of its
/// states), the pool that follows with the deck the computer would build, and the tables of eight, five and two drafters
/// in each state.
fn commander(res: &Path, out: &Path) {
    use rf_app::limited::Limited;
    use rf_app::limited::hub::Hub;
    use rf_app::world::World;
    std::fs::create_dir_all(out).expect("the folder for draft and sealed");
    let world = Arc::new(World::load(res).expect("Forge's cards"));
    let l = Arc::new(Limited::load(world, res));
    let dir = std::env::temp_dir().join(format!("rustyforge-commander-fixtures-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let hub = Hub::new(Arc::clone(&l), dir.clone(), Box::new(|| {}));
    hub.stop();
    let id_of = |v: &Value| v["id"].as_str().expect("an id").to_owned();
    let names_of = |v: &Value| -> Vec<String> {
        v.as_array().expect("cards").iter().map(|c| c["name"].as_str().unwrap_or_default().to_owned()).collect()
    };
    const SET: &str = "set:CMR";
    let mut cards = serde_json::Map::new();
    let mut note = |list: &Value| {
        for c in list.as_array().into_iter().flatten() {
            cards.entry(c["name"].as_str().unwrap_or_default().to_owned()).or_insert_with(|| c.clone());
        }
    };
    // the person takes a legendary creature when the pack has one, else the first card
    let choice = |v: &Value| -> usize {
        v["pack"]
            .as_array()
            .and_then(|p| p.iter().position(|c| c["types"].as_str().is_some_and(|t| t.contains("Legendary Creature"))))
            .unwrap_or(0)
    };
    // a draft, and a pick of it where a commander and a partner for it are in the picks: the choice in each state
    let showcase = |seed: i64| -> Option<(usize, serde_json::Map<String, Value>)> {
        let mut view = hub.start(true, SET, None, 8, seed).expect("a draft");
        let aid = id_of(&view);
        let clear = || {
            loop {
                let led = names_of(&hub.open(&aid).expect("the draft")["commander"]["lead"]);
                let Some(first) = led.first() else { break };
                hub.lead(&aid, first, None).expect("a crown");
            }
        };
        let mut at = 0;
        while view["phase"] == "draft" && at < 50 {
            let leads: Vec<String> = view["commander"]["leads"]
                .as_array()
                .expect("leads")
                .iter()
                .filter_map(|n| n.as_str().map(str::to_owned))
                .filter(|n| n != "The Prismatic Piper")
                .collect();
            if at >= 30 {
                for a in &leads {
                    clear();
                    if hub.lead(&aid, a, None).expect("a crown")["commander"]["whole"] != false {
                        continue;
                    }
                    for b in leads.iter().filter(|b| *b != a) {
                        clear();
                        hub.lead(&aid, a, None).expect("a crown");
                        let two = hub.lead(&aid, b, None).expect("a crown")["commander"].clone();
                        if two["lead"].as_array().is_some_and(|l| l.len() == 2) {
                            let mut states = serde_json::Map::new();
                            clear();
                            states.insert("none".to_owned(), hub.open(&aid).expect("the draft")["commander"].clone());
                            states.insert("one".to_owned(), hub.lead(&aid, a, None).expect("one")["commander"].clone());
                            states.insert("two".to_owned(), two);
                            states.insert("a".to_owned(), json!(a));
                            states.insert("b".to_owned(), json!(b));
                            states.insert(
                                "picks".to_owned(),
                                json!(names_of(&hub.open(&aid).expect("the draft")["picks"])),
                            );
                            clear();
                            return Some((at, states));
                        }
                    }
                }
                clear();
            }
            view = hub.pick(&aid, choice(&view)).expect("a pick");
            at += 1;
        }
        None
    };
    let (seed, at, states) = (1..80)
        .find_map(|seed| showcase(seed).map(|(at, states)| (seed, at, states)))
        .expect("a draft with a commander and a partner for it among the picks");
    eprintln!("Commander draft: seed {seed}, pick {at}");

    // the whole draft of that seed, every pick the first card: the packs the person sees
    let first = hub.start(true, SET, None, 8, seed).expect("a draft");
    let id = id_of(&first);
    let mut view = first.clone();
    let mut packs = Vec::new();
    while view["phase"] == "draft" {
        note(&view["pack"]);
        packs.push(json!({
            "round": view["round"], "pick": view["pick"], "of": view["of"], "total": view["total"], "twice": view["twice"],
            "direction": view["direction"], "pack": names_of(&view["pack"]),
        }));
        view = hub.pick(&id, choice(&view)).expect("a pick");
    }
    let picks_at = states["picks"].clone();
    for key in ["none", "one", "two"] {
        if let Some(s) = states.get(key) {
            note(&s["lead"]);
            if !s["free"].is_null() {
                note(&json!([s["free"]]));
            }
        }
    }
    let draft = json!({
        "id": id, "name": first["name"], "seats": first["seats"], "cards": cards, "packs": packs, "at": at,
        "picksAt": picks_at, "states": states,
    });

    // the pool of the whole draft, the person leading with the commander that the computer would choose, and the deck
    let pool_view = {
        let mut v = hub.start(true, SET, None, 8, seed).expect("a draft");
        let mut n = 0;
        while v["phase"] == "draft" {
            // the person's choice of commander and partner is made at the pick that the draft above stopped at
            if n == at {
                for name in [states["a"].as_str(), states["b"].as_str()].into_iter().flatten() {
                    hub.lead(&id_of(&v), name, None).expect("a crown");
                }
            }
            v = hub.pick(&id_of(&v), choice(&v)).expect("a pick");
            n += 1;
        }
        v
    };
    let bid = id_of(&pool_view);
    let data = hub.build(&bid).expect("the pool");
    let suggested = hub.suggest(&bid).expect("a deck");
    let checked = hub.check(&bid, &suggested).expect("a check");
    let mut known = serde_json::Map::new();
    let ev = events::load(&dir, &bid).expect("the event");
    let mut all: Vec<rf_app::limited::packs::Card> = ev.seats[0].pool.clone();
    for line in data["lands"].as_array().expect("lands") {
        all.push(rf_app::limited::packs::Card {
            name: line["name"].as_str().unwrap_or_default().to_owned(),
            set: line["set"].as_str().unwrap_or_default().to_owned(),
            number: line["art"].as_str().unwrap_or_default().trim_matches(['[', ']']).to_owned(),
            foil: false,
            rarity: 'L',
            art: 1,
        });
    }
    for c in &all {
        known.entry(c.name.clone()).or_insert_with(|| hub.card_value(c, 0));
    }
    // what is outside the colors of the commander of the deck: the pool, and the basic lands
    let mut full = suggested.clone();
    full.side = ev.seats[0].pool.iter().map(|c| c.line(1)).collect();
    let about = hub.check(&bid, &full).expect("a check");
    let build = json!({
        "data": data, "suggested": suggested, "checked": checked, "cards": known,
        "outside": about["lead"]["outside"], "leads": about["lead"]["leads"], "free": about["lead"]["free"],
        "lead": about["lead"]["lead"],
    });

    // the tables, in their states; the person has the most points at every table they play, the computers' go by seat
    let mut rounds = serde_json::Map::new();
    for (key, pod) in [("8", 8usize), ("5", 5), ("2", 2)] {
        let mut v = hub.start(true, SET, None, pod, seed + 1).expect("a draft");
        while v["phase"] == "draft" {
            v = hub.pick(&id_of(&v), 0).expect("a pick");
        }
        let rid = id_of(&v);
        let deck = hub.suggest(&rid).expect("a deck");
        let mut states: Vec<(String, Value)> = vec![("1".to_owned(), hub.ready(&rid, &deck).expect("ready"))];
        let computers = |round: usize, upto: usize| {
            let ev = events::load(&dir, &rid).expect("the event");
            let mut left = upto;
            for (i, t) in ev.pods[round].tables.iter().enumerate() {
                if t.done || t.place_of(0).is_some() {
                    continue;
                }
                if left == 0 {
                    break;
                }
                left -= 1;
                let points: Vec<u32> =
                    (0..t.seats.len() as u32).map(|k| (k + i as u32 + round as u32) % t.seats.len() as u32).collect();
                hub.record_table(&rid, round, i, &points).expect("a result");
            }
        };
        let mine = |round: usize| {
            let setup = hub.table_setup(&rid).expect("a table");
            let n = setup.players.len() as u32;
            // you, then the others as they sit: the person wins in the first round, comes second in the second
            let points: Vec<u32> = (0..n).map(|k| if round == 1 { (n - 1 + k) % n } else { n - 1 - k }).collect();
            hub.record_table(&rid, setup.round, setup.table, &points).expect("a result");
        };
        mine(0);
        states.push(("1b".to_owned(), hub.rounds(&rid).expect("rounds")));
        computers(0, 9);
        states.push(("1c".to_owned(), hub.rounds(&rid).expect("rounds")));
        hub.next_round(&rid).expect("round two");
        states.push(("2".to_owned(), hub.rounds(&rid).expect("rounds")));
        mine(1);
        computers(1, 9);
        states.push(("2b".to_owned(), hub.rounds(&rid).expect("rounds")));
        hub.next_round(&rid).expect("round three");
        states.push(("3".to_owned(), hub.rounds(&rid).expect("rounds")));
        mine(2);
        computers(2, 9);
        states.push(("over".to_owned(), hub.rounds(&rid).expect("rounds")));
        for (name, v) in states {
            rounds.insert(format!("{key}-{name}"), v);
        }
    }
    std::fs::write(out.join("commander.json"), json!({ "draft": draft, "build": build, "rounds": rounds }).to_string())
        .expect("a fixture");
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!("Commander draft fixtures in {}", out.display());
}

/// The cube editor's: two of the person's own cubes (a copy of the 360 card Pauper cube, and a small one that cannot be
/// drafted), and a 540 card cube, as the app opens and checks them. The own ones are saved in a folder of their own.
fn cubes(l: &Arc<rf_app::limited::Limited>, out: &Path) {
    let dir = std::env::temp_dir().join(format!("rustyforge-limited-fixtures-cubes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    l.set_cubes_dir(dir.clone());
    let open = |id: &str| l.cube_draft(Some(id), true).expect("a cube");
    let mut pauper = open("cube:Cube Tutor 360 Pauper");
    // 358 cards, as the board says
    pauper.main.truncate(358);
    pauper.name = "Pauper night".to_owned();
    let small = {
        let mut d = open("cube:Cube Tutor 360 Pauper");
        d.main.truncate(40);
        d.name = "Dad\u{2019}s cube".to_owned();
        d
    };
    let big = open("cube:Old School 93-94 (540 Cards, Cube Cobra)");
    // the older first: what is saved last is first in the list
    let small_id = l.save_cube(&small).expect("saved");
    let pauper_id = l.save_cube(&pauper).expect("saved");
    let kept = |d: &rf_app::builder::Draft, id: Option<&str>| {
        let mut d = d.clone();
        d.id = id.map(str::to_owned);
        json!({ "draft": d, "view": l.cube_view(&d, true) })
    };
    let all = json!({
        "own": kept(&pauper, Some(&pauper_id)),
        "small": kept(&small, Some(&small_id)),
        "big": kept(&big, None),
    });
    std::fs::write(out.join("cubes.json"), all.to_string()).expect("a fixture");
}
