//! The player at the window: every question goes to the window, and the game waits for the answer. What the player
//! picks to do with priority is tried first on a copy of the game (`rf_app::trial`), where they answer its
//! questions and see what it would tap and trigger; it is only done once they confirm.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use rf_engine::decide::{Choice, Refusal, Then};
use rf_engine::rules::Phase;
use rf_engine::state::CardId;
use rf_engine::{Agent, Decision, Game, PlayerId, Question};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::online::chance;
use crate::online::table::Table;
use crate::setup::Settings;
use crate::stops::{self, Facts, GameStops};
use crate::trial;
use crate::undo::{Mark, Undo, Verdict};

/// Where a person's questions go, and the board while they wait: the window of the app, or a player on the internet.
/// The seat does not know which.
pub trait Line: Send + Sync {
    /// A question, which waits for an answer that carries its number (`q`). Keep it for a window that comes back.
    fn ask(&self, ask: Value);
    /// What the table looks like while somebody else is asked or the computer plays: only the board.
    fn watch(&self, watch: Value);
    /// The game is over.
    fn over(&self, over: Over);
    /// Who is away now (seats), while this person is asked: their question stays as it is. Only rooms on the internet
    /// have anybody away.
    fn away(&self, _away: Vec<usize>) {}
    /// Somebody asks to take an answer back (their name), or the asking is over (`None`). Only rooms on the internet.
    fn undo_asked(&self, _by: Option<String>) {}
    /// The highest number that a question of this game may have had already: not 0 for a game that was brought back, so
    /// that an old answer is taken for no new question.
    fn asked_before(&self) -> u64 {
        0
    }
}

/// How a game ended, for one player.
#[derive(Clone, Debug)]
pub struct Over {
    pub text: String,
    pub won: bool,
    /// The board as they see it.
    pub view: Value,
    /// The score of the match, if there is one.
    pub score: Value,
}

/// How long priority is passed without asking, once a person said so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Passing {
    /// "Pass the turn": until this turn is over. Triggers resolve, but it stops for spells and activated abilities.
    Turn(u32),
    /// "Pass until my turn": through the turns of all the others, whatever they do. What is no question of priority, such
    /// as how to block, is asked all the same. Java: `YieldController.setMarker`, without its interrupts.
    UntilMine,
}

/// What a person's side sends back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Pick(Vec<usize>),
    /// All blocks at once: which creature blocks which attacker, by the numbers the question gave them.
    Blocks(Vec<(u32, u32)>),
    PassTurn,
    /// Pass until the stack is empty.
    ResolveStack,
    /// Do what is being tried.
    Confirm,
    /// Take back what is being tried.
    Cancel,
    /// Take back the last answer (`crate::undo`).
    Undo,
    /// Pick this mana ability, and make this kind of mana (0 to 4 in WUBRG order, 5 colorless) when the question which
    /// kind follows, without asking it.
    Make {
        pick: usize,
        kind: u8,
    },
}

/// The kinds of mana as the engine names them in its question which one to make.
const KINDS: [&str; 6] = ["white", "blue", "black", "red", "green", "colorless"];

/// A reply and the number of the question it answers. An answer to any other question is dropped.
#[derive(Clone, Debug)]
pub struct Answer {
    pub q: u64,
    pub reply: Reply,
}

/// What can happen to a person while the game goes on, set from outside the game's thread.
#[derive(Debug, Default)]
pub struct Ctl {
    /// The connection is cut: the game waits for them.
    pub away: AtomicBool,
    /// They gave up this game.
    pub conceded: AtomicBool,
    /// Somebody's connection changed: the others are told how the table is at the next look.
    pub news: AtomicBool,
    /// What they said when somebody asked to take an answer back: 0 nothing yet, 1 yes, 2 no.
    pub vote: std::sync::atomic::AtomicU8,
    /// The number of the last question that they answered: several people can be asked at the same time, and the game
    /// takes their answers one after the other (`Agent::ahead`).
    pub answered: AtomicU64,
}

/// How often the same question is asked again after answers that are none.
const MOST_REFUSED: u32 = 20;
const NO_ANSWER: &str = "That isn't an answer.";

/// What a person is told when a search found nothing.
pub const NOTHING_FOUND: &str = "Nothing found";

/// How long the others have to answer whether somebody may take an answer back.
const UNDO_PATIENCE: Duration = Duration::from_secs(60);

/// How long the seat waits for an answer before it looks at what else there is to do.
const TICK: Duration = Duration::from_millis(100);

pub struct Seat {
    line: Arc<dyn Line>,
    answers: mpsc::Receiver<Answer>,
    stop: Arc<AtomicBool>,
    /// Which player this seat plays, and what the game shows each player.
    me: PlayerId,
    table: Arc<Table>,
    ctl: Arc<Ctl>,
    /// The number of the question that is asked now; answers to others are dropped.
    q: u64,
    /// In a game over the internet nobody waits before priority is passed.
    online: bool,
    /// Who had lost the game at the last question, by seat.
    out: Vec<bool>,
    /// Why the last attack or blocks were not allowed, to show with the next question, and the creature it is about.
    refusal: Option<String>,
    refused: Option<CardId>,
    /// The attack that was declared last, to show while it is paid for and exerted, and to start from again if it was
    /// not allowed.
    attacked: Vec<Choice>,
    /// The blocks declared on the table, which answer the engine's questions about each creature in turn
    /// (`ask_for_blocks`); and the last ones, to start from again if they were not allowed.
    blocks: Option<Vec<(CardId, CardId)>>,
    planned: Vec<(CardId, CardId)>,
    /// Pass without asking for a while.
    passing: Option<(Passing, Mark)>,
    /// "Resolve stack": priority is passed until the stack is empty, whatever is added to it. Which stack that is
    /// (`Game::stack_was_empty`): the next one is asked about again. What else was said about passing stays.
    /// Java: `YieldController.setAutoPassUntilStackEmpty`, without interrupts.
    resolving: Option<(u32, Mark)>,
    /// With `RUSTYFORGE_DUMP=dir`, every question is also written there, for the page to be looked at without the
    /// app (`dev/dev.html`), and how many were.
    dump: Option<(std::path::PathBuf, usize)>,
    /// The answers given while an action was tried, to give again while it is done: the same questions come in the
    /// same order. The first question that differs ends this, and is asked.
    replay: VecDeque<(Decision, Vec<usize>)>,
    /// How many actions were tried, for the chance in each copy.
    tries: i64,
    /// The stops of every player for this game, changed from the window; and the settings, which can change too.
    stops: Arc<Mutex<GameStops>>,
    settings: Arc<Mutex<Settings>>,
    /// The journal of the game, to take answers back; and how often the game was begun anew when this seat last
    /// looked, to forget what it kept of the game before.
    undo: Arc<Undo>,
    generation: u32,
    /// The last thing of an opponent on the stack that this person was stopped for (`Settings::stack_stop`): how
    /// deep the stack was and what it came from.
    shown_top: Option<(usize, rf_engine::state::Obj)>,
    /// The combat this person was last stopped at the end of, because another follows: how many were over before it.
    shown_combat: Option<i32>,
    /// The choice and kind of mana of the last reply, if it named one.
    said: Option<(usize, u8)>,
    /// The kind of mana that was picked together with a mana ability of this card: it answers the next question, if
    /// that is which kind of mana this card makes, and is forgotten whatever the next question is.
    kept: Option<(CardId, u8)>,
    /// What was asked while others were asked as well, before the engine waits for the answer.
    early: Option<Value>,
}

/// What a seat is made from.
pub struct Wiring {
    pub line: Arc<dyn Line>,
    pub answers: mpsc::Receiver<Answer>,
    pub stop: Arc<AtomicBool>,
    pub me: PlayerId,
    pub table: Arc<Table>,
    pub ctl: Arc<Ctl>,
    pub online: bool,
    pub stops: Arc<Mutex<GameStops>>,
    pub settings: Arc<Mutex<Settings>>,
    pub undo: Arc<Undo>,
}

/// What a seat does when it waits.
enum Waited {
    Reply(Reply),
    /// The game is left.
    Left,
    Conceded,
}

/// An answer that is never allowed: the engine ends the game with it.
fn give_up() -> Vec<usize> {
    vec![usize::MAX]
}

/// How trying an action ended.
enum Tried {
    /// Do it.
    Confirmed,
    /// Try this other choice instead.
    Other(usize),
    /// Taken back, or it could not be done, and why.
    Back(Option<String>),
    /// The window left the game.
    Left,
}

impl Seat {
    pub fn new(w: Wiring) -> Self {
        let dump = std::env::var_os("RUSTYFORGE_DUMP").map(|dir| (dir.into(), 0));
        let q = w.line.asked_before();
        Self {
            line: w.line,
            answers: w.answers,
            stop: w.stop,
            me: w.me,
            table: w.table,
            ctl: w.ctl,
            q,
            online: w.online,
            out: Vec::new(),
            refusal: None,
            refused: None,
            attacked: Vec::new(),
            blocks: None,
            planned: Vec::new(),
            passing: None,
            resolving: None,
            dump,
            replay: VecDeque::new(),
            tries: chance::seed(),
            stops: w.stops,
            settings: w.settings,
            undo: w.undo,
            generation: 0,
            shown_top: None,
            shown_combat: None,
            said: None,
            kept: None,
            early: None,
        }
    }

    fn settings(&self) -> Settings {
        self.settings.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Whether priority is passed without asking: Forge's rule, with the stops of the player whose turn it is
    /// (`crate::stops`).
    fn quiet(&self, game: &Game, d: &Decision) -> bool {
        let facts = Facts {
            stack: !game.stack.is_empty(),
            trigger: game.stack.last().is_some_and(|top| top.trigger.is_some()),
            only_mana: d.choices.iter().all(|c| matches!(c, Choice::Pass | Choice::MakeMana(..))),
            passing_turn: self.passes() == Some(Passing::Turn(game.turn)),
            until_mine: self.passes() == Some(Passing::UntilMine),
            resolving: self.resolves(game),
            stop: self.stops.lock().is_ok_and(|s| s.stops_at(usize::from(game.active.0), game.phase)),
        };
        stops::quiet(&facts, &self.settings())
    }

    /// Whether "Resolve stack" was said about the stack as it is now.
    fn resolves(&self, game: &Game) -> bool {
        !game.stack.is_empty() && self.resolving.is_some_and(|(stack, _)| stack == game.stack_was_empty)
    }

    /// Whether this person is to be stopped for what is on top of the stack: an opponent's spell or ability that they
    /// were not stopped for yet (`Settings::stack_stop`). Each is stopped for once.
    fn stops_for_stack(&mut self, game: &Game) -> bool {
        let Some(top) = game.stack.last() else { return false };
        let here = (game.stack.len(), top.ctx.source.obj);
        let passes = match self.passes() {
            Some(Passing::UntilMine) => true,
            Some(Passing::Turn(turn)) => turn == game.turn && top.trigger.is_some(),
            None => false,
        };
        if top.ctx.you == self.me
            || self.shown_top == Some(here)
            || !self.settings().stack_stop
            || passes
            || self.resolves(game)
        {
            return false;
        }
        self.shown_top = Some(here);
        true
    }

    /// Whether this person is to be stopped at the end of a combat they attacked in, because another combat comes right
    /// after it: otherwise the next question can be about another attack, and what this one did was never seen. Once for
    /// each combat.
    fn stops_between_combats(&mut self, game: &Game) -> bool {
        let attacked = game.combat.as_ref().is_some_and(|c| !c.declared.is_empty());
        let passes = match self.passes() {
            Some(Passing::UntilMine) => true,
            Some(Passing::Turn(turn)) => turn == game.turn,
            None => false,
        };
        if game.phase != Phase::EndCombat
            || game.active != self.me
            || !game.stack.is_empty()
            || !attacked
            || !game.combat_follows()
            || self.shown_combat == Some(game.combats_over)
            || passes
        {
            return false;
        }
        self.shown_combat = Some(game.combats_over);
        true
    }

    /// "Pass until my turn" is over once a turn begins that this person plays: theirs, or that of a player they control.
    fn passed_enough(&mut self, game: &Game) {
        if self.passes() == Some(Passing::UntilMine) && self.plays_turn(game) {
            self.passing = None;
        }
    }

    fn passes(&self) -> Option<Passing> {
        self.passing.map(|(what, _)| what)
    }

    /// Remembers what a reply to a question of priority says about passing from now on. Whether it says anything.
    fn says_to_pass(&mut self, game: &Game, reply: &Reply) -> bool {
        match reply {
            // on their own turn it is that turn; on another's, every turn until their own
            Reply::PassTurn => {
                let what = if self.plays_turn(game) { Passing::Turn(game.turn) } else { Passing::UntilMine };
                self.passing = Some((what, self.undo.mark()));
                true
            }
            Reply::ResolveStack => {
                self.resolving = (!game.stack.is_empty()).then(|| (game.stack_was_empty, self.undo.mark()));
                true
            }
            _ => false,
        }
    }

    fn plays_turn(&self, game: &Game) -> bool {
        game.who_decides(game.active) == usize::from(self.me.0)
    }

    /// Waits before priority is passed without asking, so that the turn can be followed.
    fn wait(&self) {
        if self.online {
            return;
        }
        let ms = u64::from(self.settings().wait_ms);
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        while std::time::Instant::now() < end && !self.stop.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }

    /// Sends a question, numbered, to whoever is at the other end of the line.
    fn show(&mut self, game: &Game, ask: Value) {
        self.undo.asked(game, self.me);
        self.put(game, ask);
    }

    fn put(&mut self, game: &Game, mut ask: Value) {
        // what was held back of the table for this person is older than the question
        self.table.hold_off(self.me);
        self.q += 1;
        ask["q"] = json!(self.q);
        if let Ok(stops) = self.stops.lock() {
            ask["stops"] = json!(stops.players);
        }
        if let Some((dir, n)) = &mut self.dump {
            *n += 1;
            let written = std::fs::create_dir_all(&*dir)
                .and_then(|()| std::fs::write(dir.join(format!("ask-{n:04}.json")), ask.to_string()));
            if let Err(e) = written {
                eprintln!("{}: {e}", dir.display());
            }
        }
        self.table.spied(usize::from(self.me.0), game, &ask, "ask");
        if let Some(at) = self.table.place() {
            ask["at"] = json!(at);
        }
        self.line.ask(ask);
    }

    /// Forgets what was kept of a game that was begun anew to take an answer back: it is of another game.
    fn begun_anew(&mut self) {
        let generation = self.undo.generation();
        if generation != self.generation {
            self.generation = generation;
            (self.refusal, self.refused, self.blocks) = (None, None, None);
            // what was said about passing stands, unless the game went back to before it was said
            self.passing = self.passing.filter(|(_, at)| self.undo.stands(*at));
            self.resolving = self.resolving.filter(|(_, at)| self.undo.stands(*at));
            self.attacked.clear();
            self.planned.clear();
            self.replay.clear();
            (self.said, self.kept, self.early, self.shown_combat) = (None, None, None, None);
        }
    }

    /// Waits for the answer to the question that is asked: answers to others are dropped. Meanwhile the others are
    /// told how the table is, and a concession ends the wait.
    fn waiting(&mut self, game: Option<&Game>) -> Waited {
        loop {
            if self.stop.load(Ordering::SeqCst) {
                return Waited::Left;
            }
            if let Some(game) = game {
                self.table.flush(game);
            }
            if self.done() {
                return Waited::Conceded;
            }
            match self.answers.recv_timeout(TICK) {
                Ok(a) if a.q == self.q => {
                    self.said = None;
                    let reply = match a.reply {
                        Reply::Make { pick, kind } => {
                            self.said = Some((pick, kind));
                            Reply::Pick(vec![pick])
                        }
                        other => other,
                    };
                    return Waited::Reply(reply);
                }
                Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                // the window left the game
                Err(mpsc::RecvTimeoutError::Disconnected) => return Waited::Left,
            }
        }
    }

    /// Keeps the kind of mana that came with this answer, if the answer is the mana ability it came with.
    fn keep(&mut self, d: &Decision, answer: &[usize]) {
        self.kept = match self.said.take() {
            Some((pick, kind)) if answer == [pick] => match d.choices.get(pick) {
                Some(Choice::MakeMana(id, _)) => Some((*id, kind)),
                _ => None,
            },
            _ => None,
        };
    }

    /// The answer to this question from the kind of mana that was kept, which is forgotten here. `None` if the question
    /// is to be asked.
    fn kept_answer(&mut self, d: &Decision) -> Option<Vec<usize>> {
        let (card, kind) = self.kept.take()?;
        if d.question != Question::ManaColor || d.source != Some(card) {
            return None;
        }
        let name = KINDS.get(usize::from(kind))?;
        let at = d.choices.iter().position(|c| matches!(c, Choice::Text(t) if t == name))?;
        Some(vec![at]).filter(|a| d.allows(a))
    }

    /// Nothing is left for this person to decide: they gave up, or everybody else is out of the game.
    fn done(&self) -> bool {
        self.ctl.conceded.load(Ordering::SeqCst) || self.online && self.table.alone(self.me, &self.out)
    }

    /// An answer that is always allowed if there is one: the fewest, from the first. For a person who gave up.
    fn plain(d: &Decision) -> Vec<usize> {
        let answer: Vec<usize> = (0..d.min).collect();
        if d.allows(&answer) { answer } else { give_up() }
    }

    /// The question as the window gets it, with what combat needs: where a refusal goes, the attack or blocks to start
    /// from again after one, and the attack that is being paid for or exerted.
    fn question(&mut self, game: &Game, d: &Decision) -> Value {
        let refused = self.refused.take();
        let refusal = self.refusal.take();
        let again = refusal.is_some();
        let table = Arc::clone(&self.table);
        let v = table.view(self.me);
        let away = table.away_list();
        let mut ask = match refused {
            Some(card) => {
                let mut ask = v.ask(game, d, None);
                ask["refused"] = json!({ "card": v.num(card), "text": refusal });
                ask
            }
            None => v.ask(game, d, refusal),
        };
        // only where somebody is away (a room on the internet): a game here asks what it always asked
        if !away.is_empty() {
            ask["away"] = json!(away);
        }
        if let Some(claude) = table.claude_said(game) {
            ask["claude"] = claude;
        }
        if table.lists_open() {
            ask["lists"] = json!(true);
        }
        match self.undo.verdict(game, self.me, self.online && self.table.can_ask(self.me, &self.out)) {
            Verdict::Free => ask["undo"] = json!("free"),
            Verdict::Ask => ask["undo"] = json!("ask"),
            Verdict::No => {}
        }
        match d.question {
            Question::Attack if again => {
                let picked: Vec<usize> =
                    (0..d.choices.len()).filter(|i| self.attacked.contains(&d.choices[*i])).collect();
                ask["picked"] = json!(picked);
            }
            Question::Block(_) if again => {
                ask["planned"] = json!(self.planned.iter().map(|(b, a)| [v.num(*b), v.num(*a)]).collect::<Vec<_>>());
            }
            Question::Exert | Question::PayAttack(_) | Question::Enlist(_) | Question::Band(_)
                if game.combat.is_none() =>
            {
                let declared: Vec<Value> = self
                    .attacked
                    .iter()
                    .filter_map(|c| match c {
                        Choice::Attack(id, t) => Some(json!({ "card": v.num(*id), "at": v.target(game, *t) })),
                        _ => None,
                    })
                    .collect();
                ask["declared"] = json!(declared);
            }
            _ => {}
        }
        ask
    }

    /// The answer to the engine's question about one creature, from the blocks declared on the table.
    pub(crate) fn blocked(plan: &[(CardId, CardId)], d: &Decision) -> Vec<usize> {
        let Question::Block(id) = d.question else { return Vec::new() };
        let mut out: Vec<usize> = (0..d.choices.len())
            .filter(|i| matches!(d.choices[*i], Choice::Card(a) if plan.contains(&(id, a))))
            .collect();
        out.truncate(d.max);
        out
    }

    /// The answer given to this question while the action was tried, if it is the next one.
    fn replayed(&mut self, d: &Decision) -> Option<Vec<usize>> {
        match self.replay.pop_front() {
            Some((asked, answer)) if trial::same(&asked, d) && d.allows(&answer) => Some(answer),
            _ => {
                self.replay.clear();
                None
            }
        }
    }

    /// Takes back this person's last answer, if they may (`crate::undo`): the game stops, to be played again up to it.
    /// In a room on the internet the others are asked first if they have to agree. `None` if it is not taken back, and
    /// the question `ask` is shown again.
    fn take_back(&mut self, game: &Game, ask: &Value) -> Option<Vec<usize>> {
        let can_ask = self.online && self.table.can_ask(self.me, &self.out);
        let allowed = match self.undo.verdict(game, self.me, can_ask) {
            Verdict::Free => true,
            Verdict::No => false,
            Verdict::Ask => {
                self.table.ask_undo(self.me, &self.out);
                let mut asking = ask.clone();
                asking["undo"] = json!("asking");
                self.show(game, asking);
                let end = std::time::Instant::now() + UNDO_PATIENCE;
                let said = loop {
                    if self.stop.load(Ordering::SeqCst) {
                        self.table.undo_asked_over(self.me, &self.out);
                        return Some(give_up());
                    }
                    self.table.flush(game);
                    if let Some(said) = self.table.undo_votes(self.me, &self.out) {
                        break said;
                    }
                    if std::time::Instant::now() > end || self.done() {
                        break false;
                    }
                    // nothing else is answered meanwhile
                    if let Err(mpsc::RecvTimeoutError::Disconnected) = self.answers.recv_timeout(TICK) {
                        break false;
                    }
                };
                self.table.undo_asked_over(self.me, &self.out);
                if !said {
                    let mut again = ask.clone();
                    again["undo"] = json!("refused");
                    self.show(game, again);
                    return None;
                }
                true
            }
        };
        if !allowed {
            let mut again = ask.clone();
            again.as_object_mut().map(|a| a.remove("undo"));
            self.show(game, again);
            return None;
        }
        self.undo.take_back(self.me);
        Some(give_up())
    }

    /// The blocks a person declared, as cards; `None` if one of the numbers names no card they can name.
    fn plan(&self, game: &Game, pairs: &[(u32, u32)]) -> Option<Vec<(CardId, CardId)>> {
        let v = self.table.view(self.me);
        pairs.iter().map(|(b, a)| Some((v.card(*b, game)?, v.card(*a, game)?))).collect()
    }

    /// Tries choice `i` of the question about priority `d` on a copy of `game`, and shows what it does.
    fn try_choice(&mut self, game: &Game, d: &Decision, i: usize) -> Tried {
        let picked = d.choices[i].clone();
        let me = d.player;
        let mut record = Vec::new();
        let mut aims = Vec::new();
        let mut cancelled = false;
        self.tries = chance::seed();
        let seed = self.tries;
        let tried = {
            let trying = Trying {
                seat: self,
                me,
                picked: &picked,
                record: &mut record,
                aims: &mut aims,
                cancelled: &mut cancelled,
            };
            trial::try_choice(game, me, &picked, Box::new(trying), seed)
        };
        if self.stop.load(Ordering::SeqCst) {
            return Tried::Left;
        }
        let copy = match tried {
            Err(_) if cancelled => return Tried::Back(None),
            Err(e) => return Tried::Back(Some(format!("That can't be done: {e:?}"))),
            Ok((_, false)) => return Tried::Back(Some("That can't be done now.".to_owned())),
            Ok((copy, true)) => copy,
        };
        let table = Arc::clone(&self.table);
        let mut ask = table.view(me).ask(game, d, None);
        ask["trying"] =
            json!({ "confirm": true, "choice": i, "preview": table.view(me).preview(game, &copy, &picked) });
        self.show(game, ask.clone());
        let mut refused = 0;
        loop {
            match self.waiting(Some(game)) {
                // the card that is tried, clicked again, does it as well
                Waited::Reply(Reply::Confirm) => break,
                Waited::Reply(Reply::Pick(a)) if a == [i] => break,
                Waited::Reply(Reply::Pick(a)) if a.len() == 1 && a[0] < d.choices.len() => return Tried::Other(a[0]),
                Waited::Reply(Reply::Cancel) | Waited::Conceded => return Tried::Back(None),
                Waited::Reply(_) if refused < MOST_REFUSED => {
                    refused += 1;
                    self.show(game, ask.clone());
                }
                Waited::Reply(_) => return Tried::Back(None),
                Waited::Left => return Tried::Left,
            }
        }
        self.replay = record.into();
        Tried::Confirmed
    }
}

impl Agent for Seat {
    fn refused(&mut self, game: &Game, why: &Refusal) -> Then {
        self.refusal = Some(why.text(game));
        self.refused = Some(match *why {
            Refusal::MustAttack(id, _) | Refusal::MayNotAttack(id) => id,
            Refusal::MustBlock { blocker, .. } | Refusal::MayNotBlock { blocker, .. } => blocker,
        });
        // the blocks are declared again, from what they were
        self.blocks = None;
        // nobody is there to think again, and the same answer would come for ever: the engine changes it
        if self.done() {
            (self.refusal, self.refused) = (None, None);
            return Then::Change;
        }
        Then::AskAgain
    }

    /// So that lands and other mana sources can be clicked for mana that floats.
    fn offer_mana(&self) -> bool {
        true
    }

    fn pays_by_hand(&mut self, _game: &Game, _p: PlayerId) -> bool {
        !self.done() && self.settings().pay_by_hand
    }

    fn concedes(&mut self, _game: &Game, _p: PlayerId) -> bool {
        self.ctl.conceded.load(Ordering::SeqCst)
    }

    /// The question is shown at once, while others are asked too; [`Agent::decide`] takes the answer.
    fn ahead(&mut self, game: &Game, d: &Decision, _before: usize) {
        self.begun_anew();
        self.out = game.player_ids().map(|p| game.player(p).lost).collect();
        if self.stop.load(Ordering::SeqCst) || self.done() {
            return;
        }
        self.table.observe(game);
        let ask = self.question(game, d);
        self.put(game, ask.clone());
        self.table.asks(self.me, self.q);
        self.early = Some(ask);
    }

    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        if self.stop.load(Ordering::SeqCst) {
            return give_up();
        }
        self.begun_anew();
        let early = self.early.take();
        self.table.taken(self.me);
        self.table.observe(game);
        self.passed_enough(game);
        // picked together with the mana ability that asks: not shown, so it is no place to take an answer back to
        if let Some(answer) = self.kept_answer(d) {
            return answer;
        }
        if let Some(answer) = self.replayed(d) {
            return answer;
        }
        // the engine asks about each creature that can block, one after the other: all of them were answered at once
        match (&d.question, &self.blocks) {
            (Question::Block(_), Some(plan)) => return Self::blocked(plan, d),
            (Question::Block(_), None) => {}
            _ => self.blocks = None,
        }
        if d.question == Question::Priority
            && self.quiet(game, d)
            && !self.stops_for_stack(game)
            && !self.stops_between_combats(game)
        {
            self.table.watch(game, None);
            self.wait();
            return vec![0];
        }
        self.out = game.player_ids().map(|p| game.player(p).lost).collect();
        if self.done() {
            return Self::plain(d);
        }
        let ask = match early {
            Some(ask) => {
                self.undo.asked(game, self.me);
                ask
            }
            None => {
                let ask = self.question(game, d);
                self.show(game, ask.clone());
                ask
            }
        };
        self.table.watch(game, Some(self.me));
        let mut next = None;
        let mut refused_answers = 0;
        loop {
            let reply = match next.take() {
                Some(i) => Reply::Pick(vec![i]),
                None => match self.waiting(Some(game)) {
                    Waited::Reply(reply) => reply,
                    Waited::Left => return give_up(),
                    Waited::Conceded => return Self::plain(d),
                },
            };
            match reply {
                Reply::Pick(answer)
                    if d.question == Question::Priority
                        && answer.len() == 1
                        && d.choices.get(answer[0]).is_some_and(trial::is_tried)
                        && self.settings().try_first =>
                {
                    match self.try_choice(game, d, answer[0]) {
                        Tried::Confirmed => return answer,
                        Tried::Other(i) => next = Some(i),
                        Tried::Back(why) => {
                            let mut again = ask.clone();
                            again["refusal"] = json!(why);
                            self.show(game, again);
                        }
                        Tried::Left => return give_up(),
                    }
                }
                Reply::Pick(answer) if d.allows(&answer) => {
                    self.keep(d, &answer);
                    if d.question == Question::Attack {
                        self.attacked = answer.iter().map(|i| d.choices[*i].clone()).collect();
                    }
                    return answer;
                }
                Reply::Blocks(ref pairs)
                    if matches!(d.question, Question::Block(_)) && self.plan(game, pairs).is_some() =>
                {
                    let plan = self.plan(game, pairs).unwrap_or_default();
                    let answer = Self::blocked(&plan, d);
                    self.planned.clone_from(&plan);
                    self.blocks = Some(plan);
                    return answer;
                }
                ref said if d.question == Question::Priority && self.says_to_pass(game, said) => return vec![0],
                Reply::Undo => {
                    if let Some(answer) = self.take_back(game, &ask) {
                        return answer;
                    }
                }
                // an answer that is not allowed, or to another sort of question, or blocks with a number that names no
                // card: said so, and asked again. Whoever goes on like that gets the plainest answer, so that the
                // others do not wait for ever
                _ if refused_answers < MOST_REFUSED => {
                    refused_answers += 1;
                    let mut again = ask.clone();
                    again["refusal"] = json!(NO_ANSWER);
                    self.show(game, again);
                }
                _ => return Self::plain(d),
            }
        }
    }

    fn settled(&mut self, game: &Game, d: &Decision, _answer: &[usize]) {
        self.table.observe(game);
        // a search that found nothing asks nothing: the person is told, and clicks it away
        if matches!(d.question, Question::Find(_)) && d.choices.is_empty() && d.player == self.me && !self.done() {
            let mut ask = self.question(game, d);
            if let Some(a) = ask.as_object_mut() {
                a.remove("undo");
                a.insert("notice".into(), json!(NOTHING_FOUND));
                a.insert("choices".into(), json!([{ "i": 0, "text": "OK" }]));
                a.insert("min".into(), json!(1));
                a.insert("max".into(), json!(1));
            }
            self.show(game, ask);
            self.table.watch(game, Some(self.me));
            let _ = self.waiting(Some(game));
        }
    }

    /// With nothing to do but pass, the engine passes without asking: what an opponent put on the stack is shown
    /// until it is clicked away all the same (`Settings::stack_stop`), and so is the end of a combat before another.
    fn has_priority(&mut self, game: &Game, player: PlayerId, choices: &[Choice]) -> bool {
        self.table.handed(usize::from(player.0), game);
        self.begun_anew();
        self.kept = None;
        self.passed_enough(game);
        if player == self.me
            && choices.len() == 1
            && !self.done()
            && (self.stops_for_stack(game) || self.stops_between_combats(game))
        {
            self.table.observe(game);
            let d = Decision {
                player,
                question: Question::Priority,
                source: None,
                choices: choices.to_vec(),
                min: 1,
                max: 1,
                about: None,
            };
            let mut ask = self.question(game, &d);
            // only shown: there is no answer to take back
            ask.as_object_mut().map(|a| a.remove("undo"));
            self.show(game, ask);
            self.table.watch(game, Some(self.me));
            if let Waited::Reply(reply) = self.waiting(Some(game)) {
                self.says_to_pass(game, &reply);
            }
        }
        false
    }
}

/// The player at the window while an action is tried: the questions go to the window as usual, with what is being
/// tried, and can be taken back.
struct Trying<'a> {
    seat: &'a mut Seat,
    me: PlayerId,
    picked: &'a Choice,
    record: &'a mut Vec<(Decision, Vec<usize>)>,
    /// What was chosen to target so far, to draw.
    aims: &'a mut Vec<Choice>,
    cancelled: &'a mut bool,
}

impl Agent for Trying<'_> {
    fn refused(&mut self, game: &Game, why: &Refusal) -> Then {
        self.seat.refused(game, why)
    }

    fn pays_by_hand(&mut self, game: &Game, p: PlayerId) -> bool {
        self.seat.pays_by_hand(game, p)
    }

    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        if self.seat.stop.load(Ordering::SeqCst) {
            return give_up();
        }
        if let Some(answer) = self.seat.kept_answer(d) {
            self.record.push((d.clone(), answer.clone()));
            return answer;
        }
        let table = Arc::clone(&self.seat.table);
        let mut ask = table.view(self.me).ask(game, d, self.seat.refusal.take());
        ask["trying"] = table.view(self.me).trying(game, self.picked, self.aims);
        self.seat.show(game, ask.clone());
        let mut refused = 0;
        loop {
            // the others are not told how the table is on a copy of the game, where the action is done
            match self.seat.waiting(None) {
                // giving up paying takes the action back, as "Not yet" does
                Waited::Reply(Reply::Pick(answer))
                    if matches!(d.question, Question::PayMana(_))
                        && answer.len() == 1
                        && d.choices.get(answer[0])
                            == Some(&Choice::Text(rf_engine::decide::PAY_CANCEL.to_owned())) =>
                {
                    *self.cancelled = true;
                    return give_up();
                }
                Waited::Reply(Reply::Pick(answer)) if d.allows(&answer) => {
                    self.seat.keep(d, &answer);
                    if matches!(d.question, Question::Target { .. }) {
                        self.aims.extend(answer.iter().map(|i| d.choices[*i].clone()));
                    }
                    self.record.push((d.clone(), answer.clone()));
                    return answer;
                }
                Waited::Reply(Reply::Cancel) | Waited::Conceded => {
                    *self.cancelled = true;
                    return give_up();
                }
                Waited::Reply(_) if refused < MOST_REFUSED => {
                    refused += 1;
                    ask["refusal"] = json!(NO_ANSWER);
                    self.seat.show(game, ask.clone());
                }
                Waited::Reply(_) => {
                    *self.cancelled = true;
                    return give_up();
                }
                Waited::Left => return give_up(),
            }
        }
    }
}
