//! RustyForge as a desktop app: the engine plays in the program itself, and the window draws what one player may
//! see and asks that player's questions. Nothing runs anywhere else, except that card pictures come from Scryfall
//! the first time they are shown.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod seat;
mod update;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;

use forge_app::builder::{self, Draft};
use forge_app::deckio;
use forge_app::decks::Deck;
use forge_app::formats::Kind;
use forge_app::limited::Limited;
use forge_app::limited::events;
use forge_app::limited::hub::Hub;
use forge_app::pics::{self, Pics, Want};
use forge_app::savefile;
use forge_app::setup::{self, Settings, Setup, StopSet};
use forge_app::stops::GameStops;
use forge_app::view;
use forge_app::world::World;
use forge_engine::agents::Simple;
use forge_engine::rng::JavaRandom;
use forge_engine::{Agent, Decision, Game, Outcome, PlayerId, Question};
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
    /// The stops of every player in the game that is being played.
    stops: Arc<Mutex<GameStops>>,
    /// The settings as they are now, for the game that is being played to see.
    live: Arc<Mutex<Settings>>,
    /// Draft and sealed, loaded when first asked for.
    hub: OnceLock<Arc<Hub>>,
}

/// The computer player with a pause before what it does, so that it can be followed (the settings' pace).
struct Paced {
    inner: Box<dyn Agent>,
    live: Arc<Mutex<Settings>>,
    stop: Arc<AtomicBool>,
}

impl Agent for Paced {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        let answer = self.inner.decide(game, d);
        // only what it does is worth a pause: not passing, and not what it is asked in between
        if d.question == Question::Priority && answer.first().is_some_and(|i| *i != 0) {
            let ms = self.live.lock().map_or(250, |s| s.pace_ms());
            let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
            while std::time::Instant::now() < end && !self.stop.load(Ordering::SeqCst) {
                thread::sleep(std::time::Duration::from_millis(25));
            }
        }
        answer
    }

    fn concedes(&mut self, game: &Game, player: PlayerId) -> bool {
        self.inner.concedes(game, player)
    }

    fn has_priority(&mut self, game: &Game, player: PlayerId, choices: &[forge_engine::Choice]) -> bool {
        self.inner.has_priority(game, player, choices)
    }

    fn settled(&mut self, game: &Game, d: &Decision, answer: &[usize]) {
        self.inner.settled(game, d, answer);
    }
}

/// The computer player that a seat chose: the AI of `forge-ai`, or the engine's simple one.
fn computer(ai: &str, seed: i64, planning: bool) -> Box<dyn Agent> {
    if ai == "Simple" {
        return Box::new(Simple::default());
    }
    let mut player = forge_ai::Ai::new(seed);
    player.planning = planning;
    Box::new(player)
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
    /// Which computer player sits in each seat after the window's, `Default` or `Simple`.
    ais: Vec<String>,
    games: u32,
    played: u32,
    /// Games won, by seat; the window's player first.
    wins: Vec<u32>,
    seed: i64,
    /// The match of a draft or sealed event, whose result goes into the event when it is over.
    link: Option<Link>,
}

/// Where the result of a match of an event goes.
#[derive(Clone)]
struct Link {
    event: String,
    round: usize,
    pairing: usize,
}

impl Match {
    /// A game is over: the seat that won it has one more. A match of an event that is over goes into the event.
    fn count(&mut self, winner: Option<usize>, hub: Option<&Arc<Hub>>) {
        self.played += 1;
        if let Some(w) = winner.and_then(|i| self.wins.get_mut(i)) {
            *w += 1;
        }
        if self.over()
            && let (Some(link), Some(hub)) = (&self.link, hub)
        {
            let wins = [0, 1].map(|i| u8::try_from(self.wins.get(i).copied().unwrap_or(0)).unwrap_or(2));
            if let Err(e) = hub.record(&link.event, link.round, link.pairing, wins) {
                eprintln!("The result of the match could not be kept: {e}");
            }
        }
    }

    /// The score as the window shows it.
    fn json(&self) -> Value {
        let names: Vec<&str> = self.players.iter().map(|(n, _)| n.as_str()).collect();
        json!({
            "games": self.games, "played": self.played, "wins": self.wins, "names": names, "over": self.over(),
            "limited": self.link.as_ref().map(|l| l.event.clone()),
        })
    }

    /// Over once somebody has won more than half of the games, or all were played.
    fn over(&self) -> bool {
        self.wins.iter().any(|w| *w * 2 > self.games) || self.played >= self.games
    }
}

/// What the window says when there are no cards to play with.
const NO_CARDS: &str = "The cards are missing. Reinstall RustyForge.";

/// Where the cards are (`forge_app::world::find_res`); the app's own folder is in its bundle.
fn res(context: &tauri::Context) -> Option<PathBuf> {
    let bundled = tauri::utils::platform::resource_dir(context.package_info(), &tauri::utils::Env::default())
        .ok()
        .map(|dir| dir.join("res"));
    let from_env = std::env::var_os("FORGE_RES").map(PathBuf::from);
    forge_app::world::find_res(from_env, bundled, PathBuf::from("../forge/forge-gui/res"), |p| p.exists())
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
    let settings: Settings = setup::load(&setup::settings_file());
    world.apply(&settings);
    let mut out = world.catalog();
    out["settings"] = json!(settings);
    out["version"] = json!(env!("CARGO_PKG_VERSION"));
    let file = setup::setup_file();
    out["setup"] = if file.exists() { json!(setup::load::<Setup>(&file)) } else { json!(Setup::default()) };
    out["own"] = json!(world.folders.own().display().to_string());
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

/// Stores the settings, and lets what depends on them know. What the page cannot change (the folders) stays as it was.
#[tauri::command]
fn save_settings(table: State<'_, Table>, settings: Settings) -> Result<(), String> {
    let old: Settings = setup::load(&setup::settings_file());
    let settings = Settings { folder: old.folder, decks_folder: old.decks_folder, ..settings };
    table.pics.set_downloads(settings.pictures);
    table.pics.set_rule(settings.rule());
    if let Some(Ok(world)) = table.world.get() {
        world.apply(&settings);
    }
    if let Ok(mut live) = table.live.lock() {
        *live = settings.clone();
    }
    setup::save(&setup::settings_file(), &settings)
}

/// Turns a stop on or off for one player, for this game only. Everyone's stops, by seat.
#[tauri::command]
fn set_stop(table: State<'_, Table>, player: usize, step: usize, on: bool) -> Result<Vec<StopSet>, String> {
    let mut stops = table.stops.lock().map_err(error)?;
    if !stops.set(player, step, on) {
        return Err("No such stop.".into());
    }
    Ok(stops.players.clone())
}

/// How much room the pictures take, and where they are.
#[tauri::command(async)]
fn cache_info(table: State<'_, Table>) -> Value {
    json!({ "bytes": pics::size_of(table.pics.dir()), "dir": table.pics.dir().display().to_string() })
}

/// Deletes the pictures that RustyForge keeps, and nothing else; they come again from Scryfall when they are needed.
#[tauri::command(async)]
fn clear_cache(table: State<'_, Table>) -> Result<Value, String> {
    let freed = pics::clear_cache(table.pics.dir())?;
    Ok(json!({ "freed": freed, "bytes": pics::size_of(table.pics.dir()) }))
}

/// Moves the player's decks to another folder, chosen in a native window, and keeps them there from now on. The
/// folder, or None if the player cancels.
#[tauri::command(async)]
fn move_decks(app: AppHandle, table: State<'_, Table>) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let world = world(&table)?;
    let from = world.folders.own();
    let Some(to) = app.dialog().file().set_directory(&from).blocking_pick_folder().and_then(|p| p.into_path().ok())
    else {
        return Ok(None);
    };
    forge_app::decks::move_decks(&from, &to)?;
    let mut settings: Settings = setup::load(&setup::settings_file());
    settings.decks_folder = to.display().to_string();
    setup::save(&setup::settings_file(), &settings)?;
    world.folders.set_own(to.clone());
    world.read_decks();
    Ok(Some(to.display().to_string()))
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
    world.apply(&settings);
    let rng = JavaRandom::new(seed);
    let mut seats = vec![(settings.name.clone(), &setup.you, false)];
    seats.extend(setup.opponents().into_iter().map(|s| (s.name.clone(), s, true)));
    if seats.len() < 2 {
        return Err("Seat somebody across the table.".into());
    }
    let mut players = Vec::new();
    let ais: Vec<String> = seats.iter().skip(1).map(|(_, seat, _)| seat.ai.clone()).collect();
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
    *table.matchup.lock().map_err(error)? =
        Some(Match { kind, players, ais, games, played: 0, wins, seed, link: None });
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
    let (kind, players, ais, seed) = {
        let m = table.matchup.lock().map_err(error)?;
        let m = m.as_ref().ok_or("No match")?;
        (m.kind, m.players.clone(), m.ais.clone(), m.seed + i64::from(m.played))
    };
    for (_, deck) in &players {
        for l in deck.all().chain(&deck.extra) {
            table.pics.note_deck(&format!("{} {}", l.count, l.request()));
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
    if let Ok(mut stops) = table.stops.lock() {
        let settings = table.live.lock().map(|s| s.clone()).unwrap_or_default();
        *stops = GameStops::start(opponents + 1, &settings);
    }
    let (stops, live) = (Arc::clone(&table.stops), Arc::clone(&table.live));
    let asked = Arc::clone(&table.asked);
    let asked_after = Arc::clone(&table.asked);
    let matchup = Arc::clone(&table.matchup);
    let hub = table.hub.get().cloned();
    let app = app.clone();
    thread::Builder::new()
        .name("game".into())
        .stack_size(64 << 20)
        .spawn(move || {
            let seat = Seat::new(app.clone(), rx, Arc::clone(&stop), asked, stops, Arc::clone(&live));
            let mut agents: Vec<Box<dyn Agent>> = vec![Box::new(seat)];
            // the computer players: what each seat chose, planning ahead if the settings say so
            let planning = live.lock().map_or(true, |s| s.planning);
            agents.extend((0..opponents).map(|i| {
                let ai = ais.get(i).map_or("Default", String::as_str);
                let inner = computer(ai, seed.wrapping_add(i as i64), planning);
                Box::new(Paced { inner, live: Arc::clone(&live), stop: Arc::clone(&stop) }) as Box<dyn Agent>
            }));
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
                m.count(winner.map(|p| usize::from(p.0)), hub.as_ref());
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

/// The number of the newer version that was downloaded and waits for a restart, if there is one.
#[tauri::command]
fn update_ready(updates: State<'_, update::Updates>) -> Option<String> {
    updates.version()
}

/// Installs the version that waits and starts the app again. Whatever game is played is left.
#[tauri::command]
fn update_restart(app: AppHandle, table: State<'_, Table>, updates: State<'_, update::Updates>) -> Result<(), String> {
    leave(table);
    updates.restart(&app)
}

/// Closes the app.
#[tauri::command]
fn quit(app: AppHandle, table: State<'_, Table>) {
    if let Some(hub) = table.hub.get() {
        hub.stop();
    }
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

// ---- draft and sealed -----------------------------------------------------------------------------------------

/// The draft and sealed side of the app, loaded the first time it is asked for.
fn hub(app: &AppHandle, table: &Table) -> Result<Arc<Hub>, String> {
    if let Some(h) = table.hub.get() {
        return Ok(Arc::clone(h));
    }
    let limited = Arc::new(Limited::load(world(table)?, &table.res));
    let handle = app.clone();
    let hub = Hub::new(
        limited,
        events::dir(),
        Box::new(move || {
            let _ = handle.emit("limited", ());
        }),
    );
    Ok(Arc::clone(table.hub.get_or_init(|| hub)))
}

fn fresh_seed() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| i64::from(d.subsec_nanos()) + d.as_secs() as i64 % 1_000_000 * 1000)
}

/// What can be opened, and the events that are not over.
#[tauri::command(async)]
fn limited_home(app: AppHandle, table: State<'_, Table>) -> Result<Value, String> {
    Ok(hub(&app, &table)?.home())
}

/// Opens packs: a draft or a sealed pool of a set, a cube or the like, or of a mix of sets (`packs`), for so many
/// players.
#[tauri::command(async)]
fn limited_start(
    app: AppHandle,
    table: State<'_, Table>,
    draft: bool,
    product: String,
    packs: Option<Vec<Option<String>>>,
    pod: usize,
) -> Result<Value, String> {
    hub(&app, &table)?.start(draft, &product, packs.as_deref(), pod, fresh_seed())
}

/// An event as it is: its draft, deck or rounds.
#[tauri::command(async)]
fn limited_open(app: AppHandle, table: State<'_, Table>, id: String) -> Result<Value, String> {
    hub(&app, &table)?.open(&id)
}

#[tauri::command(async)]
fn limited_pick(app: AppHandle, table: State<'_, Table>, id: String, index: usize) -> Result<Value, String> {
    hub(&app, &table)?.pick(&id, index)
}

#[tauri::command(async)]
fn limited_delete(app: AppHandle, table: State<'_, Table>, id: String) -> Result<(), String> {
    hub(&app, &table)?.delete(&id)
}

/// The deck to build from the pool of an event.
#[tauri::command(async)]
fn limited_build(app: AppHandle, table: State<'_, Table>, id: String) -> Result<Value, String> {
    hub(&app, &table)?.build(&id)
}

#[tauri::command(async)]
fn limited_suggest(app: AppHandle, table: State<'_, Table>, id: String) -> Result<Draft, String> {
    hub(&app, &table)?.suggest(&id)
}

/// Keeps the deck as it is while it is built.
#[tauri::command(async)]
fn limited_deck(app: AppHandle, table: State<'_, Table>, id: String, draft: Draft) -> Result<(), String> {
    hub(&app, &table)?.save_deck(&id, &draft)
}

/// The deck is chosen; the rounds begin (or go on).
#[tauri::command(async)]
fn limited_ready(app: AppHandle, table: State<'_, Table>, id: String, draft: Draft) -> Result<Value, String> {
    let view = hub(&app, &table)?.ready(&id, &draft)?;
    Ok(with_pause(&table, view))
}

/// Whether the match of this event is paused at the table, for the rounds to say.
fn with_pause(table: &Table, mut view: Value) -> Value {
    let id = view["id"].as_str().unwrap_or_default().to_owned();
    let paused = table.game.lock().is_ok_and(|g| g.is_some())
        && table
            .matchup
            .lock()
            .is_ok_and(|m| m.as_ref().is_some_and(|m| !m.over() && m.link.as_ref().is_some_and(|l| l.event == id)));
    view["paused"] = json!(paused);
    view
}

#[tauri::command(async)]
fn limited_rounds(app: AppHandle, table: State<'_, Table>, id: String) -> Result<Value, String> {
    let view = hub(&app, &table)?.rounds(&id)?;
    Ok(with_pause(&table, view))
}

/// Pairs the next round, once the other matches are in.
#[tauri::command(async)]
fn limited_next(app: AppHandle, table: State<'_, Table>, id: String) -> Result<Value, String> {
    let view = hub(&app, &table)?.next_round(&id)?;
    Ok(with_pause(&table, view))
}

/// Plays the person's match of this round: three games against the seat they are paired with. Leaving it before it
/// is over leaves it at the table as any game is; a match that is not finished is played again from its start.
#[tauri::command(async)]
fn limited_play(app: AppHandle, table: State<'_, Table>, id: String) -> Result<(), String> {
    leave(table.clone());
    let hub = hub(&app, &table)?;
    let world = world(&table)?;
    let setup = hub.match_setup(&id)?;
    let seed = fresh_seed();
    let link = Link { event: id, round: setup.round, pairing: setup.pairing };
    *table.matchup.lock().map_err(error)? = Some(Match {
        kind: Kind::Duel,
        players: vec![setup.you, setup.foe],
        ais: vec!["Default".to_owned()],
        games: 3,
        played: 0,
        wins: vec![0, 0],
        seed,
        link: Some(link),
    });
    play_next(&app, &table, &world)
}

/// Gives up the game of a match of an event: the other seat wins it. Null if it is not such a match (then there is
/// nothing to lose), or the game is over already.
#[tauri::command(async)]
fn limited_concede(table: State<'_, Table>) -> Result<Value, String> {
    let of_event = table.matchup.lock().map_err(error)?.as_ref().is_some_and(|m| m.link.is_some() && !m.over());
    let playing = table.game.lock().map_err(error)?.is_some()
        && table.asked.lock().map_err(error)?.as_ref().is_none_or(|a| a["over"].is_null());
    if !of_event || !playing {
        return Ok(Value::Null);
    }
    leave(table.clone());
    let mut m = table.matchup.lock().map_err(error)?;
    let m = m.as_mut().ok_or("No match")?;
    m.count(Some(1), table.hub.get());
    Ok(m.json())
}

/// Saves the deck of an event among the person's own decks.
#[tauri::command(async)]
fn limited_keep(app: AppHandle, table: State<'_, Table>, id: String) -> Result<String, String> {
    hub(&app, &table)?.keep(&id)
}

// ---- the cube editor ----------------------------------------------------------------------------------------

/// A cube to edit: a new one (no id), or one by its product id. One of Forge's is opened as a copy, with no id.
#[tauri::command(async)]
fn cube_open(app: AppHandle, table: State<'_, Table>, id: Option<String>, copy: bool) -> Result<Draft, String> {
    hub(&app, &table)?.limited.cube_draft(id.as_deref(), copy)
}

/// Saves the cube into RustyForge's folder of cubes. Its product id.
#[tauri::command(async)]
fn cube_save(app: AppHandle, table: State<'_, Table>, draft: Draft) -> Result<Value, String> {
    Ok(json!({ "id": hub(&app, &table)?.limited.save_cube(&draft)? }))
}

/// What the editor shows of the cube as it is: how many cards, how many can draft it and play sealed, the cards that
/// are not known; with `cards`, also its cards as the deck builder shows a deck's.
#[tauri::command(async)]
fn cube_check(app: AppHandle, table: State<'_, Table>, draft: Draft, cards: bool) -> Result<Value, String> {
    Ok(hub(&app, &table)?.limited.cube_view(&draft, cards))
}

/// Moves one of the person's own cubes to the Trash.
#[tauri::command(async)]
fn cube_delete(app: AppHandle, table: State<'_, Table>, id: String) -> Result<(), String> {
    hub(&app, &table)?.limited.delete_cube(&id, &builder::to_trash)
}

// ---- the deck builder ---------------------------------------------------------------------------------------

/// A page of the cards a query in Scryfall's syntax finds, one per name, and the words it could not read.
#[tauri::command(async)]
fn search_cards(
    table: State<'_, Table>,
    query: String,
    page: usize,
    per: usize,
    within: Option<Vec<String>>,
) -> Result<Value, String> {
    let world = world(&table)?;
    let ix = world.index();
    let started = std::time::Instant::now();
    let found = ix.search(&query);
    // only among some cards (the pool of a draft): by name
    let kept: Option<Vec<usize>> = within.map(|names| {
        let names: std::collections::HashSet<String> = names.iter().map(|n| n.to_lowercase()).collect();
        found.cards.iter().copied().filter(|i| names.contains(&ix.items[*i].name.to_lowercase())).collect()
    });
    let all: &[usize] = kept.as_deref().unwrap_or(&found.cards);
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let per = per.clamp(1, 60);
    let pages = all.len().div_ceil(per).max(1);
    let page = page % pages;
    let cards: Vec<Value> = all.iter().skip(page * per).take(per).map(|i| ix.card_json(&ix.items[*i], None)).collect();
    Ok(
        json!({ "count": all.len(), "cards": cards, "bad": found.bad, "order": found.order, "page": page, "pages": pages, "ms": ms }),
    )
}

#[tauri::command(async)]
fn builder_lists(table: State<'_, Table>) -> Result<Value, String> {
    let world = world(&table)?;
    Ok(json!({ "sets": world.index().recent_sets(16) }))
}

/// A card looked at closely: its text, printings and legality.
#[tauri::command(async)]
fn card_detail(table: State<'_, Table>, name: String) -> Result<Value, String> {
    let world = world(&table)?;
    builder::detail(world.index(), &name).ok_or_else(|| format!("No card called {name}"))
}

/// A deck to build: one that exists by its id, or a new one (`new:duel:Modern`).
#[tauri::command(async)]
fn deck_open(table: State<'_, Table>, id: String) -> Result<Draft, String> {
    let world = world(&table)?;
    builder::open(&world, &id)
}

/// What the builder shows of the deck as it is now.
#[tauri::command(async)]
fn deck_check(table: State<'_, Table>, draft: Draft) -> Result<Value, String> {
    let world = world(&table)?;
    Ok(builder::check(&world, world.index(), &draft))
}

/// Saves the deck into RustyForge's folder; a deck from elsewhere becomes a copy there. Its id, and every deck.
#[tauri::command(async)]
fn deck_save(table: State<'_, Table>, draft: Draft) -> Result<Value, String> {
    let world = world(&table)?;
    let id = builder::save(&world, &draft)?;
    Ok(json!({ "id": id, "catalog": world.catalog() }))
}

/// Moves one of the person's own decks to the Trash. Every deck. A match that is under way keeps the decks it began
/// with.
#[tauri::command(async)]
fn deck_delete(table: State<'_, Table>, id: String) -> Result<Value, String> {
    let world = world(&table)?;
    builder::delete(&world, &id, &builder::to_trash)?;
    Ok(json!({ "catalog": world.catalog() }))
}

/// Reads a pasted list or a file, finding which program wrote it.
#[tauri::command(async)]
fn deck_import(table: State<'_, Table>, text: String, commander: bool, cube: Option<bool>) -> Result<Value, String> {
    let world = world(&table)?;
    let read = if cube == Some(true) {
        deckio::import_cube(&text, world.index())
    } else {
        deckio::import(&text, world.index(), commander)
    };
    let lines: Vec<Value> =
        read.lines.iter().map(|l| json!({ "text": l.text, "what": l.what, "card": l.card, "fix": l.fix })).collect();
    let d = &read.deck;
    Ok(json!({
        "style": read.style.key(),
        "styleName": read.style.name(),
        "name": read.name,
        "lines": lines,
        "main": d.main, "side": d.sideboard, "commander": d.commander,
    }))
}

/// The deck as text for another program.
#[tauri::command(async)]
fn deck_export(table: State<'_, Table>, draft: Draft, style: String) -> Result<String, String> {
    let world = world(&table)?;
    let style = deckio::Style::from_key(&style).ok_or("No such style")?;
    Ok(deckio::export(&draft.deck(), style, world.index()))
}

/// Asks where to save a file in a native window, starting in the last folder used and with `name` filled in; the
/// folder is remembered. None when the player cancels.
fn ask_where(app: &AppHandle, name: &str, ext: &str) -> Option<PathBuf> {
    use tauri_plugin_dialog::DialogExt;
    let settings: Settings = setup::load(&setup::settings_file());
    let start = savefile::start_folder(&settings.folder, &savefile::home());
    let chosen =
        app.dialog().file().set_directory(start).set_file_name(name).add_filter("Deck", &[ext]).blocking_save_file()?;
    let mut path = chosen.into_path().ok()?;
    if path.extension().is_none() {
        path.set_extension(ext);
    }
    Some(path)
}

fn write_file(path: &std::path::Path, text: &str) -> Result<String, String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    // not being able to remember the folder must not fail a deck that is saved
    let _ = savefile::remember(&setup::settings_file(), path);
    Ok(path.display().to_string())
}

/// The deck as text, written where the player says in a native save window; where it went, or None if they cancel.
#[tauri::command(async)]
fn deck_export_file(
    app: AppHandle,
    table: State<'_, Table>,
    draft: Draft,
    style: String,
) -> Result<Option<String>, String> {
    let kind = deckio::Style::from_key(&style).ok_or("No such style")?;
    let text = deck_export(table, draft.clone(), style)?;
    let ext = savefile::extension(kind);
    let Some(path) = ask_where(&app, &savefile::file_name(&draft.name, ext), ext) else { return Ok(None) };
    write_file(&path, &text).map(Some)
}

/// "Save as…": the deck as a Forge .dck file wherever the player says.
#[tauri::command(async)]
fn deck_save_as(app: AppHandle, table: State<'_, Table>, draft: Draft) -> Result<Option<String>, String> {
    deck_export_file(app, table, draft, "dck".into())
}

/// A deck file chosen in a native open window: its name and text. None if the player cancels.
#[tauri::command(async)]
fn deck_open_file(app: AppHandle) -> Result<Option<Value>, String> {
    use tauri_plugin_dialog::DialogExt;
    let settings: Settings = setup::load(&setup::settings_file());
    let start = savefile::start_folder(&settings.folder, &savefile::home());
    let chosen = app
        .dialog()
        .file()
        .set_directory(start)
        .add_filter("Deck files", &["dck", "dek", "txt", "csv"])
        .blocking_pick_file();
    let Some(path) = chosen.and_then(|c| c.into_path().ok()) else { return Ok(None) };
    let _ = savefile::remember(&setup::settings_file(), &path);
    read_deck_file(path.display().to_string()).map(Some)
}

/// A deck file dropped on the window: its name and text. Only small text files.
#[tauri::command(async)]
fn read_deck_file(path: String) -> Result<Value, String> {
    let file = PathBuf::from(&path);
    let size = std::fs::metadata(&file).map_err(|e| format!("{path}: {e}"))?.len();
    if size > 2 << 20 {
        return Err("That file is too big to be a deck.".into());
    }
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(json!({ "name": name, "text": text }))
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
    let context = tauri::generate_context!();
    let res = res(&context);
    let pics = Arc::new(Pics::new(res.clone().unwrap_or_default(), pics::cache_dir()));
    let settings: Settings = setup::load(&setup::settings_file());
    pics.set_downloads(settings.pictures);
    pics.set_rule(settings.rule());
    let live = Arc::new(Mutex::new(settings));
    // the cards and decks load while the menu is drawn, and then what the engine can play
    let world: Arc<OnceLock<Result<Arc<World>, String>>> = Arc::default();
    let (loading, from) = (Arc::clone(&world), res.clone());
    let spawned = thread::Builder::new().name("load".into()).spawn(move || {
        let Some(from) = from else {
            eprintln!("No cards: neither FORGE_RES nor the app's own folder has them");
            let _ = loading.set(Err(NO_CARDS.to_owned()));
            return;
        };
        if let Ok(w) = forge_app::world::shared(&loading, &from) {
            eprintln!(
                "RustyForge {}: {} cards from {}",
                env!("CARGO_PKG_VERSION"),
                w.library.cards.entries.len(),
                from.display()
            );
            w.playable();
            w.index();
        }
    });
    if let Err(e) = spawned {
        eprintln!("No thread to load the cards: {e}");
    }
    let served = Arc::clone(&pics);
    // only a build that was given the updater's keys and address (tauri.ship.json) can look for updates
    let updating = update::configured(context.config());
    let mut builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());
    if updating {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }
    builder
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
            app.manage(update::Updates::default());
            update::watch(app.handle(), updating);
            app.manage(Table {
                res: res.unwrap_or_default(),
                world,
                game: Mutex::new(None),
                asked: Arc::new(Mutex::new(None)),
                pics,
                matchup: Arc::default(),
                stops: Arc::default(),
                live,
                hub: OnceLock::new(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            catalog,
            problems,
            save_setup,
            save_settings,
            set_stop,
            cache_info,
            clear_cache,
            move_decks,
            start,
            next_game,
            answer,
            block,
            confirm,
            cancel,
            pass_turn,
            leave,
            quit_match,
            update_ready,
            update_restart,
            quit,
            current,
            search_cards,
            builder_lists,
            card_detail,
            deck_open,
            deck_check,
            deck_save,
            deck_delete,
            deck_import,
            deck_export,
            deck_export_file,
            deck_save_as,
            deck_open_file,
            read_deck_file,
            cube_open,
            cube_save,
            cube_check,
            cube_delete,
            limited_home,
            limited_start,
            limited_open,
            limited_pick,
            limited_delete,
            limited_build,
            limited_suggest,
            limited_deck,
            limited_ready,
            limited_rounds,
            limited_next,
            limited_play,
            limited_concede,
            limited_keep
        ])
        .run(context)
        .expect("the window could not be opened");
}
