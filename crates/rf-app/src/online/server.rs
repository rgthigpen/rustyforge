//! A server's tables: many rooms in one process, over one `World`. Nobody at a table runs it.
//!
//! Who has the server's password asks at the desk for a table (`desk.rs`) and gets its code and the owner's token; the
//! others come with the code. A room runs its own thread and every game another, as a room of an app does
//! (`room.rs`, `room/owning.rs`). Tables are made and closed here only; each has a number that stays, which is all that
//! the log says of it.
//!
//! With a folder to keep them in, tables go on after the program was stopped or killed: a folder for each, named by its
//! number, with the table's code and what `save.rs` writes of the room. Who holds a table's code can sit down at it and
//! who has the machine can read its files, so they are for their owner only.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rf_net::{Code, HostEvent, PlayerKey, ServerEndpoint};

use super::client::SLACK;
use super::deal::hex;
use super::desk::{Ask, MOST_ASK, OpenTable, Says};
use super::event::{PICK_TIMES, Spec};
use super::event_msg::Stage;
use super::net::Gateway;
use super::room::{Config, MOST_SEATS, Note, Phase, Room, Server, TableState};
use super::save::{self, Store};
use super::tour_msg::{MINUTES, MOST_PLAYERS, ROUNDS, TourStage};
use crate::formats::Kind;
use crate::limited::Limited;
use crate::limited::hub::Hub;
use crate::limited::own;
use crate::setup::{Planechase, Settings};
use crate::world::World;

/// What a server holds and for how long.
#[derive(Clone, Debug)]
pub struct Limits {
    /// Most tables at once.
    pub tables: usize,
    /// Most tables that one connection to the desk opens in a minute.
    pub opens_per_minute: usize,
    /// How long somebody has to be away before the others at their match can take them out.
    pub away: Duration,
    /// A table that nobody is connected to for this long is closed.
    pub idle: Duration,
    /// For tests: how long a tournament's round with a time limit is, whatever its minutes.
    pub round_time: Option<Duration>,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            tables: 40,
            opens_per_minute: 5,
            away: Duration::from_secs(5 * 60),
            idle: Duration::from_secs(30 * 60),
            round_time: None,
        }
    }
}

/// One line for the server's log: a table's number and what happened. Never names, decks, codes or tokens.
pub type Log = Box<dyn Fn(u32, &'static str) + Send + Sync>;

/// Most connections at the desk, and how long one may stay.
const MOST_AT_DESK: usize = 32;
/// Who may be connected to a tournament's table: its players, who only organises it, and those who come back.
const TOUR_PEOPLE: usize = MOST_PLAYERS + 1 + SLACK;
const DESK_STAY: Duration = Duration::from_secs(60);
/// How often the tables are looked at.
const LOOK_EVERY: Duration = Duration::from_millis(200);
/// The file of a table's code, in its folder.
const CODE: &str = "code";
/// A folder that was moved aside is kept this long, for whoever wants to look at it.
const ASIDE_KEPT: Duration = Duration::from_secs(14 * 24 * 60 * 60);
const PURGE_EVERY: Duration = Duration::from_secs(60 * 60);
const UNSAVED: &str = "The server cannot save tables just now.";

struct Table {
    code: Code,
    server: Server,
    /// Where it is kept, if it is.
    dir: Option<PathBuf>,
    notes: Receiver<Note>,
    /// A match or event was begun, and whether it is being played.
    started: bool,
    running: bool,
    /// Since when nobody is connected.
    empty_since: Option<Instant>,
}

pub struct Tables {
    world: Arc<World>,
    res: PathBuf,
    net: Arc<ServerEndpoint>,
    limits: Limits,
    /// The pace of the computers.
    settings: Settings,
    open: Mutex<BTreeMap<u32, Table>>,
    /// The next table's number.
    next: Mutex<u32>,
    limited: OnceLock<Arc<Limited>>,
    log: Log,
    stopped: AtomicBool,
    /// The folder of the tables' folders.
    keep: Option<PathBuf>,
}

impl Tables {
    /// Brings back the tables that `keep` has, opens the desk and begins to look after the tables; then the endpoint
    /// lets connections in, if it waited to (`ServerOptions::wait`): who comes before is not told that a table is not
    /// there. `res` is Forge's folder that `world` was read from. Without `keep` no table outlives the program.
    pub fn start(
        world: Arc<World>,
        res: PathBuf,
        net: Arc<ServerEndpoint>,
        limits: Limits,
        settings: Settings,
        keep: Option<PathBuf>,
        log: Log,
    ) -> Result<Arc<Tables>, String> {
        let desk = net.desk(MOST_AT_DESK).map_err(|e| e.to_string())?;
        let tables = Arc::new(Tables {
            world,
            res,
            net,
            limits,
            settings,
            open: Mutex::default(),
            next: Mutex::new(1),
            limited: OnceLock::new(),
            log,
            stopped: AtomicBool::new(false),
            keep,
        });
        if let Some(root) = tables.keep.clone() {
            tables.bring_back(&root)?;
        }
        let events = desk.events().ok_or("The desk has no events.")?;
        let at_desk = Arc::clone(&tables);
        std::thread::Builder::new()
            .name("desk".into())
            .spawn(move || at_desk.desk(&desk, &events))
            .map_err(|e| e.to_string())?;
        let keeper = Arc::clone(&tables);
        std::thread::Builder::new()
            .name("tables".into())
            .spawn(move || {
                let mut purged = Instant::now();
                while !keeper.stopped.load(Ordering::SeqCst) {
                    keeper.look();
                    if let Some(root) = keeper.keep.as_ref().filter(|_| purged.elapsed() >= PURGE_EVERY) {
                        purge(root);
                        purged = Instant::now();
                    }
                    std::thread::sleep(LOOK_EVERY);
                }
            })
            .map_err(|e| e.to_string())?;
        tables.net.let_in();
        Ok(tables)
    }

    /// The tables that were there when the program ended, each with its number and its code. One that cannot be brought
    /// back is moved aside.
    fn bring_back(&self, root: &Path) -> Result<(), String> {
        private_dir(root).map_err(|e| format!("{}: {e}", root.display()))?;
        purge(root);
        let kept = save::rooms(root);
        // a number that a folder has is not given again, also one of a folder that was moved aside
        let mut last = 0;
        for entry in std::fs::read_dir(root).map_err(|e| e.to_string())?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let number = name.split('.').next().and_then(|n| n.parse::<u32>().ok());
            last = last.max(number.unwrap_or(0));
            // a folder without a room is of a table whose opening was never answered
            if name.parse::<u32>().is_ok() && !kept.contains(&entry.path()) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
        *self.next.lock().unwrap_or_else(|e| e.into_inner()) = last.saturating_add(1);
        for dir in kept {
            let Some(number) = dir.file_name().and_then(|n| n.to_str()).and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            if self.bring_one(number, &dir).is_err() {
                // (a room that could not be read has moved its own folder)
                if dir.is_dir()
                    && let Ok(store) = Store::open(&dir, &self.world.version())
                {
                    store.set_aside();
                }
                (self.log)(number, "not brought back");
            }
        }
        Ok(())
    }

    fn bring_one(&self, number: u32, dir: &Path) -> Result<(), String> {
        let code = std::fs::read_to_string(dir.join(CODE)).map_err(|e| e.to_string())?;
        let code = Code::parse(code.trim()).map_err(|_| "no code")?;
        let room = std::fs::read(dir.join("room.json")).map_err(|e| e.to_string())?;
        let room = serde_json::from_slice::<serde_json::Value>(&room).unwrap_or_default();
        let has_event = !room["event"].is_null();
        let players = if room["tour"].is_null() { MOST_SEATS } else { TOUR_PEOPLE };
        let limited = has_event.then(|| self.limited());
        let store = Store::open(dir, &self.world.version())?;
        self.adopt_for(players, number, code, Some(dir.to_owned()), |host, notes| {
            Server::resume(Arc::clone(&self.world), Some(host), store, limited, Some(notes), None)
        })
    }

    /// What drafts and sealed events are made of, read when it is first needed.
    fn limited(&self) -> Arc<Limited> {
        Arc::clone(self.limited.get_or_init(|| Arc::new(Limited::load(Arc::clone(&self.world), &self.res))))
    }

    fn open_tables(&self) -> MutexGuard<'_, BTreeMap<u32, Table>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The numbers of the tables that are there.
    pub fn numbers(&self) -> Vec<u32> {
        self.open_tables().keys().copied().collect()
    }

    /// The room of a table, for who saves it and for tests.
    pub fn room(&self, number: u32) -> Option<Arc<Mutex<Room>>> {
        self.open_tables().get(&number).map(|t| Arc::clone(&t.server.room))
    }

    /// The connection of a table, for tests that sit at it in memory.
    pub fn gateway(&self, number: u32) -> Option<Arc<Gateway>> {
        self.open_tables().get(&number).map(|t| Arc::clone(&t.server.gateway))
    }

    /// Ends the threads of the tables without a word to anybody; the endpoint is to be shut down first. What is kept of
    /// them stays, and is written to the disk.
    pub fn shutdown(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let open = std::mem::take(&mut *self.open_tables());
        for table in open.into_values() {
            table.server.suspend();
        }
    }

    // ---- making and closing --------------------------------------------------------------------------------------

    /// The one place where a room is made a table: `make` builds it on the connection of this code, telling `notes`
    /// what happens. A room that is brought back comes with its old number and code; `dir` is where it is kept.
    pub fn adopt(
        &self,
        number: u32,
        code: Code,
        dir: Option<PathBuf>,
        make: impl FnOnce(rf_net::Host, Sender<Note>) -> Result<Server, String>,
    ) -> Result<(), String> {
        self.adopt_for(MOST_SEATS, number, code, dir, make)
    }

    /// `adopt`, for a room of `people`.
    fn adopt_for(
        &self,
        people: usize,
        number: u32,
        code: Code,
        dir: Option<PathBuf>,
        make: impl FnOnce(rf_net::Host, Sender<Note>) -> Result<Server, String>,
    ) -> Result<(), String> {
        if self.open_tables().contains_key(&number) {
            return Err("That number is taken.".into());
        }
        let host = self.net.table(code.clone(), people + SLACK).map_err(|e| e.to_string())?;
        let (tx, notes) = mpsc::channel();
        let server = make(host, tx)?;
        {
            let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
            *next = (*next).max(number + 1);
        }
        // a room that was brought back in the middle of something has begun, and says so no second time
        let state = server.lock().table_state();
        let started = state.phase != Phase::Lobby || state.event.is_some() || state.tour.is_some();
        let over = match state.tour {
            Some(stage) => stage == TourStage::Over,
            None => state.phase == Phase::Over || state.event == Some(Stage::Over),
        };
        let running = started && !over;
        let table = Table { code, server, dir, notes, started, running, empty_since: None };
        self.open_tables().insert(number, table);
        Ok(())
    }

    /// The one place where a table ends: whoever is there is told, its code opens nothing any more, and nothing of it
    /// is kept.
    pub fn close(&self, number: u32) {
        let table = self.open_tables().remove(&number);
        if let Some(table) = table {
            table.server.end();
            if let Some(dir) = table.dir {
                let _ = std::fs::remove_dir_all(dir);
            }
            (self.log)(number, "closed");
        }
    }

    /// Opens a table as asked at the desk. `Err` is a sentence for who asked.
    pub fn open(&self, ask: &OpenTable) -> Result<(Code, [u8; 16]), String> {
        if self.open_tables().len() >= self.limits.tables {
            return Err("The server has as many tables as it takes. Try later.".into());
        }
        if !matches!(ask.games, 1 | 3 | 5) {
            return Err("A match is one, three or five games.".into());
        }
        if let Some(t) = &ask.tournament {
            let commander = ask.kind == Kind::Commander.key();
            if ask.event.is_some() || ask.planechase || ask.communal {
                return Err("A tournament is played with decks that people bring.".into());
            }
            if !commander && ask.kind != Kind::Duel.key() {
                return Err("A tournament is of duels or of Commander.".into());
            }
            if commander && ask.games != 1 {
                return Err("A round of Commander is one game.".into());
            }
            if !ROUNDS.contains(&t.rounds) {
                return Err("No such number of rounds.".into());
            }
            if !MINUTES.contains(&t.minutes) {
                return Err("No such time for a round.".into());
            }
        }
        if ask.format != "Any" && self.world.format(&ask.format).is_none() {
            return Err("No such format.".into());
        }
        let cfg = |kind: Kind, people: usize, games: u32| Config {
            kind,
            format: ask.format.clone(),
            games,
            planechase: Planechase::new(ask.planechase, ask.communal),
            people,
            computers: Vec::new(),
            settings: self.settings.clone(),
            spy: None,
            key: None,
            claude: None,
            open_lists: false,
        };
        let (cfg, event) = match &ask.event {
            None => {
                let kind = Kind::from_key(&ask.kind).ok_or("No such game.")?;
                (cfg(kind, kind.opponents().1 + 1, ask.games), None)
            }
            Some(e) => {
                if !PICK_TIMES.contains(&e.pick_seconds) {
                    return Err("No such time for a pick.".into());
                }
                if e.product.len() > 100 || e.packs.as_ref().is_some_and(|p| p.len() > 6) {
                    return Err("No such thing to open.".into());
                }
                if e.product.strip_prefix("cube:").is_some_and(|id| id.starts_with(own::PREFIX)) {
                    return Err("The server does not have your own cubes, only those that come with the cards.".into());
                }
                let limited = self.limited();
                let hub = Hub::new(Arc::clone(&limited), PathBuf::new(), Box::new(|| {}));
                let (product, plan, pod) =
                    hub.opening(e.draft, &e.product, e.packs.as_deref(), e.pod, super::chance::seed())?;
                let spec = Spec { draft: e.draft, product, plan, pick_seconds: e.pick_seconds };
                let cfg = Config { planechase: false.into(), format: "Any".into(), ..cfg(Kind::Duel, 2, 3) };
                (cfg, Some((limited, spec, pod)))
            }
        };
        let code = Code::generate();
        let mut owner = [0u8; 16];
        super::chance::fill(&mut owner);
        let number = {
            let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
            *next += 1;
            *next - 1
        };
        let dir = self.keep.as_ref().map(|root| root.join(number.to_string()));
        // the code is on disk before anybody is told it
        if let Some(dir) = &dir
            && private_dir(dir).and_then(|()| private_file(&dir.join(CODE), &code.to_string())).is_err()
        {
            let _ = std::fs::remove_dir_all(dir);
            return Err(UNSAVED.into());
        }
        let people = if ask.tournament.is_some() { TOUR_PEOPLE } else { MOST_SEATS };
        let tour = ask.tournament.clone();
        let made = self.adopt_for(people, number, code.clone(), dir.clone(), |host, notes| {
            let server = Server::start(Arc::clone(&self.world), Some(host), cfg, Some(notes))?;
            {
                let mut room = server.lock();
                room.serve_as_table(owner, self.limits.away);
                if let Some((limited, spec, pod)) = event {
                    room.host_event(limited, spec, pod)?;
                }
                if let Some(tour) = tour {
                    room.host_tour(tour, self.limits.round_time)?;
                }
            }
            if let Some(dir) = &dir {
                server.keep_in(Store::open(dir, &self.world.version())?);
                if !dir.join("room.json").is_file() {
                    return Err(UNSAVED.into());
                }
            }
            Ok(server)
        });
        if let (Err(_), Some(dir)) = (&made, &dir) {
            let _ = std::fs::remove_dir_all(dir);
        }
        made?;
        (self.log)(number, "opened");
        Ok((code, owner))
    }

    // ---- the desk ------------------------------------------------------------------------------------------------

    fn desk(&self, desk: &rf_net::Host, events: &Receiver<HostEvent>) {
        // who is there: since when, and when they opened tables
        let mut there: HashMap<PlayerKey, (Instant, Vec<Instant>)> = HashMap::new();
        while !self.stopped.load(Ordering::SeqCst) {
            match events.recv_timeout(Duration::from_millis(500)) {
                Ok(HostEvent::Joined { player, .. }) => {
                    there.insert(player, (Instant::now(), Vec::new()));
                }
                Ok(HostEvent::Message { player, bytes }) => {
                    let Some((_, opened)) = there.get_mut(&player) else { continue };
                    let ask = (bytes.len() <= MOST_ASK).then(|| serde_json::from_slice::<Ask>(&bytes).ok()).flatten();
                    let Some(Ask::Open(ask)) = ask else {
                        there.remove(&player);
                        desk.drop_player(player, "The server could not read that.");
                        continue;
                    };
                    opened.retain(|t| t.elapsed() < Duration::from_secs(60));
                    let done = if opened.len() >= self.limits.opens_per_minute {
                        Err("You opened many tables just now. Wait a minute.".to_owned())
                    } else {
                        opened.push(Instant::now());
                        self.open(&ask)
                    };
                    let says = match done {
                        Ok((code, owner)) => Says::Opened { code: code.to_string(), owner: hex(&owner) },
                        Err(why) => Says::No { why },
                    };
                    let _ = desk.send(player, &super::proto::write(&says));
                }
                // nothing is kept for somebody who is gone from the desk
                Ok(HostEvent::Away { player }) => {
                    there.remove(&player);
                    desk.drop_player(player, "");
                }
                Ok(HostEvent::Left { player }) => {
                    there.remove(&player);
                }
                Ok(HostEvent::Back { .. }) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            let late: Vec<PlayerKey> =
                there.iter().filter(|(_, (since, _))| since.elapsed() > DESK_STAY).map(|(k, _)| *k).collect();
            for player in late {
                there.remove(&player);
                desk.drop_player(player, "Too long at the desk.");
            }
        }
    }

    // ---- looking after the tables --------------------------------------------------------------------------------

    fn look(&self) {
        // no room is waited for while the list of tables is held
        let rooms: Vec<(u32, Arc<Mutex<Room>>)> =
            self.open_tables().iter().map(|(n, t)| (*n, Arc::clone(&t.server.room))).collect();
        for (number, room) in rooms {
            let state = room.lock().unwrap_or_else(|e| e.into_inner()).table_state();
            let mut lines = Vec::new();
            let close = {
                let mut open = self.open_tables();
                let Some(table) = open.get_mut(&number) else { continue };
                let done = table.after(state, &mut lines);
                done || state.closed || table.empty_since.is_some_and(|t| t.elapsed() >= self.limits.idle)
            };
            for line in lines {
                (self.log)(number, line);
            }
            if close {
                self.close(number);
            }
        }
    }

    /// The codes of the tables by number, for who saves them.
    pub fn code_of(&self, number: u32) -> Option<Code> {
        self.open_tables().get(&number).map(|t| t.code.clone())
    }
}

impl Table {
    /// Takes in what happened: what the log is to say, and whether the table is over and empty.
    fn after(&mut self, state: TableState, lines: &mut Vec<&'static str>) -> bool {
        let mut over = false;
        for note in self.notes.try_iter() {
            match note {
                // an event's matches come in sets, and a match in several games: once is enough
                Note::Started(_) if !self.running => {
                    (self.started, self.running) = (true, true);
                    lines.push("match begun");
                }
                Note::Match(_) => over = true,
                Note::Trouble(_) => lines.push("trouble"),
                _ => {}
            }
        }
        if let Some(stage) = state.tour {
            if !self.started {
                (self.started, self.running) = (true, true);
                lines.push("match begun");
            }
            // between two rounds every match is over, and the tournament is not
            over = stage == TourStage::Over;
        } else if state.event.is_some() {
            if !self.started {
                (self.started, self.running) = (true, true);
                lines.push("match begun");
            }
            over |= state.event == Some(Stage::Over);
        } else {
            // a match that ended with the last one gone, and no word of it
            over |= self.running && state.phase == Phase::Over;
        }
        if over && self.running {
            self.running = false;
            lines.push("match over");
        }
        self.empty_since = (state.here == 0).then(|| self.empty_since.unwrap_or_else(Instant::now));
        self.started && state.people == 0
    }
}

fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

/// A new file that only its owner may read, on the disk when this returns.
fn private_file(path: &Path, text: &str) -> std::io::Result<()> {
    let mut how = std::fs::OpenOptions::new();
    how.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut how, 0o600);
    let mut file = how.open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

/// Removes the folders that were moved aside long ago; their names say when (`Store::set_aside`).
fn purge(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let when = name.split_once(".aside-").and_then(|(_, rest)| rest.split('-').next()?.parse::<u64>().ok());
        if when.is_some_and(|t| now.saturating_sub(t) > ASIDE_KEPT.as_secs()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}
