//! A room that plays several matches at once, and people who watch them: in memory, with bots.

mod support;

use std::sync::Arc;

use rf_app::decks::Deck;
use rf_app::formats::Kind;
use rf_app::online::client::Client;
use rf_app::online::net::Link;
use rf_app::online::room::{MatchPlan, MatchResult, Server};
use rf_app::online::table::Spy;
use rf_app::seat::Reply;
use rf_app::world::World;
use support::*;

/// A room that gathers this many, the first `people` of them friends and the rest computers.
struct Party {
    world: Arc<World>,
    server: Server,
    friends: Vec<Friend>,
    results: Vec<MatchResult>,
}

impl Party {
    fn new(world: &Arc<World>, people: usize, computers: usize, spy: Option<Arc<dyn Spy>>) -> Self {
        let server = Server::start(Arc::clone(world), None, config(Kind::Duel, 2, &[], 1, spy), None).expect("a room");
        server.lock().gather(people + computers).expect("seats");
        let names = ["Ann", "Bo", "Cy", "Di", "Ed", "Flo", "Gus", "Hal"];
        let friends: Vec<Friend> =
            names.iter().take(people).enumerate().map(|(i, n)| Friend::join(&server, n, i as u64 + 5)).collect();
        assert!(wait_for(10, || server.lock().people() == people));
        for seat in people..people + computers {
            server.lock().seat_computer(seat, "Default", None).expect("a computer");
        }
        Self { world: Arc::clone(world), server, friends, results: Vec::new() }
    }

    fn plan(&self, kind: Kind, games: u32, seats: &[usize]) -> MatchPlan {
        let deck = |s: usize| Deck::parse(&deck_text(&self.world, kind, 900 + s as i64), "Deck");
        let seats = seats.iter().map(|s| (*s, (*s < self.friends.len()).then(|| deck(*s)))).collect();
        MatchPlan { seats, kind, games }
    }

    fn start(&self, plans: Vec<MatchPlan>) -> Vec<u32> {
        self.server.lock().start_matches(plans).expect("the matches")
    }

    fn result(&mut self, id: u32) -> Option<MatchResult> {
        self.results.extend(self.server.lock().take_results());
        self.results.iter().find(|r| r.id == id).cloned()
    }

    fn wait_result(&mut self, id: u32) -> MatchResult {
        assert!(wait_for(400, || self.result(id).is_some()), "match {id} did not end");
        self.result(id).unwrap()
    }

    fn phase_of(&self, id: u32) -> String {
        self.server.lock().matches().into_iter().find(|m| m.id == id).map(|m| m.phase).unwrap_or_default()
    }
}

/// The wins fit the games, and the winner is in the match.
fn sound(r: &MatchResult, games: u32) {
    assert_eq!(r.error, None, "{r:?}");
    assert!(r.played >= 1 && r.played <= games, "{r:?}");
    assert!(r.wins.iter().sum::<u32>() <= games, "{r:?}");
    if let Some(w) = r.winner {
        let at = r.seats.iter().position(|s| *s == w).expect("a winner who played");
        assert!(r.wins[at] * 2 > games, "{r:?}");
    }
}

#[test]
fn four_matches_are_played_at_once_and_each_reports_its_result() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let mut party = Party::new(&world, 5, 3, None);
    for f in &party.friends {
        f.holds(true);
    }
    let plans = vec![
        party.plan(Kind::Duel, 3, &[0, 1]),
        party.plan(Kind::Duel, 1, &[2, 3]),
        party.plan(Kind::Duel, 1, &[4, 5]),
        party.plan(Kind::Duel, 1, &[6, 7]),
    ];
    // what cannot be played is refused, and nothing is changed
    let bad = vec![party.plan(Kind::Duel, 1, &[0, 1]), party.plan(Kind::Duel, 1, &[1, 2])];
    assert!(party.server.lock().start_matches(bad).is_err());
    assert!(party.server.lock().start().is_err());
    let ids = party.start(plans.clone());
    assert_eq!(ids.len(), 4);
    assert!(party.server.lock().start_matches(plans).is_err(), "not while they are played");
    assert!(party.server.lock().end_matches().is_err());
    // the three with people wait for them, all at the same time; the computers' goes on by itself
    assert!(wait_for(120, || party.friends.iter().map(|f| f.see(|g| g.asks)).sum::<u32>() >= 3));
    for id in &ids[..3] {
        assert_eq!(party.phase_of(*id), "playing");
    }
    for f in &party.friends {
        f.holds(false);
    }
    for (i, id) in ids.iter().enumerate() {
        let games = if i == 0 { 3 } else { 1 };
        let r = party.wait_result(*id);
        sound(&r, games);
        assert!(r.left.is_empty(), "{r:?}");
        assert!(r.points.iter().sum::<u32>() >= 1, "{r:?}");
        assert_eq!(r.seats, [2 * i, 2 * i + 1]);
    }
    let played: Vec<usize> = ids.iter().map(|id| party.result(*id).unwrap().played as usize).collect();
    for (i, f) in party.friends.iter().enumerate() {
        let played = played[i / 2];
        assert!(wait_for(10, || f.see(|g| g.overs.len() == played)));
        assert!(wait_for(10, || f.see(|g| g.room.as_ref().is_some_and(|r| r.phase == "over" && r.seats.len() == 2))));
    }
    party.server.lock().end_matches().expect("back to the lobby");
    assert_eq!(party.server.lock().phase(), rf_app::online::room::Phase::Lobby);
    assert_eq!(party.server.lock().view_of(0).seats.len(), 8);
}

#[test]
fn who_leaves_forfeits_who_is_away_is_waited_for_and_the_others_go_on() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let mut party = Party::new(&world, 7, 1, None);
    for f in &party.friends {
        f.holds(true);
    }
    party.friends[6].unready.store(true, std::sync::atomic::Ordering::SeqCst);
    let ids = party.start(vec![
        party.plan(Kind::Duel, 3, &[0, 1]),
        party.plan(Kind::Duel, 1, &[2, 3]),
        party.plan(Kind::Duel, 1, &[4, 5]),
        party.plan(Kind::Duel, 3, &[6, 7]),
    ]);
    assert!(wait_for(120, || party.friends.iter().map(|f| f.see(|g| g.asks)).sum::<u32>() >= 4));
    // Ann leaves in the middle of a game: Bo has the match, and the rest is as it was
    party.friends[0].client.leave();
    let r = party.wait_result(ids[0]);
    assert_eq!((r.winner, r.left.clone()), (Some(1), vec![0]), "{r:?}");
    for id in &ids[1..] {
        assert_eq!(party.phase_of(*id), "playing");
    }
    // Cy is cut off: the match waits, and nobody plays for them
    party.friends[2].link.cut_now();
    for f in &party.friends {
        f.holds(false);
    }
    sound(&party.wait_result(ids[2]), 1);
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert!(party.result(ids[1]).is_none());
    assert_eq!(party.phase_of(ids[1]), "playing");
    assert_eq!(party.server.lock().view_of(2).seats[0].who, "person");
    party.friends[2].link.restore();
    let r = party.wait_result(ids[1]);
    sound(&r, 1);
    assert!(r.left.is_empty(), "{r:?}");
    // Gus does not say ready for the second game, and is taken out between the games: the computer has the match
    assert!(wait_for(300, || party.phase_of(ids[3]) == "between"));
    party.server.lock().remove_person(6).expect("removed");
    let r = party.wait_result(ids[3]);
    assert_eq!((r.winner, r.left.clone(), r.played), (Some(7), vec![6], 1), "{r:?}");
}

#[test]
fn a_table_of_four_beside_a_match_of_two() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let mut party = Party::new(&world, 3, 3, None);
    let ids = party.start(vec![party.plan(Kind::Commander, 1, &[0, 3, 1, 4]), party.plan(Kind::Duel, 1, &[2, 5])]);
    let four = party.wait_result(ids[0]);
    sound(&four, 1);
    assert_eq!(four.seats, [0, 3, 1, 4]);
    // the last one standing outlasted three
    if let Some(w) = four.winner {
        let at = four.seats.iter().position(|s| *s == w).unwrap();
        assert_eq!(four.points[at], 3, "{four:?}");
    }
    sound(&party.wait_result(ids[1]), 1);
    assert!(wait_for(10, || party.friends[0].see(|g| g.room.as_ref().is_some_and(|r| r.seats.len() == 4))));
}

#[test]
fn somebody_who_is_not_playing_watches_one_match_then_another() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let mut party = Party::new(&world, 6, 0, None);
    for f in &party.friends {
        f.holds(true);
    }
    let ids = party.start(vec![party.plan(Kind::Duel, 1, &[0, 1]), party.plan(Kind::Duel, 1, &[2, 3])]);
    let (first, second) = (ids[0], ids[1]);
    let ed = &party.friends[4];
    ed.client.spectate(first);
    assert!(wait_for(60, || ed.see(|g| !g.spectated.is_empty())));
    assert_eq!(ed.see(|g| g.spectating.clone()), [(first, true, None)]);
    ed.see(|g| {
        assert_eq!(g.spectated[0]["id"], first);
        g.spectated.iter().for_each(outsiders_board);
        assert_eq!((g.asks, g.watches), (0, 0));
    });
    // the two who play it hear that one watches, the others nothing
    for f in &party.friends[..2] {
        assert!(wait_for(10, || f.see(|g| g.audience == [1])));
    }
    assert!(party.friends[2].see(|g| g.audience.is_empty()));
    ed.client.watched_log(first, 0);
    assert!(wait_for(10, || ed.see(|g| g.logs.iter().any(|l| l["of"] == first))));

    // somebody who plays may not watch
    let cy = &party.friends[2];
    cy.client.spectate(first);
    assert!(wait_for(10, || cy.see(|g| g.spectating == [(first, false, Some("playing".into()))])));

    // what a watcher sends does nothing to the game
    ed.client.answer(1, Reply::Pick(vec![0]));
    ed.client.concede();
    ed.client.vote(true);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(party.phase_of(first), "playing");
    assert!(ed.see(|g| g.gone.is_none()));

    ed.client.stop_spectating();
    assert!(wait_for(10, || ed.see(|g| g.spectating.last() == Some(&(first, false, Some("stopped".into()))))));
    assert!(wait_for(10, || party.friends[0].see(|g| g.audience == [1, 0])));
    let had = ed.see(|g| g.spectated.len());
    ed.client.spectate(second);
    assert!(wait_for(10, || ed.see(|g| g.spectated.len() > had)));
    ed.see(|g| assert_eq!(g.spectated.last().unwrap()["id"], second));

    // and it is counted: whoever keeps at it is dropped
    let flo = &party.friends[5];
    flo.client.spectate(first);
    assert!(wait_for(10, || flo.see(|g| !g.spectating.is_empty())));
    for _ in 0..60 {
        flo.client.answer(1, Reply::Pick(vec![0]));
    }
    assert!(wait_for(10, || flo.see(|g| g.gone.is_some())));
    assert!(wait_for(10, || party.friends[0].see(|g| g.audience == [1, 0, 1, 0])));

    for f in &party.friends {
        f.holds(false);
    }
    sound(&party.wait_result(first), 1);
    sound(&party.wait_result(second), 1);
    let ed = &party.friends[4];
    assert!(wait_for(10, || ed.see(|g| g.spectating.last() == Some(&(second, false, Some("over".into()))))));
    ed.see(|g| {
        g.spectated.iter().for_each(outsiders_board);
        assert!(g.spectated.last().unwrap()["result"].is_string());
    });
    // the log of what was watched can still be read, and a match that is over cannot be watched
    let had = ed.see(|g| g.logs.len());
    ed.client.watched_log(second, 0);
    assert!(wait_for(10, || ed.see(|g| g.logs.len() > had)));
    ed.client.spectate(first);
    assert!(wait_for(10, || ed.see(|g| g.spectating.last() == Some(&(first, false, Some("over".into()))))));
    // somebody whose own match is over may watch one that is still played
    let ids = party.start(vec![party.plan(Kind::Duel, 1, &[0, 1]), party.plan(Kind::Duel, 1, &[2, 3])]);
    party.friends[2].holds(true);
    party.friends[3].holds(true);
    sound(&party.wait_result(ids[0]), 1);
    let ann = &party.friends[0];
    ann.client.spectate(ids[1]);
    assert!(wait_for(10, || ann.see(|g| g.spectating.last() == Some(&(ids[1], true, None)))));
}

#[test]
fn a_watcher_that_does_not_read_or_is_away_holds_up_nothing() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let mut party = Party::new(&world, 3, 1, None);
    // a fourth who reads nothing once the watching has begun
    party.server.lock().gather(5).expect("a seat more");
    let link = Arc::new(party.server.gateway.memory.join("Di"));
    let stuck = Client::start(link.clone() as Arc<dyn Link>, |ev, _| {
        if matches!(ev, rf_app::online::client::Event::Spectated(_)) {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    })
    .expect("a client");
    assert!(wait_for(10, || party.server.lock().people() == 4));
    let ids = party.start(vec![party.plan(Kind::Duel, 3, &[0, 1])]);
    stuck.spectate(ids[0]);
    let cy = &party.friends[2];
    cy.client.spectate(ids[0]);
    assert!(wait_for(60, || cy.see(|g| !g.spectated.is_empty())));
    cy.link.cut_now();
    sound(&party.wait_result(ids[0]), 3);
    party.friends[2].link.restore();
}

/// Panics on the first question of the game that Cy is in: a bug inside one game.
struct Broken;

impl Spy for Broken {
    fn sent(&self, _seat: usize, game: &rf_engine::Game, _message: &serde_json::Value, kind: &str) {
        assert!(kind != "ask" || !game.players.iter().any(|p| p.name == "Cy"), "a bug, on purpose");
    }
}

#[test]
fn a_game_that_panics_ends_only_its_own_match() {
    let Some(world) = world() else { return eprintln!("no cards here") };
    let mut party = Party::new(&world, 4, 0, Some(Arc::new(Broken)));
    let ids = party.start(vec![party.plan(Kind::Duel, 1, &[0, 1]), party.plan(Kind::Duel, 1, &[2, 3])]);
    let broken = party.wait_result(ids[1]);
    assert!(broken.error.is_some() && broken.winner.is_none(), "{broken:?}");
    sound(&party.wait_result(ids[0]), 1);
}
