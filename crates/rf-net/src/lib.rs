//! The connection between the players' computers: one host, a few joiners, nothing in between
//! that knows the game. Blocking API for ordinary threads; iroh (QUIC, relays) stays inside.
//!
//! How it works:
//! - The host makes a `Code` (50 random bits, `K7MQ2-XRD4B`). Argon2id turns the code into a
//!   32 byte key (parameters in `code.rs`). That key is the host's iroh secret key, so the
//!   joiner finds the host's address from the code alone, and a host that is not who the code
//!   belongs to cannot complete the connection. Only the relay address is published for the
//!   lookup, never IP addresses. The code itself is never sent, logged or put into an error.
//! - The joiner has a fresh random key every run. ALPN `rustyforge/1`. One bidirectional
//!   stream per connection; every message is a u32 little endian length and the bytes.
//!   Limits: 4 KiB until the greeting is accepted, 4 MiB afterwards.
//! - Greeting: the joiner sends `Hello { protocol, version, name, resume, proof }`. The proof
//!   is a signature, made with the key derived from the code, over keying material of this
//!   very connection: it shows the joiner has the code, not only the public address. The
//!   host answers `Welcome { version, session, received }` or `Refused(why)`. `session` is 128 random
//!   bits, secret between the host and that player, compared in constant time.
//! - After the greeting, frames are `Data { seq, ack, payload }`, `Ack` and `Bye`. Each
//!   direction numbers its messages from 1 and keeps them until the other side acknowledges
//!   (acknowledgements ride on data, or go out alone after 40 ms). On a reconnect both sides
//!   say how many they received and send again from there: nothing is lost or doubled.
//!   At most 64 MiB or 10,000 messages may wait for an acknowledgement; beyond that the
//!   player is dropped.
//! - QUIC keep-alive every 3 s and an idle timeout of 10 s notice a dead connection. The joiner
//!   reconnects by itself, pausing 0.5 s, 1 s, 2 s, 4 s, then 5 s, until it is told to stop. The
//!   host keeps the session of an absent player until it drops them. A new connection with the
//!   session's secret replaces an old one that only looks alive.
//! - The host accepts at most 8 connections that have not greeted yet, each for at most 10 s.
//!
//! A **server** (`server.rs`) is one endpoint with a lasting key that serves many doors: the desk, for who has the
//! password, and any number of tables, each found by its code and each with sessions of its own. The joiner knows the
//! server's public key from its `Address` and iroh authenticates it, so a table's code is not enough to pose as the
//! server. ALPN `rustyforge/server/1`; the greeting names the door (the public half of a key made from the password or
//! the code) and `proof` is signed with its secret half. Anything wrong costs two seconds and gets one and the same
//! answer. At most 64 connections that have not greeted.
//!
//! Layers, from the bottom: `wire` (framing, greeting), `session` (numbers and resending, no
//! I/O), `pump` (runs one connection of a session over any byte stream), `hostcore` and
//! `clientcore` (the two sides of the protocol over any byte stream, tested in memory), `net`
//! (iroh and the thread with its own runtime).

mod address;
mod clientcore;
pub mod code;
mod hostcore;
#[cfg(test)]
mod memtest;
mod net;
mod pump;
pub mod relay;
mod server;
mod session;
mod types;
mod wire;

pub use address::{Address, ServerId};
pub use code::{Code, CodeError};
pub use net::{Client, Host};
pub use server::{ServerEndpoint, ServerOptions, wait_for_stop};
pub use types::{ClientEvent, Error, HostEvent, Options, Path, PathKind, PlayerKey, RelayMode};
