//! A draft or sealed event with friends as the app of one person has it: what the host said last, and what the screens
//! are answered, made of it with the functions of the offline event (`limited/hub.rs`). The host checks what counts;
//! what only helps (a deck built for the person, what a deck is like, who may lead) is worked out here from the
//! person's own pool. No window in it: `main.rs` and the tests' robots use the same.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::event_msg::{Act, DeckSent, Stack, Stage, State};
use super::proto::ToHost;
use crate::builder::Draft;
use crate::decks::Line;
use crate::limited::events::{Event, EventKind};
use crate::limited::hub::{Hub, Tables};
use crate::limited::packs::Card;
use crate::limited::products::{DoublePick, Kind, Product};

/// What an online event's id begins with; an offline event's never does.
const PREFIX: &str = "online-";

/// Whether this is the id of an event with friends.
pub fn is_online(id: &str) -> bool {
    id.starts_with(PREFIX)
}

pub fn id_of(state: &State) -> String {
    format!("{PREFIX}{}", state.serial)
}

/// How long the host's answer to a message is waited for.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Held {
    state: Option<State>,
    /// When the time of the pick runs out.
    until: Option<Instant>,
    /// The number of the last message sent.
    seq: u32,
    /// The round whose match the page was last sent to.
    seen: (u32, usize),
    /// The room is over for this person.
    closed: bool,
    /// The match that is watched: its number in the room, and the seat of the event whose side is at the bottom.
    watching: Option<(u32, usize)>,
}

/// The last that the host said, and those who wait for it to answer.
#[derive(Default)]
pub struct Inbox {
    held: Mutex<Held>,
    came: Condvar,
}

impl Inbox {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The host said how the event is. What the page is to be told: the phase, the round, whether the person has a match
    /// to play, and whether it has just begun (`begins`), so that the table is shown. `back`: this is the first word of
    /// the event, so a match in it was under way already, and what it asks may be on the table before this comes.
    pub fn receive(&self, state: State) -> Value {
        let mut held = self.held();
        held.until = state.time_left.map(|s| Instant::now() + Duration::from_secs(s));
        // after the app was closed the count goes on from where the host has it
        held.seq = held.seq.max(state.ack);
        let round = round_of(&state);
        let playing = playing(&state);
        let back = held.state.is_none();
        let begins = playing && held.seen != (state.serial, round);
        if begins {
            held.seen = (state.serial, round);
            // the room stopped showing what was watched
            held.watching = None;
        }
        let push = json!({
            "online": true, "id": id_of(&state), "phase": phase_word(&state), "round": round,
            "playing": playing, "begins": begins, "back": back, "picks": state.pool.len(),
        });
        held.state = Some(state);
        self.came.notify_all();
        push
    }

    /// The room is over, or another is joined.
    pub fn clear(&self) {
        let mut held = self.held();
        (held.state, held.until, held.seq, held.seen, held.closed) = (None, None, 0, (0, 0), false);
        held.watching = None;
        self.came.notify_all();
    }

    pub fn close(&self) {
        self.held().closed = true;
        self.came.notify_all();
    }

    /// The match that is watched, if one is.
    pub fn watching(&self) -> Option<(u32, usize)> {
        self.held().watching
    }

    /// Nothing is watched any more: whether something was.
    pub fn unwatched(&self) -> bool {
        self.held().watching.take().is_some()
    }

    pub fn state(&self) -> Option<State> {
        self.held().state.clone()
    }

    /// The state of the event with this id.
    pub fn of(&self, id: &str) -> Result<State, String> {
        self.state().filter(|s| id_of(s) == id).ok_or_else(|| "That event is over.".to_owned())
    }

    /// Seconds left for the pick in front of the person, if there is a limit.
    pub fn time_left(&self) -> Option<u64> {
        self.held().until.map(|t| (t.saturating_duration_since(Instant::now()).as_millis() as u64).div_ceil(1000))
    }

    /// The number that the next message gets.
    pub fn next_seq(&self) -> u32 {
        let mut held = self.held();
        held.seq += 1;
        held.seq
    }

    /// Waits until the host has handled message `seq`: how the event is then.
    pub fn answered(&self, seq: u32) -> Result<State, String> {
        let end = Instant::now() + PATIENCE;
        let mut held = self.held();
        loop {
            if let Some(s) = held.state.as_ref().filter(|s| s.ack >= seq) {
                return Ok(s.clone());
            }
            let left = end.saturating_duration_since(Instant::now());
            if held.closed || left.is_zero() {
                return Err("The host can't be reached.".to_owned());
            }
            held = self.came.wait_timeout(held, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

fn phase_word(s: &State) -> &'static str {
    match s.stage {
        Stage::Draft => "draft",
        Stage::Build => "build",
        Stage::Rounds => "rounds",
        Stage::Over => "over",
    }
}

fn round_of(s: &State) -> usize {
    s.table.rounds.len().max(s.table.pods.len())
}

/// Whether this seat has a match of the round that is not over.
fn in_match(s: &State, seat: usize) -> bool {
    if s.stage == Stage::Over {
        return false;
    }
    if s.commander {
        s.table.pods.last().is_some_and(|r| r.tables.iter().any(|t| !t.done && t.place_of(seat).is_some()))
    } else {
        s.table.rounds.last().is_some_and(|r| r.matches.iter().any(|m| !m.done && m.against(seat).is_some()))
    }
}

/// Whether the person has a match to play now.
pub fn playing(s: &State) -> bool {
    in_match(s, s.you as usize)
}

/// Cards as lines of a deck, the same printing counted together.
fn lines(cards: &[Card]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    for c in cards {
        let line = c.line(1);
        match out.iter_mut().find(|l| l.name == line.name && l.set == line.set && l.art == line.art) {
            Some(l) => l.count += 1,
            None => out.push(line),
        }
    }
    out
}

/// The deck of a builder as it is sent to the host.
pub fn deck_sent(draft: &Draft) -> DeckSent {
    let stacks = |lines: &[Line]| {
        lines
            .iter()
            .filter(|l| l.count > 0)
            .map(|l| Stack {
                n: u16::try_from(l.count).unwrap_or(u16::MAX),
                name: l.name.clone(),
                set: l.set.clone(),
                number: l.art.as_ref().map(|a| a.trim_matches(['[', ']']).to_owned()),
            })
            .collect()
    };
    DeckSent { name: draft.name.clone(), main: stacks(&draft.main), commanders: stacks(&draft.commander) }
}

/// The person's part of the event as the offline screens' functions take it.
fn own(hub: &Hub, s: &State) -> Event {
    let product = Product {
        id: "online".to_owned(),
        kind: Kind::Mix,
        name: s.name.clone(),
        code: None,
        date: None,
        sets: Vec::new(),
        draft_packs: 0,
        sealed_packs: 0,
        land_set: s.land_set.clone(),
        recommended_pod: 8,
        max_pod: 8,
        max_sealed: 8,
        double_pick: DoublePick::Never,
        commander: s.commander,
        match_players: 2,
    };
    let kind = if s.draft { EventKind::Draft } else { EventKind::Sealed };
    let mut ev = Event::of_one(kind, &s.name, &product, s.land_set.clone(), 0);
    ev.id = id_of(s);
    ev.commander = s.commander;
    ev.lead = s.lead.clone();
    ev.seats[0].pool = s.pool.clone();
    let deck = Draft {
        name: s.deck_name.clone(),
        kind: "duel".to_owned(),
        main: lines(&s.deck),
        commander: lines(&s.deck_commanders),
        limited: true,
        ..Draft::default()
    };
    if !s.deck.is_empty() || !s.deck_commanders.is_empty() {
        hub.keep_deck(&mut ev, &deck);
    }
    ev.deck_name = s.deck_name.clone();
    ev
}

fn people(s: &State) -> Value {
    s.people
        .iter()
        .map(|p| json!({ "name": p.name, "ready": p.ready, "away": p.away, "left": p.left, "packs": p.packs }))
        .collect()
}

fn me(s: &State) -> bool {
    s.people.get(s.you as usize).is_some_and(|p| p.ready)
}

/// The window's commands for an event with friends, as the person at it: what they ask is answered from what the host
/// said, and what they do is sent with `send`. `main.rs` makes one of the joined client, the tests of a robot's.
pub struct Screens<'a> {
    pub hub: &'a Hub,
    pub inbox: &'a Inbox,
    pub send: &'a dyn Fn(&ToHost) -> bool,
}

impl Screens<'_> {
    fn tell(&self, act: Act) -> Result<u32, String> {
        let seq = self.inbox.next_seq();
        if (self.send)(&ToHost::Event { seq, act }) { Ok(seq) } else { Err("The host can't be reached.".to_owned()) }
    }

    /// Sends what the person does, and waits for how the event is then.
    fn act(&self, act: Act) -> Result<State, String> {
        let state = self.inbox.answered(self.tell(act)?)?;
        match &state.refused {
            Some(why) => Err(why.clone()),
            None => Ok(state),
        }
    }

    fn view(&self, s: &State) -> Value {
        open(self.hub, s, self.inbox.time_left())
    }

    /// `limited_open`.
    pub fn open(&self, id: &str) -> Result<Value, String> {
        Ok(self.view(&self.inbox.of(id)?))
    }

    /// `limited_pick`: a pick that comes too late is not an error, and is answered with what is there now. `seen` is how
    /// many cards the person had on the screen where they clicked: the pack may have changed since.
    pub fn pick(&self, id: &str, index: usize, seen: usize) -> Result<Value, String> {
        self.inbox.of(id)?;
        let pick = u32::try_from(seen).unwrap_or(u32::MAX);
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        Ok(self.view(&self.act(Act::Pick { pick, index })?))
    }

    /// `limited_lead`: in the draft the host keeps who leads; in the deck it is part of the deck.
    pub fn lead(&self, id: &str, name: &str, deck: Option<&Draft>) -> Result<Value, String> {
        let s = self.inbox.of(id)?;
        if s.stage == Stage::Draft {
            let pick = u32::try_from(s.pool.len()).unwrap_or(u32::MAX);
            return Ok(self.view(&self.act(Act::Lead { pick, name: name.to_owned() })?));
        }
        lead_in_deck(self.hub, &s, name, deck.ok_or("There is no deck")?)
    }

    /// `limited_build`: opening the deck takes the readiness back.
    pub fn build(&self, id: &str) -> Result<Value, String> {
        let mut s = self.inbox.of(id)?;
        match s.stage {
            Stage::Draft => return Err("The draft is not over.".to_owned()),
            Stage::Over => {}
            Stage::Build | Stage::Rounds => s = self.act(Act::Open)?,
        }
        Ok(build(self.hub, &s))
    }

    /// `limited_sideboard`: the deck screen between two games of a match, with the deck as it is played now. The
    /// readiness of the event is left as it is.
    pub fn sideboard(&self, id: &str) -> Result<Value, String> {
        let mut s = self.inbox.of(id)?;
        if !playing(&s) {
            return Err("You have no match now.".to_owned());
        }
        if !s.swapped.is_empty() {
            s.deck.clone_from(&s.swapped);
        }
        Ok(build(self.hub, &s))
    }

    /// `limited_sideboard_go`: the deck for the next game of the match, and ready for it.
    pub fn sideboard_go(&self, id: &str, deck: &Draft) -> Result<(), String> {
        self.inbox.of(id)?;
        self.act(Act::Sideboard { deck: deck_sent(deck) }).map(|_| ())
    }

    /// `limited_deck`: the deck as it is now, ready or not. Nothing is waited for.
    pub fn save_deck(&self, id: &str, deck: &Draft) -> Result<(), String> {
        let s = self.inbox.of(id)?;
        if matches!(s.stage, Stage::Build | Stage::Rounds) && !playing(&s) {
            self.tell(Act::Deck { deck: deck_sent(deck), ready: false })?;
        }
        Ok(())
    }

    /// `limited_ready`: the deck is chosen.
    pub fn ready(&self, id: &str, deck: &Draft) -> Result<Value, String> {
        self.inbox.of(id)?;
        Ok(self.view(&self.act(Act::Deck { deck: deck_sent(deck), ready: true })?))
    }

    /// `limited_next`: ready with the deck as it is.
    pub fn next(&self, id: &str) -> Result<Value, String> {
        self.inbox.of(id)?;
        Ok(self.view(&self.act(Act::Ready)?))
    }

    /// `limited_unready`.
    pub fn unready(&self, id: &str) -> Result<Value, String> {
        self.inbox.of(id)?;
        Ok(self.view(&self.act(Act::NotReady)?))
    }

    /// `limited_rounds`.
    pub fn rounds(&self, id: &str) -> Result<Value, String> {
        Ok(rounds(self.hub, &self.inbox.of(id)?))
    }

    /// `limited_suggest`.
    pub fn suggest(&self, id: &str) -> Result<Draft, String> {
        suggest(self.hub, &self.inbox.of(id)?)
    }

    /// `limited_check`.
    pub fn check(&self, id: &str, deck: &Draft) -> Result<Value, String> {
        Ok(check(self.hub, &self.inbox.of(id)?, deck))
    }

    /// `limited_keep`: the deck to save among the person's own.
    pub fn kept(&self, id: &str) -> Result<Draft, String> {
        Ok(kept(self.hub, &self.inbox.of(id)?))
    }

    /// `limited_watch`: the match or table of the seats `a` and `b`, with the side of `a` at the bottom.
    pub fn watch(&self, id: &str, a: usize) -> Result<(), String> {
        let s = self.inbox.of(id)?;
        let live = s.table.live.iter().find(|l| l.seats.iter().any(|x| *x as usize == a));
        let live = live.ok_or("That match is over.")?;
        self.inbox.held().watching = Some((live.id, a));
        if (self.send)(&ToHost::Spectate { id: live.id }) {
            Ok(())
        } else {
            Err("The host can't be reached.".to_owned())
        }
    }

    /// `limited_unwatch`.
    pub fn unwatch(&self) {
        if self.inbox.unwatched() {
            (self.send)(&ToHost::StopSpectating);
        }
    }
}

/// The event as `limited_open` answers it: the draft, the deck to build, or the rounds.
pub fn open(hub: &Hub, s: &State, time_left: Option<u64>) -> Value {
    match s.stage {
        Stage::Draft => draft_view(hub, s, time_left),
        Stage::Build => json!({
            "phase": "build", "id": id_of(s), "name": s.name, "kind": kind(s), "online": true,
            "you": s.you, "host": s.host, "people": people(s), "ready": me(s),
        }),
        Stage::Rounds | Stage::Over => rounds(hub, s),
    }
}

fn kind(s: &State) -> EventKind {
    if s.draft { EventKind::Draft } else { EventKind::Sealed }
}

fn draft_view(hub: &Hub, s: &State, time_left: Option<u64>) -> Value {
    let d = s.drafting.clone().unwrap_or_default();
    let values = |cards: &[Card]| cards.iter().enumerate().map(|(i, c)| hub.card_value(c, i)).collect::<Vec<_>>();
    let pick = d.pick_number as usize;
    let of = if d.pack.is_empty() { (d.total / d.rounds.max(1)) as usize } else { d.pack.len() + pick - 1 };
    let mut view = json!({
        "phase": "draft", "id": id_of(s), "name": s.name, "kind": kind(s),
        "round": d.round, "rounds": d.rounds, "pick": pick, "of": of.max(1), "total": d.total,
        "pack": values(&d.pack), "picks": values(&s.pool),
        "seats": s.people.iter().map(|p| p.name.clone()).collect::<Vec<_>>(), "pod": s.people.len(),
        "direction": if d.upward { "left" } else { "right" },
        // the pictures of the packs to come are others' to know
        "coming": [],
        "twice": d.keeps_pack && d.pack.len() > 1,
        "you": s.you, "host": s.host, "people": people(s), "timeLeft": time_left, "waitingFor": d.waiting_for,
    });
    if s.commander {
        view["commander"] = hub.lead_value(&s.pool, &s.lead, &[], &d.pack);
    }
    view
}

/// What the screen of the deck is given (`limited_build`).
pub fn build(hub: &Hub, s: &State) -> Value {
    let mut v = hub.build_of(&own(hub, s));
    let between = s.stage == Stage::Rounds;
    v["started"] = json!(between);
    v["between"] = json!(between);
    v["online"] = json!(true);
    v["you"] = json!(s.you);
    v["host"] = json!(s.host);
    v["people"] = people(s);
    v["ready"] = json!(me(s));
    v
}

/// The rounds (`limited_rounds`).
pub fn rounds(hub: &Hub, s: &State) -> Value {
    let ev = own(hub, s);
    let you = s.you as usize;
    let names: Vec<String> = s.people.iter().map(|p| p.name.clone()).collect();
    let mut matches = s.table.rounds.clone();
    // how the matches that are played stand
    if let Some(round) = matches.last_mut() {
        for m in round.matches.iter_mut().filter(|m| !m.done) {
            let Some(live) = s.table.live.iter().find(|l| l.seats.first().map(|x| *x as usize) == Some(m.a)) else {
                continue;
            };
            for (side, wins) in m.wins.iter_mut().enumerate() {
                *wins = live.wins.get(side).map_or(0, |w| u8::try_from(*w).unwrap_or(0));
            }
        }
    }
    let mut commanders = s.table.commanders.clone();
    commanders.resize(names.len(), Vec::new());
    let tables = Tables {
        event: &ev,
        names,
        you,
        rounds: &matches,
        pods: &s.table.pods,
        commanders,
        over: s.stage == Stage::Over,
    };
    let mut v = hub.tables_view(&tables);
    v["kind"] = json!(kind(s));
    let playing = playing(s);
    // what somebody who is done may watch
    if let Some(at) = v["round"].as_u64().and_then(|r| (r as usize).checked_sub(1))
        && !playing
    {
        let list = if s.commander { "tables" } else { "matches" };
        if let Some(entries) = v["rounds"][at][list].as_array_mut() {
            for entry in entries {
                let first = if s.commander { entry["seats"][0].as_u64() } else { entry["a"].as_u64() };
                let live = s.table.live.iter().any(|l| l.seats.first().map(|x| u64::from(*x)) == first);
                if live && entry["done"] == false {
                    entry["watch"] = json!(true);
                }
            }
        }
    }
    let seats = |ok: &dyn Fn(usize) -> bool| (0..s.people.len()).filter(|i| ok(*i)).collect::<Vec<_>>();
    let ready = |i: usize| !s.people[i].left && s.people[i].ready && !in_match(s, i);
    let late = s.people.iter().enumerate().find(|(i, p)| *i != you && !p.left && (!ready(*i) || p.away));
    v["online"] = json!(true);
    v["you"] = json!(you);
    v["host"] = json!(s.host);
    v["left"] = json!(seats(&|i| s.people[i].left));
    v["away"] = json!(seats(&|i| s.people[i].away && !s.people[i].left));
    v["ready"] = json!(me(s));
    v["readySeats"] = json!(seats(&ready));
    v["waitingName"] = json!(late.map(|(_, p)| p.name.clone()).unwrap_or_default());
    v["playing"] = json!(playing);
    v["people"] = people(s);
    v
}

/// "Build it for me".
pub fn suggest(hub: &Hub, s: &State) -> Result<Draft, String> {
    hub.suggest_of(&mut own(hub, s))
}

/// A deck of a Commander draft as it is checked.
pub fn check(hub: &Hub, s: &State, deck: &Draft) -> Value {
    hub.check_of(&own(hub, s), deck)
}

/// The crown of a card is clicked in the deck that is built.
pub fn lead_in_deck(hub: &Hub, s: &State, name: &str, deck: &Draft) -> Result<Value, String> {
    hub.lead_in_deck(&mut own(hub, s), name, &mut deck.clone())
}

/// The deck as one to keep among the person's own.
pub fn kept(hub: &Hub, s: &State) -> Draft {
    hub.kept(&own(hub, s))
}

/// The seat of the game that is watched which shows the first of `seats`, by name: its side is drawn at the bottom.
pub fn watched_board(s: &State, seat: usize, spectated: &Value) -> Value {
    let mut board = spectated["board"].clone();
    let name = s.people.get(seat).map(|p| p.name.as_str());
    let at = board["players"].as_array().and_then(|ps| ps.iter().position(|p| p["name"].as_str() == name)).unwrap_or(0);
    board["me"] = board["players"][at]["id"].clone();
    board
}
