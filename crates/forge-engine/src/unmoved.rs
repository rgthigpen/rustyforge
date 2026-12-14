//! Which effects ran and changed nothing.
//!
//! An effect can be read from a script and run at the right time, and still do nothing, because it looks for a card
//! where its script means a player. Such a card counts as playable. While recorded games are replayed this compares
//! the game before and after each part of a spell or ability, so that the parts that never changed anything can be
//! gone through (`forge unmoved`). It does nothing unless it is turned on.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::fmt::Write;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use crate::replace::What;
use crate::rules::Op;
use crate::state::{Ctx, Game};

static ON: AtomicBool = AtomicBool::new(false);
/// By card and effect: how often it ran, and how often that changed something.
type Runs = HashMap<(String, String), (u32, u32)>;

static RUNS: LazyLock<Mutex<Runs>> = LazyLock::new(Mutex::default);

/// Hashes what is written to it.
struct Digest(DefaultHasher);

impl Write for Digest {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.write(s.as_bytes());
        Ok(())
    }
}

/// The beginning of a long description.
struct Short(String, usize);

impl Write for Short {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.push_str(s);
        if self.0.len() > self.1 { Err(std::fmt::Error) } else { Ok(()) }
    }
}

/// Compares from now on.
pub fn start() {
    ON.store(true, Ordering::Relaxed);
}

/// Every part of a spell or ability that ran: its card, what it is, how often it ran and how often that changed
/// something.
pub fn all() -> Vec<(String, String, u32, u32)> {
    let runs = RUNS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    runs.iter().map(|((card, op), (ran, moved))| (card.clone(), op.clone(), *ran, *moved)).collect()
}

impl Game {
    /// What an effect can change, as one number. `None` if nobody wants to know.
    pub(crate) fn digest(&self, ctx: &Ctx) -> Option<u64> {
        if !ON.load(Ordering::Relaxed) {
            return None;
        }
        let mut d = Digest(DefaultHasher::new());
        for c in &self.cards {
            let now = (c.zone, c.controller, c.face, c.stay, c.tapped, c.damage, &c.counters, c.attached_to);
            let _ = write!(d, "{now:?}{:?}{:?}", c.now, c.chosen);
            let _ = write!(d, "{:?}{:?}{:?}", c.marks, c.gains, c.exerted_by);
            let _ = write!(
                d,
                "{:?}",
                (&c.seen_by, c.must_attack, &c.enters_with, c.foretold, c.plotted, c.x_paid, c.deathtouched)
            );
            let _ = write!(
                d,
                "{:?}{:?}",
                (&c.remembered, &c.imprinted, &c.detained, c.intensity, c.encoded_on, c.haunting),
                c.cant_be_countered
            );
            (Arc::as_ptr(&c.rules) as usize, c.changes.len(), c.stickers.len()).hash(&mut d.0);
        }
        for p in &self.players {
            let zones = [&p.library, &p.hand, &p.graveyard, &p.exile, &p.command, &p.sideboard];
            let _ = write!(d, "{}{zones:?}{:?}{:?}{:?}", p.life, p.counters, p.standing, p.safe_from);
            let _ = write!(d, "{:?}", (&p.notes, &p.noted_numbers, p.lost, p.kws, p.scried, p.surveilled, p.crank));
            (p.pool.len(), p.guards.len(), p.completed.len(), p.rolls).hash(&mut d.0);
        }
        let _ = write!(d, "{:?}{:?}", self.battlefield, (self.monarch, self.initiative, self.night, self.reversed));
        let sizes = [
            self.stack.len(),
            self.lasting.len(),
            self.delayed.len(),
            self.pending.len(),
            self.waiting.len(),
            self.leave_watches.len(),
            self.extra_turns.len(),
            self.extra_phases.len(),
            self.at_turns.len(),
            self.countered.len(),
            self.combat.as_ref().map_or(0, |c| c.attacks.iter().map(|a| 1 + a.blockers.len()).sum()),
        ];
        sizes.hash(&mut d.0);
        for s in &self.stack {
            let _ = write!(d, "{:?}{:?}", s.ctx.you, s.steps.iter().map(|s| &s.targets).collect::<Vec<_>>());
        }
        // what is about to happen, if this is part of a replacement effect
        if let Some(attempt) = &ctx.attempt {
            let mut what = Short(String::new(), 4000);
            let _ = write!(what, "{:?}{:?}", attempt.affected, attempt.outcome);
            let _ = match &attempt.what {
                // without all that the card was before
                What::Move { to, how, .. } => write!(what, "{to:?}{how:?}"),
                other => write!(what, "{other:?}"),
            };
            d.0.write(what.0.as_bytes());
        }
        // what the rest of the spell or ability knows
        let _ = write!(d, "{:?}{:?}", ctx.recalled, ctx.this);
        (ctx.gathered.as_ref().map(Vec::len), ctx.paid.len(), self.turn_over, self.combat_over).hash(&mut d.0);
        Some(d.0.finish())
    }

    /// This has just run. `before` is how the game was.
    pub(crate) fn ran(&self, before: Option<u64>, op: &Op, ctx: &Ctx) {
        let Some(before) = before else { return };
        let moved = self.digest(ctx) != Some(before);
        let mut what = Short(String::new(), 400);
        let _ = write!(what, "{op:?}");
        let key = (ctx.source.base.name.clone(), what.0);
        let mut runs = RUNS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (ran, changed) = runs.entry(key).or_default();
        *ran += 1;
        *changed += u32::from(moved);
    }
}
