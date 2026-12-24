//! Numbering, acknowledging and resending of messages, apart from any connection.
//!
//! Each direction has its own numbers, starting at 1. A sender keeps every message until the
//! other side has acknowledged it; after a reconnect it starts again from what the other side
//! says it has. A receiver delivers a number once and only in order.

use std::collections::VecDeque;

/// Most unacknowledged bytes per player.
pub const MAX_UNACKED_BYTES: usize = 64 * 1024 * 1024;
/// Most unacknowledged messages per player.
pub const MAX_UNACKED_MESSAGES: usize = 10_000;
/// After this many received messages without an answer, an acknowledgement goes out at once.
const ACK_EVERY: u64 = 100;

/// Too much is waiting for an acknowledgement.
#[derive(Debug, PartialEq, Eq)]
pub struct Overflow;

/// What to do with a received number.
#[derive(Debug, PartialEq, Eq)]
pub enum Incoming {
    /// The next one: deliver it.
    New,
    /// Already delivered (sent again after a reconnect): ignore it.
    Old,
    /// A number was skipped: the other side is broken.
    Gap,
}

/// The other side claims something that cannot be true.
#[derive(Debug, PartialEq, Eq)]
pub struct BadClaim;

#[derive(Debug)]
pub struct Session {
    /// Messages not yet acknowledged, in order; the first has number `acked + 1`.
    unacked: VecDeque<Vec<u8>>,
    unacked_bytes: usize,
    /// How many of ours the other side has confirmed.
    acked: u64,
    /// How many of the unacked ones went out on the current connection.
    sent_now: usize,
    /// How many of the other side's we have delivered.
    received: u64,
    /// Our `received` as the other side last heard it.
    ack_sent: u64,
    max_messages: usize,
    max_bytes: usize,
}

impl Default for Session {
    fn default() -> Self {
        Session::with_limits(MAX_UNACKED_MESSAGES, MAX_UNACKED_BYTES)
    }
}

impl Session {
    pub fn with_limits(max_messages: usize, max_bytes: usize) -> Session {
        Session {
            unacked: VecDeque::new(),
            unacked_bytes: 0,
            acked: 0,
            sent_now: 0,
            received: 0,
            ack_sent: 0,
            max_messages,
            max_bytes,
        }
    }

    /// Keeps a message for sending; returns its number.
    pub fn queue(&mut self, payload: Vec<u8>) -> Result<u64, Overflow> {
        if self.unacked.len() >= self.max_messages || self.unacked_bytes + payload.len() > self.max_bytes {
            return Err(Overflow);
        }
        self.unacked_bytes += payload.len();
        self.unacked.push_back(payload);
        Ok(self.acked + self.unacked.len() as u64)
    }

    /// A connection begins; the other side says how many of ours it has.
    pub fn begin_connection(&mut self, peer_received: u64) -> Result<(), BadClaim> {
        if peer_received < self.acked {
            // it has forgotten something it confirmed before
            return Err(BadClaim);
        }
        self.on_ack(peer_received)?;
        self.sent_now = 0;
        // The other side just told us (greeting) what it has of ours; we told it ours.
        self.ack_sent = self.received;
        Ok(())
    }

    /// The next message that has not gone out on this connection: its number and bytes.
    pub fn next_to_send(&mut self) -> Option<(u64, &[u8])> {
        let p = self.unacked.get(self.sent_now)?;
        let seq = self.acked + self.sent_now as u64 + 1;
        self.sent_now += 1;
        Some((seq, p))
    }

    /// The other side has `n` of ours.
    pub fn on_ack(&mut self, n: u64) -> Result<(), BadClaim> {
        if n < self.acked {
            // acknowledgements only grow; an old one that arrives late changes nothing
            return Ok(());
        }
        let newly = n - self.acked;
        if newly > self.unacked.len() as u64 {
            return Err(BadClaim);
        }
        for _ in 0..newly {
            let p = self.unacked.pop_front().expect("counted above");
            self.unacked_bytes -= p.len();
        }
        self.acked = n;
        self.sent_now = self.sent_now.saturating_sub(newly as usize);
        Ok(())
    }

    /// A message with this number arrived.
    pub fn on_data(&mut self, seq: u64) -> Incoming {
        if seq == self.received + 1 {
            self.received = seq;
            Incoming::New
        } else if seq <= self.received {
            Incoming::Old
        } else {
            Incoming::Gap
        }
    }

    /// How many of the other side's we have.
    pub fn received(&self) -> u64 {
        self.received
    }

    /// Is something to acknowledge waiting?
    pub fn ack_pending(&self) -> bool {
        self.received > self.ack_sent
    }

    /// Is it so much that it should go out at once?
    pub fn ack_urgent(&self) -> bool {
        self.received - self.ack_sent >= ACK_EVERY
    }

    /// The number to put into the next frame; remembers that it went out.
    pub fn take_ack(&mut self) -> u64 {
        self.ack_sent = self.received;
        self.received
    }

    #[cfg(test)]
    pub fn unacked_messages(&self) -> usize {
        self.unacked.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_resend() {
        let mut s = Session::default();
        for i in 0..5u8 {
            assert_eq!(s.queue(vec![i]).unwrap(), i as u64 + 1);
        }
        s.begin_connection(0).unwrap();
        assert_eq!(s.next_to_send().unwrap(), (1, &[0u8][..]));
        assert_eq!(s.next_to_send().unwrap(), (2, &[1u8][..]));
        s.on_ack(1).unwrap();
        assert_eq!(s.unacked_messages(), 4);
        assert_eq!(s.next_to_send().unwrap().0, 3);
        // the connection breaks; the other side only has 2
        s.begin_connection(2).unwrap();
        assert_eq!(s.next_to_send().unwrap(), (3, &[2u8][..]));
        assert_eq!(s.next_to_send().unwrap().0, 4);
        assert_eq!(s.next_to_send().unwrap().0, 5);
        assert!(s.next_to_send().is_none());
        // a new message later gets number 6
        assert_eq!(s.queue(vec![9]).unwrap(), 6);
        assert_eq!(s.next_to_send().unwrap().0, 6);
    }

    #[test]
    fn impossible_claims() {
        let mut s = Session::default();
        s.queue(vec![1]).unwrap();
        assert_eq!(s.on_ack(2), Err(BadClaim));
        assert_eq!(s.begin_connection(5), Err(BadClaim));
        s.on_ack(1).unwrap();
        // an old acknowledgement is harmless
        s.on_ack(0).unwrap();
        assert_eq!(s.unacked_messages(), 0);
    }

    #[test]
    fn receiving() {
        let mut s = Session::default();
        assert_eq!(s.on_data(1), Incoming::New);
        assert_eq!(s.on_data(1), Incoming::Old);
        assert_eq!(s.on_data(3), Incoming::Gap);
        assert_eq!(s.on_data(2), Incoming::New);
        assert!(s.ack_pending());
        assert_eq!(s.take_ack(), 2);
        assert!(!s.ack_pending());
    }

    #[test]
    fn limits() {
        let mut s = Session::with_limits(3, 10);
        s.queue(vec![0; 4]).unwrap();
        s.queue(vec![0; 4]).unwrap();
        assert_eq!(s.queue(vec![0; 4]), Err(Overflow));
        s.queue(vec![0; 2]).unwrap();
        assert_eq!(s.queue(vec![]), Err(Overflow));
        s.on_ack(1).unwrap();
        s.queue(vec![]).unwrap();
    }
}
