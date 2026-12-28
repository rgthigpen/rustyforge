//! The window at a server's table: the servers that were added, opening a table on one, asking of it what a host's
//! window does to its own room, and what a tournament says.

use std::collections::HashMap;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rf_app::online::client::{self, Reach};
use rf_app::online::desk::OpenTable;
use rf_app::online::proto::Manage;
use rf_app::online::rejoin;
use rf_app::online::room::Room;
use rf_app::online::servers;
use rf_app::setup::{self, Settings};
use serde_json::{Value, json};
use tauri::{AppHandle, State};

use super::{Ctx, Joined, Table, client_of, error, hosting, leave, name_of, world};

/// What a server's table said of what was asked of it, and what is kept of its tournament.
#[derive(Default)]
pub struct Remote {
    answers: Mutex<Answers>,
    came: Condvar,
    /// The tournament as it was last told, for the page.
    tour: Mutex<Option<Value>>,
    /// The match of the tournament that is watched, and whose side is at the bottom.
    watching: Mutex<Option<(u32, String)>>,
}

#[derive(Default)]
struct Answers {
    got: HashMap<u32, Option<String>>,
    /// The connection to the table is over.
    gone: bool,
    /// This window closes the table itself: that it is gone is no news.
    closing: bool,
}

/// How long the server's answer is waited for.
const PATIENCE: Duration = Duration::from_secs(10);
const NO_HOST: &str = "The host can't be reached.";

/// The time now, for the page to count from: how long somebody is away, what is left of a round.
pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl Remote {
    fn answers(&self) -> std::sync::MutexGuard<'_, Answers> {
        self.answers.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Another table, or none.
    pub fn clear(&self) {
        *self.answers() = Answers::default();
        *self.tour.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.unwatched();
    }

    pub fn answered(&self, seq: u32, error: Option<String>) {
        self.answers().got.insert(seq, error);
        self.came.notify_all();
    }

    /// The room is over. Whether this window asked for that.
    pub fn gone(&self) -> bool {
        let mut a = self.answers();
        a.gone = true;
        self.came.notify_all();
        a.closing
    }

    fn wait(&self, seq: u32) -> Result<(), String> {
        let end = Instant::now() + PATIENCE;
        let mut a = self.answers();
        loop {
            if let Some(answer) = a.got.remove(&seq) {
                return answer.map_or(Ok(()), Err);
            }
            if a.gone {
                return if a.closing { Ok(()) } else { Err(NO_HOST.into()) };
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("The server did not answer".into());
            }
            a = self.came.wait_timeout(a, left).map_or_else(|e| e.into_inner().0, |r| r.0);
        }
    }

    pub fn told(&self, tour: Value) {
        *self.tour.lock().unwrap_or_else(|e| e.into_inner()) = Some(tour);
    }

    pub fn tour(&self) -> Option<Value> {
        self.tour.lock().ok()?.clone()
    }

    pub fn watching(&self) -> Option<(u32, String)> {
        self.watching.lock().ok()?.clone()
    }

    /// Nothing of the tournament is watched any more: whether something was.
    pub fn unwatched(&self) -> bool {
        self.watching.lock().is_ok_and(|mut w| w.take().is_some())
    }

    /// The watched match as this window shows it: with the side of the one it was asked for at the bottom.
    pub fn watched_board(name: &str, spectated: &Value) -> Value {
        let mut board = spectated["board"].clone();
        let at = board["players"].as_array().and_then(|ps| ps.iter().position(|p| p["name"] == name)).unwrap_or(0);
        board["me"] = board["players"][at]["id"].clone();
        board
    }
}

/// The name of the server that a table's address is of, if it was added here.
pub fn server_name(address: &str) -> Option<String> {
    servers::load(&setup::servers_file()).find(address).map(|s| s.name.clone())
}

fn change(f: impl FnOnce(&mut servers::Servers) -> Result<(), String>) -> Result<Value, String> {
    let path = setup::servers_file();
    let mut all = servers::load(&path);
    f(&mut all)?;
    servers::save(&path, &all)?;
    Ok(all.shown())
}

#[tauri::command]
pub fn servers() -> Value {
    servers::load(&setup::servers_file()).shown()
}

#[tauri::command]
pub fn server_save(
    old: Option<String>,
    name: String,
    address: String,
    password: Option<String>,
) -> Result<Value, String> {
    change(|s| s.save_one(old.as_deref(), &name, &address, password.as_deref()))
}

#[tauri::command]
pub fn server_forget(address: String) -> Result<Value, String> {
    change(|s| {
        s.forget(&address);
        Ok(())
    })
}

#[tauri::command]
pub fn server_choose(address: Option<String>) -> Result<Value, String> {
    change(|s| {
        s.choose(address.as_deref());
        Ok(())
    })
}

/// Opens a table on a server that was added, and sits down at it (or only organises). Its address comes back.
pub fn open(app: &AppHandle, table: &Table, server: &str, ask: OpenTable) -> Result<String, String> {
    let all = servers::load(&setup::servers_file());
    let server = all.find(server).ok_or("That server is not in the list")?;
    let world = world(table)?;
    let settings: Settings = setup::load(&setup::settings_file());
    let name = name_of(&settings);
    let reach = Reach::default();
    let opened = client::open_table(&server.address, &server.password, world.version(), ask, &reach)?;
    let link = client::dial_table(&opened.table, &name, world.version(), &reach)?;
    let ctx = Ctx { host: false, code: opened.table.clone(), owner: opened.owner.clone() };
    // kept before the server says who this is, so that the table is not lost if the app closes now
    let saved = rejoin::Saved {
        code: opened.table.clone(),
        owner: opened.owner.clone(),
        table: name,
        ..rejoin::Saved::default()
    };
    let c = client_of(app, table, link, None, ctx)?;
    let _ = rejoin::save(&setup::online_file(), &saved);
    if let Ok(mut s) = table.saved.lock() {
        *s = Some(saved);
    }
    *table.joined.lock().map_err(error)? = Some(Joined { client: c, server: None });
    Ok(opened.table)
}

/// Whether this window owns the server's table that it is at.
fn owner(table: &Table) -> Result<bool, String> {
    let theirs = table.joined.lock().map_err(error)?.as_ref().is_some_and(|j| j.server.is_none());
    Ok(theirs && table.room.lock().map_err(error)?.as_ref().is_some_and(|r| r["yours"] == true))
}

/// Asks the server's table for it, and waits for the answer.
fn ask(table: &Table, what: Manage) -> Result<(), String> {
    // the room is not held while the answer is waited for
    let seq = table.joined.lock().map_err(error)?.as_ref().and_then(|j| j.client.manage(what)).ok_or(NO_HOST)?;
    table.remote.wait(seq)
}

/// What the host's window does: to its own room, or by message to the table of a server that it owns. The page need
/// not know which it is.
pub fn does(table: &Table, what: Manage, here: impl FnOnce(&mut Room) -> Result<(), String>) -> Result<(), String> {
    if owner(table)? { ask(table, what) } else { hosting(table, here) }
}

/// Closes a server's table for everybody, and leaves it.
#[tauri::command(async)]
pub fn room_close(table: State<'_, Table>) -> Result<(), String> {
    table.remote.answers().closing = true;
    let done = ask(&table, Manage::Close);
    if done.is_ok() {
        // closed: nothing of it is kept to go back to
        if let Ok(mut room) = table.room.lock() {
            *room = None;
        }
        leave(table.clone());
    } else {
        table.remote.answers().closing = false;
    }
    done
}

/// Takes out somebody who has been away long enough, by their seat in the room as it was last told.
#[tauri::command(async)]
pub fn room_remove_away(table: State<'_, Table>, seat: usize) -> Result<(), String> {
    table.remote.answers().got.remove(&0);
    let sent = table.joined.lock().map_err(error)?.as_ref().is_some_and(|j| j.client.remove_away(seat));
    if !sent {
        return Err(NO_HOST.into());
    }
    table.remote.wait(0)
}

/// The tournament as it was last told, for a page that was reloaded.
#[tauri::command]
pub fn tour_current(table: State<'_, Table>) -> Option<Value> {
    table.remote.tour()
}

#[tauri::command(async)]
pub fn tour_next(table: State<'_, Table>) -> Result<(), String> {
    ask(&table, Manage::NextRound)
}

/// The organiser takes somebody out who has been away: by their number in the tournament.
#[tauri::command(async)]
pub fn tour_remove(table: State<'_, Table>, player: usize) -> Result<(), String> {
    ask(&table, Manage::RemoveFromEvent { seat: player })
}

/// Watches the match with this number, with the side of `name` at the bottom.
#[tauri::command]
pub fn tour_watch(table: State<'_, Table>, id: u32, name: String) -> Result<(), String> {
    *table.remote.watching.lock().map_err(error)? = Some((id, name));
    let sent = table.joined.lock().map_err(error)?.as_ref().is_some_and(|j| j.client.spectate(id));
    if sent { Ok(()) } else { Err(NO_HOST.into()) }
}

#[tauri::command]
pub fn tour_unwatch(table: State<'_, Table>) {
    if let Ok(mut asked) = table.asked.lock() {
        *asked = None;
    }
    if table.remote.unwatched()
        && let Ok(joined) = table.joined.lock()
        && let Some(j) = joined.as_ref()
    {
        j.client.stop_spectating();
    }
}

/// The page's copy of a room's view of a server's table: with the server's name if it was added here, the table's address,
/// and when it was said.
pub fn room_of_server(view: &mut Value, code: &str) {
    view["serverName"] = json!(server_name(code));
    view["code"] = json!(code);
    view["sentAt"] = json!(now_ms());
}
