//! Games over the internet, run in memory with bots: no network, no window.

mod support;

use forge_app::formats::Kind;
use support::*;

#[test]
fn two_bots_play_a_duel() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let (reports, _server) = play(&world, config(Kind::Duel, 2, &[], 1, None), &["Ann", "Bo"], 1, |_, _| {}, |_, _| {});
    for r in &reports {
        eprintln!("{r:?}");
        assert_eq!(r.ended, "the match is over", "{r:?}");
        assert!(r.questions > 10 && !r.overs.is_empty());
    }
}

use forge_app::online::client::Event;
use forge_app::online::proto::ToHost;
use forge_app::seat::Reply;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// A board without the numbers of cards, which are made new for every game.
fn plain(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let card = m.contains_key("img") || m.contains_key("hidden");
            let mut out = serde_json::Map::new();
            for (k, x) in m {
                let number = matches!(
                    k.as_str(),
                    "attached_to"
                        | "blocked_by"
                        | "blocking"
                        | "used"
                        | "tapped"
                        | "attackers"
                        | "blocker"
                        | "from"
                        | "to"
                ) || (k == "card" && x.is_number())
                    || (k == "id" && card);
                if !number {
                    out.insert(k.clone(), plain(x));
                }
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(plain).collect()),
        other => other.clone(),
    }
}

fn keyed(world: &Arc<forge_app::world::World>, key: [u8; 32]) -> Vec<Value> {
    let mut cfg = config(Kind::Duel, 2, &[], 1, None);
    cfg.key = Some(key);
    let rig = Rig::new(world, cfg, &["Ann", "Bo"]);
    let reports = finish(rig.bots(5, |_, _| {}));
    reports.iter().map(|r| plain(r.overs.last().expect("an end"))).collect()
}

#[test]
fn the_same_game_is_the_same_for_everybody() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let key = [9u8; 32];
    let (a, b) = (keyed(&world, key), keyed(&world, key));
    assert_eq!(a, b, "the same key and the same answers give the same final boards");
    // and a different key is another game
    assert_ne!(a, keyed(&world, [10u8; 32]));
}

#[test]
fn answers_that_are_stale_doubled_foreign_malformed_huge_or_nonsense_do_no_harm() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let rig = Rig::new(&world, config(Kind::Duel, 2, &[], 1, None), &["Ann"]);
    let handles = rig.bots(2, |_, _| {});
    let hostile = raw(&rig.server, "Mallory");
    let deck = deck_text(&world, Kind::Duel, 777);
    hostile.client.deck(&deck);
    hostile.client.ready(true);
    let mut answered = 0u32;
    let mut brain = forge_app::online::robot::Brain::new(3);
    let mut seen_q = 0;
    let end = std::time::Instant::now() + Duration::from_secs(120);
    while std::time::Instant::now() < end {
        let Ok(ev) = hostile.events.recv_timeout(Duration::from_secs(5)) else { break };
        match ev {
            Event::Ask(ask) => {
                let q = ask["q"].as_u64().unwrap();
                if q == seen_q {
                    continue;
                }
                seen_q = q;
                let c = &hostile.client;
                // an answer to a question that was not asked, and to one that was before
                c.answer(q + 5, Reply::Pick(vec![0]));
                c.answer(q.saturating_sub(1), Reply::Pick(vec![0]));
                // nonsense
                c.answer(q, Reply::Pick(vec![usize::MAX]));
                c.answer(q, Reply::Pick(vec![0, 0, 0]));
                c.answer(q, Reply::Pick(vec![999_999]));
                c.answer(q, Reply::Pick((0..100_000).collect()));
                c.answer(q, Reply::Blocks(vec![(0, 1), (u32::MAX, 7), (4_000_000_000, 4_000_000_001)]));
                c.send(&ToHost::Stop { whose: 99, step: 99, on: true });
                // not a message of ours, and a huge one
                hostile_bytes(&hostile, b"{\"t\":\"nonsense\"}");
                hostile_bytes(&hostile, b"not json at all");
                hostile_bytes(&hostile, &vec![b'x'; 3 << 20]);
                // the real answer, twice
                let reply = brain.answer(&ask);
                c.answer(q, reply.clone());
                c.answer(q, reply);
                answered += 1;
            }
            Event::Gone(why) => {
                eprintln!("dropped: {why}");
                break;
            }
            Event::Room(r) if r.phase == "over" => break,
            _ => {}
        }
    }
    // the other person is not hurt by it, and the host is still there
    let reports = finish(handles);
    eprintln!("{answered} hostile rounds; {:?}", reports[0].ended);
    assert!(answered > 0);
    // the honest bot either finished the match, or the host ended it because the hostile one had to go: not a hang
    assert!(
        reports[0].ended == "the match is over"
            || reports[0].ended.starts_with("closed")
            || reports[0].ended.starts_with("gone"),
        "{:?}",
        reports[0].ended
    );
}

fn hostile_bytes(r: &Raw, bytes: &[u8]) {
    use forge_app::online::net::Link;
    r.link.send(bytes);
}

fn all_finished(reports: &[forge_app::online::bot::Report]) {
    for r in reports {
        assert!(
            r.ended == "the match is over" || r.ended.starts_with("gone"),
            "{} ended: {} after {} questions",
            r.name,
            r.ended,
            r.questions
        );
    }
}

#[test]
fn a_connection_cut_at_random_moments_loses_nothing() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    for (kind, names) in [(Kind::Duel, vec!["Ann", "Bo"]), (Kind::Commander, vec!["Ann", "Bo", "Cy", "Di"])] {
        let rig = Rig::new(&world, config(kind, names.len(), &[], 3, None), &names);
        let reports = finish(rig.bots(11, |i, o| {
            if i == 0 || i == 2 {
                o.cut_every = Some(Duration::from_millis(15 + 10 * i as u64));
            }
        }));
        all_finished(&reports);
        assert!(reports[0].cuts > 0, "it was cut {} times", reports[0].cuts);
        // the others heard of it
        assert!(reports[1].watches > 0);
    }
}

#[test]
fn giving_up_ends_the_game_for_that_person_only() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    // a duel: the other wins
    let rig = Rig::new(&world, config(Kind::Duel, 2, &[], 1, None), &["Ann", "Bo"]);
    let reports = finish(rig.bots(21, |i, o| {
        if i == 0 {
            o.concede_after = Some(15);
        }
    }));
    all_finished(&reports);
    assert_eq!(reports[1].overs.last().unwrap()["won"], json!(true), "{:?}", reports[1].overs.last());
    assert_eq!(reports[0].overs.last().unwrap()["won"], json!(false));
    // four at the table: one gives up early, another later; the game goes on to a winner
    let rig = Rig::new(&world, config(Kind::Commander, 4, &[], 1, None), &["Ann", "Bo", "Cy", "Di"]);
    let reports = finish(rig.bots(22, |i, o| {
        o.concede_after = [Some(10), None, Some(40), None][i];
    }));
    all_finished(&reports);
    let won: Vec<bool> = reports.iter().map(|r| r.overs.last().unwrap()["won"] == json!(true)).collect();
    assert_eq!(won.iter().filter(|w| **w).count(), 1, "{won:?}");
    assert!(!won[0] && !won[2], "{won:?}");
}

#[test]
fn the_computer_plays_on_for_somebody_who_is_away_and_they_come_back() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let rig = Rig::new(&world, config(Kind::Duel, 2, &[], 1, None), &["Ann", "Bo"]);
    let seen = shared((0u32, 0u32, 0u32));
    let counts = Arc::clone(&seen);
    let handles = rig.bots(31, move |i, o| {
        if i == 1 {
            let counts = Arc::clone(&counts);
            o.watch = Some(Box::new(move |ev, _| {
                let mut c = counts.lock().unwrap();
                match ev {
                    Event::Ask(_) => c.0 += 1,
                    Event::Watch(w) if w["away"].as_array().is_some_and(|a| !a.is_empty()) => c.1 += 1,
                    Event::Watch(_) => c.2 += 1,
                    _ => {}
                }
            }));
        }
    });
    // let them play a while, then cut Ann for good measure and have the computer play for her
    while seen.lock().unwrap().0 < 12 {
        std::thread::sleep(Duration::from_millis(50));
    }
    rig.links[0].cut_now();
    assert!(rig.server.lock().computer_plays_for("Ann", true));
    let before = seen.lock().unwrap().0;
    let end = std::time::Instant::now() + Duration::from_secs(40);
    while {
        let c = *seen.lock().unwrap();
        (c.0 < before + 8 || c.1 == 0) && std::time::Instant::now() < end
    } {
        std::thread::sleep(Duration::from_millis(50));
    }
    let (asks, away, _) = *seen.lock().unwrap();
    assert!(asks >= before + 8, "the game went on without her: {before} -> {asks}");
    assert!(away > 0, "Bo was told that Ann is away: asks {asks}, away {away}, others {}", seen.lock().unwrap().2);
    rig.links[0].restore();
    let reports = finish(handles);
    all_finished(&reports);
    // she is back, and plays for herself from the next question
    assert!(reports[0].questions > 12);
}

#[test]
fn a_person_who_leaves_for_good_gives_up_their_seat() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let rig = Rig::new(&world, config(Kind::Commander, 4, &[], 1, None), &["Ann", "Bo", "Cy", "Di"]);
    let leaver = Arc::clone(&rig.links[3]);
    let handles = rig.bots(41, |_, _| {});
    std::thread::sleep(Duration::from_secs(12));
    use forge_app::online::net::Link;
    leaver.leave();
    let reports = finish(handles);
    for r in &reports[..3] {
        assert_eq!(r.ended, "the match is over", "{r:?}");
    }
}

#[test]
fn names_are_fit_for_the_table() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let rig = Rig::new(&world, config(Kind::FreeForAll, 4, &[], 1, None), &[]);
    let long = "x".repeat(10_000);
    let names = ["Ann", "Ann", "You", "", long.as_str()];
    let got: Vec<Option<String>> = names
        .iter()
        .map(|n| {
            let r = raw(&rig.server, n);
            r.wait(|ev| match ev {
                Event::Welcome { name } => Some(name.clone()),
                Event::Gone(_) => Some(String::new()),
                _ => None,
            })
        })
        .collect();
    let got: Vec<String> = got.into_iter().map(|n| n.expect("a welcome")).collect();
    assert_eq!(&got[..4], ["Ann", "Ann 2", "Player", "Player 2"]);
    // the fifth does not fit in a room of four
    assert_eq!(got[4], "");
    let again = raw(&rig.server, "ann");
    assert!(again.wait(|ev| matches!(ev, Event::Gone(_)).then_some(())).is_some());
}

#[test]
fn a_long_name_is_cut() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let rig = Rig::new(&world, config(Kind::Duel, 2, &[], 1, None), &[]);
    let long = "x".repeat(10_000);
    let r = raw(&rig.server, &long);
    let name = r.wait(|ev| if let Event::Welcome { name } = ev { Some(name.clone()) } else { None }).unwrap();
    assert_eq!(name.chars().count(), 24);
}

#[test]
fn decks_that_are_not_fit_are_refused_in_the_words_of_the_world() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let rig = Rig::new(&world, config(Kind::Duel, 2, &[], 1, None), &[]);
    let r = raw(&rig.server, "Ann");
    let verdict = |text: &str| {
        r.client.deck(text);
        r.wait(|ev| {
            if let Event::Verdict { ok, short, long } = ev { Some((*ok, short.clone(), long.clone())) } else { None }
        })
        .expect("a verdict")
    };
    // a good one
    std::thread::sleep(Duration::from_millis(300));
    assert!(verdict(&deck_text(&world, Kind::Duel, 3)).0);
    // too few cards: the words are the world's
    std::thread::sleep(Duration::from_millis(300));
    let few = "[Main]\n4 Island\n";
    let (ok, short, long) = verdict(few);
    let deck = forge_app::decks::Deck::parse(few, "Deck");
    let expect = world.problem(Kind::Duel, None, &deck).expect("a problem");
    assert!(!ok);
    assert_eq!((short.unwrap(), long.unwrap()), expect);
    // cards that do not exist
    std::thread::sleep(Duration::from_millis(300));
    let (ok, short, _) = verdict("[Main]\n60 Nonexistent Card Of Nowhere\n");
    assert!(!ok && short.is_some());
    // 100,000 cards in one line
    std::thread::sleep(Duration::from_millis(300));
    let (ok, short, _) = verdict("[Main]\n100000 Island\n");
    assert!(!ok);
    assert_eq!(short.unwrap(), "Too many cards");
    // nothing but text, 5 MB of it: no verdict, and the person is not trusted for long
    std::thread::sleep(Duration::from_millis(300));
    r.client.deck(&"4 Island\n".repeat(600_000));
    std::thread::sleep(Duration::from_millis(300));
    let text = "x".repeat(MB);
    r.client.deck(&text);
    // the room is still there and still answers
    std::thread::sleep(Duration::from_millis(300));
    assert!(verdict(&deck_text(&world, Kind::Duel, 4)).0);
}

const MB: usize = 5 << 20;

#[test]
fn closing_a_room_tells_everybody_and_leaves_nothing_behind() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let Rig { server, .. } = Rig::new(&world, config(Kind::Duel, 2, &[], 1, None), &[]);
    let people = [raw(&server, "Ann"), raw(&server, "Bo")];
    for (i, r) in people.iter().enumerate() {
        r.client.deck(&deck_text(&world, Kind::Duel, 50 + i as i64));
        r.client.ready(true);
    }
    // in the middle of a game
    let asked = people[0].wait(|ev| matches!(ev, Event::Ask(_) | Event::Watch(_)).then_some(()));
    assert!(asked.is_some());
    let (room, gateway) = (Arc::downgrade(&server.room), Arc::downgrade(&server.gateway));
    drop(server);
    for r in &people {
        assert!(r.wait(|ev| matches!(ev, Event::Gone(_)).then_some(())).is_some());
    }
    // the game's thread sees it within a moment; the gateway holds the connection of a room on the internet
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while gateway.strong_count() > 0 && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!((room.strong_count(), gateway.strong_count()), (0, 0));
}

#[test]
fn too_many_messages_that_cannot_be_used_drop_a_person() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let rig = Rig::new(&world, config(Kind::Duel, 2, &[], 1, None), &[]);
    let r = raw(&rig.server, "Mallory");
    for _ in 0..80 {
        r.client.send(&ToHost::Stop { whose: 99, step: 99, on: true });
    }
    assert!(r.wait(|ev| matches!(ev, Event::Gone(_) | Event::Closed(_)).then_some(())).is_some());
}

#[test]
fn a_duel_over_forge_net_on_this_computer() {
    use forge_app::online::bot;
    use forge_app::online::client::version;
    use forge_app::online::net::Link;
    use forge_app::online::room::Server;
    let Some(world) = world() else { return eprintln!("no cards here") };
    let opts = |name: &str, direct: Vec<std::net::SocketAddr>| forge_net::Options {
        version: version(),
        name: name.to_owned(),
        players: 2,
        relay: forge_net::RelayMode::Off,
        lookup: false,
        direct,
        ..forge_net::Options::default()
    };
    let host = forge_net::Host::open(opts("Host", Vec::new())).expect("a host");
    let (code, addrs) = (host.code().clone(), host.local_addrs().to_vec());
    let server =
        Server::start(Arc::clone(&world), Some(host), config(Kind::Duel, 2, &[], 3, None), None).expect("a room");
    server.lock().auto = true;
    let handles: Vec<_> = ["Ann", "Bo"]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let client = forge_net::Client::join(&code, opts(name, addrs.clone())).expect("joined");
            let link: Arc<dyn Link> = Arc::new(std::sync::Mutex::new(Some(client)));
            let mut o = bot::Options::new(name, &deck_text(&world, Kind::Duel, 90 + i as i64), 60 + i as u64);
            o.patience = Duration::from_secs(90);
            if i == 0 {
                o.cut_every = Some(Duration::from_millis(50));
            }
            std::thread::spawn(move || bot::run(link, o))
        })
        .collect();
    let reports = finish(handles);
    all_finished(&reports);
    assert!(reports[0].cuts > 0);
}

/// Writes decks that the room takes, for trying the host and the robot as programs: `DECK_DIR=dir cargo test --test
/// online -- --ignored write_decks`.
#[test]
#[ignore]
fn write_decks() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let Ok(dir) = std::env::var("DECK_DIR") else { return eprintln!("DECK_DIR names where the decks go") };
    for i in 0..4 {
        std::fs::write(format!("{dir}/duel{i}.dck"), deck_text(&world, Kind::Duel, 200 + i)).unwrap();
        std::fs::write(format!("{dir}/commander{i}.dck"), deck_text(&world, Kind::Commander, 300 + i)).unwrap();
    }
}
