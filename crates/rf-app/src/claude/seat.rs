//! The player that asks Claude.
//!
//! Claude is asked at the decisions that matter, one request each; everything else is passed or left to the built-in AI,
//! which also decides whenever Claude can't. The request runs on a thread of its own, so that the game can be left or
//! given up while Claude thinks.
//!
//! [`crate::undo::Kept`] does not ask this player while a game is played again, so nothing is asked twice. What it kept
//! of the part that was taken back is forgotten.

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rf_ai::fight::{Fighter, can_destroy};
use rf_cards::CoreType;
use rf_engine::decide::{Choice, FOR_MANA, Refusal, Then, Wanted};
use rf_engine::rules::Phase;
use rf_engine::state::CardId;
use rf_engine::{Agent, Decision, Game, PlayerId, Question};
use serde_json::{Value, json};

use super::api::{Talk, Trouble};
use super::{Access, words};
use crate::decks::Deck;
use crate::online::table::Table;
use crate::seat::Seat;
use crate::undo::{Mark, Undo};
use crate::view::{Arts, Book, Viewer};

/// How long one try may take, and all tries for one decision together.
const ONE_TRY: Duration = Duration::from_secs(120);
const ONE_DECISION: Duration = Duration::from_secs(240);
/// How long to wait before the second and the third try.
const WAITS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];
/// The longest wait that the API can ask for that is kept to.
const MOST_WAIT: Duration = Duration::from_secs(20);
/// How long the game's thread waits before it looks at what else there is to do.
const TICK: Duration = Duration::from_millis(50);
/// A key or an account that does not work is tried again at every so many decisions.
const AGAIN_AFTER: u32 = 10;
/// The most questions in one conversation.
const MOST_QUESTIONS: u32 = 20;
/// The most things that are done in one turn, so that nothing that can be done for ever is.
const MOST_ACTIONS: u32 = 30;
/// How often Claude is asked again after the rules refused its attack or blocks.
const MOST_REFUSED: u32 = 2;
/// The most lines of the log, and of fights, in one message.
const MOST_LOG: usize = 200;
const MOST_FIGHTS: usize = 80;
/// The most notes that are shown again, and the most characters of one.
const MOST_NOTES: usize = 12;
const MOST_NOTE: usize = 500;

const LIMIT_REACHED: &str = "The limit for this game is reached.";
const NO_FIT: &str = "Claude's answer didn't fit.";

/// What the seat is connected to.
pub struct Wiring {
    pub access: Arc<Access>,
    pub me: PlayerId,
    /// The decks of the game by seat. Of the others' only what [`Wiring::open`] allows may ever be told.
    pub decks: Vec<(String, Deck)>,
    /// The decklists are public.
    pub open: bool,
    pub table: Arc<Table>,
    pub undo: Arc<Undo>,
    /// The game is to end at once.
    pub stop: Arc<AtomicBool>,
    pub arts: Arts,
    /// What this game cost so far, in dollars: one sum for all of its seats.
    pub spent: Arc<Mutex<f64>>,
    /// The built-in AI, for what Claude is not asked and can't answer.
    pub helper: Box<dyn Agent>,
}

/// One conversation with Claude, which lasts for one play.
#[derive(Clone)]
struct Chat {
    messages: Vec<Value>,
    turn: u32,
    questions: u32,
    /// The cards whose rules were told in it.
    told: HashSet<String>,
}

/// A question as it is sent, and what is needed to read the answer.
struct Built {
    chat: Chat,
    /// The numbers of the choices that were named.
    listed: Vec<usize>,
    /// For blocks: each creature that could block, what it may block (numbers of the question) and how many.
    blockers: Vec<(CardId, Vec<usize>, usize)>,
    attackers: Vec<CardId>,
    /// How long the log was.
    log_end: usize,
}

/// A request that is on its way.
struct Flight {
    back: Receiver<Result<Value, Trouble>>,
    cancel: Arc<AtomicBool>,
    deadline: Instant,
}

impl Drop for Flight {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

/// Why Claude gave no answer.
enum Miss {
    /// The game is left, or somebody gave it up: nothing to tell.
    Left,
    Failed(&'static str),
}

enum Said {
    Picks(Vec<usize>),
    Blocks(Vec<(CardId, CardId)>),
}

/// An attack or the blocks of one combat: the turn, how many combats were before, and whether it is the attack.
type Declaring = (u32, i32, bool);

/// The blocks of one combat: Claude's, or `None` for those of the built-in AI.
type Blocks = (Declaring, Option<Vec<(CardId, CardId)>>);

pub struct ClaudeSeat {
    w: Wiring,
    /// This seat's own view of the game: numbers that mean nothing, and its own log.
    viewer: Viewer,
    book: Arc<Book>,
    /// What does not change in this game, and the cards that it tells of. Made at the first question.
    fixed: Option<(String, HashSet<String>)>,
    chat: Option<Chat>,
    /// A request that was begun before its question was asked (`Agent::ahead`).
    early: Option<(Decision, Built, Flight)>,
    blocks: Option<Blocks>,
    /// How much of the log Claude has been told.
    log_told: usize,
    /// What Claude noted for itself, where in the game, and in which turn.
    notes: Vec<(Mark, u32, String)>,
    /// Things of an opponent on the stack that were left alone.
    left_alone: HashSet<u64>,
    /// The turn, and how many things were done in it.
    done: (u32, u32),
    /// The last attack or blocks, and whether Claude declared them.
    declared: Option<(Declaring, bool)>,
    /// How often the rules refused them.
    refusals: (Declaring, u32),
    refusal: Option<String>,
    /// Claude was refused too often: the built-in AI declares.
    give_way: bool,
    /// The built-in AI made the last play: what belongs to it is its own to decide.
    helper_plays: bool,
    /// Why the key or the account does not work, and how many decisions were passed over since.
    broken: Option<(&'static str, u32)>,
    generation: u32,
}

/// Questions that are bookkeeping: always the built-in AI's.
fn bookkeeping(d: &Decision) -> bool {
    match d.question {
        Question::PayMana(_)
        | Question::Convoke(_)
        | Question::Improvise(_)
        | Question::Delve(_)
        | Question::Assist
        | Question::Help
        | Question::OrderTriggers
        | Question::OrderCopies
        | Question::CombatDamage(..)
        | Question::Arrange
        | Question::ManaColor
        | Question::Replacement
        | Question::KeepTargets { .. }
        | Question::DamageSource
        | Question::Shield { .. } => true,
        Question::Choose(Wanted::Colors) => d.about.as_deref() == Some(FOR_MANA),
        _ => false,
    }
}

/// Whether there is more than one real answer.
fn real(game: &Game, d: &Decision) -> bool {
    if d.max == 0 || d.choices.is_empty() {
        return false;
    }
    if d.min != d.max {
        return true;
    }
    let text = |i: usize| rf_engine::describe::shown(game, d, i, &d.choices[i]);
    let first = text(0);
    if (1..d.choices.len()).all(|i| text(i) == first) {
        return false;
    }
    // all have to be taken, and in whatever order
    d.max != d.choices.len() || matches!(d.question, Question::ScryTop | Question::OpeningHand)
}

/// Whether a question begins a new play, rather than belonging to the one before.
fn begins(q: &Question) -> bool {
    matches!(q, Question::Priority | Question::Attack | Question::Block(_) | Question::Mulligan)
}

/// Whether one of these choices is of a card that says something about the upkeep.
fn for_upkeep(game: &Game, d: &Decision) -> bool {
    d.choices.iter().any(|c| match c {
        Choice::Cast(id) | Choice::CastAs(id, _) | Choice::Activate(id, _) | Choice::Special(id, _) => {
            game.card(*id).rules.oracle.to_ascii_lowercase().contains("upkeep")
        }
        _ => false,
    })
}

/// Sends a request on a thread of its own, and tries again where that may help.
fn fly(talk: Arc<dyn Talk>, body: Value, deadline: Instant) -> Flight {
    let (tx, back) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancelled = Arc::clone(&cancel);
    let work = move || {
        let mut tries = 0;
        let result = loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break Err(Trouble::Late);
            }
            let result = talk.send(&body, left.min(ONE_TRY));
            let Err(trouble) = &result else { break result };
            if !trouble.passes() || tries >= WAITS.len() {
                break result;
            }
            let mut wait = WAITS[tries];
            if let Trouble::Busy(Some(asked)) = trouble {
                wait = wait.max((*asked).min(MOST_WAIT));
            }
            tries += 1;
            let until = Instant::now() + wait;
            if until >= deadline {
                break result;
            }
            while Instant::now() < until && !cancelled.load(Ordering::SeqCst) {
                std::thread::sleep(TICK);
            }
            if cancelled.load(Ordering::SeqCst) {
                return;
            }
        };
        let _ = tx.send(result);
    };
    // without a thread the channel is closed, which reads as no connection
    let _ = std::thread::Builder::new().name("claude".into()).spawn(work);
    Flight { back, cancel, deadline }
}

impl ClaudeSeat {
    pub fn new(w: Wiring) -> Self {
        let book = Arc::new(Book::default());
        let viewer = Viewer::online(w.me, Arc::clone(&w.arts)).reading(Arc::clone(&book));
        let generation = w.undo.generation();
        Self {
            w,
            viewer,
            book,
            fixed: None,
            chat: None,
            early: None,
            blocks: None,
            log_told: 0,
            notes: Vec::new(),
            left_alone: HashSet::new(),
            done: (0, 0),
            declared: None,
            refusals: ((0, 0, false), 0),
            refusal: None,
            give_way: false,
            helper_plays: false,
            broken: None,
            generation,
        }
    }

    /// Forgets what was kept of a part of the game that was taken back.
    fn sync(&mut self) {
        let generation = self.w.undo.generation();
        if generation == self.generation {
            return;
        }
        self.generation = generation;
        let undo = Arc::clone(&self.w.undo);
        self.notes.retain(|(at, _, _)| undo.stands(*at));
        (self.chat, self.early, self.blocks, self.declared, self.refusal) = (None, None, None, None, None);
        (self.give_way, self.helper_plays, self.done) = (false, false, (0, 0));
        self.refusals = ((0, 0, false), 0);
        self.left_alone.clear();
        // the log is read anew
        self.book = Arc::new(Book::default());
        self.viewer = Viewer::online(self.w.me, Arc::clone(&self.w.arts)).reading(Arc::clone(&self.book));
        self.log_told = 0;
    }

    fn look(&mut self, game: &Game) {
        let _ = self.viewer.observe(game);
    }

    /// The game is to end, or somebody gave it up: nobody should think on.
    fn leaving(&self, game: &Game) -> bool {
        self.w.stop.load(Ordering::SeqCst) || self.w.table.given_up(game)
    }

    fn over_limit(&self) -> bool {
        self.w.access.dollars.is_some_and(|limit| *self.w.spent.lock().unwrap_or_else(PoisonError::into_inner) >= limit)
    }

    /// What to do with priority without asking, if that is so: the number of "Pass".
    fn passes(&mut self, game: &Game, d: &Decision) -> Option<usize> {
        let pass = d.choices.iter().position(|c| *c == Choice::Pass)?;
        if self.done.0 != game.turn {
            self.done = (game.turn, 0);
        }
        if d.choices.iter().all(|c| matches!(c, Choice::Pass | Choice::MakeMana(..))) || self.done.1 >= MOST_ACTIONS {
            return Some(pass);
        }
        let asks = match game.stack.last() {
            // its own is left to resolve; another's is looked at once
            Some(top) => top.ctx.you != self.w.me && !self.left_alone.contains(&top.ctx.item),
            None if game.active == self.w.me => match game.phase {
                Phase::Main1 | Phase::Main2 => true,
                Phase::DeclareBlockers => game.combat.as_ref().is_some_and(|c| !c.attacks.is_empty()),
                Phase::Upkeep | Phase::Draw => for_upkeep(game, d),
                _ => false,
            },
            None => {
                matches!(game.phase, Phase::BeginCombat | Phase::DeclareAttackers | Phase::DeclareBlockers | Phase::End)
            }
        };
        if asks { None } else { Some(pass) }
    }

    /// The entries of the log that Claude has not been told, as far back as about two rounds.
    fn news(&self, game: &Game, scrub: &words::Scrub, labels: &[String]) -> (String, usize) {
        let mut entries: Vec<Value> = Vec::new();
        let mut from = self.log_told;
        loop {
            let chunk = self.book.chunk(from);
            let more = chunk["entries"].as_array().cloned().unwrap_or_default();
            if more.is_empty() {
                break;
            }
            from += more.len();
            entries.extend(more);
        }
        let rounds = u64::try_from(2 * labels.len()).unwrap_or(8);
        let since = u64::from(game.turn).saturating_sub(rounds);
        entries.retain(|e| e["t"].as_u64().unwrap_or(0) >= since);
        let lines = words::log(&entries, labels, scrub);
        let mut out = String::new();
        for line in &lines[lines.len().saturating_sub(MOST_LOG)..] {
            let _ = writeln!(out, "- {line}");
        }
        (out, self.book.len())
    }

    /// The question as it is sent: a new conversation, or the next message of the one there is.
    fn build(&mut self, game: &Game, d: &Decision) -> Built {
        let refusal = self.refusal.take();
        let ask = self.viewer.ask(game, d, None);
        let labels = words::labels(game.players.len(), usize::from(self.w.me.0));
        let mut scrub = words::Scrub::new(game.players.iter().map(|p| p.name.as_str()), &labels);
        for card in words::seen(&ask) {
            scrub.card(card);
        }
        let (w, fixed) = (&self.w, &mut self.fixed);
        let fixed = fixed.get_or_insert_with(|| words::fixed(game, w.me, &w.decks, w.open, &labels));
        let follows = (refusal.is_some() || !begins(&d.question))
            && self.chat.as_ref().is_some_and(|c| c.turn == game.turn && c.questions < MOST_QUESTIONS);
        let mut chat = match self.chat.take().filter(|_| follows) {
            Some(chat) => chat,
            None => Chat { messages: Vec::new(), turn: game.turn, questions: 0, told: fixed.1.clone() },
        };
        let (news, log_end) = self.news(game, &scrub, &labels);
        let mut text = String::new();
        if !follows {
            text.push_str(&words::board(&ask["board"], &labels, &scrub));
        }
        let rules = words::rules_seen(&ask, game, &self.viewer, &mut chat.told);
        if !rules.is_empty() {
            let _ = write!(text, "\nWhat other cards here do:\n{rules}");
        }
        if !news.is_empty() {
            let _ = write!(text, "\nSince your last decision:\n{news}");
        }
        if follows {
            text.push_str(&words::stack(&ask["board"], &labels, &scrub));
        } else if !self.notes.is_empty() {
            text.push_str("\nYour notes:\n");
            for (_, turn, note) in &self.notes[self.notes.len().saturating_sub(MOST_NOTES)..] {
                let _ = writeln!(text, "- turn {turn}: {note}");
            }
        }
        if let Some(why) = refusal {
            let _ = writeln!(text, "\nThe rules refused what you declared: {}. Declare again.", scrub.text(&why));
        }
        text.push('\n');
        text.push_str(&words::asked(&ask, &scrub));
        let (mut listed, mut blockers, mut attackers) = (Vec::new(), Vec::new(), Vec::new());
        if matches!(d.question, Question::Block(_)) {
            text.push_str(&self.block_words(game, &ask, &labels, &mut blockers, &mut attackers));
        } else {
            if d.question == Question::Attack {
                text.push_str(&self.attack_words(game, d, &ask, &labels));
            }
            let (lines, numbers) = words::choices(&ask, &labels, &scrub);
            text.push_str(&lines);
            listed = numbers;
        }
        words::unmark(&mut chat.messages);
        chat.messages.push(words::said(text));
        chat.questions += 1;
        Built { chat, listed, blockers, attackers, log_end }
    }

    /// A creature in two words, by what the view calls it.
    fn fighter(&self, game: &Game, names: &BTreeMap<u64, String>, id: CardId) -> String {
        let name = names.get(&u64::from(self.viewer.num(id))).map_or("a creature", String::as_str);
        let now = &game.card(id).now;
        format!("{name} {}/{}", now.power, now.toughness)
    }

    /// What comes of one attacker and one blocker.
    fn fight(game: &Game, attacker: CardId, blocker: CardId) -> &'static str {
        let (a, b) = (Fighter::of(game, attacker), Fighter::of(game, blocker));
        match (can_destroy(game, &b, &a), can_destroy(game, &a, &b)) {
            (true, true) => "both die",
            (true, false) => "the attacker dies",
            (false, true) => "the blocker dies",
            (false, false) => "neither dies",
        }
    }

    /// The attackers and blockers of a question about blocks, what each fight comes to, and what the built-in AI would
    /// do.
    fn block_words(
        &self,
        game: &Game,
        ask: &Value,
        labels: &[String],
        blockers: &mut Vec<(CardId, Vec<usize>, usize)>,
        attackers: &mut Vec<CardId>,
    ) -> String {
        let names = words::names_of(&ask["board"]);
        let card = |v: &Value| self.viewer.card(u32::try_from(v.as_u64()?).ok()?, game);
        for option in ask["blocks"].as_array().into_iter().flatten() {
            let Some(blocker) = card(&option["blocker"]) else { continue };
            let may: Vec<usize> = option["attackers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(card)
                .map(|a| match attackers.iter().position(|x| *x == a) {
                    Some(k) => k + 1,
                    None => {
                        attackers.push(a);
                        attackers.len()
                    }
                })
                .collect();
            let most = usize::try_from(option["most"].as_u64().unwrap_or(1)).unwrap_or(1);
            blockers.push((blocker, may, most));
        }
        let mut out = String::from("\nAttackers:\n");
        for (k, a) in attackers.iter().enumerate() {
            let _ = writeln!(out, "Attacker {}: {}", k + 1, self.fighter(game, &names, *a));
        }
        out.push_str("Your creatures that can block:\n");
        let mut fights = Vec::new();
        for (k, (b, may, most)) in blockers.iter().enumerate() {
            let list: Vec<String> = may.iter().map(usize::to_string).collect();
            let blocker = self.fighter(game, &names, *b);
            let _ = writeln!(
                out,
                "Blocker {}: {blocker}; may block attackers {} (at most {most} of them)",
                k + 1,
                list.join(", ")
            );
            for a in may {
                let id = attackers[a - 1];
                let attacker = self.fighter(game, &names, id);
                fights.push(format!("{blocker} blocking {attacker}: {}", Self::fight(game, id, *b)));
            }
        }
        out.push_str(&Self::fight_words(fights));
        let plan = rf_ai::block::plan(game, self.w.me);
        let mut pairs = Vec::new();
        for (k, (b, may, _)) in blockers.iter().enumerate() {
            for a in may.iter().filter(|a| plan.map.get(b).is_some_and(|p| p.contains(&attackers[**a - 1]))) {
                pairs.push(format!("blocker {} blocks attacker {a}", k + 1));
            }
        }
        let suggestion = if pairs.is_empty() { "block nothing".to_owned() } else { pairs.join(", ") };
        let _ = writeln!(out, "The built-in computer player, a modest one, would: {suggestion}.");
        let _ = writeln!(
            out,
            "Answer with pairs of blocker and attacker numbers in `blocks`, and leave `picks` empty. Several may block \
             one attacker. An empty list blocks nothing. ({} is you.)",
            labels.get(usize::from(self.w.me.0)).map_or("You", String::as_str)
        );
        out
    }

    /// The single fights of an attack, each said once.
    fn fight_words(mut fights: Vec<String>) -> String {
        let mut seen = HashSet::new();
        fights.retain(|f| seen.insert(f.clone()));
        if fights.is_empty() {
            return String::new();
        }
        fights.truncate(MOST_FIGHTS);
        format!("What each single fight would come to:\n- {}\n", fights.join("\n- "))
    }

    /// What each single fight of an attack would come to, and what the built-in AI would do.
    fn attack_words(&self, game: &Game, d: &Decision, ask: &Value, labels: &[String]) -> String {
        let names = words::names_of(&ask["board"]);
        let mut attackers: Vec<CardId> = d
            .choices
            .iter()
            .filter_map(|c| match c {
                Choice::Attack(id, _) => Some(*id),
                _ => None,
            })
            .collect();
        attackers.dedup();
        let theirs: Vec<CardId> = game
            .battlefield
            .iter()
            .copied()
            .filter(|id| {
                let c = game.card(*id);
                c.controller != self.w.me && !c.tapped && c.rules.is(CoreType::Creature)
            })
            .collect();
        let mut fights = Vec::new();
        for a in &attackers {
            for b in theirs.iter().filter(|b| game.can_block(**b, *a)) {
                let whose = labels.get(usize::from(game.card(*b).controller.0)).map_or("someone", String::as_str);
                fights.push(format!(
                    "{} attacking, blocked by {} of {whose}: {}",
                    self.fighter(game, &names, *a),
                    self.fighter(game, &names, *b),
                    Self::fight(game, *a, *b)
                ));
            }
        }
        let mut out = String::from("\n");
        out.push_str(&Self::fight_words(fights));
        // without planning and without play-outs it looks only at the table: it never plays ahead in a copy of the
        // game, which would deal the others' hands out of their real decks
        let mut ai = rf_ai::Ai::new(i64::from(game.turn)).unplanned().without_playouts();
        let picks: Vec<String> = ai.decide(game, d).iter().map(usize::to_string).collect();
        let suggestion = if picks.is_empty() { "not attack".to_owned() } else { format!("pick {}", picks.join(", ")) };
        let _ = writeln!(out, "The built-in computer player, a modest one, would: {suggestion}.");
        out
    }

    /// Waits for the request, while the others at the table are kept up to date.
    fn wait(&mut self, game: &Game, flight: &Flight) -> Result<Value, Miss> {
        loop {
            let result = match flight.back.recv_timeout(TICK) {
                Ok(result) => result,
                Err(RecvTimeoutError::Disconnected) => Err(Trouble::Offline),
                Err(RecvTimeoutError::Timeout) => {
                    if self.leaving(game) {
                        return Err(Miss::Left);
                    }
                    self.w.table.flush(game);
                    if Instant::now() <= flight.deadline {
                        continue;
                    }
                    Err(Trouble::Late)
                }
            };
            return result.map_err(|trouble| {
                if matches!(trouble, Trouble::Key | Trouble::Credit) {
                    self.broken = Some((trouble.text(), 0));
                }
                Miss::Failed(trouble.text())
            });
        }
    }

    fn send(&self, chat: &Chat, deadline: Instant) -> Flight {
        let fixed = self.fixed.as_ref().map_or("", |(text, _)| text.as_str());
        let body = words::request(&self.w.access.model, fixed, &chat.messages);
        fly(Arc::clone(&self.w.access.talk), body, deadline)
    }

    /// Whether the answer is one that can be given, and if not, why.
    fn fit(built: &Built, d: &Decision, answer: &words::Answer) -> Result<Said, String> {
        if !matches!(d.question, Question::Block(_)) {
            let named = answer.picks.iter().all(|p| built.listed.contains(p));
            return if named && d.allows(&answer.picks) {
                Ok(Said::Picks(answer.picks.clone()))
            } else {
                Err(format!("take from {} to {} different numbers of those listed", d.min, d.max))
            };
        }
        let mut pairs: Vec<(CardId, CardId)> = Vec::new();
        for (b, a) in &answer.blocks {
            let blocker = b.checked_sub(1).and_then(|k| built.blockers.get(k));
            let Some((id, may, most)) = blocker else { return Err(format!("there is no blocker {b}")) };
            let Some(attacker) = may.contains(a).then(|| built.attackers[a - 1]) else {
                return Err(format!("blocker {b} can't block attacker {a}"));
            };
            if pairs.contains(&(*id, attacker)) || pairs.iter().filter(|(x, _)| x == id).count() >= *most {
                return Err(format!("blocker {b} blocks too often"));
            }
            pairs.push((*id, attacker));
        }
        Ok(Said::Blocks(pairs))
    }

    /// Sends the question and reads the answer. One that does not fit is said to be so once.
    fn converse(&mut self, game: &Game, d: &Decision, mut built: Built, mut flight: Flight) -> Result<Said, Miss> {
        let deadline = flight.deadline;
        let mut again = true;
        loop {
            let message = self.wait(game, &flight)?;
            self.broken = None;
            *self.w.spent.lock().unwrap_or_else(PoisonError::into_inner) +=
                words::cost(&self.w.access.model, &message["usage"]);
            let answer = words::read(&message).map_err(Miss::Failed)?;
            // as it came, thinking and all
            built.chat.messages.push(json!({ "role": "assistant", "content": message["content"] }));
            match Self::fit(&built, d, &answer) {
                Ok(said) => {
                    if !answer.note.is_empty() {
                        let note = answer.note.chars().take(MOST_NOTE).collect();
                        self.notes.push((self.w.undo.mark(), game.turn, note));
                    }
                    self.log_told = built.log_end;
                    self.chat = Some(built.chat);
                    return Ok(said);
                }
                Err(why) if again => {
                    again = false;
                    if self.over_limit() {
                        return Err(Miss::Failed(LIMIT_REACHED));
                    }
                    words::unmark(&mut built.chat.messages);
                    let text = format!("That does not fit: {why}. Answer the same question again.");
                    built.chat.messages.push(words::said(text));
                    flight = self.send(&built.chat, deadline);
                }
                Err(_) => return Err(Miss::Failed(NO_FIT)),
            }
        }
    }

    /// Asks Claude, and shows the table that it thinks.
    fn consult(&mut self, game: &Game, d: &Decision, early: Option<(Built, Flight)>) -> Result<Said, Miss> {
        if self.leaving(game) {
            return Err(Miss::Left);
        }
        if early.is_none() {
            if let Some((why, passed)) = &mut self.broken {
                *passed += 1;
                if *passed < AGAIN_AFTER {
                    return Err(Miss::Failed(why));
                }
                *passed = 0;
            }
            if self.over_limit() {
                return Err(Miss::Failed(LIMIT_REACHED));
            }
        }
        self.w.table.claude_thinks(Some(self.w.me));
        self.w.table.watch(game, Some(self.w.me));
        let (built, flight) = early.unwrap_or_else(|| {
            let built = self.build(game, d);
            let flight = self.send(&built.chat, Instant::now() + ONE_DECISION);
            (built, flight)
        });
        let said = self.converse(game, d, built, flight);
        self.w.table.claude_thinks(None);
        self.w.table.watch(game, Some(self.w.me));
        said
    }

    /// Says at the seat who decided: Claude, or the built-in AI and why.
    fn tell(&mut self, game: &Game, why: Option<&str>) {
        self.w.table.claude_replaced(self.w.me, why);
        self.w.table.watch(game, Some(self.w.me));
    }

    /// The answer to a question about one creature's blocks: from Claude's plan, asked for at the first of them.
    fn block(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        let key = (game.turn, game.combats_over, false);
        if self.blocks.as_ref().is_none_or(|(k, _)| *k != key) {
            let plan = if std::mem::take(&mut self.give_way) {
                self.tell(game, Some(NO_FIT));
                None
            } else {
                match self.consult(game, d, None) {
                    Ok(Said::Blocks(pairs)) => {
                        self.tell(game, None);
                        Some(pairs)
                    }
                    Ok(Said::Picks(_)) | Err(Miss::Left) => None,
                    Err(Miss::Failed(why)) => {
                        self.tell(game, Some(why));
                        None
                    }
                }
            };
            self.declared = Some((key, plan.is_some()));
            self.blocks = Some((key, plan));
        }
        if let Some((_, Some(plan))) = &self.blocks {
            let answer = Seat::blocked(plan, d);
            if d.allows(&answer) {
                return answer;
            }
        }
        self.w.helper.decide(game, d)
    }

    /// The built-in AI's answer in Claude's place, and what that means for what follows.
    fn instead(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        let answer = self.w.helper.decide(game, d);
        if begins(&d.question) {
            self.helper_plays = true;
        }
        if d.question == Question::Priority {
            self.acted(game, d, &answer);
        }
        answer
    }

    /// Keeps count of what is done with priority, and of what was left alone.
    fn acted(&mut self, game: &Game, d: &Decision, answer: &[usize]) {
        if answer.first().is_some_and(|i| d.choices.get(*i) == Some(&Choice::Pass)) {
            if let Some(top) = game.stack.last() {
                self.left_alone.insert(top.ctx.item);
            }
        } else {
            self.done.1 += 1;
        }
    }
}

impl Agent for ClaudeSeat {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        if self.w.stop.load(Ordering::SeqCst) {
            return self.w.helper.decide(game, d);
        }
        self.sync();
        self.look(game);
        self.w.table.observe(game);
        self.w.table.watch(game, Some(self.w.me));
        let early = self.early.take().filter(|(asked, ..)| crate::trial::same(asked, d));
        // somebody else's seat, which this one decides for
        if d.player != self.w.me {
            return self.w.helper.decide(game, d);
        }
        if matches!(d.question, Question::Block(_)) {
            return self.block(game, d);
        }
        self.blocks = None;
        if d.question == Question::Attack {
            self.declared = None;
        }
        if d.question == Question::Priority
            && let Some(pass) = self.passes(game, d)
        {
            return vec![pass];
        }
        if bookkeeping(d) || !real(game, d) || (!begins(&d.question) && self.helper_plays) {
            return self.w.helper.decide(game, d);
        }
        if d.question == Question::Attack {
            let key = (game.turn, game.combats_over, true);
            let gave_way = std::mem::take(&mut self.give_way);
            self.declared = Some((key, !gave_way));
            if gave_way {
                self.tell(game, Some(NO_FIT));
                return self.instead(game, d);
            }
        }
        match self.consult(game, d, early.map(|(_, built, flight)| (built, flight))) {
            Ok(Said::Picks(answer)) => {
                self.tell(game, None);
                if begins(&d.question) {
                    self.helper_plays = false;
                }
                if d.question == Question::Priority {
                    self.acted(game, d, &answer);
                }
                answer
            }
            Ok(Said::Blocks(_)) | Err(Miss::Left) => self.w.helper.decide(game, d),
            Err(Miss::Failed(why)) => {
                self.chat = None;
                if d.question == Question::Attack {
                    self.declared = self.declared.map(|(key, _)| (key, false));
                }
                self.tell(game, Some(why));
                self.instead(game, d)
            }
        }
    }

    /// The request for the opening hand is begun while the others are asked.
    fn ahead(&mut self, game: &Game, d: &Decision, _before: usize) {
        self.sync();
        if d.player != self.w.me
            || d.question != Question::Mulligan
            || self.leaving(game)
            || self.broken.is_some()
            || self.over_limit()
        {
            return;
        }
        self.look(game);
        let built = self.build(game, d);
        let flight = self.send(&built.chat, Instant::now() + ONE_DECISION);
        self.early = Some((d.clone(), built, flight));
    }

    fn has_priority(&mut self, game: &Game, player: PlayerId, choices: &[Choice]) -> bool {
        self.w.table.handed(usize::from(player.0), game);
        self.sync();
        self.look(game);
        (self.blocks, self.helper_plays) = (None, false);
        self.w.helper.has_priority(game, player, choices)
    }

    fn settled(&mut self, game: &Game, d: &Decision, answer: &[usize]) {
        self.sync();
        self.look(game);
        self.w.helper.settled(game, d, answer);
    }

    /// Claude's attack or blocks that are not allowed are declared again, twice; then the built-in AI declares, and
    /// what the rules do not allow of that is changed by them.
    fn refused(&mut self, game: &Game, why: &Refusal) -> Then {
        self.blocks = None;
        let Some((key, true)) = self.declared else { return self.w.helper.refused(game, why) };
        if self.refusals.0 != key {
            self.refusals = (key, 0);
        }
        self.refusals.1 += 1;
        if self.refusals.1 <= MOST_REFUSED {
            self.refusal = Some(why.text(game));
        } else if self.refusals.1 == MOST_REFUSED + 1 {
            self.give_way = true;
        } else {
            return Then::Change;
        }
        Then::AskAgain
    }

    fn concedes(&mut self, game: &Game, player: PlayerId) -> bool {
        self.w.helper.concedes(game, player)
    }

    fn offer_mana(&self) -> bool {
        self.w.helper.offer_mana()
    }

    fn pays_by_hand(&mut self, game: &Game, player: PlayerId) -> bool {
        self.w.helper.pays_by_hand(game, player)
    }
}
