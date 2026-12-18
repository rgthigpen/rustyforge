//! The player at the window: every question goes to the window, and the game waits for the answer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use forge_engine::decide::{Refusal, Then};
use forge_engine::rules::Phase;
use forge_engine::{Agent, Decision, Game, Question};
use serde_json::Value;
use tauri::{AppHandle, Emitter};

use forge_app::view;

/// What the window sends back.
pub enum Reply {
    Pick(Vec<usize>),
    PassTurn,
}

pub struct Seat {
    app: AppHandle,
    answers: mpsc::Receiver<Reply>,
    stop: Arc<AtomicBool>,
    asked: Arc<Mutex<Option<Value>>>,
    /// Why the last attack or blocks were not allowed, to show with the next question.
    refusal: Option<String>,
    /// Pass without asking until this turn is over, unless something is on the stack.
    pass_turn: Option<u32>,
    /// With `RUSTYFORGE_DUMP=dir`, every question is also written there, for the page to be looked at without the
    /// app (`dev/dev.html`), and how many were.
    dump: Option<(std::path::PathBuf, usize)>,
}

/// An answer that is never allowed: the engine ends the game with it.
fn give_up() -> Vec<usize> {
    vec![usize::MAX]
}

impl Seat {
    pub fn new(
        app: AppHandle,
        answers: mpsc::Receiver<Reply>,
        stop: Arc<AtomicBool>,
        asked: Arc<Mutex<Option<Value>>>,
    ) -> Self {
        let dump = std::env::var_os("RUSTYFORGE_DUMP").map(|dir| (dir.into(), 0));
        Self { app, answers, stop, asked, refusal: None, pass_turn: None, dump }
    }

    /// Whether priority is passed without asking: nobody wants to be asked in every upkeep.
    fn quiet(&self, game: &Game, d: &Decision) -> bool {
        if !game.stack.is_empty() {
            return false;
        }
        if self.pass_turn == Some(game.turn) {
            return true;
        }
        let own = game.active == d.player;
        match game.phase {
            Phase::Main1 | Phase::Main2 => !own,
            Phase::DeclareBlockers | Phase::DeclareAttackers => false,
            Phase::End => own,
            _ => true,
        }
    }
}

impl Agent for Seat {
    fn refused(&mut self, game: &Game, why: &Refusal) -> Then {
        self.refusal = Some(why.text(game));
        Then::AskAgain
    }

    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        if self.stop.load(Ordering::SeqCst) {
            return give_up();
        }
        if d.question == Question::Priority && self.quiet(game, d) {
            return vec![0];
        }
        let ask = view::ask(game, d, self.refusal.take());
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
        loop {
            match self.answers.recv() {
                Ok(Reply::Pick(answer)) if d.allows(&answer) => return answer,
                Ok(Reply::Pick(_)) => {}
                Ok(Reply::PassTurn) if d.question == Question::Priority => {
                    self.pass_turn = Some(game.turn);
                    return vec![0];
                }
                Ok(Reply::PassTurn) => {}
                // the window left the game
                Err(_) => return give_up(),
            }
        }
    }
}
