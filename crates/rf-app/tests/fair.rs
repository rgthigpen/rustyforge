//! The shuffle that everybody has a part in, and the check that plays a match again on each player's computer: an honest
//! host is never accused, whatever happens in the game, and a host that changes something is found out.

mod support;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rf_app::formats::Kind;
use rf_app::online::bot::{self, Options, Report};
use rf_app::online::client::{Client, Event};
use rf_app::online::deal::Proof;
use rf_app::online::net::Link;
use rf_app::online::proto::{Prefs, ToClient, ToHost};
use rf_app::online::room::{Config, Server};
use rf_app::online::witness::Checked;
use rf_app::seat::Reply;
use rf_app::world::World;
use rf_net::ClientEvent;
use support::*;

fn fine(games: u32) -> Checked {
    Checked { fine: games, ..Checked::default() }
}

/// Every person's check of one match, which has to find nothing.
fn honest(reports: &[Report], what: &str) {
    for r in reports {
        assert_eq!(r.checked.len(), 1, "{what}: {}: {} {:?}", r.name, r.ended, r.checked);
        let c = &r.checked[0];
        assert!(
            c.wrong.is_empty() && c.unknown == 0 && c.illegal.is_empty() && c.fine > 0,
            "{what}: {}: {c:?}",
            r.name
        );
    }
}

fn checks(world: &Arc<World>, o: &mut Options) {
    o.world = Some(Arc::clone(world));
}

/// Bots with everything on that a person can do: taking back, trying first, paying by hand, being stopped.
fn busy(i: usize, seed: i64, o: &mut Options) {
    o.undo_every = (seed + i as i64).rem_euclid(3).eq(&0).then_some(9 + seed.unsigned_abs() % 7);
    o.cancels = true;
    o.prefs = Some(Prefs {
        pay_by_hand: (seed + i as i64) % 2 == 0,
        stack_stop: (seed / 2 + i as i64) % 2 == 0,
        try_first: (seed / 4 + i as i64) % 2 == 0,
        mana_stop: seed % 5 == 0,
        ..Prefs::default()
    });
}

/// Matches of this kind for these seeds, a few at a time. `RUSTYFORGE_FAIR` multiplies how many.
fn many(kind: Kind, people: &[&str], computers: &[&str], seeds: std::ops::Range<i64>, themed: bool) {
    let Some(world) = world() else { return };
    let times: i64 = std::env::var("RUSTYFORGE_FAIR").ok().and_then(|t| t.parse().ok()).unwrap_or(1);
    let seeds: Vec<i64> = (seeds.start..seeds.start + (seeds.end - seeds.start) * times).collect();
    let next = AtomicU32::new(0);
    let faults = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                while let Some(&seed) = seeds.get(next.fetch_add(1, Ordering::SeqCst) as usize) {
                    let mut cfg = config(kind, people.len(), computers, 1, None);
                    if seed % 6 == 5 {
                        cfg.planechase = rf_app::setup::Planechase::new(true, seed % 12 == 5);
                    }
                    let (reports, _server) = play(
                        &world,
                        cfg,
                        people,
                        seed,
                        |i, o| {
                            checks(&world, o);
                            busy(i, seed, o);
                            if themed {
                                o.deck = themed_deck(&world, seed as u64 * 10 + i as u64);
                            }
                            o.concede_after = (seed % 7 == 3 && i == 0).then_some(60);
                            o.cut_every = (seed % 5 == 1).then_some(Duration::from_millis(700));
                        },
                        |_, _| {},
                    );
                    // (a deck made at random may not be legal: then there is no game)
                    if reports.iter().any(|r| r.ended == "the deck was refused") {
                        continue;
                    }
                    for r in &reports {
                        if r.checked.len() != 1 || r.checked[0] != fine(1) {
                            let line = format!("seed {seed}, {}: {:?}, {}", r.name, r.checked, r.ended);
                            eprintln!("{line}");
                            faults.lock().expect("faults").push(line);
                        }
                    }
                }
            });
        }
    });
    let faults = faults.into_inner().expect("faults");
    assert!(faults.is_empty(), "{} of {} games: {faults:#?}", faults.len(), seeds.len());
}

#[test]
fn honest_duels_are_found_fine() {
    many(Kind::Duel, &["Ann", "Bo"], &[], 100..112, false);
}

#[test]
fn honest_duels_with_hidden_cards_are_found_fine() {
    many(Kind::Duel, &["Ann", "Bo"], &[], 200..212, true);
}

#[test]
fn honest_games_with_computers_are_found_fine() {
    many(Kind::Duel, &["Ann"], &["Default"], 300..306, false);
}

#[test]
fn honest_commander_games_are_found_fine() {
    many(Kind::Commander, &["Ann", "Bo", "Cy"], &["Simple"], 400..402, false);
}

/// A match of three games is checked once, at its end, with all of its games.
#[test]
fn a_match_is_checked_when_it_is_over() {
    let Some(world) = world() else { return };
    let cfg = config(Kind::Duel, 2, &[], 3, None);
    let (reports, _server) = play(&world, cfg, &["Ann", "Bo"], 7, |_, o| checks(&world, o), |_, _| {});
    honest(&reports, "a match");
    for r in &reports {
        assert_eq!(r.checked[0].fine as usize, r.overs.len());
        assert!(r.overs.len() >= 2);
    }
}

// ---- hosts that cheat ---------------------------------------------------------------------------------------------------

type Change = Arc<dyn Fn(ToClient) -> Option<ToClient> + Send + Sync>;
type Answer = Arc<dyn Fn(ToHost) -> ToHost + Send + Sync>;

/// A connection to a host that changes what it says on the way: `None` keeps a message back.
struct Crooked {
    link: Arc<dyn Link>,
    change: Change,
    /// What the host makes of what it is sent.
    takes: Answer,
}

impl Link for Crooked {
    fn send(&self, bytes: &[u8]) -> bool {
        let message = (self.takes)(serde_json::from_slice(bytes).expect("a message"));
        self.link.send(&serde_json::to_vec(&message).expect("a message"))
    }

    fn events(&self) -> Option<Receiver<ClientEvent>> {
        let from = self.link.events()?;
        let (tx, rx) = mpsc::channel();
        let (change, link) = (Arc::clone(&self.change), Arc::clone(&self.link));
        std::thread::spawn(move || {
            while let Ok(ev) = from.recv() {
                let ev = match ev {
                    ClientEvent::Message(bytes) => {
                        let message = serde_json::from_slice(&bytes).expect("a message");
                        let asks = matches!(message, ToClient::Undo { by: Some(_) });
                        let Some(message) = change(message) else {
                            // nobody is asked, and the host goes on as if they had said yes
                            if asks {
                                link.send(&serde_json::to_vec(&ToHost::Vote { allow: true }).expect("a message"));
                            }
                            continue;
                        };
                        ClientEvent::Message(serde_json::to_vec(&message).expect("a message"))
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

/// One duel in which Ann's host is crooked: what her check says. Bo's host is not.
fn crooked(
    cfg: Config,
    seed: i64,
    change: impl Fn(ToClient) -> Option<ToClient> + Send + Sync + 'static,
) -> Option<Checked> {
    crooked_both(cfg, seed, change, |m| m, None)
}

/// The same, where the host also takes what it is sent for something else, and Bo takes back answers.
fn crooked_both(
    cfg: Config,
    seed: i64,
    change: impl Fn(ToClient) -> Option<ToClient> + Send + Sync + 'static,
    takes: impl Fn(ToHost) -> ToHost + Send + Sync + 'static,
    undo_every: Option<u64>,
) -> Option<Checked> {
    let world = world()?;
    let server = Server::start(Arc::clone(&world), None, cfg, None).expect("a room");
    server.lock().auto = true;
    let link = Arc::new(server.gateway.memory.join("Ann"));
    let ann: Arc<dyn Link> = Arc::new(Crooked { link, change: Arc::new(change), takes: Arc::new(takes) });
    let bo: Arc<dyn Link> = Arc::new(server.gateway.memory.join("Bo"));
    let run = |link: Arc<dyn Link>, name: &str, seed: i64| {
        let mut o = Options::new(name, &deck_text(&world, Kind::Duel, seed), seed as u64);
        checks(&world, &mut o);
        o.undo_every = undo_every.filter(|_| name == "Bo");
        std::thread::spawn(move || bot::run(link, o))
    };
    let (ann, bo) = (run(ann, "Ann", seed), run(bo, "Bo", seed + 1));
    let ann = ann.join().expect("Ann");
    bo.join().expect("Bo");
    assert_eq!(ann.checked.len(), 1, "{}", ann.ended);
    Some(ann.checked[0].clone())
}

fn duel() -> Config {
    config(Kind::Duel, 2, &[], 1, None)
}

fn proof(change: impl Fn(&mut Proof) + Send + Sync + 'static) -> impl Fn(ToClient) -> Option<ToClient> + Send + Sync {
    move |m| {
        Some(match m {
            ToClient::Proof { mut proof, last } => {
                change(&mut proof);
                ToClient::Proof { proof, last }
            }
            other => other,
        })
    }
}

fn found(checked: Option<Checked>, words: &str) {
    let Some(c) = checked else { return };
    assert!(c.fine == 0 && c.wrong.len() == 1 && c.wrong[0].contains(words), "{words}: {c:?}");
}

/// The same way with nothing changed: what the others find is what was changed.
#[test]
fn nothing_changed_is_found_fine() {
    if let Some(c) = crooked(duel(), 31, Some) {
        assert_eq!(c, fine(1));
    }
}

/// The host deals from a shuffle that it chose itself.
#[test]
fn a_shuffle_of_the_hosts_own_is_found() {
    found(crooked(Config { key: Some([7; 32]), ..duel() }, 41, Some), "turn");
}

/// The host picks another secret when it knows the numbers of the others, or changes a deck after the deal.
#[test]
fn a_secret_or_a_deck_changed_after_the_deal_is_found() {
    let words = "changed after the deal";
    found(crooked(duel(), 51, proof(|p| p.secret = "ab".repeat(32))), words);
    found(crooked(duel(), 52, proof(|p| p.terms = p.terms.replacen("\"count\":1", "\"count\":2", 1))), words);
}

#[test]
fn a_number_that_was_left_out_of_the_shuffle_is_found() {
    found(crooked(duel(), 61, proof(|p| p.shares = p.shares.iter().map(|_| None).collect())), "Your number");
}

/// The host says that the other player sent another number.
#[test]
fn another_number_for_somebody_else_is_found() {
    let change = proof(|p| {
        let other = p.shares.len() - 1;
        p.shares[other] = Some("cd".repeat(32));
    });
    found(crooked(duel(), 66, change), "changed after yours was known");
}

/// A record with one answer more or less, or that stops too soon.
#[test]
fn a_changed_record_is_found() {
    let half = |p: &mut Proof| {
        let tape = p.tape.take().unwrap_or_default();
        p.tape = Some(tape[..tape[..tape.len() / 2].rfind(' ').unwrap_or(0)].to_owned());
    };
    found(crooked(duel(), 71, proof(half)), "turn");
    let more = |p: &mut Proof| p.tape = Some(p.tape.take().unwrap_or_default() + " p 0");
    found(crooked(duel(), 72, proof(more)), "went on");
}

#[test]
fn no_record_is_found() {
    // the check waits for it, but not for ever
    let c = crooked(duel(), 81, |m| (!matches!(m, ToClient::Proof { .. })).then_some(m));
    found(c, "no record");
}

/// The player is shown a board that the game never had, on their tenth question.
#[test]
fn a_board_that_was_not_so_is_found() {
    let asked = AtomicU32::new(0);
    let change = move |m| {
        Some(match m {
            ToClient::Ask { mut ask } => {
                if ask["trying"].is_null() && asked.fetch_add(1, Ordering::SeqCst) == 9 {
                    ask["board"]["players"][1]["life"] = 13.into();
                }
                ToClient::Ask { ask }
            }
            other => other,
        })
    };
    found(crooked(duel(), 91, change), "What you were shown on turn");
}

/// The host leaves out something that the player could have done. The cards are shuffled anew each time, so a game can
/// be over before there was anything to leave out; then another one is played.
#[test]
fn a_choice_that_was_kept_back_is_found() {
    for seed in 95..105 {
        let done = Arc::new(AtomicU32::new(0));
        let count = Arc::clone(&done);
        let change = move |m| {
            Some(match m {
                ToClient::Ask { mut ask } => {
                    let many = ask["priority"] == true && ask["choices"].as_array().is_some_and(|c| c.len() > 2);
                    if many && ask["trying"].is_null() && count.fetch_add(1, Ordering::SeqCst) == 2 {
                        ask["choices"].as_array_mut().and_then(Vec::pop);
                    }
                    ToClient::Ask { ask }
                }
                other => other,
            })
        };
        let checked = crooked(duel(), seed, change);
        if checked.is_none() || done.load(Ordering::SeqCst) > 2 {
            return found(checked, "What you were shown on turn");
        }
        eprintln!("seed {seed}: nothing was left out in this game");
    }
    panic!("nothing was left out in any game");
}

/// The player's fifth land or spell is taken for a pass.
#[test]
fn an_answer_that_was_changed_is_found() {
    let acted = AtomicU32::new(0);
    let takes = move |m| match m {
        ToHost::Answer { q, reply: Reply::Pick(v) } if v.len() == 1 && v[0] != 0 => {
            let fifth = acted.fetch_add(1, Ordering::SeqCst) == 4;
            ToHost::Answer { q, reply: Reply::Pick(if fifth { vec![0] } else { v }) }
        }
        other => other,
    };
    found(crooked_both(duel(), 101, Some, takes, None), "The host answered for you");
}

/// The host lets the other player take back what they did, and doesn't ask.
#[test]
fn taking_back_without_asking_is_found() {
    let change = |m| (!matches!(m, ToClient::Undo { by: Some(_) })).then_some(m);
    found(crooked_both(duel(), 111, change, |m| m, Some(8)), "Bo took back an action");
}

/// Somebody leaves in the middle: who stays has a game that is checked to its end.
#[test]
fn a_game_that_somebody_left_is_found_fine() {
    let Some(world) = world() else { return };
    let server =
        Server::start(Arc::clone(&world), None, config(Kind::Commander, 3, &[], 1, None), None).expect("a room");
    server.lock().auto = true;
    let run = |name: &'static str, seed: i64, patience: u64| {
        let link: Arc<dyn Link> = Arc::new(server.gateway.memory.join(name));
        let mut o = Options::new(name, &deck_text(&world, Kind::Commander, seed), seed as u64);
        checks(&world, &mut o);
        let (leaving, asked) = (Arc::clone(&link), AtomicU32::new(0));
        o.watch = Some(Box::new(move |ev, _| {
            if patience > 0 && matches!(ev, Event::Ask(_)) && asked.fetch_add(1, Ordering::SeqCst) == 40 {
                leaving.leave();
            }
        }));
        o.patience = Duration::from_secs(if patience > 0 { patience } else { 90 });
        if patience > 0 {
            o.world = None;
        }
        std::thread::spawn(move || bot::run(link, o))
    };
    let bots = [run("Ann", 121, 0), run("Bo", 122, 0), run("Cy", 123, 2)];
    let reports: Vec<Report> = bots.into_iter().map(|b| b.join().expect("a bot")).collect();
    honest(&reports[..2], "somebody left");
}

/// The other player leaves while an answer is on its way: the host has answered for this player before theirs came, and
/// is not accused of it, as nothing was left to decide.
#[test]
fn an_answer_that_came_after_the_other_had_left_is_found_fine() {
    let Some(world) = world() else { return };
    let server = Server::start(Arc::clone(&world), None, duel(), None).expect("a room");
    server.lock().auto = true;
    let (tx, rx) = mpsc::channel();
    let join = |name: &'static str, seed: i64| {
        let link: Arc<dyn Link> = Arc::new(server.gateway.memory.join(name));
        // Ann's answers come too late: the host drops them, like those to a question that is over
        let takes: Answer = Arc::new(move |m| match m {
            ToHost::Answer { q, reply } if name == "Ann" => ToHost::Answer { q: q + 1000, reply },
            other => other,
        });
        let link: Arc<dyn Link> = Arc::new(Crooked { link, change: Arc::new(Some), takes });
        let tx = tx.clone();
        let client = Client::start_checking(link, None, Some(Arc::clone(&world)), move |ev, _| {
            let _ = tx.send((name, ev));
        });
        let client = client.expect("a client");
        client.deck(&deck_text(&world, Kind::Duel, seed));
        client.ready(true);
        client
    };
    let (ann, bo) = (join("Ann", 141), join("Bo", 142));
    let checked = loop {
        match rx.recv_timeout(Duration::from_secs(60)).expect("the check") {
            ("Ann", Event::Ask(ask)) => {
                assert!(ann.answer(ask["q"].as_u64().expect("a number"), Reply::Pick(vec![1])));
                bo.leave();
            }
            (_, Event::Ask(ask)) => {
                bo.answer(ask["q"].as_u64().expect("a number"), Reply::Pick(vec![0]));
            }
            ("Ann", Event::Checked(c)) => break c,
            _ => {}
        }
    };
    assert_eq!(checked, fine(1));
}

/// The room of the next two tests: Ann and Bo play as bots, and Cy's program is at `link`.
fn table_of_three(world: &Arc<World>) -> (Server, Vec<std::thread::JoinHandle<Report>>) {
    let cfg = config(Kind::Commander, 3, &[], 1, None);
    let server = Server::start(Arc::clone(world), None, cfg, None).expect("a room");
    server.lock().auto = true;
    let bots = ["Ann", "Bo"].into_iter().enumerate().map(|(i, name)| {
        let link: Arc<dyn Link> = Arc::new(server.gateway.memory.join(name));
        let mut o = Options::new(name, &deck_text(world, Kind::Commander, 131 + i as i64), 131 + i as u64);
        checks(world, &mut o);
        std::thread::spawn(move || bot::run(link, o))
    });
    let bots = bots.collect();
    (server, bots)
}

/// Somebody leaves when everybody's hashes are there, and their number is not: the others are dealt another game, which
/// is checked and found fine.
#[test]
fn somebody_leaves_while_the_cards_are_dealt() {
    let Some(world) = world() else { return };
    let (server, bots) = table_of_three(&world);
    let link: Arc<dyn Link> = Arc::new(server.gateway.memory.join("Cy"));
    let (leaving, seals) = (Arc::clone(&link), Arc::new(AtomicU32::new(0)));
    let seen = Arc::clone(&seals);
    let change: Change = Arc::new(move |m| {
        if matches!(m, ToClient::Seals { .. }) {
            seen.fetch_add(1, Ordering::SeqCst);
            leaving.leave();
            return None;
        }
        Some(m)
    });
    let cy = Arc::new(Crooked { link, change, takes: Arc::new(|m| m) });
    let o = Options::new("Cy", &deck_text(&world, Kind::Commander, 133), 133);
    let cy =
        std::thread::spawn(move || bot::run(cy as Arc<dyn Link>, Options { patience: Duration::from_secs(5), ..o }));
    let reports: Vec<Report> = bots.into_iter().map(|b| b.join().expect("a bot")).collect();
    cy.join().expect("Cy");
    assert_eq!(seals.load(Ordering::SeqCst), 1);
    honest(&reports, "somebody left the deal");
}

/// Somebody's program is closed and opened again at that moment: the number went with it, and the game is dealt again.
#[test]
fn a_program_that_is_opened_again_while_the_cards_are_dealt() {
    let Some(world) = world() else { return };
    let (server, _bots) = table_of_three(&world);
    let link: Arc<dyn Link> = Arc::new(server.gateway.memory.join("Cy"));
    let (tx, rx) = mpsc::channel();
    let sealed = Mutex::new(tx.clone());
    let change: Change = Arc::new(move |m| {
        if matches!(m, ToClient::Seals { .. }) {
            let _ = sealed.lock().expect("the channel").send(None);
            return None;
        }
        Some(m)
    });
    let cy: Arc<dyn Link> = Arc::new(Crooked { link, change, takes: Arc::new(|m| m) });
    let first = Client::start_as(cy, None, move |ev, _| {
        let _ = tx.send(Some(ev));
    });
    let first = first.expect("a client");
    let (mut token, wait) = (String::new(), Duration::from_secs(60));
    loop {
        match rx.recv_timeout(wait).expect("the hashes") {
            Some(Event::Welcome { token: t, .. }) => {
                token = t;
                first.deck(&deck_text(&world, Kind::Commander, 133));
                first.ready(true);
            }
            Some(_) => {}
            None => break,
        }
    }
    let (tx, asked) = mpsc::channel();
    let again: Arc<dyn Link> = Arc::new(server.gateway.memory.join("Cy"));
    let _second = Client::start_as(again, Some(token), move |ev, _| {
        if matches!(ev, Event::Ask(_) | Event::Watch(_)) {
            let _ = tx.send(());
        }
    });
    asked.recv_timeout(wait).expect("the game begins");
}
