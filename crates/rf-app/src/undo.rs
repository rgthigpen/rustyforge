//! Taking back an answer after a misclick.
//!
//! Everything that the players tell the engine is written down in order: each answer, whether they give up, and the
//! like ([`Step`]). The engine plays the same game again from the same answers, as it plays Forge's recordings, so to
//! take an answer back the game is begun anew and played with what was written down up to that answer, which is then
//! asked again ([`Kept`]). The chance of the game comes from the same seed or key, so it comes out the same.
//!
//! A person may take back their own answers as long as nothing new was seen since: nobody else did anything but pass,
//! no card whose face they could not see before can be seen now, and nothing was left to chance. Further back the
//! others have to agree, which is only asked in a room on the internet.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use rf_engine::decide::{Refusal, Then};
use rf_engine::{Agent, Choice, Decision, Game, PlayerId, Question};
use serde_json::{Value, json};

use crate::online::save::GameLog;
use crate::online::table::Table;
use crate::online::tour_msg::MORE_TURNS;
use crate::view;

/// One thing that a player told the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Decide {
        p: PlayerId,
        answer: Vec<usize>,
        /// Anything but passing priority: the player did something that the others learn from.
        acts: bool,
    },
    Priority(bool),
    Concedes(bool),
    Refused(Then),
    ByHand(bool),
}

/// One entry of the tape: everything that was told to the engine, and every time that something was taken back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Step(Step),
    /// This player took back what they had answered at this step: the steps from there on are not of the game any more.
    /// [`NOBODY`] if the game went another way than before when it was played again, which is a bug.
    Back(u8, usize),
}

pub const NOBODY: u8 = u8::MAX;

/// The tape as text: a short word for each entry, and `*n` after one that comes `n` times in a row. Whether a decision
/// `acts` is not written: who reads it can see it from the question.
pub fn write(tape: &[Entry]) -> String {
    let word = |e: &Entry| match e {
        Entry::Step(Step::Decide { answer, .. }) if answer.is_empty() => "-".to_owned(),
        Entry::Step(Step::Decide { answer, .. }) => answer
            .iter()
            .map(|i| if *i == usize::MAX { "x".into() } else { i.to_string() })
            .collect::<Vec<_>>()
            .join(","),
        Entry::Step(Step::Priority(b)) => if *b { "P" } else { "p" }.to_owned(),
        Entry::Step(Step::Concedes(b)) => if *b { "C" } else { "c" }.to_owned(),
        Entry::Step(Step::ByHand(b)) => if *b { "H" } else { "h" }.to_owned(),
        Entry::Step(Step::Refused(Then::Change)) => "rc".to_owned(),
        Entry::Step(Step::Refused(Then::AskAgain)) => "ra".to_owned(),
        // only for recordings of Forge's own games
        Entry::Step(Step::Refused(Then::Keep | Then::LeaveUnblocked)) => "rk".to_owned(),
        Entry::Back(who, to) => format!("b{who}:{to}"),
    };
    let mut out: Vec<(String, usize)> = Vec::new();
    for w in tape.iter().map(word) {
        match out.last_mut() {
            Some((last, n)) if *last == w => *n += 1,
            _ => out.push((w, 1)),
        }
    }
    let words: Vec<String> = out.into_iter().map(|(w, n)| if n == 1 { w } else { format!("{w}*{n}") }).collect();
    words.join(" ")
}

/// Reads what [`write`] wrote. `None` if it is not that, or has more than `most` entries.
pub fn read(text: &str, most: usize) -> Option<Vec<Entry>> {
    let mut tape = Vec::new();
    for part in text.split_ascii_whitespace() {
        let (word, n) = match part.split_once('*') {
            Some((w, n)) => (w, n.parse::<usize>().ok()?),
            None => (part, 1),
        };
        let index = |s: &str| if s == "x" { Some(usize::MAX) } else { s.parse().ok() };
        let entry = match word {
            "p" | "P" => Entry::Step(Step::Priority(word == "P")),
            "c" | "C" => Entry::Step(Step::Concedes(word == "C")),
            "h" | "H" => Entry::Step(Step::ByHand(word == "H")),
            "rc" => Entry::Step(Step::Refused(Then::Change)),
            "ra" => Entry::Step(Step::Refused(Then::AskAgain)),
            "rk" => Entry::Step(Step::Refused(Then::Keep)),
            _ => {
                if let Some((who, to)) = word.strip_prefix('b').and_then(|w| w.split_once(':')) {
                    Entry::Back(who.parse().ok()?, to.parse().ok()?)
                } else {
                    let answer =
                        if word == "-" { Vec::new() } else { word.split(',').map(index).collect::<Option<_>>()? };
                    Entry::Step(Step::Decide { p: PlayerId(0), answer, acts: false })
                }
            }
        };
        if n > most.saturating_sub(tape.len()) {
            return None;
        }
        tape.extend(std::iter::repeat_n(entry, n));
    }
    Some(tape)
}

/// Whether an answer is anything but passing priority.
///
/// What a computer decides about its opening hand is no act either: nobody learns of it before all have kept, and it
/// only decides the same again. A person would be asked again.
pub fn acts(game: &Game, d: &Decision, answer: &[usize], person: bool) -> bool {
    let passes =
        d.question == Question::Priority && answer.first().is_some_and(|i| d.choices.get(*i) == Some(&Choice::Pass));
    !passes && (person || game.opening.is_none())
}

/// Whether something new was seen or left to chance between two moments of a game, by who knows these cards.
pub fn learned(chance: (u128, u128), known: (&[bool], &[bool])) -> bool {
    chance.0 != chance.1 || known.0.iter().zip(known.1).any(|(before, now)| !before && *now)
}

/// Where a person was asked something by hand, and what they knew then.
#[derive(Clone, Debug)]
struct Point {
    /// The step of the answer.
    at: usize,
    p: PlayerId,
    /// Where the game's chance was.
    chance: u128,
    /// Which cards they could see.
    known: Vec<bool>,
    /// How long the game's log was.
    log: usize,
}

/// A moment of the game ([`Undo::mark`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    step: usize,
    tape: usize,
}

#[derive(Default)]
struct Journal {
    steps: Vec<Step>,
    /// All of it, also what was taken back: for the others to play again after the match (`online::witness`).
    tape: Vec<Entry>,
    /// While the game is played again: the next step to give, and where to stop giving them.
    next: usize,
    until: usize,
    points: Vec<Point>,
    /// The point of the question that is asked now, until it is answered.
    open: Option<Point>,
    /// The step to go back to, once the game has stopped.
    wanted: Option<usize>,
    /// Who took an answer back, and how long the log was then: said once the game is back there.
    back: Option<(PlayerId, usize)>,
    /// How often the game was begun anew.
    generation: u32,
    /// The journal on disk, of a room that keeps its games (`online::save`).
    sink: Option<Arc<GameLog>>,
    /// Of a game that was brought back: the steps that were answered by hand, where an answer can be taken back to.
    by_hand: HashSet<usize>,
}

impl Journal {
    /// The next entry of the tape; on disk before the engine goes on with it.
    fn push(&mut self, e: Entry, by_hand: bool) {
        if let Some(sink) = &self.sink {
            sink.entry(&e, by_hand);
        }
        self.tape.push(e);
    }
}

/// What a person may do about their last answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Take it back.
    Free,
    /// Ask the others first.
    Ask,
    /// Nothing.
    No,
}

/// The end of a round of a tournament, for one game of it (`online::tour`): 0 is "not yet" in each.
#[derive(Default)]
struct Clock {
    /// The round's time is over.
    over: AtomicBool,
    /// How many turns of the game are done. Not the game's own count, which a game that is begun again in the middle
    /// (CR 728) starts anew.
    turns: AtomicU32,
    /// The game ends when this many turns are done.
    last: AtomicU32,
    /// It has ended so.
    cut: AtomicBool,
}

/// The journal of one game, shared by every player's [`Kept`] and by the people's seats.
#[derive(Default)]
pub struct Undo(Mutex<Journal>, Clock);

impl Undo {
    fn journal(&self) -> MutexGuard<'_, Journal> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Writes down on disk what is told to the engine from now on (`online::save`).
    pub(crate) fn keep_in(&self, sink: Arc<GameLog>) {
        self.journal().sink = Some(sink);
    }

    /// The journal of a game that is brought back: it is played again up to the end of what was written down, and goes
    /// on from there. `tape` says of each entry whether it was answered by hand.
    pub(crate) fn resumed(tape: Vec<(Entry, bool)>, sink: Arc<GameLog>) -> Self {
        let mut j = Journal { sink: Some(sink), ..Journal::default() };
        for (e, by_hand) in tape {
            match &e {
                Entry::Step(step) => {
                    if by_hand {
                        j.by_hand.insert(j.steps.len());
                    }
                    j.steps.push(step.clone());
                }
                Entry::Back(_, to) => {
                    j.steps.truncate(*to);
                    j.by_hand.retain(|i| i < to);
                }
            }
            j.tape.push(e);
        }
        j.until = j.steps.len();
        Self(Mutex::new(j), Clock::default())
    }

    /// The round's time is over: this game goes on for the turn that is played and `MORE_TURNS` more.
    pub(crate) fn time_over(&self) {
        self.1.over.store(true, Ordering::SeqCst);
    }

    /// The turn after which the game ends was settled before the program was started again.
    pub(crate) fn ends_after(&self, turns: u32) {
        self.1.last.store(turns, Ordering::SeqCst);
    }

    /// `turns` of the game are done: whether that was the last. Which turn is the last is settled at the end of the
    /// turn during which the time ran out, and written down, so that a game that is played again ends there too.
    pub(crate) fn turn_done(&self, turns: u32) -> bool {
        self.1.turns.store(turns, Ordering::SeqCst);
        let j = self.journal();
        let live = j.next >= j.until;
        if live && self.1.last.load(Ordering::SeqCst) == 0 && self.1.over.load(Ordering::SeqCst) {
            let last = turns + MORE_TURNS;
            if let Some(sink) = &j.sink {
                sink.last_turn(last);
            }
            self.1.last.store(last, Ordering::SeqCst);
        }
        let last = self.1.last.load(Ordering::SeqCst);
        let cut = last != 0 && turns >= last;
        self.1.cut.store(cut, Ordering::SeqCst);
        cut
    }

    /// Once the time is over: the turns that are left after the one that is played.
    pub(crate) fn turns_left(&self) -> u32 {
        match self.1.last.load(Ordering::SeqCst) {
            0 => MORE_TURNS,
            last => last.saturating_sub(self.1.turns.load(Ordering::SeqCst) + 1),
        }
    }

    /// The number of turns after which the game was ended by the round's time, if it was.
    pub(crate) fn cut(&self) -> Option<u32> {
        self.1.cut.load(Ordering::SeqCst).then(|| self.1.last.load(Ordering::SeqCst))
    }

    /// The step that was just given again was an answer by hand: it can be taken back to as before.
    fn replayed_point(&self, game: &Game, p: PlayerId) {
        let mut j = self.journal();
        let at = j.next.wrapping_sub(1);
        if j.by_hand.contains(&at) && j.points.iter().all(|point| point.at != at) {
            let (chance, log) = (game.rng.place(), game.log.as_ref().map_or(0, Vec::len));
            j.points.push(Point { at, p, chance, known: view::known_to(game, p), log });
        }
    }

    /// How often the game was begun anew: a seat forgets what it kept of the game before.
    pub fn generation(&self) -> u32 {
        self.journal().generation
    }

    /// A person is shown a question by hand: their answer can be taken back to here.
    pub fn asked(&self, game: &Game, p: PlayerId) {
        let mut j = self.journal();
        if j.open.is_none() {
            let (at, chance, log) = (j.steps.len(), game.rng.place(), game.log.as_ref().map_or(0, Vec::len));
            j.open = Some(Point { at, p, chance, known: view::known_to(game, p), log });
        }
    }

    /// What `me` may do about their last answer that was given by hand: see the module. `ask` is whether there are
    /// others to ask.
    pub fn verdict(&self, game: &Game, me: PlayerId, ask: bool) -> Verdict {
        let j = self.journal();
        let Some(point) = j.points.iter().rev().find(|p| p.p == me) else { return Verdict::No };
        let others_acted =
            j.steps[point.at..].iter().any(|s| matches!(s, Step::Decide { p, acts: true, .. } if *p != me));
        let news = learned((point.chance, game.rng.place()), (&point.known, &view::known_to(game, me)));
        match (others_acted || news, ask) {
            (false, _) => Verdict::Free,
            (true, true) => Verdict::Ask,
            (true, false) => Verdict::No,
        }
    }

    /// Goes back to the last answer of `me` that was given by hand, once the game has stopped.
    pub fn take_back(&self, me: PlayerId) {
        let mut j = self.journal();
        if let Some(point) = j.points.iter().rev().find(|p| p.p == me).cloned() {
            j.wanted = Some(point.at);
            j.back = Some((me, point.log));
        }
    }

    /// The step at which an answer is to be taken back, if one is: then everything after it is forgotten, and the
    /// game is to be played again up to it, from the beginning unless [`Undo::from_step`] says otherwise.
    pub fn rewind(&self) -> Option<usize> {
        let mut j = self.journal();
        let cut = j.wanted.take()?;
        j.steps.truncate(cut);
        j.points.retain(|p| p.at < cut);
        (j.next, j.until, j.open) = (0, cut, None);
        j.generation += 1;
        j.by_hand.retain(|i| *i < cut);
        let who = j.back.as_ref().map_or(NOBODY, |(p, _)| p.0);
        j.push(Entry::Back(who, cut), false);
        Some(cut)
    }

    /// The game is played again from a copy that was made after this many steps, not from the beginning.
    pub fn from_step(&self, step: usize) {
        self.journal().next = step;
    }

    /// How long the tape is: what is shown now is of the game as it was after so many entries.
    pub fn place(&self) -> usize {
        self.journal().tape.len()
    }

    /// Where the game is now, for what a player says that is not written down.
    pub fn mark(&self) -> Mark {
        let j = self.journal();
        Mark { step: j.steps.len(), tape: j.tape.len() }
    }

    /// Whether what was said at `mark` was not taken back since: the game never went back to that step or before it.
    pub fn stands(&self, mark: Mark) -> bool {
        let j = self.journal();
        !j.tape.iter().skip(mark.tape).any(|e| matches!(e, Entry::Back(_, to) if *to <= mark.step))
    }

    /// The whole tape, as text.
    pub fn written(&self) -> String {
        write(&self.journal().tape)
    }

    /// How many steps the game has had: while it is played again, as far as that has come, not all that is written
    /// down. A copy of the game made then is of that step.
    pub fn steps(&self) -> usize {
        let j = self.journal();
        if j.next < j.until { j.next } else { j.steps.len() }
    }

    /// The next step while the game is played again. `None` once it is live: the first time, what was told of the log
    /// is set back to where the answer was given (`table`).
    fn replayed(&self, game: &Game, table: &Table) -> Option<Step> {
        let mut j = self.journal();
        if j.next < j.until {
            j.next += 1;
            return Some(j.steps[j.next - 1].clone());
        }
        let back = j.back.take();
        drop(j);
        if let Some((who, log)) = back {
            table.played_again(game, who, log);
        }
        None
    }

    /// Whether a question that is asked at the same time as others, `before` of which are answered first, is asked now
    /// and not only played again. What was told of the log is set back as in [`Undo::replayed`].
    fn asks_ahead(&self, game: &Game, table: &Table, before: usize) -> bool {
        let mut j = self.journal();
        if j.next + before < j.until {
            return false;
        }
        let back = j.back.take();
        drop(j);
        if let Some((who, log)) = back {
            table.played_again(game, who, log);
        }
        true
    }

    fn record(&self, step: Step) {
        let mut j = self.journal();
        // what comes after an answer that is taken back is never played
        if j.wanted.is_none() {
            let by_hand = matches!(step, Step::Decide { .. }) && j.points.last().is_some_and(|p| p.at == j.steps.len());
            j.push(Entry::Step(step.clone()), by_hand);
            j.steps.push(step);
        }
    }

    /// The step written down does not fit what the engine asks: the game is played on live from here.
    fn astray(&self) {
        let mut j = self.journal();
        eprintln!("undo: the game went another way than before at step {}", j.next);
        // what was written down after here is of the other way: forgotten, so that what comes now is written in its
        // place and the answers that can be taken back are of this game
        let next = j.next;
        j.steps.truncate(next);
        j.points.retain(|p| p.at < next);
        j.until = next;
        j.by_hand.retain(|i| *i < next);
        j.push(Entry::Back(NOBODY, next), false);
    }
}

/// A player, with everything they tell the engine written down, and given again while the game is played again.
pub struct Kept {
    pub inner: Box<dyn Agent>,
    pub undo: Arc<Undo>,
    pub table: Arc<Table>,
    pub me: PlayerId,
    /// A person sits here.
    pub person: bool,
}

impl Agent for Kept {
    fn ahead(&mut self, game: &Game, d: &Decision, before: usize) {
        if self.undo.asks_ahead(game, &self.table, before) {
            self.inner.ahead(game, d, before);
        }
    }

    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        match self.undo.replayed(game, &self.table) {
            Some(Step::Decide { answer, .. }) => {
                self.undo.replayed_point(game, d.player);
                return answer;
            }
            Some(_) => self.undo.astray(),
            None => {}
        }
        self.undo.journal().open = None;
        let answer = self.inner.decide(game, d);
        let mut j = self.undo.journal();
        let open = j.open.take();
        if j.wanted.is_none() {
            j.points.extend(open);
        }
        drop(j);
        let acts = acts(game, d, &answer, self.person);
        self.undo.record(Step::Decide { p: d.player, answer: answer.clone(), acts });
        answer
    }

    fn has_priority(&mut self, game: &Game, player: PlayerId, choices: &[Choice]) -> bool {
        match self.undo.replayed(game, &self.table) {
            Some(Step::Priority(b)) => return b,
            Some(_) => self.undo.astray(),
            None => {}
        }
        let b = self.inner.has_priority(game, player, choices);
        self.undo.record(Step::Priority(b));
        b
    }

    fn concedes(&mut self, game: &Game, player: PlayerId) -> bool {
        match self.undo.replayed(game, &self.table) {
            Some(Step::Concedes(b)) => return b,
            Some(_) => self.undo.astray(),
            None => {}
        }
        let b = self.inner.concedes(game, player);
        self.undo.record(Step::Concedes(b));
        b
    }

    fn refused(&mut self, game: &Game, why: &Refusal) -> Then {
        match self.undo.replayed(game, &self.table) {
            Some(Step::Refused(t)) => return t,
            Some(_) => self.undo.astray(),
            None => {}
        }
        let t = self.inner.refused(game, why);
        self.undo.record(Step::Refused(t));
        t
    }

    fn offer_mana(&self) -> bool {
        self.inner.offer_mana()
    }

    fn pays_by_hand(&mut self, game: &Game, player: PlayerId) -> bool {
        match self.undo.replayed(game, &self.table) {
            Some(Step::ByHand(b)) => return b,
            Some(_) => self.undo.astray(),
            None => {}
        }
        let b = self.inner.pays_by_hand(game, player);
        self.undo.record(Step::ByHand(b));
        b
    }

    fn settled(&mut self, game: &Game, d: &Decision, answer: &[usize]) {
        // nobody is told anything while the game is played again
        let j = self.undo.journal();
        let live = j.next >= j.until;
        drop(j);
        if live {
            self.inner.settled(game, d, answer);
        }
    }
}

/// The line of the log that says who took an answer back, for `me`.
pub fn note(game: &Game, who: PlayerId, me: PlayerId) -> Value {
    let name = &game.player(who).name;
    let (subject, verb) = if who == me {
        (json!({ "p": "You", "s": who.0, "me": true }), " take back an action")
    } else {
        (json!({ "p": name, "s": who.0, "me": false }), " takes back an action")
    };
    json!({ "k": "other", "p": [subject, verb], "t": game.turn, "f": format!("{:?}", game.phase) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(n: usize) -> Undo {
        let undo = Undo::default();
        for _ in 0..n {
            undo.record(Step::Priority(false));
        }
        undo
    }

    fn point(at: usize) -> Point {
        Point { at, p: PlayerId(0), chance: 0, known: Vec::new(), log: 0 }
    }

    /// A copy of the game made while it is played again is of the step that has been played, not of the last one
    /// written down: played again from that copy later, it is given the answers that come after it.
    #[test]
    fn a_copy_made_while_played_again_is_of_its_own_step() {
        let undo = written(10);
        undo.journal().wanted = Some(8);
        assert_eq!(undo.rewind(), Some(8));
        assert_eq!(undo.steps(), 0);
        undo.journal().next = 5;
        assert_eq!(undo.steps(), 5);
        undo.journal().next = 8;
        assert_eq!(undo.steps(), 8);
    }

    /// The tape comes back from its text, with what was taken back, and one that is too long or no tape does not.
    #[test]
    fn the_tape_is_read_as_it_was_written() {
        let decide = |answer: &[usize]| Step::Decide { p: PlayerId(0), answer: answer.to_vec(), acts: false };
        let undo = Undo::default();
        for step in [
            Step::Priority(false),
            Step::Priority(false),
            Step::Priority(true),
            Step::Concedes(false),
            Step::Concedes(true),
            Step::ByHand(true),
            Step::Refused(Then::AskAgain),
            Step::Refused(Then::Change),
            decide(&[]),
            decide(&[3, 0, 12]),
            decide(&[usize::MAX]),
        ] {
            undo.record(step);
        }
        undo.journal().wanted = Some(4);
        undo.rewind();
        undo.record(decide(&[1]));
        assert_eq!(undo.place(), 13);
        let text = undo.written();
        assert_eq!(text, "p*2 P c C H ra rc - 3,0,12 x b255:4 1");
        assert_eq!(read(&text, 13), Some(undo.journal().tape.clone()));
        assert_eq!(read(&text, 12), None);
        assert_eq!(read("p*99999999999", 1000), None);
        assert_eq!(read("p q", 1000), None);
    }

    /// What a player said stands when somebody goes back to a later moment, and not when the game went back to before it,
    /// also if it has come further again since.
    #[test]
    fn what_was_said_stands_unless_the_game_went_back_before_it() {
        let undo = written(5);
        let mark = undo.mark();
        for _ in 0..5 {
            undo.record(Step::Priority(false));
        }
        assert!(undo.stands(mark));
        undo.journal().wanted = Some(8);
        undo.rewind();
        assert!(undo.stands(mark));
        undo.journal().wanted = Some(5);
        undo.rewind();
        assert!(!undo.stands(mark));
        for _ in 0..5 {
            undo.record(Step::Priority(false));
        }
        assert!(!undo.stands(mark));
        assert!(undo.stands(undo.mark()));
    }

    /// Once the game goes another way than before, what was written down after is forgotten, and so are the answers
    /// given there.
    #[test]
    fn going_another_way_forgets_what_came_after() {
        let undo = written(10);
        undo.journal().points = vec![point(2), point(6), point(9)];
        undo.journal().wanted = Some(9);
        undo.rewind();
        undo.journal().next = 4;
        undo.astray();
        undo.record(Step::Priority(true));
        let j = undo.journal();
        assert_eq!(j.steps.len(), 5);
        assert!(matches!(j.steps[4], Step::Priority(true)));
        assert_eq!(j.points.iter().map(|p| p.at).collect::<Vec<_>>(), vec![2]);
        assert_eq!(j.until, 4);
    }
}
