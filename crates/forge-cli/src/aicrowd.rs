//! `forge ai-crowd KIND N`: one turn on a crowded table with the AI, and where each decision's time went.

use std::io;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use forge_engine::decide::{Decision, Question};
use forge_engine::{Agent, Game, Library};

use crate::crowd;

struct Timed {
    inner: Box<dyn Agent>,
    start: Instant,
    /// Attacks with everything, so that the other player has blocks to plan.
    rush: bool,
}

impl Agent for Timed {
    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        let before = forge_ai::prof::snapshot();
        let began = Instant::now();
        let answer = if self.rush && d.question == Question::Attack {
            let mut seen = std::collections::HashSet::new();
            (0..d.choices.len())
                .filter(|i| matches!(&d.choices[*i], forge_engine::decide::Choice::Attack(id, _) if seen.insert(*id)))
                .collect()
        } else {
            self.inner.decide(g, d)
        };
        let took = began.elapsed();
        if took > Duration::from_millis(20) {
            println!(
                "  at {:>7.2} s  {:?} ({} choices): {:.0} ms",
                self.start.elapsed().as_secs_f64(),
                match &d.question {
                    Question::Block(_) => "Block".to_owned(),
                    q => format!("{q:?}").chars().take(30).collect(),
                },
                d.choices.len(),
                took.as_secs_f64() * 1000.0
            );
            for (k, n, t) in forge_ai::prof::since(&before) {
                println!("      {k:<28}{n:>7}x {:>9.1} ms", t.as_secs_f64() * 1000.0);
            }
        }
        answer
    }

    fn concedes(&mut self, g: &Game, p: forge_engine::PlayerId) -> bool {
        self.inner.concedes(g, p)
    }

    fn has_priority(&mut self, g: &Game, p: forge_engine::PlayerId, c: &[forge_engine::decide::Choice]) -> bool {
        self.inner.has_priority(g, p, c)
    }

    fn settled(&mut self, g: &Game, d: &Decision, a: &[usize]) {
        self.inner.settled(g, d, a)
    }
}

pub fn run(res: &std::path::Path, kind: &str, n: usize, rush: bool, base: bool) -> io::Result<ExitCode> {
    let library = Library::load(res)?;
    forge_ai::prof::enable();
    let mut game = match crowd::table(&library, kind, n, false) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("{e}");
            return Ok(ExitCode::FAILURE);
        }
    };
    let start = Instant::now();
    let mut agents: Vec<Box<dyn Agent>> = (0..2)
        .map(|p| {
            Box::new(Timed {
                inner: if base {
                    Box::new(forge_ai_base::Ai::new(77 + p))
                } else {
                    Box::new(forge_ai::Ai::new(77 + p))
                },
                start,
                rush: rush && p == 0,
            }) as Box<dyn Agent>
        })
        .collect();
    let r = game.resume(&mut agents, 1);
    println!("{kind} {n}: whole turn {:.2} s, {:?}", start.elapsed().as_secs_f64(), r.map(|_| ()));
    println!("totals (thread):");
    for (k, c, t) in forge_ai::prof::take() {
        println!("  {k:<28}{c:>7}x {:>9.1} ms", t.as_secs_f64() * 1000.0);
    }
    Ok(ExitCode::SUCCESS)
}
