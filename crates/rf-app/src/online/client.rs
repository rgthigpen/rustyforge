//! The joiner's side: reads what the host sends and passes it on, and sends what the person does. The window of the app
//! and the robot are both made on this.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rf_net::ClientEvent;
use serde_json::Value;

use super::event_msg;
use super::net::Link;
use super::proto::{self, MatchView, Prefs, RoomView, ToClient, ToHost};
use super::witness::{self, Checked, Witness};
use crate::seat::Reply;
use crate::stamp;
use crate::world::World;

/// What a joiner is told.
#[derive(Clone, Debug)]
pub enum Event {
    Welcome {
        name: String,
        /// Secret: brings the person back to their seat. Never shown or logged.
        token: String,
        /// The name of the host's own player.
        table: String,
    },
    Room(RoomView),
    Ask(Value),
    Watch(Value),
    /// Who is away now (seats of the game), while this person is asked.
    Absent(Vec<usize>),
    /// Somebody asks to take an answer back, or the asking is over (`None`).
    Undo(Option<String>),
    Over(Value),
    /// Entries of the game's log: `from`, `total` and `entries`.
    Log(Value),
    Verdict {
        ok: bool,
        short: Option<String>,
        long: Option<String>,
    },
    /// The person's own decks between two games (`ToClient::Yours`).
    Yours {
        brought: String,
        now: String,
    },
    /// Out of the room, and why.
    Gone(String),
    /// The matches of a room that plays several.
    Matches(Vec<MatchView>),
    /// Watching the match `id` or not (`ToClient::Spectating`).
    Spectating {
        id: u32,
        on: bool,
        why: Option<String>,
    },
    /// The watched match as an outsider sees it.
    Spectated(Value),
    /// How many watch this person's match.
    Audience(u32),
    /// The draft or sealed event, as this person may see it.
    Limited(Box<event_msg::State>),
    /// The games of a match that is over were played again here, and this is what came out.
    Checked(Checked),
    /// The connection is cut, and is being restored.
    Away,
    Back,
    /// Over for good, with a reason to show.
    Closed(String),
}

/// A person in somebody's room.
pub struct Client {
    link: Arc<dyn Link>,
    witness: Arc<Mutex<Witness>>,
    stopped: Arc<AtomicBool>,
}

impl Client {
    /// Starts reading the link; `sink` is called for everything that comes, in order, from a thread of its own, with
    /// how many bytes the message had.
    pub fn start(link: Arc<dyn Link>, sink: impl FnMut(Event, usize) + Send + 'static) -> Option<Self> {
        Self::start_as(link, None, sink)
    }

    /// As `start`, for somebody who was here before and has the token from then.
    pub fn start_as(
        link: Arc<dyn Link>,
        token: Option<String>,
        sink: impl FnMut(Event, usize) + Send + 'static,
    ) -> Option<Self> {
        Self::start_checking(link, token, None, sink)
    }

    /// As `start_as`; with a world, the games of each match are played again when it is over (`super::witness`), and what
    /// came out of it is told as `Event::Checked`.
    pub fn start_checking(
        link: Arc<dyn Link>,
        token: Option<String>,
        world: Option<Arc<World>>,
        mut sink: impl FnMut(Event, usize) + Send + 'static,
    ) -> Option<Self> {
        let events = link.events()?;
        // the host seats nobody before they say who they are
        if !link.send(&proto::write(&ToHost::Hello { token })) {
            return None;
        }
        let stopped = Arc::new(AtomicBool::new(false));
        let witness = Arc::new(Mutex::new(Witness::default()));
        let reader = Reader {
            link: Arc::clone(&link),
            stop: Arc::clone(&stopped),
            witness: Arc::clone(&witness),
            world,
            checks: mpsc::channel(),
            running: 0,
        };
        std::thread::Builder::new().name("client".into()).spawn(move || reader.read(&events, &mut sink)).ok()?;
        Some(Self { link, witness, stopped })
    }

    pub fn send(&self, message: &ToHost) -> bool {
        // before it goes, so that the next question finds it there
        if let Ok(mut w) = self.witness.lock() {
            w.says(message);
        }
        self.link.send(&proto::write(message))
    }

    pub fn deck(&self, text: &str) -> bool {
        self.send(&ToHost::Deck { text: text.to_owned() })
    }

    pub fn ready(&self, ready: bool) -> bool {
        self.send(&ToHost::Ready { ready })
    }

    pub fn answer(&self, q: u64, reply: Reply) -> bool {
        self.send(&ToHost::Answer { q, reply })
    }

    pub fn prefs(&self, prefs: Prefs) -> bool {
        self.send(&ToHost::Prefs(prefs))
    }

    /// Asks for the log from this entry on; the answer comes as `Event::Log`.
    pub fn log(&self, from: u32) -> bool {
        self.send(&ToHost::Log { from, of: None })
    }

    /// The same for the match of this number, which this person watches or watched.
    pub fn watched_log(&self, id: u32, from: u32) -> bool {
        self.send(&ToHost::Log { from, of: Some(id) })
    }

    pub fn concede(&self) -> bool {
        self.send(&ToHost::Concede)
    }

    /// Whether the person who asked may take an answer back.
    pub fn vote(&self, allow: bool) -> bool {
        self.send(&ToHost::Vote { allow })
    }

    /// For tests and the robot: cuts the connection.
    pub fn cut(&self) {
        self.link.cut();
    }

    /// Watches the match with this number.
    pub fn spectate(&self, id: u32) -> bool {
        self.send(&ToHost::Spectate { id })
    }

    pub fn stop_spectating(&self) -> bool {
        self.send(&ToHost::StopSpectating)
    }

    pub fn leave(&self) {
        self.send(&ToHost::Leave);
        self.stopped.store(true, Ordering::SeqCst);
        self.link.leave();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

/// The thread that reads what the host sends.
struct Reader {
    link: Arc<dyn Link>,
    stop: Arc<AtomicBool>,
    witness: Arc<Mutex<Witness>>,
    world: Option<Arc<World>>,
    checks: (Sender<Checked>, Receiver<Checked>),
    /// Checks that go on.
    running: usize,
}

impl Reader {
    /// Plays the games of a match again if it is time, on a thread of its own.
    fn check(&mut self, last: bool) {
        let case = self.witness.lock().ok().and_then(|mut w| w.ready(last));
        let (Some(case), Some(world)) = (case, self.world.clone()) else { return };
        let tx = self.checks.0.clone();
        let spawned = std::thread::Builder::new().name("check".into()).stack_size(witness::STACK).spawn(move || {
            let _ = tx.send(witness::check_all(&world, case));
        });
        self.running += usize::from(spawned.is_ok());
    }

    fn linked(&self, up: bool) {
        if let Ok(mut w) = self.witness.lock() {
            w.linked(up);
        }
    }

    fn read(mut self, events: &Receiver<ClientEvent>, sink: &mut dyn FnMut(Event, usize)) {
        while !self.stop.load(Ordering::SeqCst) {
            for checked in self.checks.1.try_iter() {
                self.running -= 1;
                sink(Event::Checked(checked), 0);
            }
            self.check(false);
            let ev = match events.recv_timeout(Duration::from_millis(200)) {
                Ok(ev) => ev,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            };
            let mut size = 0;
            let out = match ev {
                ClientEvent::Away => {
                    self.linked(false);
                    Event::Away
                }
                ClientEvent::Back => {
                    self.linked(true);
                    Event::Back
                }
                ClientEvent::Closed(why) => {
                    if let Ok(mut w) = self.witness.lock() {
                        w.lost();
                    }
                    self.check(false);
                    sink(Event::Closed(why), 0);
                    break;
                }
                ClientEvent::Message(bytes) => {
                    size = bytes.len();
                    let Ok(message) = serde_json::from_slice::<ToClient>(&bytes) else { continue };
                    let (reply, only) = self.witness.lock().map_or((None, false), |mut w| w.hears(&message));
                    if let Some(reply) = reply {
                        self.link.send(&proto::write(&reply));
                    }
                    if let ToClient::Proof { last: true, .. } = &message {
                        self.check(true);
                    }
                    if only {
                        continue;
                    }
                    match message {
                        ToClient::Welcome { name, token, table, .. } => Event::Welcome { name, token, table },
                        ToClient::Room(r) => Event::Room(r),
                        ToClient::Ask { ask } => Event::Ask(ask),
                        ToClient::Watch { watch } => Event::Watch(watch),
                        ToClient::Absent { away } => Event::Absent(away),
                        ToClient::Undo { by } => Event::Undo(by),
                        ToClient::Over { over } => Event::Over(over),
                        ToClient::Log { log } => Event::Log(log),
                        ToClient::Verdict { ok, short, long } => Event::Verdict { ok, short, long },
                        ToClient::Yours { brought, now } => Event::Yours { brought, now },
                        ToClient::Gone { why } => Event::Gone(why),
                        ToClient::Matches { matches } => Event::Matches(matches),
                        ToClient::Spectating { id, on, why } => Event::Spectating { id, on, why },
                        ToClient::Spectated { spectated } => Event::Spectated(spectated),
                        ToClient::Audience { n } => Event::Audience(n),
                        ToClient::Event { event } => Event::Limited(event),
                        ToClient::Deal { .. } | ToClient::Seals { .. } | ToClient::Proof { .. } => continue,
                    }
                }
            };
            sink(out, size);
        }
        // who has left the table still gets to know how it was
        while self.running > 0 {
            if let Ok(checked) = self.checks.1.recv_timeout(Duration::from_millis(200)) {
                self.running -= 1;
                sink(Event::Checked(checked), 0);
            }
        }
    }
}

/// Why a join failed, in the few words that the screen shows. The code and the version numbers are not in them.
pub fn join_words(e: &rf_net::Error) -> String {
    use rf_net::Error;
    match e {
        Error::BadCode(_) | Error::NobodyHosting => "No table has that code",
        Error::Full => "The table is full",
        Error::OtherProtocol => "You play a newer version",
        Error::OtherVersion { host, you } => stamp::difference(host, you),
        Error::UnknownSession | Error::Closed | Error::Ended => "That table is gone",
        _ => "No connection",
    }
    .to_owned()
}

/// Joins a room on the internet by its code, as `name`, if the host has the same `version` (`crate::stamp::version`). Blocks while it connects: not for a window's own thread.
pub fn dial(code: &str, name: &str, version: String) -> Result<Arc<dyn Link>, String> {
    let code = code.parse::<rf_net::Code>().map_err(|e| join_words(&rf_net::Error::BadCode(e)))?;
    let opts = rf_net::Options {
        version,
        name: name.to_owned(),
        connect_timeout: Duration::from_secs(12),
        ..rf_net::Options::default()
    };
    let client = rf_net::Client::join(&code, opts).map_err(|e| join_words(&e))?;
    Ok(Arc::new(std::sync::Mutex::new(Some(client))))
}

/// How many more connections than seats the net layer takes: somebody who comes back while their old connection still
/// counts, and somebody who is turned away by the room itself (which says why).
pub const SLACK: usize = 4;

/// Opens a room on the internet for this many people besides the host's own player. Who joins must have the
/// same `version` (`crate::stamp::version`).
pub fn open_host(others: usize, relay_only: bool, version: String) -> Result<rf_net::Host, String> {
    let opts = rf_net::Options {
        version,
        name: "Host".into(),
        players: others.max(1) + SLACK,
        relay: if relay_only { rf_net::RelayMode::Only } else { rf_net::RelayMode::Default },
        ..rf_net::Options::default()
    };
    rf_net::Host::open(opts).map_err(|e| e.to_string())
}
