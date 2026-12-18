//! RustyForge as a desktop app: the engine plays in the program itself, and the window draws what one player may
//! see and asks that player's questions. Nothing runs anywhere else, except that card pictures come from Scryfall
//! the first time they are shown.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod seat;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use forge_app::pics::{self, Pics, Want};
use forge_app::view;
use forge_engine::agents::Simple;
use forge_engine::rules::CardRules;
use forge_engine::{Agent, Game, Library, Outcome, PlayerId};
use serde_json::{Value, json};
use tauri::http::Response;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::seat::{Reply, Seat};

/// Everything the window can ask for.
struct Table {
    res: PathBuf,
    library: Mutex<Option<Library>>,
    game: Mutex<Option<Running>>,
    /// The last question, for a window that was reloaded.
    asked: Arc<Mutex<Option<Value>>>,
    pics: Arc<Pics>,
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
    // `RUSTYFORGE_DECKS=yours,theirs` lists those first, which the menu starts with: to try out a deck quickly
    if let Ok(first) = std::env::var("RUSTYFORGE_DECKS") {
        for name in first.split(',').rev() {
            if let Some(i) = names.iter().position(|n| n == name.trim()) {
                let name = names.remove(i);
                names.insert(0, name);
            }
        }
    }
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

/// A deck from Forge's ready-made ones, with its cards outside the game. Its printings are noted for the pictures.
fn deck(library: &Library, res: &Path, pics: &Pics, name: &str) -> Result<(String, Deck, Deck), String> {
    let file = res.join("geneticaidecks").join(format!("{name}.dck"));
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let cards = library
        .deck(&text)
        .map_err(|errors| format!("{name}: {}", errors.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; ")))?;
    let (outside, _) = library.sideboard(&text);
    pics.note_deck(&text);
    Ok((name.to_owned(), cards, outside))
}

/// Starts a game of the first deck, played in the window, against the second, played by the simple automatic player
/// for each of `opponents` (one to three).
#[tauri::command]
fn start(
    app: AppHandle,
    table: State<'_, Table>,
    mine: String,
    theirs: String,
    opponents: Option<usize>,
    seed: i64,
) -> Result<(), String> {
    leave(table.clone());
    let library = library(&table)?;
    let opponents = opponents.unwrap_or(1).clamp(1, 3);
    let mut decks = vec![deck(&library, &table.res, &table.pics, &mine)?];
    decks[0].0 = "You".to_owned();
    for i in 0..opponents {
        let mut d = deck(&library, &table.res, &table.pics, &theirs)?;
        d.0 = if opponents == 1 { "Opponent".to_owned() } else { format!("Opponent {}", i + 1) };
        decks.push(d);
    }
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    *table.game.lock().map_err(error)? = Some(Running { answers: tx, stop: Arc::clone(&stop) });
    let asked = Arc::clone(&table.asked);
    let asked_after = Arc::clone(&table.asked);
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
            let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(seat)];
            agents.extend((0..opponents).map(|_| Box::new(Simple::default()) as Box<dyn Agent>));
            let result = game.play(&mut agents, u32::MAX);
            let text = match result {
                _ if stop.load(Ordering::SeqCst) => "You left the game.".to_owned(),
                Ok(Outcome::Finished(Some(p))) => format!("{} won on turn {}.", game.player(p).name, game.turn),
                Ok(_) => "The game is a draw.".to_owned(),
                Err(e) => format!("The game cannot go on: {e:?}"),
            };
            let board = view::board(&game, PlayerId(0), None);
            // kept for a window that is reloaded, as a question is; unless the game was left on purpose
            if !stop.load(Ordering::SeqCst)
                && let Ok(mut asked) = asked_after.lock()
            {
                *asked = Some(json!({ "over": text, "board": board }));
            }
            let _ = app.emit("over", json!({ "text": text, "view": board }));
        })
        .map_err(error)?;
    Ok(())
}

#[tauri::command]
fn answer(table: State<'_, Table>, picks: Vec<usize>) -> Result<(), String> {
    send(&table, Reply::Pick(picks))
}

/// Declares all blocks at once: pairs of a blocker and the attacker it blocks.
#[tauri::command]
fn block(table: State<'_, Table>, pairs: Vec<[u32; 2]>) -> Result<(), String> {
    send(&table, Reply::Blocks(pairs.into_iter().map(|[b, a]| (b, a)).collect()))
}

/// Does what is being tried.
#[tauri::command]
fn confirm(table: State<'_, Table>) -> Result<(), String> {
    send(&table, Reply::Confirm)
}

/// Takes back what is being tried.
#[tauri::command]
fn cancel(table: State<'_, Table>) -> Result<(), String> {
    send(&table, Reply::Cancel)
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

/// A card picture for `card://localhost/<key>`, where the key is what the board names it by. Not found when there is
/// none, or not yet: the window then draws the card itself.
fn picture(pics: &Pics, path: &str) -> Response<Vec<u8>> {
    let key = pics::decode(path.trim_start_matches('/'));
    let found = Want::parse(&key).and_then(|want| pics.get(&want));
    let response = match found {
        Some(bytes) => {
            let png = bytes.starts_with(b"\x89PNG");
            Response::builder()
                .status(200)
                .header("Content-Type", if png { "image/png" } else { "image/jpeg" })
                .header("Cache-Control", "max-age=31536000, immutable")
                .body(bytes)
        }
        None => Response::builder().status(404).body(Vec::new()),
    };
    response.unwrap_or_else(|_| Response::new(Vec::new()))
}

fn main() {
    let res = res();
    let pics = Arc::new(Pics::new(res.clone(), pics::cache_dir()));
    let served = Arc::clone(&pics);
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("card", move |_ctx, request, responder| {
            let pics = Arc::clone(&served);
            let path = request.uri().path().to_owned();
            // a download waits for its turn with Scryfall, and the window must not
            let spawned = thread::Builder::new().name("picture".into()).spawn(move || {
                responder.respond(picture(&pics, &path));
            });
            if let Err(e) = spawned {
                eprintln!("No thread for a picture: {e}");
            }
        })
        .setup(move |app| {
            app.manage(Table {
                res,
                library: Mutex::new(None),
                game: Mutex::new(None),
                asked: Arc::new(Mutex::new(None)),
                pics,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            decks, start, answer, block, confirm, cancel, pass_turn, leave, current
        ])
        .run(tauri::generate_context!())
        .expect("the window could not be opened");
}
