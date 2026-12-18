//! RustyForge as a desktop app: the engine plays in the program itself, and the window draws what one player may
//! see and asks that player's questions. Nothing runs anywhere else, except that card pictures come from Scryfall
//! the first time they are shown.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod seat;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;

use forge_app::decks::Deck;
use forge_app::formats::Kind;
use forge_app::pics::{self, Pics, Want};
use forge_app::setup::{self, Settings, Setup};
use forge_app::view;
use forge_app::world::World;
use forge_engine::agents::Simple;
use forge_engine::rng::JavaRandom;
use forge_engine::{Agent, Outcome, PlayerId};
use serde_json::{Value, json};
use tauri::http::Response;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::seat::{Reply, Seat};

/// Everything the window can ask for.
struct Table {
    res: PathBuf,
    /// The cards, formats and decks, loaded in the background as the app starts.
    world: Arc<OnceLock<Result<Arc<World>, String>>>,
    game: Mutex<Option<Running>>,
    /// The last question, for a window that was reloaded.
    asked: Arc<Mutex<Option<Value>>>,
    pics: Arc<Pics>,
    /// The games of a match: best of one, three or five.
    matchup: Arc<Mutex<Option<Match>>>,
}

/// A game being played: where answers go, and the flag that ends it.
struct Running {
    answers: mpsc::Sender<Reply>,
    stop: Arc<AtomicBool>,
}

/// One, three or five games with the same decks, and who won which.
struct Match {
    kind: Kind,
    players: Vec<(String, Deck)>,
    games: u32,
    played: u32,
    /// Games won, by seat; the window's player first.
    wins: Vec<u32>,
    seed: i64,
}

impl Match {
    /// The score as the window shows it.
    fn json(&self) -> Value {
        let names: Vec<&str> = self.players.iter().map(|(n, _)| n.as_str()).collect();
        json!({ "games": self.games, "played": self.played, "wins": self.wins, "names": names, "over": self.over() })
    }

    /// Over once somebody has won more than half of the games, or all were played.
    fn over(&self) -> bool {
        self.wins.iter().any(|w| *w * 2 > self.games) || self.played >= self.games
    }
}

fn res() -> PathBuf {
    std::env::var_os("FORGE_RES").map_or_else(|| PathBuf::from("../forge/forge-gui/res"), PathBuf::from)
}

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn world(table: &Table) -> Result<Arc<World>, String> {
    forge_app::world::shared(&table.world, &table.res)
}

/// What the menus offer: kinds of game, formats, decks, and the settings and last setup.
#[tauri::command(async)]
fn catalog(table: State<'_, Table>) -> Result<Value, String> {
    let world = world(&table)?;
    let mut out = world.catalog();
    out["settings"] = json!(setup::load::<Settings>(&setup::settings_file()));
    let file = setup::setup_file();
    out["setup"] = if file.exists() { json!(setup::load::<Setup>(&file)) } else { json!(Setup::default()) };
    out["own"] = json!(world.folders.own.display().to_string());
    out["forge"] = json!(world.folders.forge_user.as_ref().map(|p| p.display().to_string()));
    Ok(out)
}

/// What is wrong with each deck for this game, by id.
#[tauri::command(async)]
fn problems(table: State<'_, Table>, kind: String, format: String) -> Result<Value, String> {
    let kind = Kind::from_key(&kind).ok_or("No such game")?;
    Ok(world(&table)?.problems(kind, &format))
}

#[tauri::command]
fn save_setup(setup: Setup) -> Result<(), String> {
    setup::save(&setup::setup_file(), &setup)
}

#[tauri::command]
fn save_settings(table: State<'_, Table>, settings: Settings) -> Result<(), String> {
    table.pics.set_downloads(settings.pictures);
    setup::save(&setup::settings_file(), &settings)
}

/// Starts a match as the setup table says: the decks are read or made, checked as Forge checks them, and the first
/// game begins.
#[tauri::command(async)]
fn start(app: AppHandle, table: State<'_, Table>, setup: Setup, seed: i64) -> Result<Value, String> {
    leave(table.clone());
    let _ = setup::save(&setup::setup_file(), &setup);
    let world = world(&table)?;
    let kind = setup.kind();
    let settings: Settings = setup::load(&setup::settings_file());
    let rng = JavaRandom::new(seed);
    let mut seats = vec![(settings.name.clone(), &setup.you, false)];
    seats.extend(setup.opponents().into_iter().map(|s| (s.name.clone(), s, true)));
    if seats.len() < 2 {
        return Err("Seat somebody across the table.".into());
    }
    let mut players = Vec::new();
    for (name, seat, ai) in seats {
        let deck = world.deck(&setup, seat, ai, &rng).map_err(|e| format!("{name}: {e}"))?;
        // a deck made at random is made to fit; only one that was chosen is checked
        if !seat.deck.starts_with("random:")
            && let Some((short, long)) = world.problem(kind, world.format(&setup.format), &deck)
        {
            return Err(format!("{name}: {short} ({}: {long})", deck.name));
        }
        let name = if name.trim().is_empty() { "You".to_owned() } else { name };
        players.push((name, deck));
    }
    let games = u32::from(setup.games.clamp(1, 5)) | 1;
    let wins = vec![0; players.len()];
    let shown: Vec<Value> = players.iter().map(|(n, d)| json!({ "name": n, "deck": d.name })).collect();
    *table.matchup.lock().map_err(error)? = Some(Match { kind, players, games, played: 0, wins, seed });
    play_next(&app, &table, &world)?;
    Ok(json!({ "players": shown }))
}

/// The next game of the match.
#[tauri::command(async)]
fn next_game(app: AppHandle, table: State<'_, Table>) -> Result<(), String> {
    let world = world(&table)?;
    if table.matchup.lock().map_err(error)?.as_ref().is_none_or(Match::over) {
        return Err("The match is over.".into());
    }
    play_next(&app, &table, &world)
}

/// Plays the next game of the match in its own thread.
fn play_next(app: &AppHandle, table: &Table, world: &Arc<World>) -> Result<(), String> {
    let (kind, players, seed) = {
        let m = table.matchup.lock().map_err(error)?;
        let m = m.as_ref().ok_or("No match")?;
        (m.kind, m.players.clone(), m.seed + i64::from(m.played))
    };
    for (_, deck) in &players {
        for l in deck.all().chain(&deck.extra) {
            table.pics.note_deck(&format!("{} {}|{}", l.count, l.name, l.set.as_deref().unwrap_or("")));
        }
    }
    let opponents = players.len() - 1;
    let mut game = setup::game(&world.library, kind, players, &world.cards, seed, true)?;
    if let Ok(mut asked) = table.asked.lock() {
        *asked = None;
    }
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    *table.game.lock().map_err(error)? = Some(Running { answers: tx, stop: Arc::clone(&stop) });
    let asked = Arc::clone(&table.asked);
    let asked_after = Arc::clone(&table.asked);
    let matchup = Arc::clone(&table.matchup);
    let app = app.clone();
    thread::Builder::new()
        .name("game".into())
        .stack_size(64 << 20)
        .spawn(move || {
            let seat = Seat::new(app.clone(), rx, Arc::clone(&stop), asked);
            let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(seat)];
            // every computer player is the engine's simple one, whatever its seat chose: there is no other yet
            agents.extend((0..opponents).map(|_| Box::new(Simple::default()) as Box<dyn Agent>));
            let result = game.play(&mut agents, u32::MAX);
            if stop.load(Ordering::SeqCst) {
                return;
            }
            let (text, winner) = match result {
                Ok(Outcome::Finished(Some(p))) => {
                    (format!("{} won on turn {}.", game.player(p).name, game.turn), Some(p))
                }
                Ok(_) => ("The game is a draw.".to_owned(), None),
                Err(e) => (format!("The game cannot go on: {e:?}"), None),
            };
            let score = matchup.lock().ok().and_then(|mut m| {
                let m = m.as_mut()?;
                m.played += 1;
                if let Some(w) = winner.and_then(|p| m.wins.get_mut(usize::from(p.0))) {
                    *w += 1;
                }
                Some(m.json())
            });
            let board = view::board(&game, PlayerId(0), None);
            let won = winner == Some(PlayerId(0));
            let over = json!({ "over": text, "won": won, "board": board, "match": score });
            if let Ok(mut asked) = asked_after.lock() {
                *asked = Some(over);
            }
            let _ = app.emit("over", json!({ "text": text, "won": won, "view": board, "match": score }));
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

/// Closes the app.
#[tauri::command]
fn quit(app: AppHandle, table: State<'_, Table>) {
    leave(table);
    app.exit(0);
}

/// The question that waits for an answer, if any, and the match it is in.
#[tauri::command]
fn current(table: State<'_, Table>) -> Option<Value> {
    let mut asked = table.asked.lock().ok()?.clone()?;
    if let Some(m) = table.matchup.lock().ok()?.as_ref() {
        asked["match"] = m.json();
    }
    Some(asked)
}

/// Ends the match: the game being played, and those that would come after it.
#[tauri::command]
fn quit_match(table: State<'_, Table>) {
    leave(table.clone());
    if let Ok(mut m) = table.matchup.lock() {
        *m = None;
    }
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
    let settings: Settings = setup::load(&setup::settings_file());
    pics.set_downloads(settings.pictures);
    // the cards and decks load while the menu is drawn, and then what the engine can play
    let world: Arc<OnceLock<Result<Arc<World>, String>>> = Arc::default();
    let (loading, from) = (Arc::clone(&world), res.clone());
    let spawned = thread::Builder::new().name("load".into()).spawn(move || {
        if let Ok(w) = forge_app::world::shared(&loading, &from) {
            w.playable();
        }
    });
    if let Err(e) = spawned {
        eprintln!("No thread to load the cards: {e}");
    }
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
                world,
                game: Mutex::new(None),
                asked: Arc::new(Mutex::new(None)),
                pics,
                matchup: Arc::default(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            catalog,
            problems,
            save_setup,
            save_settings,
            start,
            next_game,
            answer,
            block,
            confirm,
            cancel,
            pass_turn,
            leave,
            quit_match,
            quit,
            current
        ])
        .run(tauri::generate_context!())
        .expect("the window could not be opened");
}
