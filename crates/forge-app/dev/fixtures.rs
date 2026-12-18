//! Writes boards of automatic games as the window gets them, to look at the page without the app:
//!
//! ```text
//! FORGE_RES=…/forge-gui/res cargo run -j 4 -p forge-app --bin fixtures -- crates/forge-app/dev/fixtures
//! python3 -m http.server -d crates/forge-app 8723   # then open http://127.0.0.1:8723/dev/dev.html
//! ```
//!
//! One game of two players and one Commander game of four. Every player is the simple automatic one; the questions
//! of the first player are written as the window would get them, a few of each turn.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_app::view;
use forge_cards::{CoreType, Supertype};
use forge_engine::agents::Simple;
use forge_engine::decide::{Refusal, Then};
use forge_engine::rules::{CardRules, Phase};
use forge_engine::{Agent, Decision, Game, Library, PlayerId, Question};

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
