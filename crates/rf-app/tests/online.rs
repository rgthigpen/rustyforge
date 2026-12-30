//! Games over the internet, run in memory with bots: no network, no window.

mod support;

use rf_app::formats::Kind;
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

use rf_app::decks::Deck;
use rf_app::online::client::{Client, Event};
use rf_app::online::deal::Terms;
use rf_app::online::net::Link;
use rf_app::online::proto::{ToClient, ToHost};
use rf_app::online::room::{Server, same_token};
use rf_app::online::witness::Checked;
use rf_app::seat::Reply;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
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

fn keyed(world: &Arc<rf_app::world::World>, key: [u8; 32]) -> Vec<Value> {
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
    let mut brain = rf_app::online::robot::Brain::new(3);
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
    use rf_app::online::net::Link;
    r.link.send(bytes);
}

fn all_finished(reports: &[rf_app::online::bot::Report]) {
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

/// A room in memory with these people, and a count of the questions that each is asked.
fn counted(
    rig: &Rig,
    seed: i64,
    cut: &[usize],
) -> (Vec<std::thread::JoinHandle<rf_app::online::bot::Report>>, Vec<Arc<std::sync::atomic::AtomicU32>>) {
    use std::sync::atomic::{AtomicU32, Ordering};
    let counts: Vec<Arc<AtomicU32>> = rig.links.iter().map(|_| Arc::new(AtomicU32::new(0))).collect();
    let _ = cut;
    let handles = rig.bots(seed, |i, o| {
        let c = Arc::clone(&counts[i]);
        o.watch = Some(Box::new(move |ev, _| {
            if matches!(ev, Event::Ask(_)) {
                c.fetch_add(1, Ordering::SeqCst);
            }
        }));
    });
    (handles, counts)
}

fn count(c: &Arc<std::sync::atomic::AtomicU32>) -> u32 {
    c.load(std::sync::atomic::Ordering::SeqCst)
}

fn wait_for(secs: u64, ok: impl Fn() -> bool) -> bool {
    let end = std::time::Instant::now() + Duration::from_secs(secs);
    while std::time::Instant::now() < end {
        if ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    false
}

#[test]
fn somebody_who_is_away_keeps_the_game_waiting_and_plays_on_when_back() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let rig = Rig::new(&world, config(Kind::Duel, 2, &[], 1, None), &["Ann", "Bo"]);
    let seen = shared(0u32);
    let away_seen = Arc::clone(&seen);
    let (handles, counts) = {
        use std::sync::atomic::{AtomicU32, Ordering};
        let counts: Vec<Arc<AtomicU32>> = rig.links.iter().map(|_| Arc::new(AtomicU32::new(0))).collect();
        let handles = rig.bots(31, |i, o| {
            let c = Arc::clone(&counts[i]);
            let away = Arc::clone(&away_seen);
            o.watch = Some(Box::new(move |ev, _| match ev {
                Event::Ask(_) => {
                    c.fetch_add(1, Ordering::SeqCst);
                }
                Event::Watch(w) if i == 1 && w["away"].as_array().is_some_and(|a| !a.is_empty()) => {
                    *away.lock().unwrap() += 1;
                }
                _ => {}
            }));
        });
        (handles, counts)
    };
    assert!(wait_for(60, || count(&counts[1]) >= 12));
    rig.links[0].cut_now();
    // the game needs her answer and nobody gives it: the other is not asked again and again
    std::thread::sleep(Duration::from_millis(600));
    let (a, ann) = (count(&counts[1]), count(&counts[0]));
    std::thread::sleep(Duration::from_secs(3));
    assert!(count(&counts[1]) <= a + 2, "the game went on without her: {a} -> {}", count(&counts[1]));
    assert_eq!(count(&counts[0]), ann);
    assert!(*seen.lock().unwrap() > 0, "Bo was told that Ann is away");
    rig.links[0].restore();
    let reports = finish(handles);
    all_finished(&reports);
    assert!(reports[0].questions as u32 > ann, "she played on after she was back");
}

#[test]
fn a_seat_can_stay_empty_and_the_rest_play() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let rig = Rig::new(&world, config(Kind::Commander, 4, &[], 1, None), &["Ann", "Bo"]);
    {
        let mut room = rig.server.lock();
        room.seat_nobody(2).unwrap();
        room.seat_nobody(3).unwrap();
        assert_eq!(room.view_of(0).seats[3].who, "nobody");
    }
    let reports = finish(rig.bots(51, |_, _| {}));
    all_finished(&reports);
    for r in &reports {
        assert_eq!(r.overs.last().unwrap()["match"]["names"].as_array().unwrap().len(), 2);
    }
    let won = reports.iter().filter(|r| r.overs.last().unwrap()["won"] == json!(true)).count();
    assert_eq!(won, 1);
}

#[test]
fn kind_and_format_change_with_people_in_the_room_and_they_are_judged_again() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let server =
        Server::start(Arc::clone(&world), None, config(Kind::Commander, 4, &[], 1, None), None).expect("a room");
    let people: Vec<Raw> = ["Ann", "Bo", "Cy"].iter().map(|n| raw(&server, n)).collect();
    for (i, r) in people.iter().enumerate() {
        r.wait(|ev| matches!(ev, Event::Welcome { .. }).then_some(())).expect("welcome");
        r.client.deck(&deck_text(&world, Kind::Commander, 400 + i as i64));
        assert_eq!(r.wait(|ev| if let Event::Verdict { ok, .. } = ev { Some(*ok) } else { None }), Some(true));
        r.client.ready(true);
    }
    assert!(wait_for(5, || server.lock().view_of(0).seats.iter().filter(|s| s.ready).count() == 3));
    // three people do not fit in a duel
    assert!(server.lock().set_kind(Kind::Duel).is_err());
    assert_eq!(server.lock().view_of(0).kind, "commander");
    server.lock().remove_person(2).unwrap();
    assert!(people[2].wait(|ev| matches!(ev, Event::Gone(w) if w == "removed").then_some(())).is_some());
    // now it does: the decks are judged again, nobody is ready, and the seats are two
    server.lock().set_kind(Kind::Duel).unwrap();
    let view = server.lock().view_of(0);
    assert_eq!((view.kind.as_str(), view.seats.len()), ("duel", 2));
    for r in &people[..2] {
        // each is told what the room found of the deck now, whatever it is
        assert!(r.wait(|ev| matches!(ev, Event::Verdict { .. }).then_some(())).is_some());
    }
    assert!(view.seats.iter().all(|s| !s.ready), "{view:?}");
    // and back: the people keep their seats, the table grows
    server.lock().set_kind(Kind::Commander).unwrap();
    let view = server.lock().view_of(0);
    assert_eq!(view.seats.len(), 4);
    assert_eq!((view.seats[0].name.as_str(), view.seats[1].name.as_str()), ("Ann", "Bo"));
    assert!(server.lock().set_format("Nowhere").is_err());
    // a format that the decks may not fit: told again, and not ready
    server.lock().set_format("Pauper").unwrap();
    for r in &people[..2] {
        assert!(r.wait(|ev| matches!(ev, Event::Verdict { .. }).then_some(())).is_some());
    }
    assert_eq!(server.lock().view_of(0).format, "Pauper");
    assert!(server.lock().set_games(2).is_err());
    server.lock().set_games(3).unwrap();
    assert_eq!(server.lock().view_of(0).games, 3);
}

#[test]
fn a_computer_gets_another_name_when_somebody_with_its_name_comes() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let server = Server::start(world, None, config(Kind::Duel, 1, &["Default"], 1, None), None).expect("a room");
    assert_eq!(server.lock().view_of(0).seats[1].name, "Ada");
    let r = raw(&server, "ada");
    let name = r.wait(|ev| if let Event::Welcome { name, .. } = ev { Some(name.clone()) } else { None }).unwrap();
    assert_eq!(name, "ada");
    let view = server.lock().view_of(0);
    assert_eq!(view.seats[0].name, "ada");
    assert!(view.seats[1].who == "computer" && !view.seats[1].name.is_empty());
    assert!(!view.seats[1].name.eq_ignore_ascii_case("ada"), "{view:?}");
}

#[test]
fn a_person_is_removed_before_a_game_and_the_seat_opens() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let server = Server::start(world, None, config(Kind::Duel, 2, &[], 1, None), None).expect("a room");
    let (ann, bo) = (raw(&server, "Ann"), raw(&server, "Bo"));
    bo.wait(|ev| matches!(ev, Event::Welcome { .. }).then_some(())).unwrap();
    ann.wait(|ev| matches!(ev, Event::Welcome { .. }).then_some(())).unwrap();
    assert!(server.lock().remove_person(5).is_err());
    server.lock().remove_person(1).unwrap();
    assert!(bo.wait(|ev| matches!(ev, Event::Gone(w) if w == "removed").then_some(())).is_some());
    assert_eq!(server.lock().view_of(0).seats[1].who, "open");
    // the next who comes sits there
    let cy = raw(&server, "Cy");
    cy.wait(|ev| matches!(ev, Event::Welcome { .. }).then_some(())).unwrap();
    assert_eq!(server.lock().view_of(0).seats[1].name, "Cy");
}

#[test]
fn a_person_removed_during_a_game_loses_it_and_the_others_go_on() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    // a duel: the other one wins
    let rig = Rig::new(&world, config(Kind::Duel, 2, &[], 1, None), &["Ann", "Bo"]);
    let (handles, counts) = counted(&rig, 61, &[]);
    assert!(wait_for(60, || count(&counts[0]) >= 10 && count(&counts[1]) >= 10));
    rig.server.lock().remove_person(1).unwrap();
    let reports = finish(handles);
    assert!(reports[1].ended.contains("removed"), "{:?}", reports[1].ended);
    assert_eq!(reports[0].ended, "the match is over");
    assert_eq!(reports[0].overs.last().unwrap()["won"], json!(true));
    // four: one is removed, the rest play to a winner
    let rig = Rig::new(&world, config(Kind::Commander, 4, &[], 1, None), &["Ann", "Bo", "Cy", "Di"]);
    let (handles, counts) = counted(&rig, 62, &[]);
    assert!(wait_for(60, || counts.iter().all(|c| count(c) >= 8)));
    rig.server.lock().remove_person(3).unwrap();
    let reports = finish(handles);
    assert!(reports[3].ended.contains("removed"), "{:?}", reports[3].ended);
    let won: Vec<bool> = reports[..3].iter().map(|r| r.overs.last().unwrap()["won"] == json!(true)).collect();
    assert_eq!(won.iter().filter(|w| **w).count(), 1, "{won:?}");
    for r in &reports[..3] {
        assert_eq!(r.ended, "the match is over");
    }
    assert_eq!(rig.server.lock().view_of(0).seats[3].who, "nobody");
}

#[test]
fn coming_back_with_the_token_in_the_middle_of_a_game() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let server = Server::start(Arc::clone(&world), None, config(Kind::Duel, 2, &[], 1, None), None).expect("a room");
    server.lock().auto = true;
    let (a, b) = (raw(&server, "Ann"), raw(&server, "Bo"));
    let (sa, ha) = drive(a, deck_text(&world, Kind::Duel, 71), 1, |_| {});
    let (sb, hb) = drive(b, deck_text(&world, Kind::Duel, 72), 2, |_| {});
    assert!(until(&sa, 60, |s| s.asks >= 10 && s.token.is_some()));
    let token = sa.lock().unwrap().token.clone().unwrap();
    // a wrong token is a new arrival, and the game has begun
    let eve = raw_as(&server, "Eve", Some("00".repeat(16)));
    assert!(eve.wait(|ev| matches!(ev, Event::Gone(w) if w == "begun").then_some(())).is_some());
    // the same connection to somebody else's token: nothing happens to the owner
    // (Bo would have to say hello again, which a seated person may not)
    // Ann comes back from somewhere else
    let a2 = raw_as(&server, "Anything", Some(token.clone()));
    let (sa2, ha2) = drive(a2, String::new(), 3, |_| {});
    let old = ha.join().unwrap();
    assert!(sa.lock().unwrap().ended.contains("elsewhere"), "{}", sa.lock().unwrap().ended);
    drop(old);
    assert!(until(&sa2, 90, |s| s.ended == "the match is over"), "{}", sa2.lock().unwrap().ended);
    assert!(until(&sb, 90, |s| s.ended == "the match is over"));
    // she is the same person: her name, and the same token
    let (s2, sb) = (sa2.lock().unwrap(), sb.lock().unwrap());
    assert!(s2.asks > 0 && s2.token.as_deref() == Some(token.as_str()));
    let won = |s: &Seen| s.overs.last().map(|o| o["won"] == json!(true));
    assert_ne!(won(&s2), won(&sb));
    drop((s2, sb));
    let _ = (ha2.join(), hb.join());
}

#[test]
fn a_seated_person_cannot_take_another_seat_with_its_token() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let server = Server::start(Arc::clone(&world), None, config(Kind::Duel, 2, &[], 1, None), None).expect("a room");
    let (ann, bo) = (raw(&server, "Ann"), raw(&server, "Bo"));
    let token =
        |r: &Raw| r.wait(|ev| if let Event::Welcome { token, .. } = ev { Some(token.clone()) } else { None }).unwrap();
    let (ta, tb) = (token(&ann), token(&bo));
    assert_ne!(ta, tb);
    assert_eq!(ta.len(), 32);
    for _ in 0..3 {
        bo.client.send(&ToHost::Hello { token: Some(ta.clone()), owner: None, again: false });
    }
    std::thread::sleep(Duration::from_millis(300));
    // Ann was not touched
    assert!(ann.events.try_recv().iter().all(|ev| !matches!(ev, Event::Gone(_) | Event::Closed(_))));
    let view = server.lock().view_of(0);
    assert_eq!((view.seats[0].name.as_str(), view.seats[1].name.as_str()), ("Ann", "Bo"));
    // the table is full for a third, and a wrong token makes no difference
    let cy = raw_as(&server, "Cy", Some(tb));
    // (that is Bo's token: whoever has it is Bo, and Bo's old connection ends)
    assert!(bo.wait(|ev| matches!(ev, Event::Gone(w) if w == "elsewhere").then_some(())).is_some());
    let dee = raw_as(&server, "Dee", None);
    assert!(dee.wait(|ev| matches!(ev, Event::Gone(w) if w == "full").then_some(())).is_some());
    assert!(cy.wait(|ev| matches!(ev, Event::Welcome { name, .. } if name == "Bo").then_some(())).is_some());
    assert!(same_token(b"abcd", b"abcd") && !same_token(b"abcd", b"abce") && !same_token(b"abcd", b"abc"));
}

#[test]
fn what_only_the_host_may_do_cannot_be_asked_for_in_a_message() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let server =
        Server::start(Arc::clone(&world), None, config(Kind::Commander, 4, &[], 1, None), None).expect("a room");
    let (ann, bo) = (raw(&server, "Ann"), raw(&server, "Bo"));
    ann.wait(|ev| matches!(ev, Event::Welcome { .. }).then_some(())).unwrap();
    bo.wait(|ev| matches!(ev, Event::Welcome { .. }).then_some(())).unwrap();
    for text in [
        r#"{"t":"start"}"#,
        r#"{"t":"set_kind","kind":"duel"}"#,
        r#"{"t":"set_format","format":"Modern"}"#,
        r#"{"t":"set_games","games":5}"#,
        r#"{"t":"seat_nobody","seat":2}"#,
        r#"{"t":"seat_computer","seat":3,"ai":"Default"}"#,
        r#"{"t":"open_seat","seat":1}"#,
        r#"{"t":"remove","seat":0}"#,
        r#"{"t":"remove_person","seat":0}"#,
        r#"{"t":"sit","seat":3}"#,
        r#"{"t":"close"}"#,
    ] {
        bo.link.send(text.as_bytes());
    }
    std::thread::sleep(Duration::from_millis(400));
    let room = server.lock().phase();
    let view = server.lock().view_of(0);
    assert_eq!(room, rf_app::online::room::Phase::Lobby);
    assert_eq!((view.kind.as_str(), view.format.as_str(), view.games, view.seats.len()), ("commander", "Any", 1, 4));
    assert_eq!(view.seats.iter().map(|s| s.who.as_str()).collect::<Vec<_>>(), ["person", "person", "open", "open"]);
    assert_eq!((view.seats[0].name.as_str(), view.seats[1].name.as_str()), ("Ann", "Bo"));
}

#[test]
fn the_host_does_not_say_it_is_ready_and_starting_is_it() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let server = Server::start(Arc::clone(&world), None, config(Kind::Duel, 2, &[], 1, None), None).expect("a room");
    let link = server.join_host("Mara");
    let (tx, events) = std::sync::mpsc::channel();
    let client =
        rf_app::online::client::Client::start(link.clone() as Arc<dyn rf_app::online::net::Link>, move |ev, _| {
            let _ = tx.send(ev);
        })
        .unwrap();
    let host = Raw { client, events, link };
    host.wait(|ev| matches!(ev, Event::Welcome { .. }).then_some(())).unwrap();
    // no deck yet: no start
    assert!(server.lock().start().is_err());
    host.client.deck(&deck_text(&world, Kind::Duel, 81));
    assert_eq!(host.wait(|ev| if let Event::Verdict { ok, .. } = ev { Some(*ok) } else { None }), Some(true));
    let ann = raw(&server, "Ann");
    let welcome = ann.wait(|ev| if let Event::Welcome { table, .. } = ev { Some(table.clone()) } else { None });
    assert_eq!(welcome.as_deref(), Some("Mara"), "the table is named for the host's player");
    // a friend who is not ready: waiting
    assert!(server.lock().start().is_err());
    ann.client.deck(&deck_text(&world, Kind::Duel, 82));
    ann.wait(|ev| matches!(ev, Event::Verdict { ok: true, .. }).then_some(())).unwrap();
    ann.client.ready(true);
    assert!(wait_for(5, || server.lock().view_of(0).seats[1].ready));
    // the host's seat shows as ready by itself, and the host never said so
    assert!(server.lock().view_of(0).seats[0].ready);
    server.lock().start().unwrap();
    assert_eq!(server.lock().phase(), rf_app::online::room::Phase::Playing);
    server.lock().stop();
}

#[test]
fn a_person_who_leaves_for_good_gives_up_their_seat() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let rig = Rig::new(&world, config(Kind::Commander, 4, &[], 1, None), &["Ann", "Bo", "Cy", "Di"]);
    let leaver = Arc::clone(&rig.links[3]);
    let handles = rig.bots(41, |_, _| {});
    std::thread::sleep(Duration::from_secs(12));
    use rf_app::online::net::Link;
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
                Event::Welcome { name, .. } => Some(name.clone()),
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
    let name = r.wait(|ev| if let Event::Welcome { name, .. } = ev { Some(name.clone()) } else { None }).unwrap();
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
    let deck = rf_app::decks::Deck::parse(few, "Deck");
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
    use rf_app::online::bot;
    use rf_app::online::net::Link;
    use rf_app::online::room::Server;
    let Some(world) = world() else { return eprintln!("no cards here") };
    let opts = |name: &str, direct: Vec<std::net::SocketAddr>| rf_net::Options {
        version: world.version(),
        name: name.to_owned(),
        players: 2,
        relay: rf_net::RelayMode::Off,
        lookup: false,
        direct,
        ..rf_net::Options::default()
    };
    let host = rf_net::Host::open(opts("Host", Vec::new())).expect("a host");
    let (code, addrs) = (host.code().clone(), host.local_addrs().to_vec());
    let server =
        Server::start(Arc::clone(&world), Some(host), config(Kind::Duel, 2, &[], 3, None), None).expect("a room");
    server.lock().auto = true;
    let handles: Vec<_> = ["Ann", "Bo"]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let client = rf_net::Client::join(&code, opts(name, addrs.clone())).expect("joined");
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

#[test]
fn after_a_match_the_friends_are_still_at_the_table() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let Rig { server, .. } = Rig::new(&world, config(Kind::FreeForAll, 4, &[], 1, None), &[]);
    {
        let mut room = server.lock();
        (room.auto, room.auto_next) = (false, true);
    }
    let people = [raw(&server, "Ann"), raw(&server, "Bo"), raw(&server, "Cy")];
    for (i, r) in people.iter().enumerate() {
        assert!(r.wait(|ev| matches!(ev, Event::Welcome { .. }).then_some(())).is_some());
        r.client.deck(&deck_text(&world, Kind::FreeForAll, 70 + i as i64));
        assert!(r.wait(|ev| matches!(ev, Event::Verdict { ok: true, .. }).then_some(())).is_some());
        r.client.ready(true);
    }
    assert!(people[0].wait(|ev| matches!(ev, Event::Room(r) if r.seats[2].ready).then_some(())).is_some());
    server.lock().seat_nobody(3).unwrap();
    server.lock().start().unwrap();
    // one leaves for good, another gives up: the third has won
    people[2].client.leave();
    people[1].client.concede();
    let won = people[0].wait(|ev| if let Event::Over(o) = ev { Some(o["won"] == json!(true)) } else { None });
    assert_eq!(won, Some(true));
    let room = people[0].wait(|ev| match ev {
        Event::Room(r) if r.phase == "lobby" => Some(r.clone()),
        _ => None,
    });
    let room = room.expect("the room as before the match");
    let who: Vec<&str> = room.seats.iter().map(|s| s.who.as_str()).collect();
    // the seat of the one who left waits for somebody, the one that the host left empty stays empty
    assert_eq!(who, ["person", "person", "open", "nobody"]);
    assert!(room.seats.iter().all(|s| !s.ready), "{room:?}");
}

#[test]
fn who_never_gives_an_answer_does_not_hold_up_the_others() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let rig = Rig::new(&world, config(Kind::Duel, 2, &[], 1, None), &["Ann"]);
    let handles = rig.bots(6, |_, _| {});
    let stubborn = raw(&rig.server, "Bo");
    stubborn.client.deck(&deck_text(&world, Kind::Duel, 78));
    stubborn.client.ready(true);
    // the wrong sort of answer to every question, again and again: each is asked anew, and then answered for them
    let mut questions = 0;
    while let Ok(ev) = stubborn.events.recv_timeout(Duration::from_secs(20)) {
        match ev {
            Event::Ask(ask) => {
                questions += 1;
                stubborn.client.answer(ask["q"].as_u64().unwrap(), Reply::Blocks(vec![(1, 2)]));
            }
            Event::Over(_) | Event::Gone(_) => break,
            _ => {}
        }
    }
    let reports = finish(handles);
    assert!(questions > 21, "{questions}");
    assert_eq!(reports[0].ended, "the match is over", "{:?}", reports[0]);
}

// ---- who is waited for, and how priority passes ------------------------------------------------------------------

/// Each seat's last word of the table: what a `watch` said it waits for, or that it was asked itself.
#[derive(Clone, Debug, PartialEq)]
enum Latest {
    Nothing,
    Asked,
    Watch(Value),
}

/// Plays a game of these people (seats of a room, all driven by brains). The first time each sort of question is asked,
/// the answer waits for half a second, and then every other seat must have been told that it is the one waited for.
/// Returns the sorts of questions that were checked and what was wrong.
fn waited_for_in_every_question(
    world: &Arc<rf_app::world::World>,
    kind: Kind,
    people: usize,
) -> (Vec<String>, Vec<String>) {
    use std::collections::BTreeSet;
    let rig = Rig::new(world, config(kind, people, &[], 1, None), &[]);
    let latest = shared(vec![Latest::Nothing; people]);
    let checked = shared(BTreeSet::<String>::new());
    let wrong = shared(Vec::<String>::new());
    let mut handles = Vec::new();
    for i in 0..people {
        let person = raw(&rig.server, &format!("P{i}"));
        let (latest, checked, wrong) = (Arc::clone(&latest), Arc::clone(&checked), Arc::clone(&wrong));
        let seat = shared(None::<usize>);
        let last_q = shared(0u64);
        let with = move |ev: &Event| match ev {
            Event::Room(r) => *seat.lock().unwrap() = r.you,
            Event::Watch(w) => {
                if let Some(me) = *seat.lock().unwrap() {
                    latest.lock().unwrap()[me] = Latest::Watch(w["waiting"].clone());
                }
            }
            Event::Ask(ask) => {
                let Some(me) = *seat.lock().unwrap() else { return };
                let q = ask["q"].as_u64().unwrap_or(0);
                if std::mem::replace(&mut *last_q.lock().unwrap(), q) == q {
                    return;
                }
                latest.lock().unwrap()[me] = Latest::Asked;
                let priority = if ask["priority"] == true { " (priority)" } else { "" };
                let sort = format!("{}{priority}", ask["asks"].as_str().unwrap_or("?"));
                if !checked.lock().unwrap().insert(sort.clone()) {
                    return;
                }
                // longer than the shortest time between two watches
                std::thread::sleep(Duration::from_millis(500));
                let now = latest.lock().unwrap().clone();
                for (j, l) in now.iter().enumerate().filter(|(j, _)| *j != me) {
                    // everybody has a question of their own about the opening hand, or hears that others do
                    let opening = sort == "Mulligan" || sort == "Bottom";
                    let told = opening
                        && (*l == Latest::Asked || matches!(l, Latest::Watch(w) if w["name"] == "the others"))
                        || matches!(l, Latest::Watch(w) if w["id"] == me && w["name"].as_str().is_some_and(|n| !n.is_empty()));
                    if !told {
                        wrong
                            .lock()
                            .unwrap()
                            .push(format!("{sort}: seat {j} was not told it waits for seat {me}: {l:?}"));
                    }
                }
            }
            _ => {}
        };
        let deck = deck_text(world, kind, 300 + i as i64);
        let (_, handle) = drive(person, deck, 40 + i as u64, with);
        handles.push(handle);
    }
    for h in handles {
        let _ = h.join();
    }
    let checked: Vec<String> = checked.lock().unwrap().iter().cloned().collect();
    let wrong = wrong.lock().unwrap().clone();
    (checked, wrong)
}

#[test]
fn everybody_else_is_told_who_is_waited_for_in_every_sort_of_question() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let (checked, wrong) = waited_for_in_every_question(&world, Kind::FreeForAll, 3);
    eprintln!("checked: {checked:?}");
    assert!(wrong.is_empty(), "{wrong:#?}");
    // the opening hand and what the turn asks
    assert!(checked.iter().any(|s| s.starts_with("Mulligan")), "{checked:?}");
    assert!(checked.iter().any(|s| s.contains("(priority)")), "{checked:?}");
    assert!(checked.len() >= 4, "{checked:?}");
}

#[test]
fn a_person_is_told_when_a_computer_is_waited_for() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let rig = Rig::new(&world, config(Kind::Duel, 1, &["Simple"], 1, None), &[]);
    let seen = shared((String::new(), 0u32, Vec::<String>::new()));
    let mine = Arc::clone(&seen);
    let with = move |ev: &Event| match ev {
        Event::Room(r) => {
            if let Some(c) = r.seats.iter().find(|s| s.who == "computer") {
                mine.lock().unwrap().0 = c.name.clone();
            }
        }
        Event::Watch(w) => {
            let mut s = mine.lock().unwrap();
            match w["waiting"]["name"].as_str() {
                Some(n) if n == s.0 => s.1 += 1,
                Some(n) => s.2.push(n.to_owned()),
                None => {}
            }
        }
        _ => {}
    };
    let (_, handle) = drive(raw(&rig.server, "Ann"), deck_text(&world, Kind::Duel, 77), 5, with);
    let _ = handle.join();
    let s = seen.lock().unwrap();
    assert!(!s.0.is_empty(), "the computer has a name");
    assert!(s.1 > 0, "she was told that the computer is waited for");
    assert!(s.2.is_empty(), "somebody else was named: {:?}", s.2);
}

/// What the spy knows of each time somebody is given priority.
#[derive(Clone, Debug)]
struct Hand {
    seat: usize,
    turn: u32,
    phase: rf_engine::rules::Phase,
    active: usize,
    stack: Vec<String>,
    /// What there is to see of the game: if this is the same at the next hand, nobody did anything.
    state: Vec<i64>,
    alive: Vec<bool>,
    /// A creature has dealt first-strike damage in this combat, so there are two combat damage steps (CR 510.4), which
    /// the engine both calls `Phase::CombatDamage`.
    first_strike: bool,
}

struct Order {
    hands: Mutex<Vec<Hand>>,
    /// The seat that is to give up: set at the first time the second player of a round gets priority after the first
    /// passed, to the third.
    leaver: std::sync::atomic::AtomicUsize,
    leave: bool,
}

impl rf_app::online::table::Spy for Order {
    fn sent(&self, _: usize, _: &rf_engine::Game, _: &Value, _: &str) {}
    fn handed(&self, seat: usize, game: &rf_engine::Game) {
        use rf_engine::rules::Zone;
        use std::sync::atomic::Ordering;
        let ids: Vec<_> = game.player_ids().collect();
        let mut state = Vec::new();
        for p in &ids {
            let p = game.player(*p);
            state.extend([i64::from(p.life), p.hand.len() as i64, p.library.len() as i64, p.graveyard.len() as i64]);
        }
        state.push(game.cards_in(Zone::Battlefield).len() as i64);
        state.push(i64::from(game.resolved));
        let hand = Hand {
            seat,
            turn: game.turn,
            phase: game.phase,
            active: usize::from(game.active.0),
            stack: game.stack.iter().map(|s| format!("{:?} {:?}", s.ctx.source.obj, s.spell)).collect(),
            state,
            alive: ids.iter().map(|p| !game.player(*p).lost).collect(),
            first_strike: game.combat.as_ref().is_some_and(|c| !c.dealt_first_strike.is_empty()),
        };
        let mut hands = self.hands.lock().unwrap();
        let second = self.leave
            && hand.alive.iter().all(|a| *a)
            && hands.last().is_some_and(|l| {
                l.turn == hand.turn
                    && l.phase == hand.phase
                    && l.seat == hand.active
                    && l.state == hand.state
                    && l.stack == hand.stack
                    && hand.stack.is_empty()
                    && hand.seat != hand.active
            });
        let third = after(seat, &hand.alive);
        hands.push(hand);
        drop(hands);
        if second && self.leaver.load(Ordering::SeqCst) == usize::MAX {
            self.leaver.store(third, Ordering::SeqCst);
            // the engine goes on only when the concession has come
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

/// The next seat after `seat` that is alive, in turn order.
fn after(seat: usize, alive: &[bool]) -> usize {
    (1..=alive.len()).map(|i| (seat + i) % alive.len()).find(|s| alive[*s]).unwrap_or(seat)
}

/// What is wrong with the order in which priority was given, by the rules (CR 117, 800.4a) and Java's `PhaseHandler`:
/// the active player first; the next player in turn order after a pass; the same player again after an action; the
/// active player after something resolved; and a step ends only when everybody who is left has passed in a row with an
/// empty stack.
fn priority_faults(hands: &[Hand]) -> Vec<String> {
    let mut faults = Vec::new();
    // the players who passed in a row before the last hand
    let mut run: Vec<usize> = Vec::new();
    // whether the second combat damage step has been seen to begin
    let mut second_damage = false;
    let count = |h: &Hand| h.alive.iter().filter(|x| **x).count();
    let first = |h: &Hand| after((h.active + h.alive.len() - 1) % h.alive.len(), &h.alive);
    for (k, h) in hands.iter().enumerate() {
        if k == 0 {
            if h.seat != first(h) {
                faults.push(format!("the first hand went to {} and not to the active player: {h:?}", h.seat));
            }
            continue;
        }
        let a = &hands[k - 1];
        let same_step = a.turn == h.turn && a.phase == h.phase;
        let unchanged = a.state == h.state && a.stack == h.stack;
        if !same_step {
            // the step ended: all who were left had passed, and nothing was on the stack
            if a.alive == h.alive && !(a.stack.is_empty() && run.len() + 1 >= count(a)) {
                faults.push(format!("a step ended after {} passes of {} players: {a:?}", run.len() + 1, count(a)));
            }
            if a.alive == h.alive && count(h) > 1 && h.seat != first(h) {
                faults.push(format!("a step began with {} and not the active player: {h:?}", h.seat));
            }
            run.clear();
            second_damage = false;
        } else if h.seat == a.seat {
            // acted: the same player again. A pass always goes to the next player, so the same one twice in a row
            // took an action, and what it did need not show in `state`: a mana ability, or an action that could not
            // be completed and was taken back (CR 117.3c, 728)
            run.clear();
        } else if a.stack.len() > h.stack.len() || !unchanged {
            // something resolved: the active player gets priority
            if h.seat != first(h) {
                faults.push(format!("after a resolution {} had priority and not the active player: {h:?}", h.seat));
            }
            run.clear();
        } else if a.first_strike
            && !second_damage
            && a.phase == rf_engine::rules::Phase::CombatDamage
            && a.stack.is_empty()
            && run.len() + 1 >= count(a)
            && h.seat == first(h)
        {
            // all passed after first-strike damage, and the second damage step changed nothing that is in `state`,
            // such as damage to a planeswalker
            second_damage = true;
            run.clear();
        } else {
            // passed
            if h.seat != after(a.seat, &h.alive) {
                faults.push(format!("after {} came {} and not the next player: {h:?}", a.seat, h.seat));
            }
            if !run.contains(&a.seat) {
                run.push(a.seat);
            }
            if run.contains(&h.seat) && a.alive == h.alive {
                faults.push(format!("{} had priority again before the step was over: {h:?}", h.seat));
            }
        }
    }
    faults
}

/// The chance of the room's game: `ONLINE_KEY` (64 hex digits) if set, to play a game again, otherwise a fresh one.
fn room_key() -> [u8; 32] {
    let Ok(hex) = std::env::var("ONLINE_KEY") else { return rf_app::online::chance::key() };
    std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).expect("hex"))
}

#[test]
fn priority_goes_round_the_table_in_turn_order_in_a_game_of_three() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let order = Arc::new(Order { hands: Mutex::default(), leaver: usize::MAX.into(), leave: false });
    let spy: Arc<dyn rf_app::online::table::Spy> = order.clone();
    let key = room_key();
    eprintln!("key {}", key.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let cfg = rf_app::online::room::Config { key: Some(key), ..config(Kind::FreeForAll, 3, &[], 1, Some(spy)) };
    let (reports, _server) = play(&world, cfg, &["Ann", "Bo", "Cy"], 11, |_, _| {}, |_, _| {});
    for r in &reports {
        assert_eq!(r.ended, "the match is over", "{r:?}");
    }
    let hands = order.hands.lock().unwrap().clone();
    assert!(hands.len() > 100, "{} hands", hands.len());
    assert!((0..3).all(|s| hands.iter().any(|h| h.seat == s)));
    let faults = priority_faults(&hands);
    assert!(faults.is_empty(), "{} of {}: {:#?}", faults.len(), hands.len(), &faults[..faults.len().min(5)]);
}

#[test]
fn a_player_who_leaves_is_skipped_and_the_step_ends_without_giving_priority_again() {
    use std::sync::atomic::Ordering;
    let Some(world) = world() else { return eprintln!("no cards here") };
    let order = Arc::new(Order { hands: Mutex::default(), leaver: usize::MAX.into(), leave: true });
    let spy: Arc<dyn rf_app::online::table::Spy> = order.clone();
    let rig = Rig::new(&world, config(Kind::FreeForAll, 3, &[], 1, Some(spy)), &[]);
    let mut handles = Vec::new();
    for i in 0..3 {
        let watched = Arc::clone(&order);
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let with = move |_: &Event, client: &rf_app::online::client::Client| {
            if watched.leaver.load(Ordering::SeqCst) == i && !done.swap(true, Ordering::SeqCst) {
                client.concede();
            }
        };
        let deck = deck_text(&world, Kind::FreeForAll, 500 + i as i64);
        let (_, h) = drive_with(raw(&rig.server, &format!("P{i}")), deck, 70 + i as u64, with);
        handles.push(h);
    }
    for h in handles {
        let _ = h.join();
    }
    let hands = order.hands.lock().unwrap().clone();
    let leaver = order.leaver.load(Ordering::SeqCst);
    assert!(leaver < 3, "nobody was made to give up");
    let at = hands.iter().position(|h| h.alive.iter().any(|a| !a)).expect("somebody left");
    assert!(!hands[at].alive[leaver] && hands[at].alive.iter().filter(|a| **a).count() == 2, "{:?}", hands[at]);
    assert!(hands[at].turn == 1, "the one who gave up was the first to leave: {:?}", hands[at]);
    // nobody who left is given priority again
    assert!(hands.iter().all(|h| h.alive[h.seat]), "a player who left was given priority");
    // the step in which they left ended with the others, who had all passed
    let (before, now) = (&hands[at - 1], &hands[at]);
    assert!(
        before.turn != now.turn || before.phase != now.phase,
        "the step went on after the others had passed: {before:?} {now:?}"
    );
    let faults = priority_faults(&hands);
    assert!(faults.is_empty(), "{:#?}", &faults[..faults.len().min(5)]);
}

/// A hand for the checks of `priority_faults` alone: `n` is what there is to see of the game, `resolved` the number of
/// resolutions so far.
fn hand(seat: usize, phase: rf_engine::rules::Phase, stack: &[&str], n: i64, resolved: i64) -> Hand {
    Hand {
        seat,
        turn: 5,
        phase,
        active: 0,
        stack: stack.iter().map(|s| (*s).to_owned()).collect(),
        state: vec![n, resolved],
        alive: vec![true, false, true],
        first_strike: false,
    }
}

#[test]
fn after_first_strike_damage_there_is_a_second_damage_step_with_priority_of_its_own() {
    use rf_engine::rules::Phase::{CombatDamage, EndCombat};
    // both pass in each of the two damage steps, and only a planeswalker's loyalty changes between them
    let struck = |seat, phase| Hand { first_strike: true, ..hand(seat, phase, &[], 1, 0) };
    let mut hands = vec![
        struck(0, CombatDamage),
        struck(2, CombatDamage),
        struck(0, CombatDamage),
        struck(2, CombatDamage),
        struck(0, EndCombat),
    ];
    assert_eq!(priority_faults(&hands), Vec::<String>::new());
    // there is no third one
    hands.splice(4..4, [struck(0, CombatDamage), struck(2, CombatDamage)]);
    assert!(!priority_faults(&hands).is_empty());
    // and without first strike there is only one
    hands.drain(4..6);
    hands.iter_mut().for_each(|h| h.first_strike = false);
    assert!(!priority_faults(&hands).is_empty());
}

#[test]
fn the_same_player_twice_in_a_row_acted_and_did_not_pass() {
    use rf_engine::rules::Phase::Main1;
    // 0 taps a land for mana or has an action taken back: nothing shows. Then 0 passes, 2 passes, the step ends
    let hands = [
        hand(0, Main1, &[], 1, 0),
        hand(0, Main1, &[], 1, 0),
        hand(2, Main1, &[], 1, 0),
        hand(0, rf_engine::rules::Phase::BeginCombat, &[], 1, 0),
    ];
    assert_eq!(priority_faults(&hands), Vec::<String>::new());
    // still a fault: 0 and 2 passed and 0 has priority again, with nobody having acted in between
    let hands = [hand(0, Main1, &[], 1, 0), hand(2, Main1, &[], 1, 0), hand(0, Main1, &[], 1, 0)];
    assert!(!priority_faults(&hands).is_empty());
    // and a player who acted visibly is given priority again, as before
    let hands = [hand(0, Main1, &[], 1, 0), hand(0, Main1, &["a"], 2, 0), hand(2, Main1, &["a"], 2, 0)];
    assert!(priority_faults(&hands).is_empty());
}

#[test]
fn something_that_resolved_gives_priority_to_the_active_player_even_if_the_same_comes_up() {
    use rf_engine::rules::Phase::CombatDamage;
    // a trigger resolves and the same kind of trigger is put on the stack at once: the stack looks the same, only the
    // number of resolutions shows that the active player gets priority again after both passed
    let hands = [
        hand(0, CombatDamage, &["t"], 1, 4),
        hand(2, CombatDamage, &["t"], 1, 4),
        hand(0, CombatDamage, &["t"], 1, 5),
        hand(2, CombatDamage, &["t"], 1, 5),
        hand(0, CombatDamage, &[], 1, 6),
    ];
    assert_eq!(priority_faults(&hands), Vec::<String>::new());
    // the same, with the resolution not counted, is two passes in a row of the same two players
    let hands =
        [hand(0, CombatDamage, &["t"], 1, 4), hand(2, CombatDamage, &["t"], 1, 4), hand(0, CombatDamage, &["t"], 1, 4)];
    assert!(!priority_faults(&hands).is_empty());
}

// ---- sideboarding ---------------------------------------------------------------------------------------------------

/// A person who checks their matches, with everything that the host said to them kept; `change` is what they get
/// instead of it.
struct Checking {
    client: Client,
    events: std::sync::mpsc::Receiver<Event>,
    said: Arc<Mutex<Vec<ToClient>>>,
}

struct Heard {
    link: Arc<dyn Link>,
    said: Arc<Mutex<Vec<ToClient>>>,
    change: fn(ToClient) -> ToClient,
}

impl Link for Heard {
    fn send(&self, bytes: &[u8]) -> bool {
        self.link.send(bytes)
    }

    fn events(&self) -> Option<std::sync::mpsc::Receiver<rf_net::ClientEvent>> {
        let from = self.link.events()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let (said, change) = (Arc::clone(&self.said), self.change);
        std::thread::spawn(move || {
            for ev in from {
                let ev = match ev {
                    rf_net::ClientEvent::Message(bytes) => {
                        let message: ToClient = serde_json::from_slice(&bytes).expect("a message");
                        said.lock().unwrap().push(message.clone());
                        rf_net::ClientEvent::Message(serde_json::to_vec(&change(message)).expect("a message"))
                    }
                    other => other,
                };
                if tx.send(ev).is_err() {
                    break;
                }
            }
        });
        Some(rx)
    }

    fn leave(&self) {
        self.link.leave();
    }
}

impl Checking {
    fn join(server: &Server, world: &Arc<rf_app::world::World>, name: &str, change: fn(ToClient) -> ToClient) -> Self {
        let link: Arc<dyn Link> = Arc::new(server.gateway.memory.join(name));
        let said = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::new(Heard { link, said: Arc::clone(&said), change });
        let (tx, events) = std::sync::mpsc::channel();
        let client = Client::start_checking(heard, None, Some(Arc::clone(world)), move |ev, _| {
            let _ = tx.send(ev);
        });
        Self { client: client.expect("a client"), events, said }
    }

    fn wait<T>(&self, what: &str, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        let end = std::time::Instant::now() + Duration::from_secs(120);
        while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
            let Ok(ev) = self.events.recv_timeout(left) else { break };
            if let Some(t) = pick(ev) {
                return t;
            }
        }
        panic!("never: {what}")
    }

    /// The game has begun for them.
    fn begun(&self) {
        self.wait("a game", |ev| matches!(ev, Event::Ask(_) | Event::Watch(_)).then_some(()));
    }

    fn over(&self) -> Value {
        self.wait("the end of a game", |ev| if let Event::Over(o) = ev { Some(o) } else { None })
    }

    fn yours(&self) -> (Deck, Deck) {
        self.wait("their decks", |ev| match ev {
            Event::Yours { brought, now } => Some((Deck::parse(&brought, "Deck"), Deck::parse(&now, "Deck"))),
            _ => None,
        })
    }

    fn refused(&self) {
        let ok = self.wait("a verdict", |ev| if let Event::Verdict { ok, .. } = ev { Some(ok) } else { None });
        assert!(!ok);
    }

    fn sideboard(&self, deck: &Deck) {
        // nobody sends decks faster than this
        std::thread::sleep(Duration::from_millis(300));
        self.client.send(&ToHost::Sideboard { text: deck.text() });
    }
}

/// The record of the second game says that the first player had one card more.
fn other_cards(message: ToClient) -> ToClient {
    let ToClient::Proof { mut proof, last } = message else { return message };
    if proof.deal == 2 {
        let mut terms: Value = serde_json::from_str(&proof.terms).expect("terms");
        let count = &mut terms["seats"][0]["deck"]["main"][0]["count"];
        *count = json!(count.as_u64().expect("a count") + 1);
        proof.terms = terms.to_string();
    }
    ToClient::Proof { proof, last }
}

#[test]
fn a_deck_is_sideboarded_between_the_games_of_a_match_and_no_longer() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let Rig { server, .. } = Rig::new(&world, config(Kind::Duel, 2, &[], 3, None), &[]);
    {
        let mut room = server.lock();
        (room.auto, room.auto_next) = (false, true);
    }
    let ann = Checking::join(&server, &world, "Ann", |m| m);
    let bo = Checking::join(&server, &world, "Bo", other_cards);
    let brought = Deck::parse(&format!("{}[Sideboard]\n2 Wastes\n", deck_text(&world, Kind::Duel, 61)), "Deck");
    let others = deck_text(&world, Kind::Duel, 62);
    let start = |ann_deck: Option<&str>| {
        for (p, deck) in [(&ann, ann_deck), (&bo, Some(others.as_str()))] {
            if let Some(deck) = deck {
                p.client.deck(deck);
                p.wait("a verdict", |ev| matches!(ev, Event::Verdict { ok: true, .. }).then_some(()));
            }
            p.client.ready(true);
        }
        assert!(wait_for(20, || server.lock().start().is_ok()), "started");
    };
    start(Some(&brought.text()));

    // the first game; Bo has no sideboard, so there is nothing for him to do
    ann.begun();
    bo.begun();
    ann.client.concede();
    let (first, now) = ann.yours();
    assert_eq!((&first.main, &first.sideboard), (&brought.main, &brought.sideboard));
    assert_eq!(now, first);
    assert_eq!(ann.over()["match"]["sideboard"], true);
    assert_eq!(bo.over()["match"]["sideboard"], false);
    bo.client.ready(true);

    // another deck is not taken now, and that is no fault
    std::thread::sleep(Duration::from_millis(300));
    ann.client.deck(&deck_text(&world, Kind::Duel, 63));
    let mut foreign = brought.clone();
    foreign.main[0].count -= 1;
    foreign.main.push(rf_app::decks::Line::new(1, "Shock"));
    ann.sideboard(&foreign);
    ann.refused();
    let mut short = brought.clone();
    short.sideboard = short.main.split_off(1);
    short.sideboard.extend(brought.sideboard.iter().cloned());
    ann.sideboard(&short);
    ann.refused();
    assert!(!server.lock().view_of(0).seats[0].ready);
    let mut swapped = brought.clone();
    swapped.main[0].count -= 2;
    swapped.main.append(&mut swapped.sideboard);
    swapped.sideboard.push(rf_app::decks::Line { count: 2, ..brought.main[0].clone() });
    ann.sideboard(&swapped);
    let (_, now) = ann.yours();
    assert_eq!((&now.main, &now.sideboard), (&swapped.main, &swapped.sideboard));

    // the second game is played with it, and so is the third
    ann.begun();
    bo.begun();
    bo.client.concede();
    assert_eq!(ann.yours().1.main, swapped.main);
    ann.over();
    bo.over();
    ann.client.ready(true);
    bo.client.ready(true);
    ann.begun();
    bo.begun();
    ann.client.concede();

    let checked = |p: &Checking| p.wait("the check", |ev| if let Event::Checked(c) = ev { Some(c) } else { None });
    assert_eq!(checked(&ann), Checked { fine: 3, ..Checked::default() });
    let bos = checked(&bo);
    assert!(bos.wrong.contains(&"Ann's cards were not the same in every game.".to_owned()), "{bos:?}");
    let decks: Vec<Vec<rf_app::decks::Line>> = ann
        .said
        .lock()
        .unwrap()
        .iter()
        .filter_map(|m| match m {
            ToClient::Proof { proof, .. } => Some(serde_json::from_str::<Terms>(&proof.terms).expect("terms")),
            _ => None,
        })
        .map(|t| t.seats.into_iter().find(|s| s.name == "Ann").expect("Ann").deck.main)
        .collect();
    assert_eq!(decks, [brought.main.clone(), swapped.main.clone(), swapped.main.clone()]);
    // nothing told Bo of it
    let told = |m: &ToClient| matches!(m, ToClient::Yours { .. }) || matches!(m, ToClient::Room(r) if r.sideboard);
    assert!(!bo.said.lock().unwrap().iter().any(told));

    // the next match begins with the deck as it was brought
    start(None);
    ann.begun();
    ann.client.concede();
    let (first, now) = ann.yours();
    assert_eq!((&first.main, &now.main, &now.sideboard), (&brought.main, &brought.main, &brought.sideboard));
}
