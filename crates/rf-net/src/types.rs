//! The types of the public API. None of them is an iroh type.

use std::fmt;
use std::net::SocketAddr;
use std::time::Duration;

use crate::code::{Code, CodeError};
use crate::wire::Why;

/// Names a player on the host's side. Only meaningful for that host, and not secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PlayerKey(pub u64);

/// What happens on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    /// A new player came in.
    Joined { player: PlayerKey, name: String },
    /// A message of a player, exactly once and in order.
    Message { player: PlayerKey, bytes: Vec<u8> },
    /// The connection to a player is cut; they may come back.
    Away { player: PlayerKey },
    /// A player came back.
    Back { player: PlayerKey },
    /// A player said goodbye or was dropped.
    Left { player: PlayerKey },
}

/// What happens on a joiner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientEvent {
    Message(Vec<u8>),
    /// The connection is cut; it is being restored.
    Away,
    /// Restored.
    Back,
    /// Over for good, with a reason to show.
    Closed(String),
}

/// How the bytes travel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathKind {
    Direct,
    Relay,
}

/// The way to the other side right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Path {
    pub kind: PathKind,
    pub rtt: Duration,
}

/// Whether and how relay servers are used (they help to get through routers, and carry the
/// traffic when no direct connection is possible).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayMode {
    /// The relays of the app (see `relay.rs`).
    Default,
    /// Never direct: all traffic through the relay. For testing.
    Only,
    /// This relay, given as an https address.
    Custom(String),
    /// No relay: direct connections only.
    Off,
}

/// Settings of a host or a joiner.
#[derive(Debug, Clone)]
pub struct Options {
    /// Version of the app; both sides must have the same.
    pub version: String,
    /// Name of the player.
    pub name: String,
    /// Most players (host only).
    pub players: usize,
    pub relay: RelayMode,
    /// A code to use again, such as after a restart (host only).
    pub code: Option<Code>,
    /// Use the public address lookup. Switched off for tests, which pass `direct` instead.
    pub lookup: bool,
    /// Addresses to try directly, besides what the lookup finds (joiner only).
    pub direct: Vec<SocketAddr>,
    /// How long `Client::join` keeps trying (joiner only).
    pub connect_timeout: Duration,
    /// The first pause before a new try after a cut; it doubles up to ten times that
    /// (joiner only).
    pub reconnect_pause: Duration,
    /// How long a joiner that has an opening message (`Client::set_opening`) keeps trying to get in anew when the host
    /// does not know it any more, such as after the host was restarted (joiner only).
    pub rejoin_for: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            version: String::new(),
            name: String::new(),
            players: 4,
            relay: RelayMode::Default,
            code: None,
            lookup: true,
            direct: Vec::new(),
            connect_timeout: Duration::from_secs(20),
            reconnect_pause: Duration::from_millis(500),
            rejoin_for: Duration::from_secs(5 * 60),
        }
    }
}

/// What can go wrong; every text is meant to be shown to a player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    BadCode(CodeError),
    /// Nothing answers at the address of that code.
    NobodyHosting,
    OtherProtocol,
    OtherVersion {
        host: String,
        you: String,
    },
    Full,
    UnknownSession,
    Closed,
    /// A message longer than the limit.
    TooBig,
    /// The other side does not keep up.
    TooMuchUnsent,
    /// No such player (any more).
    NoSuchPlayer,
    /// It is over; the host or client was closed.
    Ended,
    /// The network could not be set up.
    Setup(String),
    BadRelay,
    /// A server said no: wrong password, or no such table.
    Denied,
    /// The text of a server's address is not one.
    BadAddress,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadCode(e) => write!(f, "{e}"),
            Error::NobodyHosting => f.write_str("Nobody is hosting with that code."),
            Error::OtherProtocol => {
                f.write_str("The host uses a different way of talking. Both of you need the latest update.")
            }
            Error::OtherVersion { host, you } => {
                let (h, y) = (numbers(host), numbers(you));
                let who = match h.cmp(&y) {
                    std::cmp::Ordering::Less => " The host's is the older: the host needs to update.",
                    std::cmp::Ordering::Greater => " Yours is the older: you need to update.",
                    std::cmp::Ordering::Equal => "",
                };
                write!(
                    f,
                    "The host plays version {host} and you play version {you}. Both of you need the same version.{who}"
                )
            }
            Error::Full => f.write_str("The game is full."),
            Error::UnknownSession => f.write_str("The host does not know you any more. Join again with the code."),
            Error::Closed => f.write_str("The host has closed the game."),
            Error::TooBig => f.write_str("That message is too big to send."),
            Error::TooMuchUnsent => f.write_str("The other side is not keeping up, so the connection was ended."),
            Error::NoSuchPlayer => f.write_str("That player is not in the game any more."),
            Error::Ended => f.write_str("The connection has ended."),
            Error::Setup(why) => write!(f, "The network could not be set up: {why}"),
            Error::BadRelay => f.write_str("The relay address is not valid."),
            Error::Denied => f.write_str("The server did not let you in: wrong password, or no such table."),
            Error::BadAddress => f.write_str("That is not a whole server address. Copy all of it."),
        }
    }
}

/// The numbers of a version such as `0.1.0+3`, to tell which of two is older. Text that is no version has none.
fn numbers(version: &str) -> Vec<u64> {
    version.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).filter_map(|p| p.parse().ok()).collect()
}

impl std::error::Error for Error {}

impl From<CodeError> for Error {
    fn from(e: CodeError) -> Self {
        Error::BadCode(e)
    }
}

impl From<Why> for Error {
    fn from(w: Why) -> Self {
        match w {
            Why::OtherProtocol => Error::OtherProtocol,
            Why::OtherVersion { host, you } => Error::OtherVersion { host, you },
            Why::Full => Error::Full,
            Why::UnknownSession => Error::UnknownSession,
            Why::Closed => Error::Closed,
            Why::Denied => Error::Denied,
        }
    }
}
