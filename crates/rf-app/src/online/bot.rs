//! A person made of code, for tests and for trying: joins a room with a deck, says it is ready, and answers every
//! question with the `Brain`'s random allowed answer. It can cut its connection now and then and give up a game.

use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::client::{Client, Event};
use super::net::Link;
use super::proto::{Manage, Prefs, RoomView};
use super::robot::Brain;
use super::witness::Checked;
use crate::seat::Reply;
use crate::world::World;

/// How long a bot waits for the check of its match.
const CHECK_WITHIN: Duration = Duration::from_secs(180);

/// What a bot hands every message to.
pub type Log = Box<dyn FnMut(&str) + Send>;
/// What a bot hands every event to, with its size in bytes.
pub type Watch = Box<dyn FnMut(&Event, usize) + Send>;

pub struct Options {
    pub name: String,
    /// The deck, as the text of a `.dck` file.
    pub deck: String,
    pub seed: u64,
    /// Cuts the connection this often (`Link::cut`).
    pub cut_every: Option<Duration>,
    /// Concedes after answering this many questions.
    pub concede_after: Option<u64>,
    /// Gets every message as text, as it came.
    pub log: Option<Log>,
    pub prefs: Option<Prefs>,
    /// Gets every message, with its size in bytes.
    pub watch: Option<Watch>,
    /// Gives up waiting after this long without any message.
    pub patience: Duration,
    /// Asks for the game's log, and keeps what comes (`Report::log`).
    pub reads_log: bool,
    /// Asks to take its last answer back instead of answering, after it answered this many questions since the last
    /// time (when the question offers it).
    pub undo_every: Option<u64>,
    /// What it says when somebody else asks to take an answer back.
    pub allows_undo: bool,
    /// Without `prefs`: pays mana by hand, and is stopped for what an opponent puts on the stack. Both make many
    /// more questions, so a test asks for them only where they are what it is about.
    pub pays_by_hand: bool,
    pub stops_for_stack: bool,
    /// Takes back what it tries now and then, and gives up paying (`Brain::cancels`).
    pub cancels: bool,
    /// Checks each match when it is over (`Report::checked`), and waits for that before it leaves.
    pub world: Option<Arc<World>>,
    /// Comes as the owner of a server's table, with the owner's token.
    pub owner: Option<String>,
    /// As the owner: once this many people are ready, the other seats stay empty and the match is started.
    pub start_with: Option<usize>,
}

impl Options {
    pub fn new(name: &str, deck: &str, seed: u64) -> Self {
        Self {
            name: name.to_owned(),
            deck: deck.to_owned(),
            seed,
            cut_every: None,
            concede_after: None,
            log: None,
            prefs: None,
            watch: None,
            patience: Duration::from_secs(120),
            reads_log: false,
            undo_every: None,
            allows_undo: true,
            pays_by_hand: false,
            stops_for_stack: false,
            cancels: false,
            world: None,
            owner: None,
            start_with: None,
        }
    }
}

/// What happened to a bot.
#[derive(Debug, Default, Clone)]
pub struct Report {
    /// The name the host gave.
    pub name: String,
    pub questions: u64,
    pub watches: u64,
    pub messages: u64,
    pub bytes: u64,
    pub overs: Vec<Value>,
    /// Why it stopped.
    pub ended: String,
    pub room: Option<RoomView>,
    /// What the host said of the deck, if it was refused.
    pub refused: Option<(String, String)>,
    pub cuts: u32,
    /// The last message that came, cut short: to see where a game stopped.
    pub last: String,
    /// The entries of the log that it asked for, as they came.
    pub log: Vec<Value>,
    /// How often it asked to take an answer back, and how often somebody else asked it.
    pub undos: u64,
    pub undo_asked: u64,
    /// What came out of the checks of its matches.
    pub checked: Vec<Checked>,
}

/// Asks for the log from `have` on, at most as often as the host allows.
fn more_log(client: &Client, have: usize, last: &mut Option<Instant>) {
    if let Some(t) = last {
        std::thread::sleep(Duration::from_millis(60).saturating_sub(t.elapsed()));
    }
    *last = Some(Instant::now());
    client.log(u32::try_from(have).unwrap_or(u32::MAX));
}

/// Whether the bot asks to take its last answer back instead of answering this question (`Options::undo_every`).
/// `answered` counts the answers since it last did, of those that can be taken back: only to a question that offers
/// taking back. A notice to click away, or the question as it stays while the others are asked, is no answer that the
/// host keeps. Counted as one, the bot takes back the only answer it gave since the last time, again and again, and
/// the game never goes on.
fn takes_back(ask: &Value, every: Option<u64>, answered: &mut u64) -> bool {
    if !matches!(ask["undo"].as_str(), Some("free" | "ask")) {
        return false;
    }
    if every.is_some_and(|n| *answered >= n) {
        *answered = 0;
        return true;
    }
    *answered += 1;
    false
}

/// Plays until the match is over, the bot is out of the room, or nothing comes for `patience`.
pub fn run(link: Arc<dyn Link>, mut o: Options) -> Report {
    let (tx, rx) = mpsc::channel::<(Event, usize)>();
    let owner = o.owner.clone();
    let Some(client) = Client::start_owning(Arc::clone(&link), None, owner, o.world.clone(), move |ev, n| {
        let _ = tx.send((ev, n));
    }) else {
        return Report { ended: "no link".into(), ..Report::default() };
    };
    let mut brain = Brain::new(o.seed);
    brain.cancels = o.cancels;
    let mut report = Report::default();
    let mut last_q = 0u64;
    let mut conceded = false;
    // answers given since the last one was taken back
    let mut answered = 0u64;
    let mut cut_at = o.cut_every.map(|d| Instant::now() + d);
    // the log: how much of it was read, whether it is asked for now, and when it was asked for last
    let (mut have, mut asking, mut asked_at) = (0usize, false, None::<Instant>);
    loop {
        if let (Some(t), Some(every)) = (cut_at, o.cut_every)
            && Instant::now() >= t
        {
            link.cut();
            report.cuts += 1;
            cut_at = Some(Instant::now() + every);
        }
        let wait = match cut_at {
            Some(t) => t.saturating_duration_since(Instant::now()).min(o.patience),
            None => o.patience,
        };
        let (ev, size) = match rx.recv_timeout(wait) {
            Ok(m) => m,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if cut_at.is_some_and(|t| Instant::now() >= t) {
                    continue;
                }
                report.ended = format!("nothing came, after: {}", report.last);
                break;
            }
            Err(_) => {
                report.ended = "the link ended".into();
                break;
            }
        };
        report.messages += 1;
        report.bytes += size as u64;
        if let Some(w) = &mut o.watch {
            w(&ev, size);
        }
        if let Some(log) = &mut o.log {
            log(&describe(&ev));
        }
        report.last = match &ev {
            Event::Ask(a) => format!("ask {} q {} {:?}", a["asks"], a["q"], a["question"]),
            Event::Watch(w) => format!("watch waiting {} away {}", w["waiting"], w["away"]),
            other => describe(other).chars().take(200).collect(),
        };
        let told = match &ev {
            Event::Ask(a) => a["board"]["log_len"].as_u64(),
            Event::Watch(w) => w["board"]["log_len"].as_u64(),
            Event::Over(o) => o["view"]["log_len"].as_u64(),
            _ => None,
        };
        if o.reads_log && !asking && told.is_some_and(|n| n as usize > have) {
            asking = true;
            more_log(&client, have, &mut asked_at);
        }
        match ev {
            Event::Log(l) => {
                let entries = l["entries"].as_array().cloned().unwrap_or_default();
                have = l["from"].as_u64().unwrap_or(0) as usize + entries.len();
                report.log.extend(entries);
                asking = o.reads_log && l["total"].as_u64().is_some_and(|n| n as usize > have);
                if asking {
                    more_log(&client, have, &mut asked_at);
                }
            }
            Event::Welcome { name, .. } => {
                report.name = name;
                let quick = Prefs { pay_by_hand: o.pays_by_hand, stack_stop: o.stops_for_stack, ..Prefs::default() };
                client.prefs(o.prefs.clone().unwrap_or(quick));
                client.deck(&o.deck);
            }
            Event::Verdict { ok, short, long } => {
                if ok {
                    client.ready(true);
                } else {
                    report.refused = Some((short.unwrap_or_default(), long.unwrap_or_default()));
                    report.ended = "the deck was refused".into();
                    break;
                }
            }
            Event::Room(room) => {
                if let Some(n) = o.start_with
                    && room.yours
                    && room.phase == "lobby"
                    && room.seats.iter().filter(|s| s.who == "person" && s.ready).count() >= n
                {
                    o.start_with = None;
                    for (seat, _) in room.seats.iter().enumerate().filter(|(_, s)| s.who == "open") {
                        client.manage(Manage::Nobody { seat });
                    }
                    client.manage(Manage::Start);
                }
                let mine = room.you.and_then(|i| room.seats.get(i));
                let ready_again =
                    matches!(room.phase.as_str(), "between" | "lobby") && mine.is_some_and(|s| !s.ready && s.deck_ok);
                let over = room.phase == "over";
                report.room = Some(room);
                if over {
                    report.ended = "the match is over".into();
                    break;
                }
                if ready_again {
                    client.ready(true);
                }
            }
            Event::Ask(ask) => {
                report.questions += 1;
                let q = ask["q"].as_u64().unwrap_or(0);
                if q == last_q {
                    continue;
                }
                last_q = q;
                if !conceded && o.concede_after.is_some_and(|n| report.questions > n) {
                    conceded = true;
                    client.concede();
                }
                if takes_back(&ask, o.undo_every, &mut answered) {
                    report.undos += 1;
                    client.answer(q, Reply::Undo);
                    continue;
                }
                client.answer(q, brain.answer(&ask));
            }
            Event::Watch(_) => report.watches += 1,
            Event::Absent(_) => {}
            Event::Undo(by) => {
                if by.is_some() {
                    report.undo_asked += 1;
                    client.vote(o.allows_undo);
                }
            }
            Event::Over(v) => report.overs.push(v),
            Event::Gone(why) => {
                report.ended = format!("gone: {why}");
                break;
            }
            Event::Closed(why) => {
                report.ended = format!("closed: {why}");
                break;
            }
            Event::Back => asking = false,
            Event::Away => {}
            // a bot does not watch, and plays in no draft
            Event::Matches(_) | Event::Spectating { .. } | Event::Spectated(_) | Event::Audience(_) => {}
            Event::Limited(_) | Event::Tour(_) | Event::Yours { .. } | Event::List(_) => {}
            Event::Checked(c) => report.checked.push(c),
            Event::Managed { error, .. } => {
                if let Some(e) = error {
                    report.ended = format!("refused: {e}");
                    break;
                }
            }
        }
    }
    // the check comes after the end of the match, which may be the end of the room
    let end = Instant::now() + CHECK_WITHIN;
    while o.world.is_some() && report.checked.is_empty() && Instant::now() < end {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok((Event::Checked(c), _)) => report.checked.push(c),
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => break,
        }
    }
    client.leave();
    report
}

fn describe(ev: &Event) -> String {
    match ev {
        Event::Welcome { name, .. } => json!({ "welcome": name }).to_string(),
        Event::Room(r) => json!({ "room": r }).to_string(),
        Event::Ask(a) => json!({ "ask": a }).to_string(),
        Event::Watch(w) => json!({ "watch": w }).to_string(),
        Event::Absent(a) => json!({ "absent": a }).to_string(),
        Event::Undo(by) => json!({ "undo": by }).to_string(),
        Event::Over(o) => json!({ "over": o }).to_string(),
        Event::Log(l) => json!({ "log": l }).to_string(),
        Event::List(l) => json!({ "list": l }).to_string(),
        Event::Verdict { ok, short, long } => {
            json!({ "verdict": { "ok": ok, "short": short, "long": long } }).to_string()
        }
        Event::Yours { brought, now } => json!({ "yours": { "brought": brought, "now": now } }).to_string(),
        Event::Gone(w) => json!({ "gone": w }).to_string(),
        Event::Away => json!({ "away": true }).to_string(),
        Event::Back => json!({ "back": true }).to_string(),
        Event::Closed(w) => json!({ "closed": w }).to_string(),
        Event::Matches(m) => json!({ "matches": m }).to_string(),
        Event::Spectating { id, on, why } => json!({ "spectating": { "id": id, "on": on, "why": why } }).to_string(),
        Event::Spectated(v) => json!({ "spectated": v }).to_string(),
        Event::Audience(n) => json!({ "audience": n }).to_string(),
        Event::Limited(s) => json!({ "event": s }).to_string(),
        Event::Tour(t) => json!({ "tour": t }).to_string(),
        Event::Checked(c) => format!("{c:?}"),
        Event::Managed { seq, error } => json!({ "managed": { "seq": seq, "error": error } }).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As it went in a room: the bot took an answer back, answered the question that stays while the others are asked,
    /// gave one real answer and clicked a notice away. The next question is where it was before, so it has to answer
    /// it: taking back there undoes the one real answer, and the same four questions come for ever.
    #[test]
    fn what_cannot_be_taken_back_does_not_count_towards_the_next_time() {
        let offers = |undo: &str| json!({ "undo": undo });
        let mut answered = 3;
        assert!(takes_back(&offers("ask"), Some(3), &mut answered));
        assert!(!takes_back(&offers("asking"), Some(3), &mut answered));
        assert!(!takes_back(&offers("ask"), Some(3), &mut answered));
        assert!(!takes_back(&json!({ "notice": "Nothing found" }), Some(3), &mut answered));
        assert!(!takes_back(&offers("ask"), Some(3), &mut answered));
        // after three answers that can be taken back, it takes one back again
        assert!(!takes_back(&offers("free"), Some(3), &mut answered));
        assert!(takes_back(&offers("free"), Some(3), &mut answered));
    }
}
