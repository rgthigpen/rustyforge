//! Tests of the protocol over streams in memory: fast, and the cuts can be placed anywhere.

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
use tokio::time::Instant;

use crate::clientcore::{ClientCore, Dial, Dialed};
use crate::hostcore::{HostCore, Served, Who};
use crate::pump::End;
use crate::types::{ClientEvent, Error, HostEvent, PlayerKey};
use crate::wire::{
    Frame, Hello, MAX_AFTER_GREETING, PROTOCOL, Reply, Resume, Why, decode_json, encode_json, read_frame, write_frame,
};

const BIND: &[u8] = b"binding";

/// Small deterministic random numbers, so that a failing run can be repeated from its seed.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03)
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn host(max: usize) -> (Arc<HostCore>, Receiver<HostEvent>) {
    host_checking(max, |binding, proof| binding == proof)
}

fn host_checking(
    max: usize,
    ok: impl Fn(&[u8], &[u8]) -> bool + Send + Sync + 'static,
) -> (Arc<HostCore>, Receiver<HostEvent>) {
    let (tx, rx) = mpsc::channel();
    (Arc::new(HostCore::new("v1".into(), max, Box::new(ok), tx)), rx)
}

fn hello(name: &str, resume: Option<(&str, u64)>) -> Hello {
    Hello {
        protocol: PROTOCOL,
        version: "v1".into(),
        name: name.into(),
        resume: resume.map(|(s, r)| Resume { session: s.into(), received: r }),
        proof: BIND.to_vec(),
        door: None,
    }
}

/// Starts the host's side of a connection; returns the joiner's end and the host's task.
fn connect(core: &Arc<HostCore>) -> (DuplexStream, tokio::task::JoinHandle<Served>) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    connect_as(core, NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst).to_le_bytes())
}

fn connect_as(core: &Arc<HostCore>, peer: [u8; 8]) -> (DuplexStream, tokio::task::JoinHandle<Served>) {
    let (a, b) = duplex(64 * 1024);
    let core = core.clone();
    let task = tokio::spawn(async move {
        let u = core.enter().expect("room to greet");
        let (r, w) = tokio::io::split(b);
        core.serve(
            u,
            Instant::now() + Duration::from_secs(5),
            r,
            w,
            Who { binding: BIND, peer: &peer, path: Arc::new(|| None) },
        )
        .await
    });
    (a, task)
}

async fn greet(core: &Arc<HostCore>, h: &Hello) -> (DuplexStream, tokio::task::JoinHandle<Served>, Reply) {
    let (mut c, task) = connect(core);
    write_frame(&mut c, &encode_json(h)).await.unwrap();
    let body = read_frame(&mut c, 4096).await.unwrap();
    let reply = decode_json(&body).unwrap();
    (c, task, reply)
}

fn welcome(r: Reply) -> (String, u64) {
    match r {
        Reply::Welcome { session, received, .. } => (session, received),
        other => panic!("expected a welcome, got {other:?}"),
    }
}

fn events(rx: &Receiver<HostEvent>) -> Vec<HostEvent> {
    // events are sent before the call returns; give tasks a moment to finish
    std::thread::sleep(Duration::from_millis(50));
    rx.try_iter().collect()
}

#[tokio::test]
async fn refused_other_protocol_and_version() {
    let (core, _rx) = host(4);
    let mut h = hello("a", None);
    h.protocol = 99;
    let (_c, _t, reply) = greet(&core, &h).await;
    assert_eq!(reply, Reply::Refused(Why::OtherProtocol));

    let mut h = hello("a", None);
    h.version = "v0".into();
    let (_c, _t, reply) = greet(&core, &h).await;
    assert_eq!(reply, Reply::Refused(Why::OtherVersion { host: "v1".into(), you: "v0".into() }));
}

#[tokio::test]
async fn refused_full_unknown_wrong_secret_closed() {
    let (core, rx) = host(1);
    let (_c1, _t1, reply) = greet(&core, &hello("a", None)).await;
    let (secret, _) = welcome(reply);

    let (_c2, _t2, reply) = greet(&core, &hello("b", None)).await;
    assert_eq!(reply, Reply::Refused(Why::Full));

    // an unknown session, and the right one with a single character changed
    let (_c3, _t3, reply) = greet(&core, &hello("a", Some(("00112233445566778899aabbccddeeff", 0)))).await;
    assert_eq!(reply, Reply::Refused(Why::UnknownSession));
    let mut wrong = secret.clone().into_bytes();
    wrong[5] = if wrong[5] == b'0' { b'1' } else { b'0' };
    let (_c4, _t4, reply) = greet(&core, &hello("a", Some((&String::from_utf8(wrong).unwrap(), 0)))).await;
    assert_eq!(reply, Reply::Refused(Why::UnknownSession));
    // a secret of the wrong length
    let (_c5, _t5, reply) = greet(&core, &hello("a", Some((&secret[..10], 0)))).await;
    assert_eq!(reply, Reply::Refused(Why::UnknownSession));

    core.close();
    let (_c6, _t6, reply) = greet(&core, &hello("a", Some((&secret, 0)))).await;
    assert_eq!(reply, Reply::Refused(Why::Closed));
    let seen = events(&rx);
    assert!(matches!(seen[0], HostEvent::Joined { .. }));
    assert!(seen.iter().any(|e| matches!(e, HostEvent::Left { .. })));
}

/// The welcome got lost and the joiner greets again without a session: no second player.
#[tokio::test]
async fn a_lost_welcome_does_not_make_a_second_player() {
    let (core, rx) = host(4);
    let (mut c, task) = connect_as(&core, *b"samepeer");
    write_frame(&mut c, &encode_json(&hello("ann", None))).await.unwrap();
    let first = welcome(decode_json(&read_frame(&mut c, 4096).await.unwrap()).unwrap());
    drop(c); // the joiner never got it, as far as it knows
    task.await.unwrap();
    let (mut c2, task2) = connect_as(&core, *b"samepeer");
    write_frame(&mut c2, &encode_json(&hello("ann", None))).await.unwrap();
    let second = welcome(decode_json(&read_frame(&mut c2, 4096).await.unwrap()).unwrap());
    assert_eq!(first, second);
    drop(c2);
    task2.await.unwrap();
    let seen = events(&rx);
    assert_eq!(
        seen,
        vec![
            HostEvent::Joined { player: PlayerKey(1), name: "ann".into() },
            HostEvent::Away { player: PlayerKey(1) },
            HostEvent::Back { player: PlayerKey(1) },
            HostEvent::Away { player: PlayerKey(1) },
        ]
    );
    // somebody else is somebody else
    let (_c3, _t3, reply) = greet(&core, &hello("bob", None)).await;
    welcome(reply);
    assert_eq!(core.send(PlayerKey(2), vec![1]), Ok(()));
}

#[tokio::test]
async fn a_stranger_without_the_proof_gets_nothing() {
    let (core, rx) = host_checking(4, |_, _| false);
    let (mut c, task) = connect(&core);
    write_frame(&mut c, &encode_json(&hello("x", None))).await.unwrap();
    assert!(matches!(task.await.unwrap(), Served::Rejected(_)));
    assert!(read_frame(&mut c, 4096).await.is_err());
    assert!(events(&rx).is_empty());
}

#[tokio::test]
async fn bad_greetings_are_closed_not_answered() {
    let (core, _rx) = host(4);
    // too long
    let (mut c, task) = connect(&core);
    c.write_all(&(5000u32).to_le_bytes()).await.unwrap();
    assert_eq!(task.await.unwrap(), Served::Rejected("greeting too long"));
    // garbage
    let (mut c, task) = connect(&core);
    write_frame(&mut c, b"this is not json").await.unwrap();
    assert_eq!(task.await.unwrap(), Served::Rejected("garbage"));
    // silence
    let (a, b) = duplex(1024);
    let (r, w) = tokio::io::split(b);
    let u = core.enter().unwrap();
    let served = core
        .serve(
            u,
            Instant::now() + Duration::from_millis(100),
            r,
            w,
            Who { binding: BIND, peer: b"p", path: Arc::new(|| None) },
        )
        .await;
    assert_eq!(served, Served::Rejected("too slow"));
    drop(a);
}

#[tokio::test]
async fn at_most_eight_connections_may_be_silent() {
    let (core, _rx) = host(4);
    let held: Vec<_> = (0..8).map(|_| core.enter().expect("room")).collect();
    assert!(core.enter().is_none());
    drop(held);
    assert!(core.enter().is_some());
}

#[tokio::test]
async fn garbage_after_the_greeting_ends_only_that_connection() {
    let (core, rx) = host(4);
    let (mut c, task, reply) = greet(&core, &hello("a", None)).await;
    welcome(reply);
    // claims 4 GiB
    c.write_all(&u32::MAX.to_le_bytes()).await.unwrap();
    assert!(matches!(task.await.unwrap(), Served::Ended(End::Protocol(_))));
    // a frame that is none of ours
    let (mut c2, task2, reply) = greet(&core, &hello("b", None)).await;
    welcome(reply);
    write_frame(&mut c2, &[77, 1, 2, 3]).await.unwrap();
    assert!(matches!(task2.await.unwrap(), Served::Ended(End::Protocol(_))));
    // a gap in the numbers
    let (mut c3, task3, reply) = greet(&core, &hello("c", None)).await;
    welcome(reply);
    write_frame(&mut c3, &Frame::Data { seq: 5, ack: 0, payload: vec![] }.encode()).await.unwrap();
    assert!(matches!(task3.await.unwrap(), Served::Ended(End::Protocol(_))));
    // an acknowledgement of what was never sent
    let (mut c4, task4, reply) = greet(&core, &hello("d", None)).await;
    welcome(reply);
    write_frame(&mut c4, &Frame::Ack { ack: 9 }.encode()).await.unwrap();
    assert!(matches!(task4.await.unwrap(), Served::Ended(End::Protocol(_))));
    let seen = events(&rx);
    assert_eq!(seen.iter().filter(|e| matches!(e, HostEvent::Away { .. })).count(), 4);
}

#[tokio::test]
async fn a_message_of_the_largest_size_arrives() {
    let (core, rx) = host(4);
    let (mut c, _task, reply) = greet(&core, &hello("a", None)).await;
    welcome(reply);
    let payload = vec![7u8; crate::wire::MAX_PAYLOAD];
    let frame = Frame::Data { seq: 1, ack: 0, payload: payload.clone() }.encode();
    assert_eq!(frame.len(), MAX_AFTER_GREETING);
    write_frame(&mut c, &frame).await.unwrap();
    let got = tokio::task::spawn_blocking(move || {
        loop {
            if let HostEvent::Message { bytes, .. } = rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                return bytes;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(got, payload);
}

/// What was sent before the host closes, or before a player is dropped, arrives before the goodbye.
#[tokio::test]
async fn the_last_messages_come_before_the_goodbye() {
    let (core, _rx) = host(4);
    let (mut c, _task, reply) = greet(&core, &hello("a", None)).await;
    welcome(reply);
    for n in 0..5u8 {
        core.send(PlayerKey(1), vec![n; 300_000]).unwrap();
    }
    core.close();
    for n in 0..5u8 {
        let f = Frame::decode(&read_frame(&mut c, MAX_AFTER_GREETING).await.unwrap()).unwrap();
        assert!(matches!(&f, Frame::Data { payload, .. } if *payload == vec![n; 300_000]), "message {n}");
    }
    let f = Frame::decode(&read_frame(&mut c, MAX_AFTER_GREETING).await.unwrap()).unwrap();
    assert!(matches!(f, Frame::Bye { .. }), "{f:?}");
}

/// Somebody who doesn't read what is sent doesn't hold up their own goodbye for ever.
#[tokio::test]
async fn who_does_not_read_is_let_go_all_the_same() {
    let (core, _rx) = host(4);
    let (_c, task, reply) = greet(&core, &hello("a", None)).await;
    welcome(reply);
    // all of it is there at once, with the goodbye: the writer first runs when this waits
    core.send(PlayerKey(1), vec![0; 3_000_000]).unwrap();
    core.drop_player(PlayerKey(1), "away with you");
    tokio::time::timeout(Duration::from_secs(5), task).await.expect("the connection ends").unwrap();
}

#[tokio::test]
async fn replaced_by_the_players_own_newer_connection() {
    let (core, rx) = host(4);
    let (mut a, task_a, reply) = greet(&core, &hello("ann", None)).await;
    let (secret, _) = welcome(reply);
    write_frame(&mut a, &Frame::Data { seq: 1, ack: 0, payload: b"one".to_vec() }.encode()).await.unwrap();
    core.send(PlayerKey(1), b"to-ann".to_vec()).unwrap();
    let f = Frame::decode(&read_frame(&mut a, MAX_AFTER_GREETING).await.unwrap()).unwrap();
    assert!(matches!(f, Frame::Data { seq: 1, .. }));

    // the second connection comes while the first one looks alive; it has 1 of the host's messages
    let (mut b, _task_b, reply) = greet(&core, &hello("ann", Some((&secret, 1)))).await;
    let (secret_b, received) = welcome(reply);
    assert_eq!(secret_b, secret);
    assert_eq!(received, 1, "the host kept message one of the first connection");
    assert_eq!(task_a.await.unwrap(), Served::Ended(End::Replaced));

    // numbering goes on where it was
    write_frame(&mut b, &Frame::Data { seq: 2, ack: 1, payload: b"two".to_vec() }.encode()).await.unwrap();
    core.send(PlayerKey(1), b"to-ann-2".to_vec()).unwrap();
    let f = Frame::decode(&read_frame(&mut b, MAX_AFTER_GREETING).await.unwrap()).unwrap();
    assert!(matches!(f, Frame::Data { seq: 2, .. }), "message 1 was acknowledged by the resume, so 2 is next: {f:?}");
    let seen = events(&rx);
    let messages: Vec<_> = seen
        .iter()
        .filter_map(|e| match e {
            HostEvent::Message { bytes, .. } => Some(bytes.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(messages, vec![b"one".to_vec(), b"two".to_vec()]);
    // no Away, no Back, no second Joined: the host never noticed
    assert_eq!(seen.iter().filter(|e| !matches!(e, HostEvent::Message { .. })).count(), 1, "{seen:?}");
}

#[tokio::test]
async fn a_dropped_player_is_told_and_cannot_return() {
    let (core, rx) = host(4);
    let (mut c, task, reply) = greet(&core, &hello("ann", None)).await;
    let (secret, _) = welcome(reply);
    core.drop_player(PlayerKey(1), "Bad behaviour");
    let f = Frame::decode(&read_frame(&mut c, MAX_AFTER_GREETING).await.unwrap()).unwrap();
    assert_eq!(f, Frame::Bye { reason: "Bad behaviour".into() });
    assert_eq!(task.await.unwrap(), Served::Ended(End::WeBye));
    let (_c2, _t2, reply) = greet(&core, &hello("ann", Some((&secret, 0)))).await;
    assert_eq!(reply, Reply::Refused(Why::UnknownSession));
    assert_eq!(core.send(PlayerKey(1), vec![1]), Err(Error::NoSuchPlayer));
    let seen = events(&rx);
    assert_eq!(seen.last(), Some(&HostEvent::Left { player: PlayerKey(1) }));
}

#[tokio::test]
async fn too_much_unacknowledged_drops_the_player() {
    let (core, rx) = host(4);
    let (c, task, reply) = greet(&core, &hello("ann", None)).await;
    welcome(reply);
    drop(c);
    task.await.unwrap();
    // away: nothing is acknowledged
    for i in 0..crate::session::MAX_UNACKED_MESSAGES {
        core.send(PlayerKey(1), vec![i as u8]).unwrap();
    }
    assert_eq!(core.send(PlayerKey(1), vec![0]), Err(Error::TooMuchUnsent));
    assert_eq!(core.send(PlayerKey(1), vec![0]), Err(Error::NoSuchPlayer));
    let seen = events(&rx);
    assert_eq!(seen.last(), Some(&HostEvent::Left { player: PlayerKey(1) }));

    // and by size
    let (core, _rx) = host(4);
    let (_c, _task, reply) = greet(&core, &hello("ann", None)).await;
    welcome(reply);
    let big = vec![0u8; 4 * 1024 * 1024 - 100];
    let mut sent = 0;
    let err = loop {
        match core.send(PlayerKey(1), big.clone()) {
            Ok(()) => sent += 1,
            Err(e) => break e,
        }
    };
    assert_eq!(err, Error::TooMuchUnsent);
    assert!((15..=17).contains(&sent), "64 MiB of 4 MiB messages: {sent}");
}

// ---- the lossless test: client and host over a connection that is cut again and again ----

/// Copies between the two ends in random small pieces until `budget` bytes went through, then
/// drops both: a cut at an arbitrary place, also in the middle of a frame.
async fn cutting_proxy(a: DuplexStream, b: DuplexStream, mut budget: usize, seed: u64) {
    let (mut ar, mut aw) = tokio::io::split(a);
    let (mut br, mut bw) = tokio::io::split(b);
    let mut rng = Rng::new(seed);
    let mut abuf = vec![0u8; 4096];
    let mut bbuf = vec![0u8; 4096];
    loop {
        let limit = 1 + rng.below(1500) as usize;
        tokio::select! {
            n = ar.read(&mut abuf[..limit]) => {
                let Ok(n) = n else { return };
                if n == 0 { return; }
                let n2 = n.min(budget);
                if bw.write_all(&abuf[..n2]).await.is_err() { return; }
                budget -= n2;
                if budget == 0 { return; }
            }
            n = br.read(&mut bbuf[..limit]) => {
                let Ok(n) = n else { return };
                if n == 0 { return; }
                let n2 = n.min(budget);
                if aw.write_all(&bbuf[..n2]).await.is_err() { return; }
                budget -= n2;
                if budget == 0 { return; }
            }
        }
    }
}

fn flaky_dial(core: Arc<HostCore>, rng: Arc<Mutex<Rng>>, cuts: Arc<std::sync::atomic::AtomicUsize>) -> Dial {
    Box::new(move || {
        let core = core.clone();
        let rng = rng.clone();
        let cuts = cuts.clone();
        Box::pin(async move {
            let (client_end, p1) = duplex(16 * 1024);
            let (p2, host_end) = duplex(16 * 1024);
            let (budget, seed) = {
                let mut g = rng.lock().unwrap();
                // sometimes a cut right in the greeting, mostly later
                let range = if g.below(4) == 0 { 400 } else { 20_000 };
                (50 + g.below(range) as usize, g.next())
            };
            cuts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::spawn(cutting_proxy(p1, p2, budget, seed));
            let core2 = core.clone();
            tokio::spawn(async move {
                let Some(u) = core2.enter() else { return };
                let (r, w) = tokio::io::split(host_end);
                core2
                    .serve(
                        u,
                        Instant::now() + Duration::from_secs(10),
                        r,
                        w,
                        Who { binding: BIND, peer: b"client", path: Arc::new(|| None) },
                    )
                    .await;
            });
            let (r, w) = tokio::io::split(client_end);
            Ok(Dialed {
                r: Box::new(r),
                w: Box::new(w),
                binding: BIND.to_vec(),
                path: Arc::new(|| None),
                close: Box::new(|_| Box::pin(async {})),
            })
        })
    })
}

fn seeds() -> (u64, u64) {
    let first = std::env::var("FORGE_NET_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let runs = std::env::var("FORGE_NET_RUNS").ok().and_then(|s| s.parse().ok()).unwrap_or(3);
    (first, runs)
}

async fn lossless_once(seed: u64) {
    const N: usize = 2000;
    let (core, host_rx) = host(2);
    let (ctx, crx) = mpsc::channel();
    let client =
        Arc::new(ClientCore::new("ann".into(), "v1".into(), Box::new(|b| b.to_vec()), Duration::from_millis(2), ctx));
    let rng = Arc::new(Mutex::new(Rng::new(seed)));
    let cuts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let dial = flaky_dial(core.clone(), rng.clone(), cuts.clone());
    let (first_tx, first_rx) = mpsc::channel();
    let runner = {
        let client = client.clone();
        tokio::spawn(async move { client.run(dial, first_tx, Duration::from_secs(30)).await })
    };
    // the first greeting may itself be cut; join returns when it worked
    tokio::task::spawn_blocking(move || {
        first_rx.recv_timeout(Duration::from_secs(30)).expect("joined").expect("no error")
    })
    .await
    .unwrap();

    let sender_client = {
        let client = client.clone();
        let rng = Arc::new(Mutex::new(Rng::new(seed ^ 1)));
        tokio::spawn(async move {
            for i in 0..N {
                client.send(format!("c{i}").into_bytes()).unwrap();
                let pause = rng.lock().unwrap().below(4);
                if pause == 0 {
                    tokio::time::sleep(Duration::from_micros(300)).await;
                } else if pause == 1 {
                    tokio::task::yield_now().await;
                }
            }
        })
    };
    let sender_host = {
        let core = core.clone();
        let rng = Arc::new(Mutex::new(Rng::new(seed ^ 2)));
        tokio::spawn(async move {
            for i in 0..N {
                core.send(PlayerKey(1), format!("h{i}").into_bytes()).unwrap();
                let pause = rng.lock().unwrap().below(4);
                if pause == 0 {
                    tokio::time::sleep(Duration::from_micros(300)).await;
                } else if pause == 1 {
                    tokio::task::yield_now().await;
                }
            }
        })
    };

    let collect = tokio::task::spawn_blocking(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        let (mut at_host, mut at_client) = (Vec::new(), Vec::new());
        let (mut aways, mut backs) = (0, 0);
        while at_host.len() < N || at_client.len() < N {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                break;
            }
            while let Ok(e) = host_rx.try_recv() {
                match e {
                    HostEvent::Message { bytes, .. } => at_host.push(String::from_utf8(bytes).unwrap()),
                    HostEvent::Away { .. } => aways += 1,
                    HostEvent::Back { .. } => backs += 1,
                    _ => {}
                }
            }
            while let Ok(e) = crx.try_recv() {
                if let ClientEvent::Message(bytes) = e {
                    at_client.push(String::from_utf8(bytes).unwrap());
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        (at_host, at_client, aways, backs)
    });
    let (at_host, at_client, aways, backs) = collect.await.unwrap();
    sender_client.await.unwrap();
    sender_host.await.unwrap();
    let want_c: Vec<String> = (0..N).map(|i| format!("c{i}")).collect();
    let want_h: Vec<String> = (0..N).map(|i| format!("h{i}")).collect();
    assert_eq!(at_host.len(), want_c.len(), "seed {seed}: host got {} of {N}", at_host.len());
    assert!(at_host == want_c, "seed {seed}: the host's messages are not once and in order");
    assert_eq!(at_client.len(), want_h.len(), "seed {seed}: client got {} of {N}", at_client.len());
    assert!(at_client == want_h, "seed {seed}: the client's messages are not once and in order");
    let connections = cuts.load(std::sync::atomic::Ordering::SeqCst);
    assert!(connections >= 5, "seed {seed}: only {connections} connections, the test cut too little");
    eprintln!("seed {seed}: {connections} connections, {aways} away, {backs} back");
    client.leave("done");
    let _ = tokio::time::timeout(Duration::from_secs(5), runner).await;
    core.close();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_lost_or_doubled_over_cut_connections() {
    let (first, runs) = seeds();
    for seed in first..first + runs {
        lossless_once(seed).await;
    }
}

/// A host that was changed to let anybody in still says what it is, and the joiner does not play it.
#[tokio::test]
async fn the_joiner_leaves_a_host_of_another_version() {
    for (says, plays) in [("v1", true), ("v2", false), ("", false)] {
        let (ctx, _crx) = mpsc::channel();
        let client =
            ClientCore::new("ann".into(), "v1".into(), Box::new(|b| b.to_vec()), Duration::from_millis(2), ctx);
        let dial: Dial = Box::new(move || {
            Box::pin(async move {
                let (c, mut h) = duplex(64 * 1024);
                tokio::spawn(async move {
                    let _ = read_frame(&mut h, 4096).await;
                    let welcome = Reply::Welcome { version: says.into(), session: "s".into(), received: 0 };
                    let _ = write_frame(&mut h, &encode_json(&welcome)).await;
                    tokio::time::sleep(Duration::from_secs(5)).await;
                });
                let (r, w) = tokio::io::split(c);
                Ok(Dialed {
                    r: Box::new(r),
                    w: Box::new(w),
                    binding: BIND.to_vec(),
                    path: Arc::new(|| None),
                    close: Box::new(|_| Box::pin(async {})),
                })
            })
        });
        let (first, answer) = mpsc::channel();
        tokio::spawn(async move { client.run(dial, first, Duration::from_secs(5)).await });
        let expect = if plays { Ok(()) } else { Err(Error::OtherVersion { host: says.into(), you: "v1".into() }) };
        let got = loop {
            match answer.try_recv() {
                Err(mpsc::TryRecvError::Empty) => tokio::time::sleep(Duration::from_millis(5)).await,
                got => break got.unwrap(),
            }
        };
        assert_eq!(got, expect, "{says}");
    }
}

#[tokio::test]
async fn client_core_refusals_become_errors() {
    for (version, max, expect) in
        [("v0", 4, Error::OtherVersion { host: "v1".into(), you: "v0".into() }), ("v1", 0, Error::Full)]
    {
        let (core, _rx) = host(max);
        let (ctx, _crx) = mpsc::channel();
        let client =
            ClientCore::new("ann".into(), version.into(), Box::new(|b| b.to_vec()), Duration::from_millis(2), ctx);
        let rng = Arc::new(Mutex::new(Rng::new(1)));
        let _ = rng;
        let dial: Dial = {
            let core = core.clone();
            Box::new(move || {
                let core = core.clone();
                Box::pin(async move {
                    let (c, h) = duplex(64 * 1024);
                    tokio::spawn(async move {
                        let u = core.enter().unwrap();
                        let (r, w) = tokio::io::split(h);
                        core.serve(
                            u,
                            Instant::now() + Duration::from_secs(5),
                            r,
                            w,
                            Who { binding: BIND, peer: b"client", path: Arc::new(|| None) },
                        )
                        .await;
                    });
                    let (r, w) = tokio::io::split(c);
                    Ok(Dialed {
                        r: Box::new(r),
                        w: Box::new(w),
                        binding: BIND.to_vec(),
                        path: Arc::new(|| None),
                        close: Box::new(|_| Box::pin(async {})),
                    })
                })
            })
        };
        let (tx, rx) = mpsc::channel();
        client.run(dial, tx, Duration::from_secs(5)).await;
        assert_eq!(rx.recv().unwrap(), Err(expect.clone()));
        assert!(!expect.to_string().is_empty());
    }
}

/// A dial to whichever host is there now.
fn dial_to(now: Arc<Mutex<Arc<HostCore>>>) -> Dial {
    Box::new(move || {
        let core = now.lock().unwrap().clone();
        Box::pin(async move {
            let (c, h) = duplex(64 * 1024);
            tokio::spawn(async move {
                let u = core.enter().unwrap();
                let (r, w) = tokio::io::split(h);
                let who = Who { binding: BIND, peer: b"client", path: Arc::new(|| None) };
                core.serve(u, Instant::now() + Duration::from_secs(5), r, w, who).await;
            });
            let (r, w) = tokio::io::split(c);
            Ok(Dialed {
                r: Box::new(r),
                w: Box::new(w),
                binding: BIND.to_vec(),
                path: Arc::new(|| None),
                close: Box::new(|_| Box::pin(async {})),
            })
        })
    })
}

fn next<T>(rx: &Receiver<T>) -> T {
    rx.recv_timeout(Duration::from_secs(5)).expect("an event")
}

/// A host that was started again does not know the client. With an opening message the client comes in anew and says
/// that first; without one that is the end, as before. A host that never comes back to know it ends it too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restarted_host_is_joined_anew() {
    for (opening, rejoin_for) in [(true, 5000), (false, 5000), (true, 200)] {
        let (first, first_rx) = host(4);
        let (second, second_rx) = if rejoin_for < 1000 { host(0) } else { host(4) };
        let now = Arc::new(Mutex::new(first.clone()));
        let (ctx, crx) = mpsc::channel();
        let client =
            ClientCore::new("ann".into(), "v1".into(), Box::new(|b| b.to_vec()), Duration::from_millis(5), ctx);
        let client = Arc::new(client.rejoining_for(Duration::from_millis(rejoin_for)));
        let (tx, ready) = mpsc::channel();
        let running = {
            let (client, dial) = (client.clone(), dial_to(now.clone()));
            tokio::spawn(async move { client.run(dial, tx, Duration::from_secs(5)).await })
        };
        tokio::task::block_in_place(|| {
            next(&ready).unwrap();
            if opening {
                client.set_opening(Some(b"it is me".to_vec()));
            }
            client.send(b"before".to_vec()).unwrap();
            assert!(matches!(next(&first_rx), HostEvent::Joined { .. }));
            assert!(matches!(next(&first_rx), HostEvent::Message { .. }));
            // the first host is gone without a goodbye; the second knows no session
            *now.lock().unwrap() = second.clone();
            first.cut(PlayerKey(1));
            assert_eq!(next(&crx), ClientEvent::Away);
            if !opening {
                assert_eq!(next(&crx), ClientEvent::Closed(Error::UnknownSession.to_string()));
            } else if rejoin_for < 1000 {
                // (the second host has no room, which says so: that ends it at once)
                assert!(matches!(next(&crx), ClientEvent::Closed(_)));
            } else {
                assert_eq!(next(&crx), ClientEvent::Back);
                client.send(b"after".to_vec()).unwrap();
                assert!(matches!(next(&second_rx), HostEvent::Joined { .. }));
                for want in [&b"it is me"[..], b"after"] {
                    let got = next(&second_rx);
                    assert!(matches!(&got, HostEvent::Message { bytes, .. } if bytes == want), "{got:?}");
                }
                second.send(PlayerKey(1), b"hello again".to_vec()).unwrap();
                assert_eq!(next(&crx), ClientEvent::Message(b"hello again".to_vec()));
            }
        });
        client.leave("done");
        let _ = tokio::time::timeout(Duration::from_secs(5), running).await;
    }
}
