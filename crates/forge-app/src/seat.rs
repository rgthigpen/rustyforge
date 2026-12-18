//! The player at the window: every question goes to the window, and the game waits for the answer. What the player
//! picks to do with priority is tried first on a copy of the game (`forge_app::trial`), where they answer its
//! questions and see what it would tap and trigger; it is only done once they confirm.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use forge_engine::decide::{Choice, Refusal, Then};
use forge_engine::state::CardId;
use forge_engine::{Agent, Decision, Game, PlayerId, Question};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter};

use forge_app::setup::Settings;
use forge_app::stops::{self, Facts, GameStops};
use forge_app::{trial, view};

/// What the window sends back.
pub enum Reply {
    Pick(Vec<usize>),
    /// All blocks at once: which creature blocks which attacker.
    Blocks(Vec<(u32, u32)>),
    PassTurn,
    /// Do what is being tried.
    Confirm,
    /// Take back what is being tried.
    Cancel,
}

pub struct Seat {
    app: AppHandle,
    answers: mpsc::Receiver<Reply>,
    stop: Arc<AtomicBool>,
    asked: Arc<Mutex<Option<Value>>>,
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
    /// Pass without asking until this turn is over, unless something is on the stack.
    pass_turn: Option<u32>,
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
    pub fn new(
        app: AppHandle,
        answers: mpsc::Receiver<Reply>,
        stop: Arc<AtomicBool>,
        asked: Arc<Mutex<Option<Value>>>,
        stops: Arc<Mutex<GameStops>>,
        settings: Arc<Mutex<Settings>>,
    ) -> Self {
        let dump = std::env::var_os("RUSTYFORGE_DUMP").map(|dir| (dir.into(), 0));
        let tries =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |t| t.as_nanos() as i64);
        Self {
            app,
            answers,
            stop,
            asked,
            refusal: None,
            refused: None,
            attacked: Vec::new(),
            blocks: None,
            planned: Vec::new(),
            pass_turn: None,
            dump,
            replay: VecDeque::new(),
            tries,
            stops,
            settings,
        }
    }

    fn settings(&self) -> Settings {
        self.settings.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Whether priority is passed without asking: Forge's rule, with the stops of the player whose turn it is
    /// (`forge_app::stops`).
    fn quiet(&self, game: &Game, d: &Decision) -> bool {
        let facts = Facts {
            stack: !game.stack.is_empty(),
            only_mana: d.choices.iter().all(|c| matches!(c, Choice::Pass | Choice::MakeMana(..))),
            passing_turn: self.pass_turn == Some(game.turn),
            stop: self.stops.lock().is_ok_and(|s| s.stops_at(usize::from(game.active.0), game.phase)),
        };
        stops::quiet(&facts, &self.settings())
    }

    /// Waits before priority is passed without asking, so that the turn can be followed.
    fn wait(&self) {
        let ms = u64::from(self.settings().wait_ms);
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        while std::time::Instant::now() < end && !self.stop.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }

    /// Sends a question to the window, and keeps it for a window that is reloaded.
    fn show(&mut self, mut ask: Value) {
        if let Ok(stops) = self.stops.lock() {
            ask["stops"] = json!(stops.players);
        }
        if let Ok(mut asked) = self.asked.lock() {
            *asked = Some(ask.clone());
        }
        if let Some((dir, n)) = &mut self.dump {
            *n += 1;
            let written = std::fs::create_dir_all(&*dir)
                .and_then(|()| std::fs::write(dir.join(format!("ask-{n:04}.json")), ask.to_string()));
            if let Err(e) = written {
                eprintln!("{}: {e}", dir.display());
            }
        }
        let _ = self.app.emit("ask", ask);
    }

    /// The question as the window gets it, with what combat needs: where a refusal goes, the attack or blocks to start
    /// from again after one, and the attack that is being paid for or exerted.
    fn question(&mut self, game: &Game, d: &Decision) -> Value {
        let refused = self.refused.take();
        let refusal = self.refusal.take();
        let again = refusal.is_some();
        let mut ask = match refused {
            Some(card) => {
                let mut ask = view::ask(game, d, None);
                ask["refused"] = json!({ "card": card.0, "text": refusal });
                ask
            }
            None => view::ask(game, d, refusal),
        };
        match d.question {
            Question::Attack if again => {
                let picked: Vec<usize> =
                    (0..d.choices.len()).filter(|i| self.attacked.contains(&d.choices[*i])).collect();
                ask["picked"] = json!(picked);
            }
            Question::Block(_) if again => {
                ask["planned"] = json!(self.planned.iter().map(|(b, a)| [b.0, a.0]).collect::<Vec<_>>());
            }
            Question::Exert | Question::PayAttack(_) | Question::Enlist(_) | Question::Band(_)
                if game.combat.is_none() =>
            {
                let declared: Vec<Value> = self
                    .attacked
                    .iter()
                    .filter_map(|c| match c {
                        Choice::Attack(id, t) => Some(json!({ "card": id.0, "at": view::target(game, d.player, *t) })),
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
    fn blocked(plan: &[(CardId, CardId)], d: &Decision) -> Vec<usize> {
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

    /// Tries choice `i` of the question about priority `d` on a copy of `game`, and shows what it does.
    fn try_choice(&mut self, game: &Game, d: &Decision, i: usize) -> Tried {
        let picked = d.choices[i].clone();
        let me = d.player;
        let mut record = Vec::new();
        let mut aims = Vec::new();
        let mut cancelled = false;
        self.tries = self.tries.wrapping_add(1);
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
        let mut ask = view::ask(game, d, None);
        ask["trying"] = json!({ "confirm": true, "choice": i, "preview": view::preview(game, &copy, me, &picked) });
        self.show(ask);
        loop {
            match self.answers.recv() {
                // the card that is tried, clicked again, does it as well
                Ok(Reply::Confirm) => break,
                Ok(Reply::Pick(a)) if a == [i] => break,
                Ok(Reply::Pick(a)) if a.len() == 1 && a[0] < d.choices.len() => return Tried::Other(a[0]),
                Ok(Reply::Cancel) => return Tried::Back(None),
                Ok(_) => {}
                Err(_) => return Tried::Left,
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
        Then::AskAgain
    }

    /// So that lands and other mana sources can be clicked for mana that floats.
    fn offer_mana(&self) -> bool {
        true
    }

    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        if self.stop.load(Ordering::SeqCst) {
            return give_up();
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
        if d.question == Question::Priority && self.quiet(game, d) {
            self.wait();
            return vec![0];
        }
        let ask = self.question(game, d);
        self.show(ask.clone());
        let mut next = None;
        loop {
            let reply = match next.take() {
                Some(i) => Reply::Pick(vec![i]),
                None => match self.answers.recv() {
                    Ok(reply) => reply,
                    // the window left the game
                    Err(_) => return give_up(),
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
                            self.show(again);
                        }
                        Tried::Left => return give_up(),
                    }
                }
                Reply::Pick(answer) if d.allows(&answer) => {
                    if d.question == Question::Attack {
                        self.attacked = answer.iter().map(|i| d.choices[*i].clone()).collect();
                    }
                    return answer;
                }
                Reply::Blocks(pairs) if matches!(d.question, Question::Block(_)) => {
                    let plan: Vec<(CardId, CardId)> = pairs.into_iter().map(|(b, a)| (CardId(b), CardId(a))).collect();
                    let answer = Self::blocked(&plan, d);
                    self.planned.clone_from(&plan);
                    self.blocks = Some(plan);
                    return answer;
                }
                Reply::PassTurn if d.question == Question::Priority => {
                    self.pass_turn = Some(game.turn);
                    return vec![0];
                }
                _ => {}
            }
        }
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

    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        if self.seat.stop.load(Ordering::SeqCst) {
            return give_up();
        }
        let mut ask = view::ask(game, d, self.seat.refusal.take());
        ask["trying"] = view::trying(game, self.me, self.picked, self.aims);
        self.seat.show(ask);
        loop {
            match self.seat.answers.recv() {
                Ok(Reply::Pick(answer)) if d.allows(&answer) => {
                    if matches!(d.question, Question::Target { .. }) {
                        self.aims.extend(answer.iter().map(|i| d.choices[*i].clone()));
                    }
                    self.record.push((d.clone(), answer.clone()));
                    return answer;
                }
                Ok(Reply::Cancel) => {
                    *self.cancelled = true;
                    return give_up();
                }
                Ok(_) => {}
                Err(_) => return give_up(),
            }
        }
    }
}
