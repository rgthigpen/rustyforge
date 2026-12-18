//! RustyForge as a desktop app: the engine plays in the program itself, and the window draws what one player may
//! see and asks that player's questions. Nothing runs anywhere else.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod seat;
mod view;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use forge_engine::agents::Simple;
use forge_engine::rules::CardRules;
use forge_engine::{Agent, Game, Library, Outcome, PlayerId};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::seat::{Reply, Seat};

/// Everything the window can ask for.
struct Table {
    res: PathBuf,
    library: Mutex<Option<Library>>,
    game: Mutex<Option<Running>>,
    /// The last question, for a window that was reloaded.
    asked: Arc<Mutex<Option<Value>>>,
}

/// A game being played: where answers go, and the flag that ends it.
struct Running {
    answers: mpsc::Sender<Reply>,
    stop: Arc<AtomicBool>,
}

fn res() -> PathBuf {
    std::env::var_os("FORGE_RES").map_or_else(|| PathBuf::from("../forge/forge-gui/res"), PathBuf::from)
}

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Forge's ready-made decks, by file name.
#[tauri::command]
fn decks(table: State<'_, Table>) -> Result<Vec<String>, String> {
    let dir = table.res.join("geneticaidecks");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".dck").map(str::to_owned))
        .collect();
    names.sort();
    Ok(names)
}

fn library(table: &Table) -> Result<Library, String> {
    let mut loaded = table.library.lock().map_err(error)?;
    if loaded.is_none() {
        *loaded = Some(Library::load(&table.res).map_err(error)?);
    }
    Ok(loaded.clone().expect("loaded above"))
}

type Deck = Vec<Arc<CardRules>>;

/// A deck from Forge's ready-made ones, with its cards outside the game.
fn deck(library: &Library, res: &Path, name: &str) -> Result<(String, Deck, Deck), String> {
    let file = res.join("geneticaidecks").join(format!("{name}.dck"));
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let cards = library
        .deck(&text)
        .map_err(|errors| format!("{name}: {}", errors.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; ")))?;
    let (outside, _) = library.sideboard(&text);
    Ok((name.to_owned(), cards, outside))
}

/// Starts a game of the first deck, played in the window, against the second, played by the simple automatic player.
#[tauri::command]
fn start(app: AppHandle, table: State<'_, Table>, mine: String, theirs: String, seed: i64) -> Result<(), String> {
    leave(table.clone());
    let library = library(&table)?;
    let mut decks = vec![deck(&library, &table.res, &mine)?, deck(&library, &table.res, &theirs)?];
    decks[0].0 = "You".to_owned();
    decks[1].0 = format!("Opponent ({})", decks[1].0);
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    *table.game.lock().map_err(error)? = Some(Running { answers: tx, stop: Arc::clone(&stop) });
    let asked = Arc::clone(&table.asked);
    thread::Builder::new()
        .name("game".into())
        .stack_size(64 << 20)
        .spawn(move || {
            let outside: Vec<_> = decks.iter().map(|(_, _, o)| o.clone()).collect();
            let decks = decks.into_iter().map(|(n, d, _)| (n, d)).collect();
            let mut game = Game::new(library, decks, seed, true);
            for (p, cards) in game.player_ids().zip(outside) {
                game.add_sideboard(p, cards);
            }
            let seat = Seat::new(app.clone(), rx, Arc::clone(&stop), asked);
            let mut agents: [Box<dyn Agent>; 2] = [Box::new(seat), Box::new(Simple::default())];
            let result = game.play(&mut agents, u32::MAX);
            let text = match result {
                _ if stop.load(Ordering::SeqCst) => "You left the game.".to_owned(),
                Ok(Outcome::Finished(Some(p))) => format!("{} won on turn {}.", game.player(p).name, game.turn),
                Ok(_) => "The game is a draw.".to_owned(),
                Err(e) => format!("The game cannot go on: {e:?}"),
            };
            let _ = app.emit("over", json!({ "text": text, "view": view::board(&game, PlayerId(0)) }));
        })
        .map_err(error)?;
    Ok(())
}

#[tauri::command]
fn answer(table: State<'_, Table>, picks: Vec<usize>) -> Result<(), String> {
    send(&table, Reply::Pick(picks))
}

/// Passes until the next turn, unless something is on the stack.
#[tauri::command]
fn pass_turn(table: State<'_, Table>) -> Result<(), String> {
    send(&table, Reply::PassTurn)
}

fn send(table: &Table, reply: Reply) -> Result<(), String> {
    let game = table.game.lock().map_err(error)?;
    let running = game.as_ref().ok_or("No game is being played.")?;
    running.answers.send(reply).map_err(|_| "The game is over.".to_owned())
}

/// Ends the game at once, whatever it is waiting for.
#[tauri::command]
fn leave(table: State<'_, Table>) {
    if let Some(running) = table.game.lock().ok().and_then(|mut g| g.take()) {
        running.stop.store(true, Ordering::SeqCst);
        // dropping the sender wakes up the game if it waits for an answer
    }
    if let Ok(mut asked) = table.asked.lock() {
        *asked = None;
    }
}

/// The question that waits for an answer, if any.
#[tauri::command]
fn current(table: State<'_, Table>) -> Option<Value> {
    table.asked.lock().ok()?.clone()
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            app.manage(Table {
                res: res(),
                library: Mutex::new(None),
                game: Mutex::new(None),
                asked: Arc::new(Mutex::new(None)),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![decks, start, answer, pass_turn, leave, current])
        .run(tauri::generate_context!())
        .expect("the window could not be opened");
}
