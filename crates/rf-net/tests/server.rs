//! A server with real iroh endpoints on this machine: no relay, no lookup, direct addresses on 127.0.0.1.

use std::time::{Duration, Instant};

use rf_net::{
    Client, ClientEvent, Code, Error, Host, HostEvent, Options, PlayerKey, RelayMode, ServerEndpoint, ServerOptions,
};

fn server(port: Option<u16>) -> ServerEndpoint {
    ServerEndpoint::open(ServerOptions {
        key: [5; 32],
        version: "1.0".into(),
        password: "open sesame".into(),
        relay: RelayMode::Off,
        lookup: false,
        port,
        wait: false,
    })
    .unwrap()
}

fn options(server: &ServerEndpoint) -> Options {
    Options {
        version: "1.0".into(),
        name: "Ann".into(),
        relay: RelayMode::Off,
        lookup: false,
        direct: server.local_addrs().to_vec(),
        connect_timeout: Duration::from_secs(10),
        reconnect_pause: Duration::from_millis(50),
        ..Options::default()
    }
}

fn message(host: &Host) -> (PlayerKey, Vec<u8>) {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if let Some(HostEvent::Message { player, bytes }) = host.next(Duration::from_millis(100)) {
            return (player, bytes);
        }
    }
    panic!("no message");
}

fn event(client: &Client) -> ClientEvent {
    client.next(Duration::from_secs(30)).expect("an event")
}

#[test]
fn the_desk_and_two_tables_are_apart() {
    let s = server(None);
    let desk = s.desk(4).unwrap();
    let (a, b) = (Code::generate(), Code::generate());
    let first = s.table(a.clone(), 4).unwrap();
    let second = s.table(b.clone(), 4).unwrap();
    assert!(s.table(a.clone(), 4).is_err(), "one door per code");

    let at_desk = Client::join_desk(s.id(), "open sesame", options(&s)).unwrap();
    let at_first = Client::join_table(s.id(), &a, options(&s)).unwrap();
    let at_second = Client::join_table(s.id(), &b, options(&s)).unwrap();
    at_desk.send(b"desk").unwrap();
    at_first.send(b"first").unwrap();
    at_second.send(b"second").unwrap();
    assert_eq!(message(&desk).1, b"desk");
    assert_eq!(message(&first).1, b"first");
    let (player, bytes) = message(&second);
    assert_eq!(bytes, b"second");
    second.send(player, b"back").unwrap();
    assert_eq!(event(&at_second), ClientEvent::Message(b"back".to_vec()));

    // a table that is closed says goodbye to its own people, and is not found again
    drop(second);
    assert!(matches!(event(&at_second), ClientEvent::Closed(_)));
    let began = Instant::now();
    assert_eq!(Client::join_table(s.id(), &b, options(&s)).err(), Some(Error::Denied));
    assert!(began.elapsed() >= Duration::from_secs(2));
    at_first.send(b"still").unwrap();
    assert_eq!(message(&first).1, b"still");
}

#[test]
fn wrong_password_wrong_code_and_wrong_version() {
    let s = server(None);
    let _desk = s.desk(4).unwrap();
    let code = Code::generate();
    let _table = s.table(code.clone(), 4).unwrap();
    let began = Instant::now();
    assert_eq!(Client::join_desk(s.id(), "sesame", options(&s)).err(), Some(Error::Denied));
    assert_eq!(Client::join_table(s.id(), &Code::generate(), options(&s)).err(), Some(Error::Denied));
    assert!(began.elapsed() >= Duration::from_secs(4));
    let mut old = options(&s);
    old.version = "0.9".into();
    assert!(matches!(Client::join_table(s.id(), &code, old).err(), Some(Error::OtherVersion { .. })));
    // another server with another key is not this one, whatever the code
    let other = rf_net::ServerId(*iroh::SecretKey::from_bytes(&[6; 32]).public().as_bytes());
    let mut opts = options(&s);
    opts.connect_timeout = Duration::from_secs(2);
    assert_eq!(Client::join_table(other, &code, opts).err(), Some(Error::NobodyHosting));
}

/// The server is stopped and started again with the same key and table: the client is back by itself.
#[test]
fn a_restarted_server_is_found_again() {
    let s = server(None);
    let port = s.local_addrs()[0].port();
    let code = Code::generate();
    let table = s.table(code.clone(), 4).unwrap();
    let client = Client::join_table(s.id(), &code, options(&s)).unwrap();
    client.set_opening(b"it is me");
    client.send(b"before").unwrap();
    assert_eq!(message(&table).1, b"before");
    s.shutdown();
    drop(table);
    drop(s);
    assert_eq!(event(&client), ClientEvent::Away);

    let s = server(Some(port));
    // the table comes a moment after the server, as when it is read from disk
    std::thread::sleep(Duration::from_secs(3));
    let table = s.table(code, 4).unwrap();
    assert_eq!(message(&table).1, b"it is me");
    assert_eq!(event(&client), ClientEvent::Back);
    client.send(b"after").unwrap();
    assert_eq!(message(&table).1, b"after");
}
