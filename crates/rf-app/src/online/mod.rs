//! Games over the internet. One computer, the host, plays the whole game; the people at the other computers get what
//! their player may see and send back answers.
//!
//! - `proto`: every message, in both directions.
//! - `chance`: chance from the system's secure source.
//! - `table`: what everybody is shown while others decide.
//! - `gallery`: those who watch a match without playing in it.
//! - `runner`: plays one game, for any mix of people and computers.
//! - `room`: the host's side: seats, decks, readiness, the matches (`matches`).
//! - `event`: a draft or sealed event of a room, on the host; `event_msg` what is said of it, `event_client` what a
//!   person's app makes of that.
//! - `tour`: a tournament at a server's table; `tour_msg` what is said of it.
//! - `deal`: the shuffle that everybody has a part in, and the record that the host gives out after a match.
//! - `witness`: plays such a record again on the computer of each player, and compares it with what they saw.
//! - `server`: many tables in one program that nobody who plays runs; `desk` what is said to open one.
//! - `net`: the ways messages travel (rf-net, or memory for tests), and the line of a person on the other end.
//! - `client`: the joiner's side.
//! - `rejoin`: the file that lets the app go back to a table after it was closed; `servers` the file of the servers that
//!   were added.
//! - `robot`: a player made of code, for tests and for trying.
//!
//! The host's code has no window in it, and the host's own player is a client like all the others.

pub mod bot;
pub mod chance;
pub mod client;
pub mod deal;
pub mod desk;
pub mod event;
pub mod event_client;
pub mod event_msg;
pub mod gallery;
mod matches;
pub mod net;
pub mod proto;
pub mod rejoin;
pub mod robot;
pub mod room;
pub mod runner;
pub mod save;
pub mod server;
pub mod servers;
pub mod table;
pub mod tour;
pub mod tour_msg;
pub mod witness;
pub mod yours;
