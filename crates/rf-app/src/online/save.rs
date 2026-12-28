//! A room on disk, so that its games go on after the program that held it was stopped, killed or restarted.
//!
//! A [`Store`] is the folder of one room. It holds `room.json`, the whole of what lasts of the room, written anew
//! whenever that changes (`room/keeping.rs`), and for each game that is played a journal, `game-<deal>.journal`: first
//! all that the game is made from, then a line for everything that is told to the engine and for every question and
//! board that a person is sent. A line is handed to the system before anybody sees what comes of it, so that a program
//! that is killed loses nothing; another thread has the disk keep it, at most once a second. A line without its end is
//! one that was being written, and is left out.
//!
//! The files hold everybody's deck and the key of the shuffle: only their owner may read them. Nothing here is logged.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::deal::Proof;
use crate::undo::{self, Entry, Step};
use rf_engine::PlayerId;

/// The snapshot of the room.
const ROOM: &str = "room.json";
/// What a folder that could not be read is called after it was moved out of the way.
const ASIDE: &str = ".aside";
/// How often the disk is made to keep what was written to the journals.
const SYNC_EVERY: Duration = Duration::from_secs(1);

/// All that a game is made from: the first line of its journal.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Header {
    pub deal: u32,
    /// The key of the game's chance, in hex.
    pub key: String,
    /// The record as it is so far: the secret, everybody's number and the terms.
    pub proof: Proof,
    /// By seat in the game: the AI of a computer, nothing for a person.
    pub ais: Vec<Option<String>>,
    pub planning: bool,
    /// Which start of the computer it was written in (see [`boot`]).
    pub boot: String,
}

/// What a journal has after its header.
#[derive(Debug, Default)]
pub(super) struct Read {
    /// The tape, and whether each entry is an answer to a question that was shown by hand.
    pub tape: Vec<(Entry, bool)>,
    /// By seat in the game: `net::Remote`'s marks.
    pub marks: Vec<Vec<usize>>,
    /// The number of turns after which the game ends, if a round's time has settled it.
    pub last_turn: Option<u32>,
    /// The last lines may be gone: the computer went down before the disk had them.
    pub doubtful: bool,
    /// The last line says that the program ended in good order.
    clean: bool,
}

/// What tells one start of this computer from the next, where the system says it (Linux); empty elsewhere.
fn boot() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|s| s.trim().to_owned()).unwrap_or_default()
}

/// The journal of one game.
pub struct GameLog {
    path: PathBuf,
    /// Gone once the room is given up, or a line could not be written.
    file: Mutex<Option<File>>,
    unsynced: AtomicBool,
}

impl GameLog {
    fn lock(&self) -> MutexGuard<'_, Option<File>> {
        self.file.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn line(&self, text: &str) {
        let mut file = self.lock();
        let Some(f) = file.as_mut() else { return };
        if f.write_all(format!("{text}\n").as_bytes()).is_err() {
            // a journal with a hole in it would give another game than was played: better none
            eprintln!("save: a game could not be written down, and is not kept");
            *file = None;
            let _ = std::fs::remove_file(&self.path);
        }
        self.unsynced.store(true, Ordering::SeqCst);
    }

    /// An entry of the tape. `by_hand`: the answer was to a question that a person was shown.
    pub(crate) fn entry(&self, e: &Entry, by_hand: bool) {
        let (mut p, mut flags) = (0, String::new());
        if let Entry::Step(Step::Decide { p: who, acts, .. }) = e {
            p = who.0;
            if *acts {
                flags.push('a');
            }
        }
        if by_hand {
            flags.push('h');
        }
        if flags.is_empty() {
            flags.push('-');
        }
        self.line(&format!("E {} {p} {flags}", undo::write(std::slice::from_ref(e))));
    }

    /// A question or board for the person in this seat of the game belongs at this place of the tape.
    pub(super) fn mark(&self, seat: usize, at: usize) {
        self.line(&format!("M {seat} {at}"));
    }

    /// The game ends after this many turns (`Undo::turn_done`).
    pub(crate) fn last_turn(&self, turns: u32) {
        self.line(&format!("L {turns}"));
    }

    fn sync(&self) {
        if self.unsynced.swap(false, Ordering::SeqCst) {
            // on a handle of its own, so that nobody who writes waits for the disk
            let copy = self.lock().as_ref().and_then(|f| f.try_clone().ok());
            if let Some(f) = copy {
                let _ = f.sync_data();
            }
        }
    }

    fn close(&self) {
        *self.lock() = None;
    }
}

/// The folder of one room.
pub struct Store {
    dir: PathBuf,
    /// `stamp::version`: a room that another version wrote is not brought back.
    version: String,
    /// What `room.json` holds now.
    written: String,
    games: Arc<Mutex<Vec<Weak<GameLog>>>>,
    /// The records that have their file, by seat and deal.
    held: HashSet<(usize, u32)>,
}

/// The folders of the rooms that are kept under `root`: each is one for [`Store::open`] and `Server::resume`.
pub fn rooms(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(ROOM).is_file())
        .filter(|p| p.file_name().is_some_and(|n| !n.to_string_lossy().contains(ASIDE)))
        .collect();
    out.sort();
    out
}

#[cfg(unix)]
fn owner_only(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn owner_only(_: &Path, _: u32) {}

/// A file that only its owner may read, from its first moment on.
fn private(path: &Path) -> std::io::Result<File> {
    let mut how = OpenOptions::new();
    how.create(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        how.mode(0o600);
    }
    let file = how.open(path)?;
    owner_only(path, 0o600);
    Ok(file)
}

/// What the files of the records that are kept begin with.
const HELD: &str = "held";

fn held_name(seat: usize, deal: u32) -> String {
    format!("{HELD}-{seat}-{deal}.json")
}

fn name_of(deal: u32) -> String {
    format!("game-{deal}.journal")
}

impl Store {
    /// The folder `dir` for one room, made if it is not there. `version` is this program's (`stamp::version`).
    pub fn open(dir: impl Into<PathBuf>, version: &str) -> Result<Self, String> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        owner_only(&dir, 0o700);
        let games: Arc<Mutex<Vec<Weak<GameLog>>>> = Arc::default();
        let list = Arc::downgrade(&games);
        std::thread::Builder::new()
            .name("save".into())
            .spawn(move || {
                // ends with the store
                while let Some(list) = list.upgrade() {
                    let logs: Vec<Arc<GameLog>> = list.lock().map_or_else(
                        |_| Vec::new(),
                        |mut l| {
                            l.retain(|w| w.strong_count() > 0);
                            l.iter().filter_map(Weak::upgrade).collect()
                        },
                    );
                    drop(list);
                    for log in logs {
                        log.sync();
                    }
                    std::thread::sleep(SYNC_EVERY);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { dir, version: version.to_owned(), written: String::new(), games, held: HashSet::new() })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub(super) fn version(&self) -> &str {
        &self.version
    }

    /// The snapshot, as it was written last.
    pub(super) fn read_room(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.join(ROOM)).ok()
    }

    /// Writes a record that is kept until the end of an event or tournament, once: it does not change, and the
    /// snapshot, which is written again and again, only names it.
    pub(super) fn write_held(&mut self, seat: usize, deal: u32, proof: &Proof) -> Result<(), String> {
        let path = self.dir.join(held_name(seat, deal));
        if self.held.contains(&(seat, deal)) {
            return Ok(());
        }
        let text = serde_json::to_string(proof).map_err(|e| e.to_string())?;
        let tmp = self.dir.join("held.tmp");
        let write = || -> std::io::Result<()> {
            let mut f = private(&tmp)?;
            f.set_len(0)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, &path)
        };
        write().map_err(|e| e.to_string())?;
        self.held.insert((seat, deal));
        Ok(())
    }

    pub(super) fn read_held(&self, seat: usize, deal: u32) -> Option<Proof> {
        serde_json::from_str(&std::fs::read_to_string(self.dir.join(held_name(seat, deal))).ok()?).ok()
    }

    /// Writes the snapshot whole, if it is not what is there.
    pub(super) fn write_room(&mut self, text: String) -> Result<(), String> {
        if text == self.written {
            return Ok(());
        }
        let tmp = self.dir.join("room.tmp");
        let write = || -> std::io::Result<()> {
            let mut f = private(&tmp)?;
            f.set_len(0)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, self.dir.join(ROOM))
        };
        write().map_err(|e| e.to_string())?;
        self.written = text;
        Ok(())
    }

    fn keep(&self, path: PathBuf, file: File) -> Arc<GameLog> {
        let log = Arc::new(GameLog { path, file: Mutex::new(Some(file)), unsynced: AtomicBool::new(true) });
        if let Ok(mut l) = self.games.lock() {
            l.push(Arc::downgrade(&log));
        }
        log
    }

    /// Begins the journal of a game.
    pub(super) fn begin(&self, mut header: Header) -> Option<Arc<GameLog>> {
        header.boot = boot();
        let path = self.dir.join(name_of(header.deal));
        let text = serde_json::to_string(&header).ok()?;
        let file = private(&path).and_then(|f| f.set_len(0).map(|()| f)).ok()?;
        let log = self.keep(path, file);
        log.line(&text);
        let written = log.lock().is_some();
        written.then_some(log)
    }

    /// The journal of this deal, to read and to go on writing. `Ok(None)` if there is none; an error if it is there and
    /// is not one.
    pub(super) fn journal(&self, deal: u32) -> Result<Option<(Header, Read, Arc<GameLog>)>, ()> {
        let path = self.dir.join(name_of(deal));
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(()),
        };
        // what comes after the last end of a line was being written when the program ended
        let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let text = std::str::from_utf8(&bytes[..whole]).map_err(|_| ())?;
        let mut lines = text.lines();
        // not even the header: the game had not begun
        let Some(first) = lines.next() else { return Ok(None) };
        let header: Header = serde_json::from_str(first).map_err(|_| ())?;
        if header.deal != deal {
            return Err(());
        }
        let mut read = Read { marks: vec![Vec::new(); header.ais.len()], ..Read::default() };
        for line in lines {
            parse(line, &mut read).ok_or(())?;
        }
        let file = OpenOptions::new().append(true).open(&path).map_err(|_| ())?;
        file.set_len(whole as u64).map_err(|_| ())?;
        let log = self.keep(path, file);
        if !read.clean && header.boot != boot() {
            read.doubtful = true;
            log.line("D");
        }
        Ok(Some((header, read, log)))
    }

    /// Removes the journals but those of these deals.
    pub(super) fn keep_only(&self, deals: &[u32]) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".journal") && !deals.iter().any(|d| name_of(*d) == name) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    /// Nothing more is written; the files stay. `good` says in the journals that nothing is missing from them.
    pub(super) fn freeze(&self, good: bool) {
        let logs: Vec<Arc<GameLog>> =
            self.games.lock().map_or_else(|_| Vec::new(), |l| l.iter().filter_map(Weak::upgrade).collect());
        for log in logs {
            if good {
                log.line("Z");
                log.sync();
            }
            log.close();
        }
    }

    /// The room is over: its files are removed.
    pub(super) fn delete(self) {
        self.freeze(false);
        // only what a store writes, and the folder if that leaves it empty
        self.keep_only(&[]);
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with(HELD) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        for name in [ROOM, "room.tmp"] {
            let _ = std::fs::remove_file(self.dir.join(name));
        }
        let _ = std::fs::remove_dir(&self.dir);
    }

    /// The files can't be used: they are moved out of the way, where they can be looked at.
    pub(super) fn set_aside(self) {
        self.freeze(false);
        let name = self.dir.file_name().unwrap_or_default();
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        // a name that nothing has: a folder of the same name may have been moved aside this very second
        for n in 0..1000 {
            let mut aside = name.to_os_string();
            aside.push(format!("{ASIDE}-{secs}-{n}"));
            let to = self.dir.with_file_name(aside);
            if !to.exists() {
                let _ = std::fs::rename(&self.dir, to);
                return;
            }
        }
    }
}

fn parse(line: &str, read: &mut Read) -> Option<()> {
    let words: Vec<&str> = line.split(' ').collect();
    read.clean = false;
    match words[..] {
        ["E", word, p, flags] => {
            let mut e = undo::read(word, 1)?.pop()?;
            if let Entry::Step(Step::Decide { p: who, acts, .. }) = &mut e {
                *who = PlayerId(p.parse().ok()?);
                *acts = flags.contains('a');
            }
            read.tape.push((e, flags.contains('h')));
        }
        ["M", seat, at] => read.marks.get_mut(seat.parse::<usize>().ok()?)?.push(at.parse().ok()?),
        ["L", turns] => read.last_turn = Some(turns.parse().ok()?),
        ["Z"] => read.clean = true,
        ["D"] => read.doubtful = true,
        _ => return None,
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> Header {
        Header {
            deal: 3,
            key: String::new(),
            proof: Proof::default(),
            ais: vec![None, Some("Default".into())],
            planning: false,
            boot: String::new(),
        }
    }

    /// What is written is read, also the flags; a line that was being written is left out and written over.
    #[test]
    fn a_journal_is_read_back_and_a_torn_line_left_out() {
        let dir = std::env::temp_dir().join(format!("rf-save-{}", std::process::id()));
        let store = Store::open(&dir, "v").unwrap();
        let log = store.begin(header()).unwrap();
        let decide = Entry::Step(Step::Decide { p: PlayerId(1), answer: vec![2, 0], acts: true });
        log.entry(&decide, true);
        log.mark(0, 1);
        log.entry(&Entry::Back(0, 0), false);
        log.close();
        let path = dir.join("game-3.journal");
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.extend_from_slice(b"E 1 0");
        std::fs::write(&path, bytes).unwrap();
        let (h, read, log) = store.journal(3).unwrap().unwrap();
        assert_eq!(h.ais.len(), 2);
        assert_eq!(read.tape, vec![(decide, true), (Entry::Back(0, 0), false)]);
        assert_eq!(read.marks, vec![vec![1], Vec::new()]);
        log.mark(1, 2);
        assert_eq!(store.journal(3).unwrap().unwrap().1.marks, vec![vec![1], vec![2]]);
        assert!(store.journal(4).unwrap().is_none());
        std::fs::write(&path, "no journal\n").unwrap();
        assert!(store.journal(3).is_err());
        store.delete();
        assert!(!dir.exists());
    }

    /// What a snapshot costs, which is written while the room is locked: as large as a table of two has it, and as large
    /// as an event of eight.
    #[test]
    fn what_a_snapshot_costs() {
        let dir = std::env::temp_dir().join(format!("rf-save-room-{}", std::process::id()));
        let mut store = Store::open(&dir, "v").unwrap();
        for size in [20_000usize, 400_000] {
            const TIMES: u32 = 50;
            let mut all: Vec<Duration> = (0..TIMES)
                .map(|i| {
                    let text = format!("{i}{}", "x".repeat(size));
                    let start = std::time::Instant::now();
                    store.write_room(text).unwrap();
                    start.elapsed()
                })
                .collect();
            all.sort();
            writeln!(
                std::io::stderr(),
                "MEASURE snapshot of {size} bytes: median {:?}, worst {:?}",
                all[all.len() / 2],
                all[all.len() - 1]
            )
            .unwrap();
        }
        store.delete();
    }

    /// What writing down costs while a game is played: a line for an answer, and one for each board that is sent.
    #[test]
    fn what_a_line_costs() {
        let dir = std::env::temp_dir().join(format!("rf-save-cost-{}", std::process::id()));
        let store = Store::open(&dir, "v").unwrap();
        let log = store.begin(header()).unwrap();
        let answer = Entry::Step(Step::Decide { p: PlayerId(1), answer: vec![2], acts: true });
        const LINES: u32 = 20_000;
        let start = std::time::Instant::now();
        for i in 0..LINES {
            log.entry(&answer, true);
            log.mark(0, i as usize);
        }
        let each = start.elapsed() / LINES;
        // past the harness, which keeps what a test that passes prints
        writeln!(std::io::stderr(), "MEASURE one answer and one mark written down: {each:?}").unwrap();
        store.delete();
    }
}
