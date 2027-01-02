//! Public decklists, which a table with Claude may have: nobody is ready for something they were not told, and a deck is
//! shown only where the room said that it would be.

mod support;

use std::sync::Arc;
use std::time::Duration;

use rf_app::claude::Access;
use rf_app::claude::api::{Talk, Trouble};
use rf_app::formats::Kind;
use rf_app::online::client::Event;
use rf_app::online::proto::RoomView;
use rf_app::online::room::{Config, Server};
use rf_app::setup::Setup;
use serde_json::Value;
use support::*;

/// Nothing is ever asked of it that it answers.
struct Silent;

impl Talk for Silent {
    fn send(&self, _: &Value, _: Duration) -> Result<Value, Trouble> {
        Err(Trouble::Offline)
    }
}

fn access() -> Option<Arc<Access>> {
    Some(Arc::new(Access { talk: Arc::new(Silent), model: "a model".into(), dollars: None }))
}

/// The room as `who` last heard of it, once it is as `ok` wants.
fn hears(who: &Raw, ok: impl Fn(&RoomView) -> bool) -> RoomView {
    who.wait(|e| match e {
        Event::Room(r) if ok(r) => Some(r.clone()),
        _ => None,
    })
    .expect("the room")
}

/// The next thing that was asked for: a deck, or the log.
fn answered(who: &Raw) -> Event {
    who.wait(|e| match e {
        Event::List(v) => Some(Event::List(v.clone())),
        Event::Log(v) => Some(Event::Log(v.clone())),
        _ => None,
    })
    .expect("an answer")
}

fn ready(view: &RoomView, name: &str) -> bool {
    view.seats.iter().any(|s| s.name == name && s.ready)
}

#[test]
fn settings_and_rooms_of_before_have_private_lists() {
    let old: Setup = serde_json::from_str(r#"{"kind":"commander","games":3}"#).expect("an old setup");
    assert!(!old.open_lists);
    let Some(world) = world() else { return eprintln!("no cards here") };
    let server = Server::start(world, None, config(Kind::Duel, 2, &[], 1, None), None).expect("a room");
    let mut view = serde_json::to_value(server.lock().view_of(0)).unwrap();
    view.as_object_mut().unwrap().remove("open_lists");
    assert!(!serde_json::from_value::<RoomView>(view).expect("an old room").open_lists);
}

#[test]
fn nobody_stays_ready_for_what_they_were_not_told() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let cfg = Config { claude: access(), ..config(Kind::Commander, 3, &[], 1, None) };
    let server = Server::start(Arc::clone(&world), None, cfg, None).expect("a room");
    let ann = raw(&server, "Ann");
    hears(&ann, |r| r.you.is_some());
    let bo = raw(&server, "Bo");
    hears(&bo, |r| r.you.is_some());
    let get_ready = || {
        bo.client.deck(&deck_text(&world, Kind::Commander, 4));
        bo.client.ready(true);
        hears(&bo, |r| ready(r, "Bo"));
    };

    // Claude sits down
    get_ready();
    server.lock().seat_computer(2, "Claude", None).expect("seated");
    let seen = hears(&bo, |r| r.seats[2].ai.as_deref() == Some("Claude"));
    assert!(!ready(&seen, "Bo") && !seen.open_lists);

    // the lists are made public, and the guest is told
    get_ready();
    server.lock().set_open_lists(true).expect("public");
    assert!(!ready(&hears(&bo, |r| r.open_lists), "Bo"));

    // the same again changes nothing
    get_ready();
    server.lock().set_open_lists(true).expect("still public");
    server.lock().seat_computer(2, "Claude", None).expect("still seated");
    assert!(ready(&server.lock().view_of(0), "Bo"));

    // Claude leaves: the lists are nobody's to see any more
    server.lock().open_seat(2).expect("open");
    let seen = hears(&bo, |r| r.seats[2].who == "open");
    assert!(!ready(&seen, "Bo") && !seen.open_lists);
}

#[test]
fn a_table_without_the_key_has_no_claude_and_no_lists() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let cfg = Config { open_lists: true, ..config(Kind::Commander, 3, &[], 1, None) };
    let server = Server::start(world, None, cfg, None).expect("a room");
    assert!(server.lock().seat_computer(2, "Claude", None).is_err());
    assert!(server.lock().set_open_lists(false).is_err());
    assert!(!server.lock().view_of(0).open_lists);
}

#[test]
fn a_deck_is_shown_only_in_a_match_with_public_lists() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    for open in [true, false] {
        let cfg = Config { claude: access(), open_lists: open, ..config(Kind::Duel, 1, &["Claude"], 1, None) };
        let server = Server::start(Arc::clone(&world), None, cfg, None).expect("a room");
        server.lock().auto = true;
        let ann = raw(&server, "Ann");
        let view = hears(&ann, |r| r.you.is_some());
        assert_eq!(view.open_lists, open);

        // not before the match: the log is answered, the deck is not
        ann.client.list(0);
        ann.client.log(0);
        assert!(matches!(answered(&ann), Event::Log(_)));

        ann.client.deck(&deck_text(&world, Kind::Duel, 9));
        ann.client.ready(true);
        ann.wait(|e| matches!(e, Event::Ask(_)).then_some(())).expect("a question");
        std::thread::sleep(Duration::from_millis(600));
        ann.client.list(1);
        ann.client.log(0);
        match answered(&ann) {
            Event::List(v) => {
                assert!(open, "a deck of a private table");
                assert_eq!(v["seat"], 1);
                let cards = |part: &str| {
                    v["list"][part].as_array().expect("cards").iter().map(|c| c["count"].as_u64().unwrap()).sum::<u64>()
                };
                assert!(cards("commander") == 0 && cards("main") >= 60, "{}", v["list"]);
            }
            Event::Log(_) => assert!(!open, "the deck never came"),
            _ => unreachable!(),
        }
    }
}
