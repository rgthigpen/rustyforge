//! The joiner's side: reads what the host sends and passes it on, and sends what the person does. The window of the app
//! and the robot are both made on this.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use forge_net::ClientEvent;
use serde_json::Value;

use super::net::Link;
use super::proto::{self, PROTOCOL, Prefs, RoomView, ToClient, ToHost};
use crate::seat::Reply;

/// What a joiner is told.
#[derive(Clone, Debug)]
pub enum Event {
    Welcome {
        name: String,
    },
    Room(RoomView),
    Ask(Value),
    Watch(Value),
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
    pub fn start(link: Arc<dyn Link>, mut sink: impl FnMut(Event, usize) + Send + 'static) -> Option<Self> {
        let events = link.events()?;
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
        self.send(&ToHost::Log { from })
    }

    pub fn concede(&self) -> bool {
        self.send(&ToHost::Concede)
    }

    /// For tests and the robot: cuts the connection.
    pub fn cut(&self) {
        self.link.cut();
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
                    Ok(ToClient::Welcome { name, .. }) => Event::Welcome { name },
                    Ok(ToClient::Room(r)) => Event::Room(r),
                    Ok(ToClient::Ask { ask }) => Event::Ask(ask),
                    Ok(ToClient::Watch { watch }) => Event::Watch(watch),
                    Ok(ToClient::Over { over }) => Event::Over(over),
                    Ok(ToClient::Log { log }) => Event::Log(log),
                    Ok(ToClient::Verdict { ok, short, long }) => Event::Verdict { ok, short, long },
                    Ok(ToClient::Gone { why }) => Event::Gone(why),
                    Err(_) => continue,
                }
            }
        };
        sink(out, size);
    }
}

/// Joins a room on the internet by its code, as `name`.
pub fn dial(code: &str, name: &str) -> Result<Arc<dyn Link>, String> {
    let code = code.parse::<forge_net::Code>().map_err(|e| e.to_string())?;
    let opts = forge_net::Options { version: version(), name: name.to_owned(), ..forge_net::Options::default() };
    let client = forge_net::Client::join(&code, opts).map_err(|e| e.to_string())?;
    Ok(Arc::new(std::sync::Mutex::new(Some(client))))
}

/// Opens a room on the internet for this many people besides the host's own player.
pub fn open_host(others: usize, relay_only: bool) -> Result<forge_net::Host, String> {
    let opts = forge_net::Options {
        version: version(),
        name: "Host".into(),
        players: others.max(1),
        relay: if relay_only { forge_net::RelayMode::Only } else { forge_net::RelayMode::Default },
        ..forge_net::Options::default()
    };
    forge_net::Host::open(opts).map_err(|e| e.to_string())
}
