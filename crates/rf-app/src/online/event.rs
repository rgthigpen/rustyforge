//! A draft or sealed event of a room, on the host: the draft (sealed pools skip it), the decks, three rounds, and the
//! end. It is kept in memory only: it ends when the host closes the room.
//!
//! The event's table has the room's seats that hold a person or a computer when the host starts, in their order. A
//! computer never takes over a person's seat: who leaves is skipped in the draft and forfeits their matches.
//!
//! Rounds start when everybody who has not left is ready with a legal deck, and their matches are matches of the room
//! (`Room::start_matches`), which others can watch. Somebody away holds the round up until they are back or the host
//! removes them.
//!
//! What a person is sent (`event_msg::State`) is made here, one for each, from nothing but what is theirs or public.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::event_msg::{
    Act, DeckSent, Drafting, Live, MOST_CARD_NAME, MOST_DECK_NAME, MOST_STACK, Member, Rounds, Stack, Stage, State,
};
use super::matches::{MatchPlan, MatchResult};
use super::net::Key;
use super::proto::{LimitedRoom, ToClient, why};
use super::room::{Note, Room, Slot};
use crate::builder::Draft as Builder;
use crate::decks::Line;
use crate::formats::Kind;
use crate::limited::Limited;
use crate::limited::build::Built;
use crate::limited::commander;
use crate::limited::draft::Draft;
use crate::limited::events::{Event, EventKind};
use crate::limited::hub::{self, Hub, MIN_DECK};
use crate::limited::packs::Card;
use crate::limited::pods::{self, PodRound};
use crate::limited::products::{PackSource, Product};
use crate::limited::rounds::{self, ROUNDS, Round};

pub(super) mod saved;

/// The time that a pick has beyond its limit, for the way to the person and back.
const GRACE: Duration = Duration::from_secs(1);
/// The times a host can choose for a pick, in seconds; 0 is no limit.
pub const PICK_TIMES: [u64; 4] = [0, 30, 60, 90];
/// The shortest time between two messages about the event from one person, save a few.
const ACT_EVERY: Duration = Duration::from_millis(40);

/// What the host's room opens.
pub struct Spec {
    pub draft: bool,
    pub product: Product,
    pub plan: Vec<PackSource>,
    pub pick_seconds: u64,
}

/// What is true of one seat at the moment that it is told something: for tests that look for what is hidden.
pub struct Truth {
    /// The pack in front of them.
    pub pack: Vec<Card>,
    /// Their picks or sealed pool.
    pub pool: Vec<Card>,
    /// What anybody may know: commanders from the first round on.
    pub public: Vec<Card>,
}

/// One seat of the event's table.
struct Seat {
    name: String,
    computer: bool,
    left: bool,
    ready: bool,
    /// The pool to build from, the deck and the commander that lead it.
    own: Event,
    /// The deck for the next game of the match that they play now, if they changed it between games.
    swapped: Option<Built>,
    /// Which pick the time runs for (the number of cards they have), and since when.
    timed: Option<(usize, Instant)>,
    ack: u32,
    refused: Option<String>,
    /// What they were last told, without the time.
    told: Option<State>,
}

pub struct OnlineEvent {
    hub: Arc<Hub>,
    spec: Spec,
    serial: u32,
    /// `None` while the room waits for its people.
    stage: Option<Stage>,
    /// The room's seat of each seat of the event.
    order: Vec<usize>,
    seats: Vec<Seat>,
    draft: Option<Draft>,
    commander: bool,
    land_set: Option<String>,
    rounds: Vec<Round>,
    pods: Vec<PodRound>,
    /// The commander or two of every seat as they are at the tables of this round: one that is changed for the next
    /// round is nobody else's to know until it begins.
    shown: Vec<Vec<Card>>,
    /// The matches of this round that are not over: the room's number, and which pairing or table.
    live: Vec<(u32, usize)>,
    /// The kind of the product's pack, as the room's screen draws it.
    pack: serde_json::Value,
}

impl OnlineEvent {
    fn limited(&self) -> &Limited {
        &self.hub.limited
    }

    fn begun(&self) -> bool {
        self.stage.is_some()
    }

    /// The seats that still play: not left.
    fn playing(&self) -> Vec<usize> {
        (0..self.seats.len()).filter(|i| !self.seats[*i].left).collect()
    }

    fn computers(&self) -> Vec<bool> {
        self.seats.iter().map(|s| s.computer).collect()
    }

    /// The matches or tables of the round that is played, or of the last one.
    fn round_done(&self) -> bool {
        if self.commander {
            self.pods.last().is_none_or(PodRound::all_done)
        } else {
            self.rounds.last().is_none_or(Round::all_done)
        }
    }

    fn played(&self) -> usize {
        if self.commander { self.pods.len() } else { self.rounds.len() }
    }

    /// Whether this seat has a match in the round that is not over: its deck is fixed till then.
    fn in_match(&self, seat: usize) -> bool {
        if self.commander {
            self.pods.last().is_some_and(|r| r.tables.iter().any(|t| !t.done && t.place_of(seat).is_some()))
        } else {
            self.rounds.last().is_some_and(|r| r.matches.iter().any(|m| !m.done && m.against(seat).is_some()))
        }
    }

    // ---- starting ---------------------------------------------------------------------------------------------------

    /// Opens the packs for these seats of the room.
    fn start(&mut self, order: Vec<usize>, names: Vec<String>, computer: Vec<bool>) -> Result<(), String> {
        let l = Arc::clone(&self.hub.limited);
        let n = order.len();
        let people: Vec<usize> = (0..n).filter(|i| !computer[*i]).collect();
        let seed = super::chance::seed();
        let rng = super::chance::rng();
        let product = self.spec.product.clone();
        let (mut draft, mut sealed) = (None, None);
        if self.spec.draft {
            draft = Some(l.start_draft_table(&product, &self.spec.plan, n, None, &people, seed, &rng)?);
        } else {
            let computers = n - people.len();
            let t = l.start_sealed_table(&product, &self.spec.plan, people.len(), computers, true, seed, &rng)?;
            if t.computers.len() < computers {
                return Err("There are not enough cards for so many.".into());
            }
            sealed = Some(t);
        }
        self.commander = draft.as_ref().is_some_and(Draft::is_commander);
        self.land_set =
            draft.as_ref().map_or_else(|| sealed.as_ref().and_then(|s| s.land_set.clone()), |d| d.land_set.clone());
        let kind = if self.spec.draft { EventKind::Draft } else { EventKind::Sealed };
        let name = draft
            .as_ref()
            .map(|d| d.name.clone())
            .or_else(|| sealed.as_ref().map(|s| s.name.clone()))
            .unwrap_or_default();
        let mut others = 0..;
        let mut mine = 0..;
        self.seats = names
            .into_iter()
            .zip(computer)
            .map(|(seat_name, computer)| {
                let mut own = Event::of_one(kind, &name, &product, self.land_set.clone(), super::chance::seed());
                own.commander = self.commander;
                if let Some(s) = &sealed {
                    if computer {
                        if let Some(o) = s.computers.get(others.next().unwrap_or(0)) {
                            own.seats[0].pool = o.pool.clone();
                            own.seats[0].deck = o.deck.clone();
                        }
                    } else {
                        own.seats[0].pool = s.pool(mine.next().unwrap_or(0));
                    }
                }
                Seat {
                    name: seat_name,
                    computer,
                    left: false,
                    ready: computer && !self.spec.draft,
                    own,
                    swapped: None,
                    timed: None,
                    ack: 0,
                    refused: None,
                    told: None,
                }
            })
            .collect();
        self.order = order;
        self.draft = draft;
        self.rounds.clear();
        self.pods.clear();
        self.shown.clear();
        self.live.clear();
        self.stage = Some(if self.spec.draft { Stage::Draft } else { Stage::Build });
        Ok(())
    }

    // ---- what people do ----------------------------------------------------------------------------------------------

    /// What a person did. `true` if it was nothing that their screen can send.
    fn act(&mut self, seat: usize, seq: u32, act: Act, between: bool) -> bool {
        let s = &mut self.seats[seat];
        s.ack = seq;
        s.refused = None;
        match act {
            Act::Pick { pick, index } => self.pick(seat, pick, index),
            Act::Lead { name, .. } => self.lead(seat, &name),
            Act::Deck { deck, ready } => self.deck(seat, &deck, ready),
            Act::Sideboard { deck } => self.sideboard(seat, &deck, between),
            Act::Ready => {
                self.say_ready(seat);
                false
            }
            Act::NotReady | Act::Open => {
                if matches!(self.stage, Some(Stage::Build | Stage::Rounds)) {
                    self.seats[seat].ready = false;
                }
                false
            }
        }
    }

    fn pick(&mut self, seat: usize, pick: u32, index: u32) -> bool {
        let l = Arc::clone(&self.hub.limited);
        let Some(draft) = self.draft.as_mut().filter(|_| self.stage == Some(Stage::Draft)) else { return false };
        let Ok(view) = draft.view(seat) else { return true };
        // for a pack that is no longer in front of them
        if view.picks.len() != pick as usize {
            return false;
        }
        let Some(card) = view.pack.get(index as usize) else { return true };
        draft.pick_for(&l, seat, card).is_err()
    }

    fn lead(&mut self, seat: usize, name: &str) -> bool {
        let l = Arc::clone(&self.hub.limited);
        if name.len() > MOST_CARD_NAME {
            return true;
        }
        let Some(draft) = self.draft.as_mut().filter(|_| self.stage == Some(Stage::Draft) && self.commander) else {
            return false;
        };
        let Ok(view) = draft.view(seat) else { return true };
        let Some(card) = self.hub.leader_named(&view.picks, name) else { return true };
        let lead = l.toggle_lead(&view.picks, &view.lead, &card);
        draft.set_lead_for(&l, seat, lead).is_err()
    }

    fn deck(&mut self, seat: usize, sent: &DeckSent, ready: bool) -> bool {
        if !matches!(self.stage, Some(Stage::Build | Stage::Rounds)) {
            return false;
        }
        if self.in_match(seat) {
            self.seats[seat].refused = Some("Your deck is fixed until your match is over.".into());
            return false;
        }
        let Some(deck) = builder_deck(sent) else { return true };
        let (commanders, main, _) = self.hub.resolve(&self.seats[seat].own, &deck);
        let count = |lines: &[Line]| lines.iter().map(|x| x.count).sum::<usize>();
        // a card that is neither in their pool nor a basic land is left out by `resolve`
        if main.len() != count(&deck.main) || commanders.len() != count(&deck.commander) {
            self.seats[seat].refused = Some("That deck has cards that are not yours.".into());
            return true;
        }
        let s = &mut self.seats[seat];
        let before = cards_of(&s.own);
        self.hub.keep_deck(&mut s.own, &deck);
        if before != cards_of(&s.own) {
            s.ready = false;
        }
        if ready {
            self.say_ready(seat);
        }
        false
    }

    /// The deck for the next game of the match, if the person is between two games of theirs (`between`). The event's
    /// own deck stays as it is.
    fn sideboard(&mut self, seat: usize, sent: &DeckSent, between: bool) -> bool {
        if !between {
            self.seats[seat].refused = Some("You can't change your deck now.".into());
            return false;
        }
        let Some(deck) = builder_deck(sent) else { return true };
        let (_, main, rest) = self.hub.resolve(&self.seats[seat].own, &deck);
        let s = &mut self.seats[seat];
        if main.len() != deck.main.iter().map(|x| x.count).sum::<usize>() || !deck.commander.is_empty() {
            s.refused = Some("That deck has cards that are not yours.".into());
            return true;
        }
        if main.len() < MIN_DECK {
            s.refused = Some(format!("A deck needs {MIN_DECK} cards."));
            return false;
        }
        s.swapped = Some(Built { colors: String::new(), main, sideboard: rest, commanders: Vec::new() });
        false
    }

    /// What is wrong with the deck that the host has of a seat.
    fn deck_problem(&self, seat: usize) -> Option<String> {
        let own = &self.seats[seat].own;
        let built = &own.seats[0].deck;
        if self.commander {
            self.limited().commander_problem(&own.seats[0].pool, &built.commanders, &built.main)
        } else {
            (built.main.len() < MIN_DECK).then(|| format!("A deck needs {MIN_DECK} cards."))
        }
    }

    fn say_ready(&mut self, seat: usize) {
        if !matches!(self.stage, Some(Stage::Build | Stage::Rounds)) || self.in_match(seat) {
            return;
        }
        match self.deck_problem(seat) {
            None => self.seats[seat].ready = true,
            Some(problem) => {
                self.seats[seat].ready = false;
                self.seats[seat].refused = Some(problem);
            }
        }
    }

    /// The person of a seat is gone for good.
    fn gone(&mut self, seat: usize) {
        let l = Arc::clone(&self.hub.limited);
        let s = &mut self.seats[seat];
        if s.left {
            return;
        }
        s.left = true;
        s.ready = false;
        s.timed = None;
        if let Some(d) = self.draft.as_mut() {
            let _ = d.leave(&l, seat);
        }
    }

    // ---- what goes on by itself --------------------------------------------------------------------------------------

    /// Sets the time of the pick in front of each person, and picks for those whose time has run out.
    fn time(&mut self) {
        let l = Arc::clone(&self.hub.limited);
        let limit = Duration::from_secs(self.spec.pick_seconds);
        loop {
            let Some(draft) = self.draft.as_mut() else { return };
            let mut late = None;
            for (i, s) in self.seats.iter_mut().enumerate() {
                let now = draft.pack_for(i).map(|_| draft.pick_number_for(i) + 100 * draft.round());
                match now {
                    None => s.timed = None,
                    Some(n) if s.timed.is_none_or(|(m, _)| m != n) => s.timed = Some((n, Instant::now())),
                    Some(_) => {}
                }
                if !limit.is_zero() && s.timed.is_some_and(|(_, at)| at.elapsed() > limit + GRACE) {
                    late = Some(i);
                }
            }
            let Some(seat) = late else { return };
            self.seats[seat].timed = None;
            if draft.auto_pick_for(&l, seat).is_err() {
                return;
            }
        }
    }

    /// The draft is over: each person has their picks to build from, and each computer its deck.
    fn drafted(&mut self) -> Result<(), String> {
        let Some(draft) = self.draft.take() else { return Ok(()) };
        for (i, s) in self.seats.iter_mut().enumerate() {
            s.own.seats[0].pool = draft.seat(i).map(|(p, _)| p.to_vec()).unwrap_or_default();
            s.own.lead = draft.lead(i).cloned().unwrap_or_default();
            s.timed = None;
        }
        let decks = draft.decks(self.limited(), true, false)?;
        for (seat, deck) in draft.computer_seats().into_iter().zip(decks) {
            self.seats[seat].own.seats[0].deck = deck;
            self.seats[seat].ready = true;
        }
        self.stage = Some(Stage::Build);
        Ok(())
    }

    /// A match of the round is over.
    fn result(&mut self, r: &MatchResult) {
        let Some(at) = self.live.iter().position(|(id, _)| *id == r.id) else { return };
        let (_, index) = self.live.remove(at);
        // the event's seat of each place of the match, and who left it
        let seats: Vec<Option<usize>> = r.seats.iter().map(|s| self.order.iter().position(|o| o == s)).collect();
        // what was changed between the games was for this match only
        for &s in seats.iter().flatten() {
            self.seats[s].swapped = None;
        }
        let gone: Vec<bool> = seats.iter().map(|s| s.is_none_or(|s| self.seats[s].left)).collect();
        if self.commander {
            let Some(t) = self.pods.last_mut().and_then(|p| p.tables.get_mut(index)) else { return };
            for (place, seat) in seats.iter().enumerate() {
                if let Some(i) = seat.and_then(|s| t.place_of(s)) {
                    t.points[i] =
                        if r.error.is_some() || gone[place] { 0 } else { r.points.get(place).copied().unwrap_or(0) };
                }
            }
            t.done = true;
        } else {
            let Some(m) = self.rounds.last_mut().and_then(|p| p.matches.get_mut(index)) else { return };
            let mut wins = [0u8; 2];
            for (place, seat) in seats.iter().enumerate() {
                let side = usize::from(*seat != Some(m.a));
                wins[side] = u8::try_from(r.wins.get(place).copied().unwrap_or(0)).unwrap_or(2);
            }
            if r.error.is_some() {
                wins = [0, 0];
            }
            // who left has forfeited, whatever the games say
            let left =
                [0, 1].map(|side| seats.iter().zip(&gone).any(|(s, g)| *g && usize::from(*s != Some(m.a)) == side));
            match left {
                [true, false] => wins = [wins[0].min(1), 2],
                [false, true] => wins = [2, wins[1].min(1)],
                [true, true] => wins = [0, 0],
                [false, false] => {}
            }
            m.wins = wins;
            m.done = true;
        }
    }

    /// Whether the next round may start: everybody who has not left is ready, and nobody of them is away.
    fn all_ready(&self, away: &[bool]) -> bool {
        self.seats.iter().enumerate().all(|(i, s)| {
            s.left
                || s.computer
                || (s.ready && !away.get(i).copied().unwrap_or(false) && self.deck_problem(i).is_none())
        })
    }

    /// Pairs the next round and says which matches are to be played.
    fn next_round(&mut self) -> Vec<MatchPlan> {
        let playing = self.playing();
        let computers = self.computers();
        let mut plans = Vec::new();
        self.live.clear();
        if self.commander {
            self.shown = self.seats.iter().map(|s| s.own.seats[0].deck.commanders.clone()).collect();
            let mut round = pods::people_first(&playing, &computers, &self.pods);
            for (i, t) in round.tables.iter_mut().enumerate() {
                if t.seats.len() < 2 {
                    t.done = true;
                    continue;
                }
                let seats = t.seats.iter().map(|s| {
                    let name = format!("{}'s deck", self.seats[*s].name);
                    (self.order[*s], Some(commander::deck_of(&name, &self.seats[*s].own.seats[0].deck)))
                });
                plans.push(MatchPlan { seats: seats.collect(), kind: Kind::Commander, games: 1 });
                self.live.push((0, i));
            }
            self.pods.push(round);
        } else {
            let round = rounds::pair_people(&playing, &computers, &self.rounds, &super::chance::rng());
            for (i, m) in round.matches.iter().enumerate() {
                let (Some(b), false) = (m.b, m.done) else { continue };
                let seats = [m.a, b].map(|s| {
                    let name = format!("{}'s deck", self.seats[s].name);
                    (self.order[s], Some(hub::deck_of(&name, &self.seats[s].own.seats[0].deck)))
                });
                plans.push(MatchPlan { seats: seats.to_vec(), kind: Kind::Duel, games: 3 });
                self.live.push((0, i));
            }
            self.rounds.push(round);
        }
        // readiness for the round after this one is said once this match is over
        for s in &mut self.seats {
            s.ready = s.computer;
            s.swapped = None;
        }
        self.stage = Some(Stage::Rounds);
        plans
    }

    /// The room has started the matches of the round, under these numbers.
    fn started(&mut self, ids: &[u32]) {
        for (live, id) in self.live.iter_mut().zip(ids) {
            live.0 = *id;
        }
    }

    /// The matches of the round could not be started: they are drawn.
    fn not_started(&mut self) {
        for (_, index) in std::mem::take(&mut self.live) {
            if let Some(t) = self.pods.last_mut().and_then(|p| p.tables.get_mut(index)) {
                t.done = true;
            }
            if let Some(m) = self.rounds.last_mut().and_then(|p| p.matches.get_mut(index)) {
                m.done = true;
            }
        }
    }

    /// Goes on as far as it can: the matches to start, if a round is due.
    fn step(&mut self, away: &[bool], results: &[MatchResult]) -> Result<Option<Vec<MatchPlan>>, String> {
        for r in results {
            self.result(r);
        }
        if self.stage == Some(Stage::Draft) {
            self.time();
            if self.draft.as_ref().is_some_and(Draft::is_over) && self.playing().len() >= 2 {
                self.drafted()?;
            }
        }
        let few = self.playing().len() < 2;
        match self.stage {
            Some(Stage::Draft | Stage::Build) if few => self.stage = Some(Stage::Over),
            Some(Stage::Rounds) if self.round_done() && (few || self.played() >= ROUNDS) => {
                self.stage = Some(Stage::Over);
            }
            Some(Stage::Build) if self.all_ready(away) => return Ok(Some(self.next_round())),
            Some(Stage::Rounds) if self.round_done() && self.all_ready(away) => return Ok(Some(self.next_round())),
            _ => {}
        }
        Ok(None)
    }

    // ---- what is told ------------------------------------------------------------------------------------------------

    fn member(&self, i: usize, away: bool) -> Member {
        let s = &self.seats[i];
        Member {
            name: s.name.clone(),
            computer: s.computer,
            ready: s.ready,
            away,
            left: s.left,
            packs: self.draft.as_ref().map_or(0, |d| u32::try_from(d.waiting(i)).unwrap_or(0)),
        }
    }

    /// The event as the person in `seat` may see it. `wins` is how the matches that are played stand, by number.
    fn state(&self, seat: usize, host: bool, away: &[bool], wins: &[(u32, Vec<usize>, Vec<u32>)]) -> State {
        let s = &self.seats[seat];
        let n = |x: usize| u32::try_from(x).unwrap_or(u32::MAX);
        let mut pool = s.own.seats[0].pool.clone();
        let mut lead = s.own.lead.clone();
        let mut drafting = None;
        if let Some(view) = self.draft.as_ref().and_then(|d| d.view(seat).ok()) {
            // packs come from the seat before, going the way they are passed
            let back = if view.upward { self.seats.len() - 1 } else { 1 };
            let mut at = seat;
            let waiting_for = view.pack.is_empty().then(|| {
                (1..self.seats.len()).find_map(|_| {
                    at = (at + back) % self.seats.len();
                    (!view.seats[at].left && view.seats[at].waiting > 0).then_some(n(at))
                })
            });
            drafting = Some(Drafting {
                round: n(view.round),
                rounds: n(view.rounds),
                upward: view.upward,
                pick_number: n(view.pick_number),
                total: n(view.total),
                keeps_pack: view.keeps_pack,
                pack: view.pack,
                waiting_for: waiting_for.flatten(),
            });
            pool = view.picks;
            lead = view.lead;
        }
        let limit = self.spec.pick_seconds;
        let time_left = s
            .timed
            .filter(|_| limit > 0)
            .map(|(_, at)| (Duration::from_secs(limit).saturating_sub(at.elapsed()).as_millis() as u64).div_ceil(1000));
        let mut table = Rounds::default();
        if self.played() > 0 {
            table.rounds = self.rounds.clone();
            table.pods = self.pods.clone();
            if self.commander {
                table.commanders = self.shown.clone();
            }
            for (id, _) in &self.live {
                let Some((_, seats, games)) = wins.iter().find(|w| w.0 == *id) else { continue };
                let seats = seats.iter().filter_map(|r| self.order.iter().position(|o| o == r)).map(n).collect();
                table.live.push(Live { id: *id, seats, wins: games.clone() });
            }
        }
        let built = &s.own.seats[0].deck;
        State {
            serial: self.serial,
            ack: s.ack,
            refused: s.refused.clone(),
            stage: self.stage.unwrap_or_default(),
            draft: self.spec.draft,
            commander: self.commander,
            name: s.own.name.clone(),
            land_set: self.land_set.clone(),
            you: n(seat),
            host,
            people: (0..self.seats.len()).map(|i| self.member(i, away.get(i).copied().unwrap_or(false))).collect(),
            time_left,
            drafting,
            pool,
            lead,
            deck: built.main.clone(),
            deck_commanders: built.commanders.clone(),
            deck_name: s.own.deck_name.clone(),
            swapped: s.swapped.as_ref().map(|d| d.main.clone()).unwrap_or_default(),
            table,
        }
    }

    fn truth(&self, seat: usize) -> Truth {
        let own = &self.seats[seat].own.seats[0];
        let view = self.draft.as_ref().and_then(|d| d.view(seat).ok());
        let public = self.shown.concat();
        match view {
            Some(v) => Truth { pack: v.pack, pool: v.picks, public },
            None => Truth { pack: Vec::new(), pool: own.pool.clone(), public },
        }
    }
}

/// The cards of a deck whatever their order: only a deck that is changed takes the readiness back.
fn cards_of(own: &Event) -> (Vec<String>, Vec<String>) {
    let sorted = |cards: &[Card]| {
        let mut all: Vec<String> = cards.iter().map(|c| format!("{}|{}|{}", c.name, c.set, c.number)).collect();
        all.sort();
        all
    };
    (sorted(&own.seats[0].deck.main), sorted(&own.seats[0].deck.commanders))
}

/// A deck as its builder has it, if what was sent is within the bounds.
fn builder_deck(sent: &DeckSent) -> Option<Builder> {
    let lines = |stacks: &[Stack]| -> Option<Vec<Line>> {
        if stacks.len() > MOST_STACK || stacks.iter().map(|s| usize::from(s.n)).sum::<usize>() > MOST_STACK {
            return None;
        }
        let short = |t: &Option<String>| t.as_ref().is_none_or(|t| t.len() <= 16);
        stacks
            .iter()
            .map(|s| {
                (s.name.len() <= MOST_CARD_NAME && short(&s.set) && short(&s.number)).then(|| Line {
                    count: usize::from(s.n),
                    name: s.name.clone(),
                    set: s.set.clone(),
                    art: s.number.as_ref().map(|n| format!("[{n}]")),
                })
            })
            .collect()
    };
    Some(Builder {
        name: sent.name.chars().filter(|c| !c.is_control()).take(MOST_DECK_NAME).collect(),
        kind: "duel".to_owned(),
        format: "Any".to_owned(),
        main: lines(&sent.main)?,
        commander: lines(&sent.commanders)?,
        limited: true,
        ..Builder::default()
    })
}

// ---- the room's side ---------------------------------------------------------------------------------------------

impl Room {
    /// Makes this a room for a draft or a sealed event of `seats` at most: people join it, the host seats computers,
    /// and `start` opens the packs.
    pub fn host_event(&mut self, limited: Arc<Limited>, spec: Spec, seats: usize) -> Result<(), String> {
        self.gather(seats)?;
        let hub = Hub::new(limited, std::path::PathBuf::new(), Box::new(|| {}));
        let pack = hub.product_json(&spec.product);
        self.event_serial += 1;
        self.event = Some(Box::new(OnlineEvent {
            hub,
            spec,
            serial: self.event_serial,
            stage: None,
            order: Vec::new(),
            seats: Vec::new(),
            draft: None,
            commander: false,
            land_set: None,
            rounds: Vec::new(),
            pods: Vec::new(),
            shown: Vec::new(),
            live: Vec::new(),
            pack,
        }));
        self.broadcast();
        Ok(())
    }

    /// The time for a pick, in seconds; 0 for none. The host's window offers `PICK_TIMES`.
    pub fn set_pick_time(&mut self, seconds: u64) -> Result<(), String> {
        self.in_lobby()?;
        let ev = self.event.as_mut().ok_or("This is not a draft.")?;
        ev.spec.pick_seconds = seconds;
        self.broadcast();
        Ok(())
    }

    /// Whether the packs of an event are open: nobody new comes in, and the seats stay as they are.
    pub(super) fn event_begun(&self) -> bool {
        self.event.as_ref().is_some_and(|e| e.begun())
    }

    /// Where the event is, if it has begun.
    pub fn event_stage(&self) -> Option<Stage> {
        self.event.as_ref().and_then(|e| e.stage)
    }

    /// The pairings and tables of the event's rounds so far.
    pub fn event_rounds(&self) -> (Vec<Round>, Vec<PodRound>) {
        self.event.as_ref().map(|e| (e.rounds.clone(), e.pods.clone())).unwrap_or_default()
    }

    pub(super) fn event_view(&self) -> Option<LimitedRoom> {
        let ev = self.event.as_ref()?;
        Some(LimitedRoom {
            kind: if ev.spec.draft { "draft" } else { "sealed" }.to_owned(),
            name: ev.spec.product.name.clone(),
            packs: u32::try_from(ev.spec.plan.len()).unwrap_or(0),
            pick_seconds: ev.spec.pick_seconds,
            pack: ev.pack.clone(),
            started: ev.begun(),
        })
    }

    /// The host starts: the packs are opened for everybody who sits.
    pub(super) fn event_start(&mut self) -> Result<(), String> {
        if self.event_begun() {
            return Err("The packs are open.".into());
        }
        if self.seats.contains(&Slot::Open) {
            return Err("A seat is open.".into());
        }
        let order: Vec<usize> = (0..self.seats.len()).filter(|i| self.seats[*i] != Slot::Nobody).collect();
        if order.len() < 2 {
            return Err("Two have to play.".into());
        }
        let host = self.host;
        let ready = self.people.iter().all(|(k, p)| Some(*k) == host || p.ready);
        if !ready {
            return Err("Not everybody is ready.".into());
        }
        let names = self.names();
        let names = order.iter().map(|i| names[*i].clone()).collect();
        let computer = order.iter().map(|i| matches!(self.seats[*i], Slot::Computer { .. })).collect();
        let Some(ev) = self.event.as_mut() else { return Err("This is not a draft.".into()) };
        ev.start(order, names, computer)?;
        for p in self.people.values_mut() {
            p.ready = false;
        }
        self.broadcast();
        self.event_step();
        Ok(())
    }

    /// The host takes the person in this seat of the event out of it.
    pub fn remove_event_person(&mut self, seat: usize) -> Result<(), String> {
        let room_seat = self.event_room_seat(seat).ok_or("Nobody sits there.")?;
        self.remove_person(room_seat)
    }

    /// The room's seat of this seat of the event.
    pub(super) fn event_room_seat(&self, seat: usize) -> Option<usize> {
        self.event.as_ref()?.order.get(seat).copied()
    }

    /// The event's seat of this person.
    fn event_seat(&self, key: Key) -> Option<usize> {
        let seat = self.people.get(&key)?.seat?;
        self.event.as_ref()?.order.iter().position(|o| *o == seat)
    }

    /// A message of a person about the event.
    pub(super) fn event_act(&mut self, key: Key, seq: u32, act: Act) {
        let Some(seat) = self.event_seat(key) else { return self.strike(key) };
        let Some(p) = self.people.get_mut(&key) else { return };
        if p.last_act.is_some_and(|t| t.elapsed() < ACT_EVERY) {
            p.act_rush += 1;
        } else {
            p.act_rush = p.act_rush.saturating_sub(1);
        }
        p.last_act = Some(Instant::now());
        if p.act_rush > 20 {
            self.strike(key);
        }
        let between = self.people.get(&key).is_some_and(|p| self.may_sideboard(p));
        let sideboards = matches!(act, Act::Sideboard { .. });
        let Some(ev) = self.event.as_mut() else { return };
        let nonsense = ev.act(seat, seq, act, between);
        // the deck that was taken is that of the next game
        let taken = (sideboards && !nonsense && ev.seats[seat].refused.is_none())
            .then(|| ev.seats[seat].swapped.clone())
            .flatten();
        if let Some(built) = taken {
            self.ready_with(key, |name| hub::deck_of(name, &built));
        }
        if nonsense {
            self.strike(key);
        }
    }

    /// The person in this seat of the room is gone for good.
    pub(super) fn event_gone(&mut self, room_seat: usize) {
        if let Some(ev) = self.event.as_mut()
            && ev.begun()
            && let Some(seat) = ev.order.iter().position(|o| *o == room_seat)
        {
            ev.gone(seat);
        }
    }

    /// Who is away, by seat of the event.
    fn event_away(&self) -> Vec<bool> {
        let Some(ev) = &self.event else { return Vec::new() };
        let away = |s: &Slot| match s {
            Slot::Person(k) => self.people.get(k).is_some_and(|p| p.away),
            _ => false,
        };
        ev.order.iter().map(|o| self.seats.get(*o).is_some_and(away)).collect()
    }

    /// Does what the event does by itself, and tells everybody what changed for them.
    pub(super) fn event_step(&mut self) {
        if !self.event_begun() {
            return;
        }
        // a few times: matches that cannot be played end a round at once
        for _ in 0..=ROUNDS {
            let results = self.take_results();
            let away = self.event_away();
            let Some(ev) = self.event.as_mut() else { return };
            let plans = match ev.step(&away, &results) {
                Ok(Some(plans)) => plans,
                Ok(None) => break,
                Err(e) => {
                    ev.stage = Some(Stage::Over);
                    self.note(Note::Trouble(e));
                    break;
                }
            };
            if plans.is_empty() {
                continue;
            }
            // Nothing is written down while the round is only half begun: a program that is killed now comes back to
            // before it. Its matches have their numbers, and the event knows them, only when all have begun.
            self.starting_round = true;
            // they hear of the round before its first question comes
            self.event_tell();
            match self.start_matches(plans) {
                Ok(ids) => {
                    if let Some(ev) = self.event.as_mut() {
                        ev.started(&ids);
                    }
                }
                Err(e) => {
                    self.note(Note::Trouble(e));
                    if let Some(ev) = self.event.as_mut() {
                        ev.not_started();
                    }
                }
            }
            self.starting_round = false;
        }
        self.event_tell();
    }

    /// Each person is told how the event is, if something of it changed for them.
    pub(super) fn event_tell(&mut self) {
        let away = self.event_away();
        let wins: Vec<(u32, Vec<usize>, Vec<u32>)> =
            self.matches().into_iter().map(|m| (m.id, m.seats, m.wins)).collect();
        let host = self.host;
        let spy = self.cfg.spy.clone();
        let Some(ev) = self.event.as_mut().filter(|e| e.begun()) else { return };
        let mut news = Vec::new();
        for (key, p) in &self.people {
            let Some(seat) = p.seat.and_then(|s| ev.order.iter().position(|o| *o == s)) else { continue };
            if p.leaving || p.away || ev.seats[seat].left {
                continue;
            }
            let state = ev.state(seat, host == Some(*key), &away, &wins);
            let mut same = state.clone();
            same.time_left = None;
            if ev.seats[seat].told.as_ref() == Some(&same) {
                continue;
            }
            ev.seats[seat].told = Some(same);
            let truth = spy.as_ref().map(|_| ev.truth(seat));
            news.push((Arc::clone(&p.line), seat, truth, state));
        }
        if news.is_empty() {
            return;
        }
        // on disk before anybody hears it: a program that is killed comes back no further behind than they have seen
        self.touch();
        self.keep(false);
        for (line, seat, truth, state) in news {
            if let (Some(spy), Some(truth)) = (&spy, truth) {
                spy.event(seat, &truth, &state);
            }
            line.tell(&ToClient::Event { event: Box::new(state) });
        }
    }

    /// Somebody who is back is told everything again.
    pub(super) fn event_again(&mut self, key: Key) {
        if let Some(seat) = self.event_seat(key)
            && let Some(ev) = self.event.as_mut()
        {
            ev.seats[seat].told = None;
        }
    }

    /// The words for somebody who comes when the packs are open.
    pub(super) fn closed_to_new(&self) -> Option<&'static str> {
        (self.event_begun() || self.tour_begun()).then_some(why::BEGUN)
    }
}
