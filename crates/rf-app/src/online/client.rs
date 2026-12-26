//! The joiner's side: reads what the host sends and passes it on, and sends what the person does. The window of the app
//! and the robot are both made on this.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use rf_net::ClientEvent;
use serde_json::Value;

use super::event_msg;
use super::net::Link;
use super::proto::{self, MatchView, PROTOCOL, Prefs, RoomView, ToClient, ToHost};
use crate::seat::Reply;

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
    /// The connection is cut, and is being restored.
    Away,
    Back,
    /// Over for good, with a reason to show.
    Closed(String),
}

/// A person in somebody's room.
pub struct Client {
    link: Arc<dyn Link>,
    stopped: Arc<AtomicBool>,
}

/// The version that host and joiner compare: the program's and the messages'.
pub fn version() -> String {
    format!("{}+{PROTOCOL}", env!("CARGO_PKG_VERSION"))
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
        mut sink: impl FnMut(Event, usize) + Send + 'static,
    ) -> Option<Self> {
        let events = link.events()?;
        // the host seats nobody before they say who they are
        if !link.send(&proto::write(&ToHost::Hello { token })) {
            return None;
        }
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&stopped);
        std::thread::Builder::new().name("client".into()).spawn(move || read(&events, &stop, &mut sink)).ok()?;
        Some(Self { link, stopped })
    }

    pub fn send(&self, message: &ToHost) -> bool {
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

fn read(events: &Receiver<ClientEvent>, stop: &AtomicBool, sink: &mut dyn FnMut(Event, usize)) {
    while !stop.load(Ordering::SeqCst) {
        let ev = match events.recv_timeout(Duration::from_millis(200)) {
            Ok(ev) => ev,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => return,
        };
        let mut size = 0;
        let out = match ev {
            ClientEvent::Away => Event::Away,
            ClientEvent::Back => Event::Back,
            ClientEvent::Closed(why) => {
                sink(Event::Closed(why), 0);
                return;
            }
            ClientEvent::Message(bytes) => {
                size = bytes.len();
                match serde_json::from_slice::<ToClient>(&bytes) {
                    Ok(ToClient::Welcome { name, token, table, .. }) => Event::Welcome { name, token, table },
                    Ok(ToClient::Room(r)) => Event::Room(r),
                    Ok(ToClient::Ask { ask }) => Event::Ask(ask),
                    Ok(ToClient::Watch { watch }) => Event::Watch(watch),
                    Ok(ToClient::Absent { away }) => Event::Absent(away),
                    Ok(ToClient::Undo { by }) => Event::Undo(by),
                    Ok(ToClient::Over { over }) => Event::Over(over),
                    Ok(ToClient::Log { log }) => Event::Log(log),
                    Ok(ToClient::Verdict { ok, short, long }) => Event::Verdict { ok, short, long },
                    Ok(ToClient::Gone { why }) => Event::Gone(why),
                    Ok(ToClient::Matches { matches }) => Event::Matches(matches),
                    Ok(ToClient::Spectating { id, on, why }) => Event::Spectating { id, on, why },
                    Ok(ToClient::Spectated { spectated }) => Event::Spectated(spectated),
                    Ok(ToClient::Audience { n }) => Event::Audience(n),
                    Ok(ToClient::Event { event }) => Event::Limited(event),
                    Err(_) => continue,
                }
            }
        };
        sink(out, size);
    }
}

/// Why a join failed, in the few words that the screen shows. The code and the version numbers are not in them.
pub fn join_words(e: &rf_net::Error) -> String {
    use rf_net::Error;
    match e {
        Error::BadCode(_) | Error::NobodyHosting => "No table has that code",
        Error::Full => "The table is full",
        Error::OtherProtocol => "You play a newer version",
        Error::OtherVersion { host, you } => {
            let n = |v: &str| -> Vec<u64> {
                v.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).collect()
            };
            match n(host).cmp(&n(you)) {
                std::cmp::Ordering::Greater => "The host plays a newer version",
                std::cmp::Ordering::Less => "You play a newer version",
                std::cmp::Ordering::Equal => "The versions differ",
            }
        }
        Error::UnknownSession | Error::Closed | Error::Ended => "That table is gone",
        _ => "No connection",
    }
    .to_owned()
}

/// Joins a room on the internet by its code, as `name`. Blocks while it connects: not for a window's own thread.
pub fn dial(code: &str, name: &str) -> Result<Arc<dyn Link>, String> {
    let code = code.parse::<rf_net::Code>().map_err(|e| join_words(&rf_net::Error::BadCode(e)))?;
    let opts = rf_net::Options {
        version: version(),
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

/// Opens a room on the internet for this many people besides the host's own player.
pub fn open_host(others: usize, relay_only: bool) -> Result<rf_net::Host, String> {
    let opts = rf_net::Options {
        version: version(),
        name: "Host".into(),
        players: others.max(1) + SLACK,
        relay: if relay_only { rf_net::RelayMode::Only } else { rf_net::RelayMode::Default },
        ..rf_net::Options::default()
    };
    rf_net::Host::open(opts).map_err(|e| e.to_string())
}
