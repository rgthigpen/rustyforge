//! Messages on the wire: length framing, the greeting, and the frames after it.

use std::fmt;
use std::io;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The protocol number in the greeting; a different number means the two cannot talk.
pub const PROTOCOL: u32 = 1;
/// Largest frame before the greeting was accepted.
pub const MAX_BEFORE_GREETING: usize = 4 * 1024;
/// Largest frame afterwards.
pub const MAX_AFTER_GREETING: usize = 4 * 1024 * 1024;
/// Bytes of a data frame besides the payload: tag, sequence number, acknowledgement.
const DATA_HEADER: usize = 1 + 8 + 8;
/// Largest payload one message can have.
pub const MAX_PAYLOAD: usize = MAX_AFTER_GREETING - DATA_HEADER;
/// Longest name of a player, in characters.
pub const MAX_NAME_CHARS: usize = 40;

/// Why reading a frame failed.
#[derive(Debug)]
pub enum FrameError {
    /// The stream ended or broke.
    Io(io::Error),
    /// The frame claims to be longer than allowed.
    TooLong { claimed: u64, limit: usize },
    /// The bytes make no sense.
    Garbage(&'static str),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::Io(e) => write!(f, "the connection broke: {e}"),
            FrameError::TooLong { claimed, limit } => {
                write!(f, "a message claimed {claimed} bytes, more than the {limit} allowed")
            }
            FrameError::Garbage(why) => write!(f, "the other side sent something that makes no sense ({why})"),
        }
    }
}

impl From<io::Error> for FrameError {
    fn from(e: io::Error) -> Self {
        FrameError::Io(e)
    }
}

/// Reads one frame: a u32 little endian length, then that many bytes.
/// The claimed length is checked before anything is allocated, and the buffer grows only as
/// bytes really arrive.
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R, limit: usize) -> Result<Vec<u8>, FrameError> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).await?;
    let len = u32::from_le_bytes(len) as u64;
    if len > limit as u64 {
        return Err(FrameError::TooLong { claimed: len, limit });
    }
    let mut body = Vec::new();
    let got = r.take(len).read_to_end(&mut body).await?;
    if got as u64 != len {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
    }
    Ok(body)
}

/// Writes one frame.
pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, body: &[u8]) -> io::Result<()> {
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    w.write_all(&out).await
}

/// First message of the joiner.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Hello {
    pub protocol: u32,
    pub version: String,
    pub name: String,
    pub resume: Option<Resume>,
    /// Signature over this connection's keying material, made with the key derived from the code.
    /// Shows the host that the joiner has the code, not only the host's public address.
    pub proof: Vec<u8>,
    /// On a server only: which of its doors is meant, the public half of the key that signs `proof`, in hex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub door: Option<String>,
}

/// A joiner coming back: its secret and how many messages from the host it already has.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Resume {
    pub session: String,
    pub received: u64,
}

// The session is a secret: never in a log.
impl fmt::Debug for Resume {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Resume {{ received: {}, .. }}", self.received)
    }
}

/// Answer of the host.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Reply {
    /// `received`: how many messages of the joiner the host has. `version`: the host's, so that the joiner checks it too;
    /// empty from a host that does not say.
    Welcome {
        #[serde(default)]
        version: String,
        session: String,
        received: u64,
    },
    Refused(Why),
}

impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Reply::Welcome { received, .. } => write!(f, "Welcome {{ received: {received}, .. }}"),
            Reply::Refused(why) => write!(f, "Refused({why:?})"),
        }
    }
}

/// Why the host does not let somebody in.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Why {
    OtherProtocol,
    OtherVersion {
        host: String,
        you: String,
    },
    Full,
    UnknownSession,
    Closed,
    /// A server's only answer to a wrong password, a wrong code and a table that is not there.
    Denied,
}

pub fn encode_json<T: Serialize>(v: &T) -> Vec<u8> {
    serde_json::to_vec(v).expect("greeting messages always serialize")
}

pub fn decode_json<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, FrameError> {
    serde_json::from_slice(bytes).map_err(|_| FrameError::Garbage("greeting"))
}

/// Frames after the greeting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// Message number `seq`; `ack` is how many messages of the other direction the sender has.
    Data { seq: u64, ack: u64, payload: Vec<u8> },
    /// Only an acknowledgement.
    Ack { ack: u64 },
    /// Goodbye with a reason to show.
    Bye { reason: String },
}

const TAG_DATA: u8 = 1;
const TAG_ACK: u8 = 2;
const TAG_BYE: u8 = 3;

impl Frame {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Frame::Data { seq, ack, payload } => {
                let mut out = Vec::with_capacity(DATA_HEADER + payload.len());
                out.push(TAG_DATA);
                out.extend_from_slice(&seq.to_le_bytes());
                out.extend_from_slice(&ack.to_le_bytes());
                out.extend_from_slice(payload);
                out
            }
            Frame::Ack { ack } => {
                let mut out = vec![TAG_ACK];
                out.extend_from_slice(&ack.to_le_bytes());
                out
            }
            Frame::Bye { reason } => {
                let mut out = vec![TAG_BYE];
                out.extend_from_slice(reason.as_bytes());
                out
            }
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Frame, FrameError> {
        let (tag, rest) = bytes.split_first().ok_or(FrameError::Garbage("empty"))?;
        let u64_at = |b: &[u8]| -> Result<u64, FrameError> {
            let a: [u8; 8] = b.get(..8).and_then(|s| s.try_into().ok()).ok_or(FrameError::Garbage("short"))?;
            Ok(u64::from_le_bytes(a))
        };
        match *tag {
            TAG_DATA => {
                let seq = u64_at(rest)?;
                let ack = u64_at(rest.get(8..).unwrap_or(&[]))?;
                Ok(Frame::Data { seq, ack, payload: rest[16..].to_vec() })
            }
            TAG_ACK if rest.len() == 8 => Ok(Frame::Ack { ack: u64_at(rest)? }),
            TAG_BYE => Ok(Frame::Bye { reason: clean_reason(&String::from_utf8_lossy(rest)) }),
            _ => Err(FrameError::Garbage("unknown frame")),
        }
    }
}

/// A reason from the other side is shown to a player: keep it short and printable.
pub fn clean_reason(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// A player name as the host keeps it: control characters dropped, trimmed, at most 40 characters.
pub fn clean_name(s: &str) -> String {
    let no_control: String = s.chars().filter(|c| !c.is_control()).collect();
    let cut: String = no_control.trim().chars().take(MAX_NAME_CHARS).collect();
    cut.trim_end().to_string()
}

/// Compares two secrets without stopping at the first difference.
pub fn same_secret(a: &[u8], b: &[u8]) -> bool {
    let mut diff = (a.len() ^ b.len()) as u8;
    for i in 0..a.len().min(b.len()) {
        diff |= a[i] ^ b[i];
    }
    std::hint::black_box(diff) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncWriteExt, duplex};

    /// A reader that hands out one byte per read.
    struct OneByte(io::Cursor<Vec<u8>>);
    impl AsyncRead for OneByte {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<io::Result<()>> {
            let mut one = [0u8; 1];
            let n = io::Read::read(&mut self.0, &mut one)?;
            if n == 1 {
                buf.put_slice(&one);
            }
            std::task::Poll::Ready(Ok(()))
        }
    }

    fn framed(body: &[u8]) -> Vec<u8> {
        let mut v = (body.len() as u32).to_le_bytes().to_vec();
        v.extend_from_slice(body);
        v
    }

    #[tokio::test]
    async fn split_into_single_bytes() {
        let frames = [
            Frame::Data { seq: 7, ack: 3, payload: vec![1, 2, 3] },
            Frame::Ack { ack: 9 },
            Frame::Bye { reason: "bye".into() },
        ];
        let mut bytes = Vec::new();
        for f in &frames {
            bytes.extend(framed(&f.encode()));
        }
        let mut r = OneByte(io::Cursor::new(bytes));
        for f in &frames {
            let body = read_frame(&mut r, MAX_AFTER_GREETING).await.unwrap();
            assert_eq!(&Frame::decode(&body).unwrap(), f);
        }
        assert!(matches!(read_frame(&mut r, 100).await, Err(FrameError::Io(_))));
    }

    #[tokio::test]
    async fn too_long_is_refused_before_allocating() {
        // claims 4 GiB, delivers nothing
        let mut r = io::Cursor::new(u32::MAX.to_le_bytes().to_vec());
        let e = read_frame(&mut r, MAX_AFTER_GREETING).await.unwrap_err();
        assert!(matches!(e, FrameError::TooLong { claimed, .. } if claimed == u32::MAX as u64));
        // just over the limit
        let mut r = io::Cursor::new(((MAX_AFTER_GREETING + 1) as u32).to_le_bytes().to_vec());
        assert!(matches!(read_frame(&mut r, MAX_AFTER_GREETING).await, Err(FrameError::TooLong { .. })));
        // exactly the limit but cut short: an error, not a hang or a panic
        let mut data = (MAX_AFTER_GREETING as u32).to_le_bytes().to_vec();
        data.extend_from_slice(&[0u8; 10]);
        let mut r = io::Cursor::new(data);
        assert!(matches!(read_frame(&mut r, MAX_AFTER_GREETING).await, Err(FrameError::Io(_))));
    }

    #[tokio::test]
    async fn greeting_too_long() {
        let hello = Hello {
            protocol: 1,
            version: "x".repeat(MAX_BEFORE_GREETING),
            name: "a".into(),
            resume: None,
            proof: vec![],
            door: None,
        };
        let (mut a, mut b) = duplex(64 * 1024);
        write_frame(&mut a, &encode_json(&hello)).await.unwrap();
        assert!(matches!(read_frame(&mut b, MAX_BEFORE_GREETING).await, Err(FrameError::TooLong { .. })));
    }

    #[test]
    fn garbage() {
        assert!(Frame::decode(&[]).is_err());
        assert!(Frame::decode(&[9, 1, 2]).is_err());
        assert!(Frame::decode(&[TAG_DATA, 1, 2]).is_err());
        assert!(Frame::decode(&[TAG_ACK, 1]).is_err());
        assert!(decode_json::<Hello>(b"{not json").is_err());
        assert!(decode_json::<Hello>(&[0xff, 0xfe]).is_err());
        // every prefix of a good frame is either an error or a valid shorter frame, never a panic
        let good = Frame::Data { seq: 1, ack: 2, payload: vec![5; 4] }.encode();
        for n in 0..good.len() {
            let _ = Frame::decode(&good[..n]);
        }
    }

    #[test]
    fn names() {
        assert_eq!(clean_name("  Ann\u{0}\n "), "Ann");
        assert_eq!(clean_name(&"é".repeat(100)).chars().count(), MAX_NAME_CHARS);
        assert_eq!(clean_name("\u{7}\u{1b}"), "");
    }

    #[test]
    fn secrets() {
        assert!(same_secret(b"abc", b"abc"));
        assert!(!same_secret(b"abc", b"abd"));
        assert!(!same_secret(b"abc", b"abcd"));
    }

    #[tokio::test]
    async fn write_then_read() {
        let (mut a, mut b) = duplex(1024);
        write_frame(&mut a, b"hello").await.unwrap();
        a.flush().await.unwrap();
        assert_eq!(read_frame(&mut b, 100).await.unwrap(), b"hello");
    }
}
