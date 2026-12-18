//! Writes boards of automatic games as the window gets them, to look at the page without the app:
//!
//! ```text
//! FORGE_RES=…/forge-gui/res cargo run -j 4 -p forge-app --bin fixtures -- crates/forge-app/dev/fixtures
//! python3 -m http.server -d crates/forge-app 8723   # then open http://127.0.0.1:8723/dev/dev.html
//! ```
//!
//! One game of two players and one Commander game of four. Every player is the simple automatic one; the questions
//! of the first player are written as the window would get them, a few of each turn. Then a position made by hand in
//! which cards are played by clicking (`play-*`): a card with several ways to play it, a spell that is choosing its
//! target, and what spells and abilities will tap and trigger before they are done. And positions for combat
//! (`fight-*`): a crowd that attacks a player and a planeswalker, four players, blocking a crowd, a refusal, exerting,
//! and dividing damage among blockers.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_app::{trial, view};
use forge_cards::{CoreType, Supertype};
use forge_engine::agents::Simple;
use forge_engine::decide::Choice;
use forge_engine::decide::{Refusal, Then};
use forge_engine::rules::{CardRules, CounterKind, Phase, Zone};
use forge_engine::state::Target;
use forge_engine::{Agent, Decision, Game, Library, PlayerId, Question};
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
    let out = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "crates/forge-app/dev/fixtures".to_owned()));
    let res = PathBuf::from(std::env::var_os("FORGE_RES").expect("FORGE_RES names Forge's res folder"));
    std::fs::create_dir_all(&out).expect("the fixture folder");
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
    index.extend(fighting(&library, &out));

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
    let d = Decision { player: me, question: Question::Priority, source: None, choices, min: 1, max: 1 };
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
            Choice::CastAs(c, way) => *c == id && way.face != forge_engine::rules::Face::Original,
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

fn fighting(library: &Library, out: &Path) -> Vec<String> {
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
    let put = |game: &mut Game, who: PlayerId, name: &str, n: usize| -> Vec<forge_engine::state::CardId> {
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
            let mut done: Vec<forge_engine::state::CardId> = Vec::new();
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
