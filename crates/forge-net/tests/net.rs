//! Tests with real iroh endpoints on this machine: no relay, no lookup, direct addresses on 127.0.0.1.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use forge_net::{Client, ClientEvent, Code, Error, Host, HostEvent, Options, PathKind, PlayerKey, RelayMode};

fn host_options(players: usize) -> Options {
    Options {
        version: "1.0".into(),
        name: "host".into(),
        players,
        relay: RelayMode::Off,
        lookup: false,
        ..Options::default()
    }
}

fn join_options(host: &Host, name: &str) -> Options {
    Options {
        version: "1.0".into(),
        name: name.into(),
        relay: RelayMode::Off,
        lookup: false,
        direct: host.local_addrs().to_vec(),
        connect_timeout: Duration::from_secs(10),
        reconnect_pause: Duration::from_millis(20),
        ..Options::default()
    }
}

fn wait_host(host: &Host, want: impl Fn(&HostEvent) -> bool) -> HostEvent {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if let Some(e) = host.next(Duration::from_millis(100))
            && want(&e)
        {
            return e;
        }
    }
    panic!("the event never came");
}

fn wait_client(client: &Client, want: impl Fn(&ClientEvent) -> bool) -> ClientEvent {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if let Some(e) = client.next(Duration::from_millis(100))
            && want(&e)
        {
            return e;
        }
    }
    panic!("the event never came");
}

#[test]
fn join_talk_and_leave() {
    let host = Host::open(host_options(2)).unwrap();
    let client = Client::join(host.code(), join_options(&host, "  Ann\u{7} ")).unwrap();
    let HostEvent::Joined { player, name } = wait_host(&host, |e| matches!(e, HostEvent::Joined { .. })) else {
        unreachable!()
    };
    assert_eq!(name, "Ann");
    client.send(b"hello").unwrap();
    let HostEvent::Message { bytes, .. } = wait_host(&host, |e| matches!(e, HostEvent::Message { .. })) else {
        unreachable!()
    };
    assert_eq!(bytes, b"hello");
    host.send(player, b"world").unwrap();
    assert_eq!(wait_client(&client, |e| matches!(e, ClientEvent::Message(_))), ClientEvent::Message(b"world".to_vec()));
    let path = client.path().expect("a path while connected");
    assert_eq!(path.kind, PathKind::Direct);
    assert_eq!(host.path(player).unwrap().kind, PathKind::Direct);
    client.leave();
    assert_eq!(wait_host(&host, |e| matches!(e, HostEvent::Left { .. })), HostEvent::Left { player });
}

#[test]
fn the_same_code_after_a_restart_is_the_same_game() {
    let first = Host::open(host_options(2)).unwrap();
    let code = first.code().clone();
    first.close();
    let mut opts = host_options(2);
    opts.code = Some(code.clone());
    let again = Host::open(opts).unwrap();
    assert_eq!(again.code(), &code);
    let client = Client::join(&code, join_options(&again, "Ann")).unwrap();
    wait_host(&again, |e| matches!(e, HostEvent::Joined { .. }));
    client.leave();
}

#[test]
fn a_wrong_code_finds_nobody() {
    let host = Host::open(host_options(2)).unwrap();
    let mut opts = join_options(&host, "Ann");
    opts.connect_timeout = Duration::from_secs(2);
    let other = Code::generate();
    let started = Instant::now();
    let e = Client::join(&other, opts).err().unwrap();
    assert_eq!(e, Error::NobodyHosting);
    assert_eq!(e.to_string(), "Nobody is hosting with that code.");
    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(host.try_next().is_none(), "the host noticed nothing");
}

#[test]
fn refusals_read_well() {
    let host = Host::open(host_options(1)).unwrap();
    let mut other = join_options(&host, "Bob");
    other.version = "2.0".into();
    let e = Client::join(host.code(), other).err().unwrap();
    assert_eq!(e, Error::OtherVersion { host: "1.0".into(), you: "2.0".into() });
    assert!(e.to_string().contains("1.0") && e.to_string().contains("2.0"));

    let ann = Client::join(host.code(), join_options(&host, "Ann")).unwrap();
    let e = Client::join(host.code(), join_options(&host, "Bob")).err().unwrap();
    assert_eq!(e, Error::Full);
    drop(ann);
}

#[test]
fn the_host_closes_the_game() {
    let host = Host::open(host_options(2)).unwrap();
    let client = Client::join(host.code(), join_options(&host, "Ann")).unwrap();
    let HostEvent::Joined { player, .. } = wait_host(&host, |e| matches!(e, HostEvent::Joined { .. })) else {
        unreachable!()
    };
    host.drop_player(player, "You were removed.");
    assert_eq!(
        wait_client(&client, |e| matches!(e, ClientEvent::Closed(_))),
        ClientEvent::Closed("You were removed.".into())
    );
    assert_eq!(client.send(b"x"), Err(Error::Ended));

    let other = Client::join(host.code(), join_options(&host, "Bob")).unwrap();
    host.close();
    assert_eq!(
        wait_client(&other, |e| matches!(e, ClientEvent::Closed(_))),
        ClientEvent::Closed("The host closed the game.".into())
    );
}

/// 2,000 numbered messages each way while the connection is cut again and again.
#[test]
fn nothing_lost_or_doubled_over_real_cuts() {
    const N: usize = 2000;
    let seed: u64 = std::env::var("FORGE_NET_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(7);
    let host = Arc::new(Host::open(host_options(2)).unwrap());
    let client = Arc::new(Client::join(host.code(), join_options(&host, "Ann")).unwrap());
    let HostEvent::Joined { player, .. } = wait_host(&host, |e| matches!(e, HostEvent::Joined { .. })) else {
        unreachable!()
    };

    let done = Arc::new(AtomicBool::new(false));
    let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = move |n: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng % n
    };
    let cutter = {
        let (host, client, done) = (host.clone(), client.clone(), done.clone());
        let pauses: Vec<(u64, bool)> = (0..2000).map(|_| (3 + next(40), next(2) == 0)).collect();
        std::thread::spawn(move || {
            let mut cuts = 0;
            for (ms, by_host) in pauses {
                if done.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(ms));
                if by_host {
                    host.cut(player)
                } else {
                    client.cut()
                }
                cuts += 1;
            }
            cuts
        })
    };
    let sender = |tx: Box<dyn Fn(Vec<u8>) + Send>, tag: &'static str| {
        std::thread::spawn(move || {
            for i in 0..N {
                tx(format!("{tag}{i}").into_bytes());
                if i % 10 == 0 {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        })
    };
    let s1 = {
        let c = client.clone();
        sender(Box::new(move |b| c.send(&b).unwrap()), "c")
    };
    let s2 = {
        let h = host.clone();
        sender(Box::new(move |b| h.send(player, &b).unwrap()), "h")
    };

    let (mut at_host, mut at_client) = (Vec::new(), Vec::new());
    let end = Instant::now() + Duration::from_secs(90);
    while (at_host.len() < N || at_client.len() < N) && Instant::now() < end {
        if let Some(HostEvent::Message { bytes, .. }) = host.next(Duration::from_millis(5)) {
            at_host.push(String::from_utf8(bytes).unwrap());
        }
        while let Some(e) = client.try_next() {
            if let ClientEvent::Message(b) = e {
                at_client.push(String::from_utf8(b).unwrap());
            }
        }
    }
    s1.join().unwrap();
    s2.join().unwrap();
    done.store(true, Ordering::SeqCst);
    let cuts = cutter.join().unwrap();
    let want = |tag: &str| (0..N).map(|i| format!("{tag}{i}")).collect::<Vec<_>>();
    assert_eq!(at_host.len(), N, "seed {seed}: host got {} after {cuts} cuts", at_host.len());
    assert!(at_host == want("c"), "seed {seed}: host's messages out of order or doubled");
    assert_eq!(at_client.len(), N, "seed {seed}: client got {}", at_client.len());
    assert!(at_client == want("h"), "seed {seed}: client's messages out of order or doubled");
    assert!(cuts >= 5, "only {cuts} cuts");
    eprintln!("seed {seed}: {cuts} cuts");
}

/// Dropping one side while the other keeps sending must not hang or panic.
#[test]
fn dropping_while_the_other_side_sends() {
    for drop_host in [false, true] {
        let host = Arc::new(Host::open(host_options(2)).unwrap());
        let client = Arc::new(Client::join(host.code(), join_options(&host, "Ann")).unwrap());
        let HostEvent::Joined { player, .. } = wait_host(&host, |e| matches!(e, HostEvent::Joined { .. })) else {
            unreachable!()
        };
        let stop = Arc::new(AtomicBool::new(false));
        let spam = |f: Box<dyn Fn() -> bool + Send>| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) && f() {
                    std::thread::sleep(Duration::from_micros(200));
                }
            })
        };
        let t1 = {
            let c = client.clone();
            spam(Box::new(move || c.send(&[1u8; 2000]).is_ok()))
        };
        let t2 = {
            let h = host.clone();
            spam(Box::new(move || h.send(player, &[2u8; 2000]).is_ok()))
        };
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        if drop_host {
            // the spammer holds a clone of the Arc: stop it first, then drop the last one
            stop.store(true, Ordering::SeqCst);
            t2.join().unwrap();
            t1.join().unwrap();
            drop(host);
            assert!(started.elapsed() < Duration::from_secs(4));
            drop(client);
        } else {
            stop.store(true, Ordering::SeqCst);
            t1.join().unwrap();
            t2.join().unwrap();
            drop(client);
            assert!(started.elapsed() < Duration::from_secs(4));
            drop(host);
        }
        assert!(started.elapsed() < Duration::from_secs(6));
    }
}

/// Dropping from inside a tokio runtime must not panic.
#[tokio::test]
async fn dropping_inside_a_runtime() {
    let host = Host::open(host_options(2)).unwrap();
    let client = Client::join(host.code(), join_options(&host, "Ann")).unwrap();
    drop(client);
    drop(host);
}

#[test]
fn too_big_messages_are_refused_locally() {
    let host = Host::open(host_options(2)).unwrap();
    let client = Client::join(host.code(), join_options(&host, "Ann")).unwrap();
    assert_eq!(client.send(&vec![0u8; 5 * 1024 * 1024]), Err(Error::TooBig));
    assert_eq!(host.send(PlayerKey(99), b"x"), Err(Error::NoSuchPlayer));
}
