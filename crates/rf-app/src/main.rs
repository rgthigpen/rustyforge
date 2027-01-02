//! RustyForge as a desktop app: the engine plays in the program itself, and the window draws what one player may
//! see and asks that player's questions. Nothing runs anywhere else, except that card pictures come from Scryfall
//! the first time they are shown.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod tables;
mod update;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;

use rf_app::builder::{self, Draft};
use rf_app::claude::advice::{Conversation, Word};
use rf_app::claude::{self, Access};
use rf_app::deckio;
use rf_app::decks::Deck;
use rf_app::formats::Kind;
use rf_app::limited::Limited;
use rf_app::limited::events;
use rf_app::limited::hub::Hub;
use rf_app::limited::pods;
use rf_app::online::chance;
use rf_app::online::client::{self, Client, Event};
use rf_app::online::desk::{OpenEvent, OpenTable};
use rf_app::online::event;
use rf_app::online::event_client::{self, Inbox, Screens};
use rf_app::online::proto::{Manage, ToHost};
use rf_app::online::rejoin;
use rf_app::online::room::{Config, Server};
use rf_app::online::runner::{self, Entry, Person, Plan, Who};
use rf_app::online::tour_msg::OpenTour;
use rf_app::online::yours::Yours;
use rf_app::pics::{self, Pics, Want};
use rf_app::puzzles;
use rf_app::savefile;
use rf_app::seat::{Answer, Ctl, Line, Over, Reply};
use rf_app::setup::{self, Settings, Setup, StopSet};
use rf_app::sideboard::{self, Row};
use rf_app::stops::GameStops;
use rf_app::view::Book;
use rf_app::world::World;
use rf_engine::rng::JavaRandom;
use serde_json::{Value, json};
use tauri::http::Response;
use tauri::{AppHandle, Emitter, Manager, State};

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
    /// The room this window plays in, if it is not a game on this computer.
    joined: Arc<Mutex<Option<Joined>>>,
    /// The last state of the room, and what is kept for going back to it.
    room: Arc<Mutex<Option<Value>>>,
    saved: Arc<Mutex<Option<rejoin::Saved>>>,
    /// What the host of a draft or sealed event with friends said last.
    event: Arc<Inbox>,
    /// What a server's table answered, and its tournament.
    remote: Arc<tables::Remote>,
    /// This player's decks between two games of a match in a room, as the host said last.
    yours: Arc<Yours>,
    /// What the player at this window was told of the log of the game here, which stays until the next game begins.
    book: Arc<Mutex<Arc<Book>>>,
    /// The way to Claude, once the key was tried at the start: `None` inside if there is none that works.
    claude: Arc<OnceLock<Option<Arc<Access>>>>,
    /// What was last said with Claude about a deck in the builder, by the page's number.
    advice: Mutex<Option<(u64, Conversation)>>,
    /// The decks of the game here by seat, if its decklists are public.
    lists: Mutex<Option<Vec<Deck>>>,
}

impl Table {
    /// The way to Claude, if its key works.
    fn claude(&self) -> Option<Arc<Access>> {
        self.claude.get().cloned().flatten()
    }
}

/// The window as a person's line: questions and the end of the game go to the page, and the last of them is kept for a
/// page that is reloaded.
struct WindowLine {
    app: AppHandle,
    asked: Arc<Mutex<Option<Value>>>,
    /// The puzzle that is played, if the game is one.
    puzzle: Option<Value>,
}

impl WindowLine {
    fn keep(&self, v: &Value) {
        if let Ok(mut asked) = self.asked.lock() {
            *asked = Some(v.clone());
        }
    }

    /// Says with a message which puzzle it is of, and whether that was solved before.
    fn of_puzzle(&self, mut v: Value) -> Value {
        if let Some(mut puzzle) = self.puzzle.clone() {
            let solved = puzzle["id"].as_str().is_some_and(|id| puzzles::solved().contains(id));
            puzzle["solved"] = json!(solved);
            v["puzzle"] = puzzle;
        }
        v
    }
}

impl Line for WindowLine {
    fn ask(&self, ask: Value) {
        let ask = self.of_puzzle(ask);
        self.keep(&ask);
        let _ = self.app.emit("ask", ask);
    }

    fn watch(&self, watch: Value) {
        let watch = self.of_puzzle(watch);
        self.keep(&json!({ "watch": watch }));
        let _ = self.app.emit("watch", watch);
    }

    fn over(&self, over: Over) {
        let kept = json!({ "over": over.text, "won": over.won, "board": over.view, "match": over.score });
        self.keep(&self.of_puzzle(kept));
        let told = json!({ "text": over.text, "won": over.won, "view": over.view, "match": over.score });
        let _ = self.app.emit("over", self.of_puzzle(told));
    }
}

/// A game being played: where answers go, the flag that ends it, and what its person does apart from answers.
struct Running {
    answers: mpsc::Sender<Answer>,
    stop: Arc<AtomicBool>,
    ctl: Arc<Ctl>,
}

/// A room that this window is in: joined by a code, or opened here (then `server` is the room, and this window's player
/// is a client of it like any other).
struct Joined {
    client: Client,
    server: Option<Server>,
}

/// One, three or five games, and who won which.
struct Match {
    kind: Kind,
    /// A game of Planechase.
    planechase: setup::Planechase,
    players: Vec<(String, Deck)>,
    /// The format that the decks were checked against.
    format: String,
    /// The window's player's deck as the match began with it; `players` has what is played next.
    brought: Deck,
    /// A game is over, and the next one has not begun.
    between: bool,
    /// Which computer player sits in each seat after the window's: `Default`, `Simple` or `claude::NAME`.
    ais: Vec<String>,
    /// The setup says that the decklists are public; it counts only if Claude plays.
    open_lists: bool,
    games: u32,
    played: u32,
    /// Games won, by seat; the window's player first.
    wins: Vec<u32>,
    seed: i64,
    /// The match of a draft or sealed event, whose result goes into the event when it is over.
    link: Option<Link>,
    /// The game of a table of a Commander draft: its result is the points of everybody at the table.
    pod: bool,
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
    fn count(&mut self, winner: Option<usize>, points: &[u32], hub: Option<&Arc<Hub>>) {
        self.played += 1;
        if let Some(w) = winner.and_then(|i| self.wins.get_mut(i)) {
            *w += 1;
        }
        self.between = !self.over();
        if self.over()
            && let (Some(link), Some(hub)) = (&self.link, hub)
        {
            let kept = if self.pod {
                hub.record_table(&link.event, link.round, link.pairing, points)
            } else {
                let wins = [0, 1].map(|i| u8::try_from(self.wins.get(i).copied().unwrap_or(0)).unwrap_or(2));
                hub.record(&link.event, link.round, link.pairing, wins)
            };
            if let Err(e) = kept {
                eprintln!("The result of the match could not be kept: {e}");
            }
        }
    }

    /// The score as the window shows it.
    fn json(&self) -> Value {
        let names: Vec<&str> = self.players.iter().map(|(n, _)| n.as_str()).collect();
        json!({
            "games": self.games, "played": self.played, "wins": self.wins, "names": names, "over": self.over(),
            "limited": self.link.as_ref().map(|l| l.event.clone()), "sideboard": self.may_sideboard(),
        })
    }

    /// Whether the window's player may sideboard now. In a match of an event the rest of the pool is the sideboard.
    fn may_sideboard(&self) -> bool {
        self.between
            && !self.over()
            && !self.pod
            && (self.link.is_some() && self.games > 1 || sideboard::may(self.kind, self.games, &self.brought))
    }

    /// Over once somebody has won more than half of the games, or all were played.
    fn over(&self) -> bool {
        self.wins.iter().any(|w| *w * 2 > self.games) || self.played >= self.games
    }
}

/// What the window says when there are no cards to play with.
const NO_CARDS: &str = "The cards are missing. Reinstall RustyForge.";

/// Where the cards are (`rf_app::world::find_res`); the app's own folder is in its bundle.
fn res(context: &tauri::Context) -> Option<PathBuf> {
    let bundled = tauri::utils::platform::resource_dir(context.package_info(), &tauri::utils::Env::default())
        .ok()
        .map(|dir| dir.join("res"));
    let from_env = std::env::var_os("FORGE_RES").map(PathBuf::from);
    rf_app::world::find_res(from_env, bundled, PathBuf::from("../forge/forge-gui/res"), |p| p.exists())
}

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn world(table: &Table) -> Result<Arc<World>, String> {
    rf_app::world::shared(&table.world, &table.res)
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
    out["draftOnline"] = json!(true);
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
    table.pics.set_language(&settings.language);
    if let Some(Ok(world)) = table.world.get() {
        world.apply(&settings);
    }
    if let Ok(mut live) = table.live.lock() {
        *live = settings.clone();
    }
    if let Some(j) = table.joined.lock().map_err(error)?.as_ref() {
        j.client.prefs(rf_app::online::proto::Prefs::of(&settings));
    }
    setup::save(&setup::settings_file(), &settings)
}

/// The name of a card chosen at random for the picture of a computer player.
#[tauri::command(async)]
fn random_card(table: State<'_, Table>) -> Result<String, String> {
    Ok(world(&table)?.random_card())
}

/// Turns a stop on or off for one player, for this game only. Everyone's stops, by seat.
#[tauri::command]
fn set_stop(table: State<'_, Table>, player: usize, step: usize, on: bool) -> Result<Vec<StopSet>, String> {
    if let Some(j) = table.joined.lock().map_err(error)?.as_ref() {
        j.client.send(&rf_app::online::proto::ToHost::Stop { whose: player, step, on });
    }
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
    rf_app::decks::move_decks(&from, &to)?;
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
fn start(app: AppHandle, table: State<'_, Table>, setup: Setup, seed: Option<i64>) -> Result<Value, String> {
    // the page's seed is not used: a game's chance comes from the system
    let seed = seed.map_or_else(fresh_seed, |_| fresh_seed());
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
        let mut deck = world.deck(&setup, seat, ai, &rng).map_err(|e| format!("{name}: {e}"))?;
        seat.planes.apply(&mut deck);
        // a deck made at random is made to fit; only one that was chosen is checked
        if !seat.deck.starts_with("random:")
            && let Some((short, long)) = world.problem(kind, world.format(&setup.format), &deck)
        {
            return Err(format!("{name}: {short} ({}: {long})", deck.name));
        }
        let name = if name.trim().is_empty() { "You".to_owned() } else { name };
        players.push((name, deck));
    }
    let planechase = setup::Planechase::new(setup.planechase, setup.communal);
    if planechase.on() {
        setup::check_planes(&world.library, &players, planechase)?;
    }
    let games = u32::from(setup.games.clamp(1, 5)) | 1;
    let wins = vec![0; players.len()];
    let shown: Vec<Value> = players.iter().map(|(n, d)| json!({ "name": n, "deck": d.name })).collect();
    let brought = players[0].1.clone();
    *table.matchup.lock().map_err(error)? = Some(Match {
        kind,
        planechase,
        players,
        format: setup.format.clone(),
        brought,
        between: false,
        ais,
        open_lists: setup.open_lists,
        games,
        played: 0,
        wins,
        seed,
        link: None,
        pod: false,
    });
    play_next(&app, &table, &world)?;
    Ok(json!({ "players": shown }))
}

/// The next game of the match.
#[tauri::command(async)]
fn next_game(app: AppHandle, table: State<'_, Table>) -> Result<(), String> {
    let world = world(&table)?;
    {
        let mut m = table.matchup.lock().map_err(error)?;
        let m = m.as_mut().filter(|m| !m.over()).ok_or("The match is over.")?;
        // asked for twice, it begins once
        if !std::mem::take(&mut m.between) {
            return Err("A game is being played.".into());
        }
    }
    play_next(&app, &table, &world)
}

/// Plays the next game of the match in its own thread.
fn play_next(app: &AppHandle, table: &Table, world: &Arc<World>) -> Result<(), String> {
    let (kind, planechase, players, ais, seed, claude, open_lists) = {
        let mut m = table.matchup.lock().map_err(error)?;
        let m = m.as_mut().ok_or("No match")?;
        m.between = false;
        // Claude plays no match of an event
        let claude = table.claude().filter(|_| m.link.is_none() && !m.pod && m.ais.iter().any(|a| a == claude::NAME));
        let open = m.open_lists && claude.is_some();
        (m.kind, m.planechase, m.players.clone(), m.ais.clone(), m.seed + i64::from(m.played), claude, open)
    };
    *table.lists.lock().map_err(error)? = open_lists.then(|| players.iter().map(|(_, d)| d.clone()).collect());
    let opponents = players.len() - 1;
    if let Ok(mut asked) = table.asked.lock() {
        *asked = None;
    }
    let (tx, rx) = mpsc::channel();
    let (stop, ctl) = (Arc::new(AtomicBool::new(false)), Arc::new(Ctl::default()));
    let book = Arc::new(Book::default());
    *table.book.lock().map_err(error)? = Arc::clone(&book);
    *table.game.lock().map_err(error)? = Some(Running { answers: tx, stop: Arc::clone(&stop), ctl: Arc::clone(&ctl) });
    let settings = table.live.lock().map(|s| s.clone()).unwrap_or_default();
    if let Ok(mut stops) = table.stops.lock() {
        *stops = GameStops::start(opponents + 1, &settings);
    }
    let (stops, live) = (Arc::clone(&table.stops), Arc::clone(&table.live));
    let asked = Arc::clone(&table.asked);
    let matchup = Arc::clone(&table.matchup);
    let hub = table.hub.get().cloned();
    let app = app.clone();
    let world = Arc::clone(world);
    thread::Builder::new()
        .name("game".into())
        .stack_size(64 << 20)
        .spawn(move || {
            let line: Arc<dyn Line> = Arc::new(WindowLine { app, asked: Arc::clone(&asked), puzzle: None });
            let planning = live.lock().map_or(true, |s| s.planning);
            let mut rx = Some(rx);
            let mut entries: Vec<Entry> = Vec::new();
            for (i, (name, deck)) in players.into_iter().enumerate() {
                let who = match rx.take_if(|_| i == 0) {
                    Some(answers) => Who::Person(Person {
                        line: Arc::clone(&line),
                        answers,
                        stops: Arc::clone(&stops),
                        settings: Arc::clone(&live),
                        ctl: Arc::clone(&ctl),
                        book: Arc::clone(&book),
                    }),
                    None => Who::Computer(ais.get(i - 1).cloned().unwrap_or_else(|| "Default".to_owned())),
                };
                entries.push(Entry { name, deck, who });
            }
            let plan = Plan {
                kind,
                entries,
                seed,
                online: false,
                planning,
                planechase,
                live,
                stop,
                spy: None,
                key: None,
                mulligan: None,
                puzzle: None,
                claude,
                open_lists,
            };
            let finished = match runner::play(&world, plan) {
                Ok(Some(f)) => f,
                Ok(None) => return,
                Err(e) => {
                    line.over(Over { text: e, won: false, view: Value::Null, score: Value::Null });
                    return;
                }
            };
            let score = matchup.lock().ok().and_then(|mut m| {
                let m = m.as_mut()?;
                m.count(finished.winner, &pods::points_of(&finished.game), hub.as_ref());
                Some(m.json())
            });
            line.over(finished.over(0, score.unwrap_or(Value::Null)));
        })
        .map_err(error)?;
    Ok(())
}

/// What there is to sideboard: the deck as it was brought and as it is now, and what the window says with them.
struct Sideboarding {
    kind: Kind,
    brought: Deck,
    now: Deck,
    game: u64,
    names: Value,
    wins: Value,
}

const NOTHING_TO_SIDEBOARD: &str = "There is nothing to sideboard now.";

/// Whether this window plays in a room.
fn in_room(table: &Table) -> Result<bool, String> {
    Ok(table.joined.lock().map_err(error)?.is_some())
}

fn sideboarding(table: &Table) -> Result<Sideboarding, String> {
    if !in_room(table)? {
        let m = table.matchup.lock().map_err(error)?;
        // a match of an event has its own screen (`limited_sideboard`)
        let m = m.as_ref().filter(|m| m.link.is_none() && m.may_sideboard()).ok_or(NOTHING_TO_SIDEBOARD)?;
        let shown = m.json();
        return Ok(Sideboarding {
            kind: m.kind,
            brought: m.brought.clone(),
            now: m.players[0].1.clone(),
            game: u64::from(m.played) + 1,
            names: shown["names"].clone(),
            wins: shown["wins"].clone(),
        });
    }
    let room = table.room.lock().map_err(error)?.clone().filter(|r| r["sideboard"] == true);
    let room = room.ok_or(NOTHING_TO_SIDEBOARD)?;
    let (brought, now) = table.yours.decks().ok_or(NOTHING_TO_SIDEBOARD)?;
    // those who play, in the order of the seats
    let seats = room["seats"].as_array().into_iter().flatten().enumerate();
    let playing: Vec<_> = seats.filter(|(_, s)| s["who"] == "person" || s["who"] == "computer").collect();
    Ok(Sideboarding {
        kind: room["kind"].as_str().and_then(Kind::from_key).ok_or(NOTHING_TO_SIDEBOARD)?,
        brought,
        now,
        game: room["played"].as_u64().unwrap_or(0) + 1,
        names: playing.iter().map(|(_, s)| s["name"].clone()).collect(),
        wins: playing.iter().map(|(i, _)| room["wins"][*i].clone()).collect(),
    })
}

/// The screen between two games of a match on which cards go to and from the sideboard.
#[tauri::command(async)]
fn sideboard(table: State<'_, Table>) -> Result<Value, String> {
    let world = world(&table)?;
    let s = sideboarding(&table)?;
    let rows = sideboard::rows(&s.brought, &s.now);
    let lines = rows.iter().map(|r| r.line.clone()).collect();
    let shown = Draft { kind: s.kind.key().to_owned(), main: lines, ..Draft::default() };
    let mut cards = builder::check(&world, world.index(), &shown)["main"].take();
    for (card, Row { main, side, first_main, first_side, .. }) in cards.as_array_mut().into_iter().flatten().zip(rows) {
        (card["main"], card["side"]) = (json!(main), json!(side));
        (card["firstMain"], card["firstSide"]) = (json!(first_main), json!(first_side));
    }
    let (min, most) = sideboard::limits(s.kind, &s.brought, world.illegal_play());
    Ok(json!({
        "name": s.brought.name, "game": s.game, "names": s.names, "wins": s.wins, "min": min, "most": most,
        "cards": cards,
    }))
}

/// The cards are laid out: the next game begins with them, or in a room the host is sent them and the person is ready.
#[tauri::command(async)]
fn sideboard_go(app: AppHandle, table: State<'_, Table>, counts: Vec<[usize; 2]>) -> Result<(), String> {
    let world = world(&table)?;
    let s = sideboarding(&table)?;
    let deck = sideboard::arranged(&s.brought, &counts)?;
    if in_room(&table)? {
        // the room is not held while the host's answer is waited for
        let send = |m: &ToHost| table.joined.lock().is_ok_and(|j| j.as_ref().is_some_and(|j| j.client.send(m)));
        return table.yours.send(&deck, &send);
    }
    {
        let mut m = table.matchup.lock().map_err(error)?;
        let m = m.as_mut().filter(|m| m.may_sideboard()).ok_or(NOTHING_TO_SIDEBOARD)?;
        if let Some((short, long)) = world.problem(m.kind, world.format(&m.format), &deck) {
            return Err(format!("{short}: {long}"));
        }
        m.players[0].1 = deck;
        // a second click does not begin a second game
        m.between = false;
    }
    play_next(&app, &table, &world)
}

/// The deck that the match of this event was played with last, if it is between two games.
fn event_match(table: &Table, id: &str) -> Result<Deck, String> {
    let m = table.matchup.lock().map_err(error)?;
    let of = |m: &&Match| m.link.as_ref().is_some_and(|l| l.event == id) && m.may_sideboard();
    m.as_ref().filter(of).map(|m| m.players[0].1.clone()).ok_or_else(|| NOTHING_TO_SIDEBOARD.to_owned())
}

/// The deck screen of an event between two games of a match.
#[tauri::command(async)]
fn limited_sideboard(app: AppHandle, table: State<'_, Table>, id: String) -> Result<Value, String> {
    if event_client::is_online(&id) {
        return with_friends(&app, &table, |s| s.sideboard(&id));
    }
    let played = event_match(&table, &id)?;
    hub(&app, &table)?.sideboard(&id, &played)
}

/// The next game of the match is played with this deck; the event keeps its own.
#[tauri::command(async)]
fn limited_sideboard_go(app: AppHandle, table: State<'_, Table>, id: String, draft: Draft) -> Result<(), String> {
    if event_client::is_online(&id) {
        return with_friends(&app, &table, |s| s.sideboard_go(&id, &draft));
    }
    let name = event_match(&table, &id)?.name;
    let deck = hub(&app, &table)?.sideboarded(&id, &draft, &name)?;
    let world = world(&table)?;
    {
        let mut m = table.matchup.lock().map_err(error)?;
        let m = m.as_mut().filter(|m| m.may_sideboard()).ok_or(NOTHING_TO_SIDEBOARD)?;
        m.players[0].1 = deck;
        m.between = false;
    }
    play_next(&app, &table, &world)
}

/// Forge's puzzles that can be played, in their groups.
#[tauri::command(async)]
fn puzzles(table: State<'_, Table>) -> Result<Value, String> {
    Ok(puzzles::list(&*world(&table)?))
}

/// Starts a puzzle, or starts it again. It is no game of a match: nothing of the setup, the matches or the events is
/// touched.
#[tauri::command(async)]
fn start_puzzle(app: AppHandle, table: State<'_, Table>, id: String) -> Result<Value, String> {
    let world = world(&table)?;
    let (listed, puzzle) = puzzles::open(&world, &id)?;
    let info = listed.json();
    leave(table.clone());
    *table.matchup.lock().map_err(error)? = None;
    let settings: Settings = setup::load(&setup::settings_file());
    world.apply(&settings);
    let (tx, rx) = mpsc::channel();
    let (stop, ctl) = (Arc::new(AtomicBool::new(false)), Arc::new(Ctl::default()));
    let book = Arc::new(Book::default());
    *table.book.lock().map_err(error)? = Arc::clone(&book);
    *table.game.lock().map_err(error)? = Some(Running { answers: tx, stop: Arc::clone(&stop), ctl: Arc::clone(&ctl) });
    let settings = table.live.lock().map(|s| s.clone()).unwrap_or_default();
    if let Ok(mut stops) = table.stops.lock() {
        *stops = GameStops::start(2, &settings);
        // a puzzle that begins in a step without a stop would be passed by before anything can be done
        for (whose, phase) in puzzles::first_stops(&puzzle) {
            if let Some(step) = rf_app::stops::step_of(phase) {
                stops.set(whose, step, true);
            }
        }
    }
    let (stops, live) = (Arc::clone(&table.stops), Arc::clone(&table.live));
    let asked = Arc::clone(&table.asked);
    let shown = info.clone();
    thread::Builder::new()
        .name("game".into())
        .stack_size(64 << 20)
        .spawn(move || {
            let line: Arc<dyn Line> = Arc::new(WindowLine { app, asked, puzzle: Some(shown) });
            let planning = live.lock().map_or(true, |s| s.planning);
            let you = Person { line: Arc::clone(&line), answers: rx, stops, settings: Arc::clone(&live), ctl, book };
            let name = if settings.name.trim().is_empty() { "You".to_owned() } else { settings.name.clone() };
            let entries = vec![
                Entry { name, deck: Deck::default(), who: Who::Person(you) },
                Entry { name: "Computer".to_owned(), deck: Deck::default(), who: Who::Computer("Default".to_owned()) },
            ];
            let plan = Plan {
                kind: Kind::Duel,
                entries,
                seed: fresh_seed(),
                online: false,
                planning,
                planechase: false.into(),
                live,
                stop,
                spy: None,
                key: None,
                mulligan: None,
                puzzle: Some(puzzle),
                claude: None,
                open_lists: false,
            };
            let said = |over: Over| line.over(over);
            let finished = match runner::play(&world, plan) {
                Ok(Some(f)) => f,
                Ok(None) => return,
                Err(e) => return said(Over { text: e, won: false, view: Value::Null, score: Value::Null }),
            };
            let mut over = finished.over(0, Value::Null);
            if over.won
                && let Err(e) = puzzles::mark_solved(&id)
            {
                eprintln!("That the puzzle was solved could not be kept: {e}");
            }
            // a game that could not go on keeps the words that say why
            if finished.winner.is_some() {
                over.text = if over.won { "Solved" } else { "Not solved" }.to_owned();
            }
            said(over);
        })
        .map_err(error)?;
    Ok(json!({ "puzzle": info }))
}

/// Tauri's usual menu of a Mac without Undo and Redo, whose keys would never reach the page: there they take back an
/// answer (`rf_app::undo`). Cut, copy and paste stay for the boxes that are typed in. Elsewhere there is no menu.
#[cfg(target_os = "macos")]
fn menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{AboutMetadata, Menu, PredefinedMenuItem as Item, Submenu};
    let info = app.package_info();
    let about =
        AboutMetadata { name: Some(info.name.clone()), version: Some(info.version.to_string()), ..Default::default() };
    let own = Submenu::with_items(
        app,
        info.name.clone(),
        true,
        &[
            &Item::about(app, None, Some(about))?,
            &Item::separator(app)?,
            &Item::services(app, None)?,
            &Item::separator(app)?,
            &Item::hide(app, None)?,
            &Item::hide_others(app, None)?,
            &Item::separator(app)?,
            &Item::quit(app, None)?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[&Item::cut(app, None)?, &Item::copy(app, None)?, &Item::paste(app, None)?, &Item::select_all(app, None)?],
    )?;
    let view = Submenu::with_items(app, "View", true, &[&Item::fullscreen(app, None)?])?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &Item::minimize(app, None)?,
            &Item::maximize(app, None)?,
            &Item::separator(app)?,
            &Item::close_window(app, None)?,
        ],
    )?;
    Menu::with_items(app, &[&own, &edit, &view, &window])
}

/// The answer to the question that has this number; an answer to any other is dropped.
#[tauri::command]
fn answer(table: State<'_, Table>, q: u64, picks: Vec<usize>, kind: Option<u8>) -> Result<(), String> {
    // a mana ability and the kind of mana it is to make go together
    let reply = match (kind, picks.as_slice()) {
        (Some(kind), &[pick]) => Reply::Make { pick, kind },
        _ => Reply::Pick(picks),
    };
    send(&table, q, reply)
}

/// Declares all blocks at once: pairs of a blocker and the attacker it blocks.
#[tauri::command]
fn block(table: State<'_, Table>, q: u64, pairs: Vec<[u32; 2]>) -> Result<(), String> {
    send(&table, q, Reply::Blocks(pairs.into_iter().map(|[b, a]| (b, a)).collect()))
}

/// Does what is being tried.
#[tauri::command]
fn confirm(table: State<'_, Table>, q: u64) -> Result<(), String> {
    send(&table, q, Reply::Confirm)
}

/// Takes back what is being tried.
#[tauri::command]
fn cancel(table: State<'_, Table>, q: u64) -> Result<(), String> {
    send(&table, q, Reply::Cancel)
}

/// Takes back the last answer, if it may be (`rf_app::undo`); in a room perhaps after the others agreed.
#[tauri::command]
fn undo(table: State<'_, Table>, q: u64) -> Result<(), String> {
    send(&table, q, Reply::Undo)
}

/// Whether somebody who asked may take an answer back. False if this is not a room.
#[tauri::command]
fn undo_vote(table: State<'_, Table>, allow: bool) -> Result<bool, String> {
    let joined = table.joined.lock().map_err(error)?;
    Ok(joined.as_ref().is_some_and(|j| j.client.vote(allow)))
}

/// The entries of the game's log from number `from` on, a few at a time: what this player may read, kept as the game
/// went on. In a room on the internet the host answers with a `log` event, and this returns nothing.
#[tauri::command]
fn game_log(table: State<'_, Table>, from: u32) -> Result<Option<Value>, String> {
    if let Some(j) = table.joined.lock().map_err(error)?.as_ref() {
        let watched = table.event.watching().map(|w| w.0).or_else(|| table.remote.watching().map(|w| w.0));
        let sent = match watched {
            Some(id) => j.client.watched_log(id, from),
            None => j.client.log(from),
        };
        return if sent { Ok(None) } else { Err("The host can't be reached.".to_owned()) };
    }
    let book = Arc::clone(&*table.book.lock().map_err(error)?);
    Ok(Some(book.chunk(from as usize)))
}

/// The deck of the player in this seat of the game, to look through, if the decklists are public. In a room on the
/// internet the host answers with a `list` event, and this returns nothing.
#[tauri::command(async)]
fn decklist(table: State<'_, Table>, seat: usize) -> Result<Option<Value>, String> {
    if let Some(j) = table.joined.lock().map_err(error)?.as_ref() {
        return if j.client.list(seat) { Ok(None) } else { Err("The host can't be reached.".to_owned()) };
    }
    let deck = table.lists.lock().map_err(error)?.as_ref().and_then(|l| l.get(seat).cloned());
    let Some(deck) = deck else { return Ok(None) };
    let world = world(&table)?;
    Ok(Some(json!({ "seat": seat, "list": builder::list(&world, &deck) })))
}

/// Whether the key for Claude was found to work. False while it is still tried.
#[tauri::command]
fn claude_ready(table: State<'_, Table>) -> bool {
    table.claude().is_some()
}

/// Passes until the next turn, unless something is on the stack.
#[tauri::command]
fn pass_turn(table: State<'_, Table>, q: u64) -> Result<(), String> {
    send(&table, q, Reply::PassTurn)
}

/// Passes until the stack is empty.
#[tauri::command]
fn resolve_stack(table: State<'_, Table>, q: u64) -> Result<(), String> {
    send(&table, q, Reply::ResolveStack)
}

fn send(table: &Table, q: u64, reply: Reply) -> Result<(), String> {
    if let Some(j) = table.joined.lock().map_err(error)?.as_ref() {
        return if j.client.answer(q, reply) { Ok(()) } else { Err("The host can't be reached.".to_owned()) };
    }
    let game = table.game.lock().map_err(error)?;
    let running = game.as_ref().ok_or("No game is being played.")?;
    running.answers.send(Answer { q, reply }).map_err(|_| "The game is over.".to_owned())
}

/// Ends the game at once, whatever it is waiting for.
#[tauri::command]
fn leave(table: State<'_, Table>) {
    if let Some(j) = table.joined.lock().ok().and_then(|mut j| j.take()) {
        // whoever leaves, or is removed, does not come back to this table; who only organises a tournament on a
        // server has no seat to lose, and may
        if !table.room.lock().is_ok_and(|r| r.as_ref().is_some_and(organises)) {
            rejoin::forget(&setup::online_file());
            if let Ok(mut s) = table.saved.lock() {
                *s = None;
            }
        }
        j.client.leave();
        table.event.clear();
        table.yours.clear();
        table.remote.clear();
    }
    if let Some(running) = table.game.lock().ok().and_then(|mut g| g.take()) {
        running.stop.store(true, Ordering::SeqCst);
        // dropping the sender wakes up the game if it waits for an answer
    }
    if let Ok(mut asked) = table.asked.lock() {
        *asked = None;
    }
    if let Ok(mut lists) = table.lists.lock() {
        *lists = None;
    }
}

/// Whether the room, as it was last told, is a tournament that this window owns and does not play in.
fn organises(room: &Value) -> bool {
    room["server"] == true && room["yours"] == true && room["tour"].is_object() && room["you"].is_null()
}

/// Lets go of a room without saying goodbye, and without forgetting the table (a window that goes back to it).
fn leave_quietly(table: &Table) {
    drop(table.joined.lock().ok().and_then(|mut j| j.take()));
}

/// The number of the newer version that was downloaded and waits for a restart, if there is one.
#[tauri::command]
fn update_ready(updates: State<'_, update::Updates>) -> Option<String> {
    updates.version()
}

/// Where the look for a newer version is: checking, downloading, ready, up to date, or nothing to say.
#[tauri::command]
fn update_status(updates: State<'_, update::Updates>) -> update::Status {
    updates.status()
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

// ---- rooms on the internet ------------------------------------------------------------------------------------

/// What a room tells this window goes to the page as events: `ask`, `watch`, `over` and `log` as in a game here, and
/// `room`, `welcome`, `verdict`, `link` (the connection is `away` or `up`) and `gone` (out of the room for good, and
/// why). The last question is kept for a page that is reloaded.
fn page_gets(app: &AppHandle, asked: &Arc<Mutex<Option<Value>>>, ctx: &Ctx, ev: Event) {
    let keep = |v: Value| {
        if let Ok(mut a) = asked.lock() {
            *a = Some(v);
        }
    };
    match ev {
        Event::Ask(a) => {
            remember(app, ctx, |s| s.turn = turn_of(&a["board"]).unwrap_or(s.turn));
            keep(a.clone());
            let _ = app.emit("ask", a);
        }
        Event::Watch(w) => {
            remember(app, ctx, |s| s.turn = turn_of(&w["board"]).unwrap_or(s.turn));
            keep(json!({ "watch": w }));
            let _ = app.emit("watch", w);
        }
        Event::Over(mut o) => {
            // a match of a draft or sealed event leads back to its rounds
            if let Some(state) = app.state::<Table>().event.state() {
                o["match"]["limited"] = json!(event_client::id_of(&state));
            }
            keep(json!({ "over": o["text"], "won": o["won"], "board": o["view"], "match": o["match"] }));
            let _ =
                app.emit("over", json!({ "text": o["text"], "won": o["won"], "view": o["view"], "match": o["match"] }));
        }
        Event::List(list) => {
            let _ = app.emit("list", list);
        }
        Event::Log(l) => {
            let _ = app.emit("log", l);
        }
        Event::Absent(away) => {
            let _ = app.emit("away", away);
        }
        Event::Undo(by) => {
            let _ = app.emit("undo_asked", by);
        }
        Event::Room(r) => {
            remember(app, ctx, |s| {
                s.kind = match &r.limited {
                    Some(l) => l.kind.clone(),
                    None if r.tour.is_some() => "tournament".to_owned(),
                    None => r.kind.clone(),
                };
            });
            let mut v = json!(r);
            if r.server {
                tables::room_of_server(&mut v, &ctx.code);
            }
            if let Ok(mut room) = app.state::<Table>().room.lock() {
                *room = Some(v.clone());
            }
            let _ = app.emit("room", v);
        }
        Event::Welcome { name, token, table } => {
            let saved = rejoin::Saved {
                code: ctx.code.clone(),
                token,
                owner: ctx.owner.clone(),
                table: table.clone(),
                ..rejoin::Saved::default()
            };
            if let Ok(mut s) = app.state::<Table>().saved.lock() {
                *s = Some(saved.clone());
            }
            // the host's room dies with the host's program: only a guest can go back
            if !ctx.host {
                let _ = rejoin::save(&setup::online_file(), &saved);
            }
            let _ = app.emit("welcome", json!({ "name": name, "table": table }));
        }
        Event::Yours { brought, now } => app.state::<Table>().yours.told(brought, now),
        Event::Verdict { ok, short, long } => {
            if !ok {
                app.state::<Table>().yours.refused(long.clone().unwrap_or_default());
            }
            let _ = app.emit("verdict", json!({ "ok": ok, "short": short, "long": long }));
        }
        Event::Matches(m) => {
            let _ = app.emit("matches", m);
        }
        Event::Spectating { id, on, why } => {
            let table = app.state::<Table>();
            // the watched match of an event is over: back to the rounds
            if !on
                && table.event.watching().is_some_and(|w| w.0 == id)
                && table.event.unwatched()
                && let Some(state) = table.event.state()
            {
                if let Ok(mut a) = asked.lock() {
                    *a = None;
                }
                let over = json!({ "online": true, "id": event_client::id_of(&state), "watch_over": true });
                let _ = app.emit("limited", over);
            }
            // the watched match of a tournament is over, or may not be watched: back to the rounds
            if !on && table.remote.watching().is_some_and(|w| w.0 == id) && table.remote.unwatched() {
                if let Ok(mut a) = asked.lock() {
                    *a = None;
                }
                let _ = app.emit("tour_watch_over", ());
            }
            let _ = app.emit("spectating", json!({ "id": id, "on": on, "why": why }));
        }
        Event::Spectated(v) => {
            let table = app.state::<Table>();
            match (table.event.watching(), table.event.state()) {
                (Some((id, seat)), Some(state)) if v["id"].as_u64() == Some(u64::from(id)) => {
                    let w = json!({
                        "board": event_client::watched_board(&state, seat, &v), "waiting": v["waiting"],
                        "away": v["away"], "watching": { "id": event_client::id_of(&state) },
                    });
                    keep(json!({ "watch": w }));
                    let _ = app.emit("watch", w);
                }
                _ => match table.remote.watching() {
                    Some((id, name)) if v["id"].as_u64() == Some(u64::from(id)) => {
                        let w = json!({
                            "board": tables::Remote::watched_board(&name, &v), "waiting": v["waiting"],
                            "away": v["away"], "watching": { "id": "tour" },
                        });
                        keep(json!({ "watch": w }));
                        let _ = app.emit("watch", w);
                    }
                    _ => {
                        let _ = app.emit("spectated", v);
                    }
                },
            }
        }
        Event::Limited(state) => {
            let push = app.state::<Table>().event.receive(*state);
            // the question of the match before is not to come back with a reload
            if push["begins"] == true
                && push["back"] == false
                && let Ok(mut a) = asked.lock()
            {
                *a = None;
            }
            let _ = app.emit("limited", push);
        }
        Event::Managed { seq, error } => app.state::<Table>().remote.answered(seq, error),
        Event::Tour(tour) => {
            let table = app.state::<Table>();
            let mut v = json!(tour);
            v["sentAt"] = json!(tables::now_ms());
            v["serverName"] = json!(tables::server_name(&ctx.code));
            // the end of the match before is not to come back with a reload
            let another = table.remote.tour().is_some_and(|before| {
                before["serial"] != v["serial"]
                    || before["rounds"].as_array().map(Vec::len) != v["rounds"].as_array().map(Vec::len)
            });
            if another
                && let Ok(mut a) = asked.lock()
                && a.as_ref().is_some_and(|a| a.get("over").is_some())
            {
                *a = None;
            }
            table.remote.told(v.clone());
            let _ = app.emit("tour", v);
        }
        Event::Checked(c) => {
            let checked = json!({ "fine": c.fine, "wrong": c.wrong, "unknown": c.unknown, "illegal": c.illegal });
            let _ = app.emit("checked", checked);
        }
        Event::Audience(n) => {
            let _ = app.emit("audience", n);
        }
        Event::Away => {
            let _ = app.emit("link", "away");
        }
        Event::Back => {
            let _ = app.emit("link", "up");
        }
        Event::Gone(ref why) | Event::Closed(ref why) => {
            // a server's table lives on when a connection to it is given up: only the table says that it is over
            let kept = matches!(ev, Event::Closed(_)) && rf_net::Address::looks_like(&ctx.code);
            let why = why.clone();
            let table = app.state::<Table>();
            table.event.close();
            let name = table.saved.lock().ok().and_then(|s| s.as_ref().map(|s| s.table.clone())).unwrap_or_default();
            if !kept {
                forget_table(app);
            }
            // a table that this window closed itself is not news to it
            if !table.remote.gone() {
                let _ = app.emit("gone", json!({ "why": why, "table": name }));
            }
            // the room is over for this window: let go of it, from another thread (a room's thread is joined)
            let app = app.clone();
            thread::spawn(move || {
                let table = app.state::<Table>();
                let gone = table.joined.lock().ok().and_then(|mut j| j.take());
                drop(gone);
            });
        }
    }
}

/// What a client of a room knows of itself.
#[derive(Clone)]
struct Ctx {
    host: bool,
    code: String,
    /// The owner's secret of a server's table that this person opened; else empty.
    owner: String,
}

fn turn_of(board: &Value) -> Option<u32> {
    board["turn"].as_u64().and_then(|t| u32::try_from(t).ok())
}

/// Updates what is kept for going back, and writes it if it changed.
fn remember(app: &AppHandle, ctx: &Ctx, f: impl FnOnce(&mut rejoin::Saved)) {
    let table = app.state::<Table>();
    let Ok(mut saved) = table.saved.lock() else { return };
    let Some(s) = saved.as_mut() else { return };
    let before = s.clone();
    f(s);
    if *s != before && !ctx.host {
        let _ = rejoin::save(&setup::online_file(), s);
    }
}

/// The person left, was removed, or the match is over: nothing to go back to.
fn forget_table(app: &AppHandle) {
    if let Ok(mut s) = app.state::<Table>().saved.lock() {
        *s = None;
    }
    rejoin::forget(&setup::online_file());
}

fn name_of(settings: &Settings) -> String {
    if settings.name.trim().is_empty() { "Player".to_owned() } else { settings.name.clone() }
}

/// The text of a deck of the page's setup (a deck of the catalog, or one made at random now).
fn text_of(world: &World, kind: &str, format: &str, id: &str, planes: setup::Planes) -> Result<String, String> {
    let setup = Setup { kind: kind.to_owned(), format: format.to_owned(), ..Setup::default() };
    let seat = setup::Seat { deck: id.to_owned(), ..setup::Seat::default() };
    let mut deck = world.deck(&setup, &seat, false, &JavaRandom::new(chance::seed()))?;
    // the planes the person picked go with the deck, which is how the host gets to know them
    planes.apply(&mut deck);
    Ok(deck.text())
}

/// Starts reading a room's messages for the page, as the client of a link.
fn client_of(
    app: &AppHandle,
    table: &Table,
    link: Arc<dyn rf_app::online::net::Link>,
    token: Option<String>,
    ctx: Ctx,
) -> Result<Client, String> {
    if let Ok(mut s) = table.saved.lock() {
        *s = None;
    }
    if let Ok(mut r) = table.room.lock() {
        *r = None;
    }
    table.event.clear();
    table.yours.clear();
    table.remote.clear();
    let (pages, asked) = (app.clone(), Arc::clone(&table.asked));
    // the host's own window has nothing to check: it is the host
    let world = if ctx.host { None } else { world(table).ok() };
    let owner = (!ctx.owner.is_empty()).then(|| ctx.owner.clone());
    Client::start_owning(link, token, owner, world, move |ev, _| page_gets(&pages, &asked, &ctx, ev))
        .ok_or_else(|| "No connection".to_owned())
}

/// Joins a room by its code, or a server's table by its address. The connection takes a moment: not on the window's
/// thread.
#[tauri::command(async)]
fn online_join(app: AppHandle, table: State<'_, Table>, code: String) -> Result<(), String> {
    leave(table.clone());
    let settings: Settings = setup::load(&setup::settings_file());
    let parsed = if rf_net::Address::looks_like(&code) {
        code.parse::<rf_net::Address>().map_err(|e| client::join_words(&e))?.to_string()
    } else {
        code.parse::<rf_net::Code>().map_err(|_| "No table has that code".to_owned())?.to_string()
    };
    let link = client::dial(&parsed, &name_of(&settings), world(&table)?.version())?;
    let ctx = Ctx { host: false, code: parsed, owner: String::new() };
    let c = client_of(&app, &table, link, None, ctx.clone())?;
    *table.joined.lock().map_err(error)? = Some(Joined { client: c, server: None });
    Ok(())
}

/// The code of the table to the clipboard.
#[tauri::command]
fn copy_code(text: String) -> Result<(), String> {
    arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).map_err(error)
}

/// The code of a table from the clipboard, when the player asks for it. Anything longer than a short message is none.
#[tauri::command]
fn paste_code() -> Option<String> {
    let text = arboard::Clipboard::new().and_then(|mut c| c.get_text()).ok()?;
    (text.len() <= 500).then_some(text)
}

/// What was kept of a table that can be gone back to: its name, the kind of game and the turn.
#[tauri::command]
fn online_saved() -> Option<Value> {
    rejoin::load(&setup::online_file()).map(|s| s.shown())
}

/// Goes back to the table that was kept: joins by its code and says the token first.
#[tauri::command(async)]
fn online_rejoin(app: AppHandle, table: State<'_, Table>) -> Result<(), String> {
    leave_quietly(&table);
    let saved = rejoin::load(&setup::online_file()).ok_or("That table is gone")?;
    let settings: Settings = setup::load(&setup::settings_file());
    let link = match client::dial(&saved.code, &name_of(&settings), world(&table)?.version()) {
        Ok(l) => l,
        Err(e) => {
            // a table that does not answer to its own code is gone; no connection is not the same
            if rejoin::Saved::lost_by(&e) {
                rejoin::forget(&setup::online_file());
                return Err("That table is gone".into());
            }
            return Err(e);
        }
    };
    let ctx = Ctx { host: false, code: saved.code.clone(), owner: saved.owner.clone() };
    let token = (!saved.token.is_empty()).then(|| saved.token.clone());
    let c = client_of(&app, &table, link, token, ctx)?;
    if let Ok(mut s) = table.saved.lock() {
        *s = Some(saved);
    }
    *table.joined.lock().map_err(error)? = Some(Joined { client: c, server: None });
    Ok(())
}

/// Opens a room for a game of this kind and format with all the seats open, and sits down in it, here or on the
/// `server` with that address. The code comes with it. Opening it takes a moment (the code's key, the network): not on
/// the window's thread.
// the arguments are what the page's command says
#[allow(clippy::too_many_arguments)]
#[tauri::command(async)]
fn online_host(
    app: AppHandle,
    table: State<'_, Table>,
    kind: String,
    format: String,
    games: u32,
    planechase: bool,
    communal: Option<bool>,
    server: Option<String>,
    tournament: Option<OpenTour>,
    open_lists: Option<bool>,
) -> Result<String, String> {
    leave(table.clone());
    if let Some(server) = server {
        let communal = communal.unwrap_or(false);
        let ask = OpenTable { kind, format, games, planechase, communal, event: None, tournament };
        return tables::open(&app, &table, &server, ask);
    }
    if tournament.is_some() {
        return Err("A tournament needs a server".into());
    }
    let world = world(&table)?;
    let settings: Settings = setup::load(&setup::settings_file());
    world.apply(&settings);
    let kind = Kind::from_key(&kind).ok_or("No such game")?;
    let seats = kind.opponents().1 + 1;
    let cfg = Config {
        kind,
        format,
        games: games.clamp(1, 5) | 1,
        planechase: setup::Planechase::new(planechase, communal.unwrap_or(false)),
        people: seats,
        computers: Vec::new(),
        settings: settings.clone(),
        spy: None,
        key: None,
        claude: table.claude(),
        open_lists: open_lists.unwrap_or(false),
    };
    let net = client::open_host(seats - 1, false, world.version())?;
    let server = Server::start(world, Some(net), cfg, None)?;
    server.lock().auto_next = true;
    let code = server.code().unwrap_or_default();
    let link = server.join_host(&name_of(&settings));
    let ctx = Ctx { host: true, code: code.clone(), owner: String::new() };
    let c = client_of(&app, &table, link, None, ctx)?;
    *table.joined.lock().map_err(error)? = Some(Joined { client: c, server: Some(server) });
    Ok(code)
}

/// Opens a room for a draft or a sealed event of `pod` seats, and sits down in it. The code comes with it.
#[tauri::command(async)]
fn online_host_limited(
    app: AppHandle,
    table: State<'_, Table>,
    draft: bool,
    product: String,
    packs: Option<Vec<Option<String>>>,
    pod: usize,
    server: Option<String>,
) -> Result<String, String> {
    leave(table.clone());
    if let Some(server) = server {
        let event = Some(OpenEvent { draft, product, packs, pod, pick_seconds: 0 });
        let ask = OpenTable {
            kind: "duel".into(),
            format: "Any".into(),
            games: 3,
            planechase: false,
            communal: false,
            event,
            tournament: None,
        };
        return tables::open(&app, &table, &server, ask);
    }
    let world = world(&table)?;
    let settings: Settings = setup::load(&setup::settings_file());
    world.apply(&settings);
    let hub = hub(&app, &table)?;
    let (product, plan, pod) = hub.opening(draft, &product, packs.as_deref(), pod, fresh_seed())?;
    let cfg = Config {
        kind: Kind::Duel,
        format: "Any".to_owned(),
        games: 3,
        planechase: false.into(),
        people: 2,
        computers: Vec::new(),
        settings: settings.clone(),
        spy: None,
        key: None,
        claude: None,
        open_lists: false,
    };
    let net = client::open_host(pod - 1, false, world.version())?;
    let server = Server::start(world, Some(net), cfg, None)?;
    let spec = event::Spec { draft, product, plan, pick_seconds: 0 };
    server.lock().host_event(Arc::clone(&hub.limited), spec, pod)?;
    let code = server.code().unwrap_or_default();
    let link = server.join_host(&name_of(&settings));
    let ctx = Ctx { host: true, code: code.clone(), owner: String::new() };
    let c = client_of(&app, &table, link, None, ctx)?;
    *table.joined.lock().map_err(error)? = Some(Joined { client: c, server: Some(server) });
    Ok(code)
}

/// The time for a pick of the draft that is about to start, in seconds; 0 for none.
#[tauri::command(async)]
fn room_pick_time(table: State<'_, Table>, seconds: u64) -> Result<(), String> {
    if !event::PICK_TIMES.contains(&seconds) {
        return Err("No such time.".into());
    }
    tables::does(&table, Manage::PickTime { seconds }, |r| r.set_pick_time(seconds))
}

/// Answers a command of a draft or sealed event with friends (`online/event_client.rs`).
fn with_friends<T>(app: &AppHandle, table: &Table, f: impl FnOnce(&Screens) -> Result<T, String>) -> Result<T, String> {
    let hub = hub(app, table)?;
    // the room is not held while the host's answer is waited for
    let send = |m: &ToHost| table.joined.lock().is_ok_and(|j| j.as_ref().is_some_and(|j| j.client.send(m)));
    f(&Screens { hub: &hub, inbox: &table.event, send: &send })
}

/// Takes the deck back from being ready (events with friends).
#[tauri::command(async)]
fn limited_unready(app: AppHandle, table: State<'_, Table>, id: String) -> Result<Value, String> {
    with_friends(&app, &table, |s| s.unready(&id))
}

/// The host takes somebody who is away out of the event: their seat of the event's table.
#[tauri::command(async)]
fn limited_remove(table: State<'_, Table>, id: String, seat: usize) -> Result<(), String> {
    table.event.of(&id)?;
    tables::does(&table, Manage::RemoveFromEvent { seat }, |r| r.remove_event_person(seat))
}

/// Watches the match or table that the seat `a` plays, with their side at the bottom.
#[tauri::command(async)]
fn limited_watch(app: AppHandle, table: State<'_, Table>, id: String, a: usize) -> Result<(), String> {
    with_friends(&app, &table, |s| s.watch(&id, a))
}

#[tauri::command(async)]
fn limited_unwatch(app: AppHandle, table: State<'_, Table>) -> Result<(), String> {
    if let Ok(mut asked) = table.asked.lock() {
        *asked = None;
    }
    with_friends(&app, &table, |s| {
        s.unwatch();
        Ok(())
    })
}

/// Where the event with friends is, for a page that was reloaded: as the `limited` event says it.
#[tauri::command]
fn limited_current(table: State<'_, Table>) -> Option<Value> {
    let s = table.event.state()?;
    let phase = match s.stage {
        rf_app::online::event_msg::Stage::Draft => "draft",
        rf_app::online::event_msg::Stage::Build => "build",
        rf_app::online::event_msg::Stage::Rounds => "rounds",
        rf_app::online::event_msg::Stage::Over => "over",
    };
    Some(json!({
        "online": true, "id": event_client::id_of(&s), "phase": phase, "playing": event_client::playing(&s),
    }))
}

/// The deck of this window's player for the room, from the page's setup: the room judges it and says so (`verdict`).
#[tauri::command(async)]
fn online_deck(
    table: State<'_, Table>,
    kind: String,
    format: String,
    deck: String,
    planes: Option<setup::Planes>,
) -> Result<(), String> {
    let world = world(&table)?;
    let settings: Settings = setup::load(&setup::settings_file());
    world.apply(&settings);
    let text = text_of(&world, &kind, &format, &deck, planes.unwrap_or_default())?;
    let joined = table.joined.lock().map_err(error)?;
    let j = joined.as_ref().ok_or("You are not in a room.")?;
    // who sits here is told with the deck, so that the others see the picture too
    j.client.prefs(rf_app::online::proto::Prefs::of(&settings));
    if j.client.deck(&text) { Ok(()) } else { Err("The host can't be reached.".to_owned()) }
}

#[tauri::command]
fn online_ready(table: State<'_, Table>, ready: bool) -> Result<(), String> {
    let joined = table.joined.lock().map_err(error)?;
    let j = joined.as_ref().ok_or("You are not in a room.")?;
    if j.client.ready(ready) { Ok(()) } else { Err("The host can't be reached.".to_owned()) }
}

/// The room's last state, for a page that was reloaded.
#[tauri::command]
fn room_state(table: State<'_, Table>) -> Option<Value> {
    let mut view = table.room.lock().ok()?.clone()?;
    let joined = table.joined.lock().ok()?;
    let server = joined.as_ref()?.server.as_ref();
    if view["server"] == true {
        // its address is in the view already
        view["host"] = view["yours"].clone();
    } else {
        view["host"] = json!(server.is_some());
        view["code"] = json!(server.and_then(Server::code));
    }
    view["table"] = json!(table.saved.lock().ok()?.as_ref().map(|s| s.table.clone()));
    Some(view)
}

/// Runs what the host's window may do to its room. A guest's window has no room of its own, so it can do none of it.
fn hosting<T>(
    table: &Table,
    f: impl FnOnce(&mut rf_app::online::room::Room) -> Result<T, String>,
) -> Result<T, String> {
    let joined = table.joined.lock().map_err(error)?;
    let server = joined.as_ref().and_then(|j| j.server.as_ref()).ok_or("You are not the host.")?;
    let mut room = server.lock();
    f(&mut room)
}

#[tauri::command(async)]
fn room_kind(table: State<'_, Table>, kind: String) -> Result<(), String> {
    let chosen = Kind::from_key(&kind).ok_or("No such game")?;
    tables::does(&table, Manage::Kind { kind }, |r| r.set_kind(chosen))
}

#[tauri::command(async)]
fn room_format(table: State<'_, Table>, format: String) -> Result<(), String> {
    tables::does(&table, Manage::Format { format: format.clone() }, |r| r.set_format(&format))
}

#[tauri::command(async)]
fn room_planechase(table: State<'_, Table>, on: bool) -> Result<(), String> {
    tables::does(&table, Manage::Planechase { on }, |r| r.set_planechase(on))
}

#[tauri::command(async)]
fn room_communal(table: State<'_, Table>, on: bool) -> Result<(), String> {
    tables::does(&table, Manage::Communal { on }, |r| r.set_communal(on))
}

#[tauri::command(async)]
fn room_games(table: State<'_, Table>, games: u32) -> Result<(), String> {
    tables::does(&table, Manage::Games { games }, |r| r.set_games(games))
}

/// Public or private decklists, at a table that this window hosts itself.
#[tauri::command(async)]
fn room_lists(table: State<'_, Table>, on: bool) -> Result<(), String> {
    hosting(&table, |r| r.set_open_lists(on))
}

/// What a seat is: `open`, `nobody`, or `computer` with its AI and a deck (an id of the catalog; none for one made when
/// the game begins).
#[tauri::command(async)]
fn room_seat(
    table: State<'_, Table>,
    seat: usize,
    what: String,
    ai: Option<String>,
    deck: Option<String>,
    kind: String,
    format: String,
) -> Result<(), String> {
    let text = match deck.as_deref() {
        Some(id) if !id.starts_with("random:") => {
            Some(text_of(&*world(&table)?, &kind, &format, id, setup::Planes::default())?)
        }
        _ => None,
    };
    let ai = ai.unwrap_or_else(|| "Default".into());
    let asked = match what.as_str() {
        "open" => Manage::Open { seat },
        "nobody" => Manage::Nobody { seat },
        "computer" => Manage::Computer { seat, ai: ai.clone(), deck: text.clone() },
        _ => return Err("No such thing for a seat.".into()),
    };
    tables::does(&table, asked, |r| match what.as_str() {
        "open" => r.open_seat(seat),
        "nobody" => r.seat_nobody(seat),
        _ => r.seat_computer(seat, &ai, text.as_deref()),
    })
}

/// Takes the person in this seat out of the game (a seat of the room).
#[tauri::command(async)]
fn room_remove(table: State<'_, Table>, seat: usize) -> Result<(), String> {
    tables::does(&table, Manage::Remove { seat }, |r| r.remove_person(seat))
}

/// Takes the player with this number in the game that is played out of it: they lose, and the others go on.
#[tauri::command]
fn room_remove_player(table: State<'_, Table>, player: usize) -> Result<(), String> {
    hosting(&table, |r| {
        let seat = r.playing_seat(player).ok_or("No such player.")?;
        r.remove_person(seat)
    })
}

/// Starts the match.
#[tauri::command(async)]
fn room_start(table: State<'_, Table>) -> Result<(), String> {
    tables::does(&table, Manage::Start, |r| r.start())
}

/// Gives up the game that is played, in a room or on this computer. The others go on if there are enough of them, and
/// the person stays and watches. False if there is none.
#[tauri::command]
fn concede(table: State<'_, Table>) -> Result<bool, String> {
    if let Some(j) = table.joined.lock().map_err(error)?.as_ref() {
        return Ok(j.client.concede());
    }
    let game = table.game.lock().map_err(error)?;
    if let Some(running) = game.as_ref() {
        running.ctl.conceded.store(true, Ordering::SeqCst);
    }
    Ok(game.is_some())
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
    chance::seed()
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
    if event_client::is_online(&id) {
        return with_friends(&app, &table, |s| s.open(&id));
    }
    hub(&app, &table)?.open(&id)
}

#[tauri::command(async)]
fn limited_pick(
    app: AppHandle,
    table: State<'_, Table>,
    id: String,
    index: usize,
    seen: usize,
) -> Result<Value, String> {
    if event_client::is_online(&id) {
        return with_friends(&app, &table, |s| s.pick(&id, index, seen));
    }
    hub(&app, &table)?.pick(&id, index)
}

#[tauri::command(async)]
fn limited_delete(app: AppHandle, table: State<'_, Table>, id: String) -> Result<(), String> {
    // nothing of an event with friends is written down
    if event_client::is_online(&id) {
        return Ok(());
    }
    hub(&app, &table)?.delete(&id)
}

/// The deck to build from the pool of an event.
#[tauri::command(async)]
fn limited_build(app: AppHandle, table: State<'_, Table>, id: String) -> Result<Value, String> {
    if event_client::is_online(&id) {
        return with_friends(&app, &table, |s| s.build(&id));
    }
    hub(&app, &table)?.build(&id)
}

#[tauri::command(async)]
fn limited_suggest(app: AppHandle, table: State<'_, Table>, id: String) -> Result<Draft, String> {
    if event_client::is_online(&id) {
        return with_friends(&app, &table, |s| s.suggest(&id));
    }
    hub(&app, &table)?.suggest(&id)
}

/// Keeps the deck as it is while it is built.
#[tauri::command(async)]
fn limited_deck(app: AppHandle, table: State<'_, Table>, id: String, draft: Draft) -> Result<(), String> {
    if event_client::is_online(&id) {
        return with_friends(&app, &table, |s| s.save_deck(&id, &draft));
    }
    hub(&app, &table)?.save_deck(&id, &draft)
}

/// The deck is chosen; the rounds begin (or go on).
#[tauri::command(async)]
fn limited_ready(app: AppHandle, table: State<'_, Table>, id: String, draft: Draft) -> Result<Value, String> {
    if event_client::is_online(&id) {
        return with_friends(&app, &table, |s| s.ready(&id, &draft));
    }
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
    if event_client::is_online(&id) {
        // back from a match that is over: a page that is reloaded does not show its end again
        if table.event.state().is_some_and(|s| !event_client::playing(&s))
            && let Ok(mut asked) = table.asked.lock()
            && asked.as_ref().is_some_and(|a| a.get("over").is_some())
        {
            *asked = None;
        }
        return with_friends(&app, &table, |s| s.rounds(&id));
    }
    let view = hub(&app, &table)?.rounds(&id)?;
    Ok(with_pause(&table, view))
}

/// Pairs the next round, once the other matches are in.
#[tauri::command(async)]
fn limited_next(app: AppHandle, table: State<'_, Table>, id: String) -> Result<Value, String> {
    if event_client::is_online(&id) {
        return with_friends(&app, &table, |s| s.next(&id));
    }
    let view = hub(&app, &table)?.next_round(&id)?;
    Ok(with_pause(&table, view))
}

/// Plays the person's match of this round: three games against the seat they are paired with. Leaving it before it
/// is over leaves it at the table as any game is; a match that is not finished is played again from its start.
#[tauri::command(async)]
fn limited_play(app: AppHandle, table: State<'_, Table>, id: String) -> Result<(), String> {
    // the matches of an event with friends open by themselves: there is only the way back to the table
    if event_client::is_online(&id) {
        return Ok(());
    }
    leave(table.clone());
    let hub = hub(&app, &table)?;
    let world = world(&table)?;
    if hub.is_commander(&id) {
        // a game of four (or three, or two) of the drafted decks: one game, whose points go into the event
        let setup = hub.table_setup(&id)?;
        let others = setup.players.len() - 1;
        let link = Link { event: id, round: setup.round, pairing: setup.table };
        *table.matchup.lock().map_err(error)? = Some(Match {
            kind: Kind::Commander,
            planechase: false.into(),
            wins: vec![0; setup.players.len()],
            format: "Any".to_owned(),
            brought: setup.players[0].1.clone(),
            between: false,
            players: setup.players,
            ais: vec!["Default".to_owned(); others],
            open_lists: false,
            games: 1,
            played: 0,
            seed: fresh_seed(),
            link: Some(link),
            pod: true,
        });
        return play_next(&app, &table, &world);
    }
    let setup = hub.match_setup(&id)?;
    let seed = fresh_seed();
    let link = Link { event: id, round: setup.round, pairing: setup.pairing };
    *table.matchup.lock().map_err(error)? = Some(Match {
        kind: Kind::Duel,
        planechase: false.into(),
        format: "Any".to_owned(),
        brought: setup.you.1.clone(),
        between: false,
        players: vec![setup.you, setup.foe],
        ais: vec!["Default".to_owned()],
        open_lists: false,
        games: 3,
        played: 0,
        wins: vec![0, 0],
        seed,
        link: Some(link),
        pod: false,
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
    if m.pod {
        // the person comes last; the others are ranked by the draw of the seed
        let points = pods::conceded(m.players.len(), 0, m.seed);
        m.count(None, &points, table.hub.get());
    } else {
        m.count(Some(1), &[], table.hub.get());
    }
    Ok(m.json())
}

/// The crown of a card is clicked: the card leads the deck of a Commander draft, or no more (`deck` is the deck being
/// built, once the draft is over).
#[tauri::command(async)]
fn limited_lead(
    app: AppHandle,
    table: State<'_, Table>,
    id: String,
    name: String,
    deck: Option<Draft>,
) -> Result<Value, String> {
    if event_client::is_online(&id) {
        return with_friends(&app, &table, |s| s.lead(&id, &name, deck.as_ref()));
    }
    hub(&app, &table)?.lead(&id, &name, deck.as_ref())
}

/// A deck of a Commander draft as it is checked: with its commander, their colours and what is wrong with it.
#[tauri::command(async)]
fn limited_check(app: AppHandle, table: State<'_, Table>, id: String, draft: Draft) -> Result<Value, String> {
    if event_client::is_online(&id) {
        return with_friends(&app, &table, |s| s.check(&id, &draft));
    }
    hub(&app, &table)?.check(&id, &draft)
}

/// Saves the deck of an event among the person's own decks.
#[tauri::command(async)]
fn limited_keep(app: AppHandle, table: State<'_, Table>, id: String) -> Result<String, String> {
    if event_client::is_online(&id) {
        let deck = with_friends(&app, &table, |s| s.kept(&id))?;
        return builder::save(&*world(&table)?, &deck);
    }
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
    let cards: Vec<Value> = all.iter().skip(page * per).take(per).map(|i| ix.found_json(&found, *i)).collect();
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

/// The Oracle text of a card or token, by its picture's key. Nothing if it has none.
#[tauri::command(async)]
fn card_text(table: State<'_, Table>, img: String) -> Result<Option<String>, String> {
    Ok(builder::text(&world(&table)?.library, &img))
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

/// The better cards that strictly-better.com knows for the cards of a deck, only when the person asks. An error is
/// the site not answering.
#[tauri::command(async)]
fn deck_upgrades(table: State<'_, Table>, draft: Draft) -> Result<Value, String> {
    let world = world(&table)?;
    rf_app::upgrade::ask(&world, &draft, &rf_app::upgrade::Client::site())
}

/// What each better card of one card of the deck changes (`id` is the site's, as `deck_upgrades` gave it).
#[tauri::command(async)]
fn deck_upgrade_rows(table: State<'_, Table>, draft: Draft, id: String) -> Result<Value, String> {
    let world = world(&table)?;
    rf_app::upgrade::explain(&world, &draft, &id, &rf_app::upgrade::Client::site())
}

/// What Claude says to `word` about the deck as it is now. `talk` is the page's number of the conversation, a higher one
/// for each: a new number begins with Claude's advice, and `word` is what the player wants. Takes as long as Claude does.
#[tauri::command(async)]
fn deck_advice(table: State<'_, Table>, draft: Draft, talk: u64, word: Word) -> Result<Value, String> {
    let access = table.claude().ok_or("Claude isn't ready.")?;
    let world = world(&table)?;
    // taken out for as long as Claude takes, so that nothing waits for it
    let kept = table.advice.lock().map_err(error)?.take_if(|(n, _)| *n == talk);
    let (result, now) = match kept {
        Some((_, mut c)) => (c.go_on(&world, world.index(), &access, &draft, &word), Some(c)),
        None => match claude::advice::advise(&world, world.index(), &access, &draft, &word.text) {
            Ok((answer, c)) => (Ok(answer), Some(c)),
            Err(why) => (Err(why), None),
        },
    };
    let mut place = table.advice.lock().map_err(error)?;
    // the player may have begun another one
    if let Some(c) = now.filter(|_| place.as_ref().is_none_or(|(n, _)| *n < talk)) {
        *place = Some((talk, c));
    }
    result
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
    pics.set_language(&settings.language);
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
        if let Ok(w) = rf_app::world::shared(&loading, &from) {
            eprintln!(
                "RustyForge {}: {} cards from {}",
                env!("CARGO_PKG_VERSION"),
                w.library.cards.entries.len(),
                from.display()
            );
            w.playable();
            w.index();
            w.version();
            w.puzzles();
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
    #[cfg(target_os = "macos")]
    {
        builder = builder.menu(menu);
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
            // the key is tried beside the start: it asks Anthropic
            let claude: Arc<OnceLock<Option<Arc<Access>>>> = Arc::default();
            let (found, told) = (Arc::clone(&claude), app.handle().clone());
            let tried = thread::Builder::new().name("claude".into()).spawn(move || {
                let _ = found.set(claude::key::open(&claude::key::file()).map(Arc::new));
                let _ = told.emit("claude", ());
            });
            drop(tried);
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
                joined: Arc::default(),
                room: Arc::default(),
                saved: Arc::default(),
                book: Arc::default(),
                claude: Arc::clone(&claude),
                advice: Mutex::default(),
                lists: Mutex::default(),
                event: Arc::default(),
                remote: Arc::default(),
                yours: Arc::default(),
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
            puzzles,
            start_puzzle,
            next_game,
            sideboard,
            sideboard_go,
            answer,
            block,
            confirm,
            cancel,
            undo,
            undo_vote,
            pass_turn,
            resolve_stack,
            game_log,
            decklist,
            claude_ready,
            leave,
            quit_match,
            update_ready,
            update_status,
            update_restart,
            quit,
            copy_code,
            paste_code,
            online_join,
            online_saved,
            online_rejoin,
            online_host,
            online_host_limited,
            online_deck,
            online_ready,
            room_state,
            tables::servers,
            tables::server_save,
            tables::server_forget,
            tables::server_choose,
            tables::room_close,
            tables::room_remove_away,
            tables::tour_current,
            tables::tour_next,
            tables::tour_remove,
            tables::tour_watch,
            tables::tour_unwatch,
            room_kind,
            room_format,
            room_planechase,
            room_communal,
            room_games,
            room_lists,
            room_seat,
            room_remove,
            room_remove_player,
            room_start,
            room_pick_time,
            concede,
            current,
            search_cards,
            builder_lists,
            card_detail,
            card_text,
            deck_open,
            deck_check,
            deck_upgrades,
            deck_upgrade_rows,
            deck_advice,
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
            random_card,
            limited_deck,
            limited_ready,
            limited_rounds,
            limited_next,
            limited_play,
            limited_concede,
            limited_keep,
            limited_sideboard,
            limited_sideboard_go,
            limited_lead,
            limited_check,
            limited_unready,
            limited_remove,
            limited_watch,
            limited_unwatch,
            limited_current
        ])
        .run(context)
        .expect("the window could not be opened");
}
