//! Timing counters for finding out where the AI spends its time on crowded tables. Off unless [`enable`] was called, so
//! that they cost one flag check each.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    static TIMES: RefCell<BTreeMap<&'static str, (u64, Duration)>> = const { RefCell::new(BTreeMap::new()) };
}

pub fn enable() {
    ON.store(true, Ordering::Relaxed);
}

/// Times its scope and adds it to `what` when dropped.
pub struct Span(Option<(&'static str, Instant)>);

pub fn span(what: &'static str) -> Span {
    Span(ON.load(Ordering::Relaxed).then(|| (what, Instant::now())))
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some((what, at)) = self.0.take() {
            let took = at.elapsed();
            TIMES.with(|t| {
                let mut t = t.borrow_mut();
                let e = t.entry(what).or_default();
                e.0 += 1;
                e.1 += took;
            });
        }
    }
}

/// What was timed so far (on this thread), and forgets it.
pub fn take() -> Vec<(&'static str, u64, Duration)> {
    TIMES.with(|t| std::mem::take(&mut *t.borrow_mut()).into_iter().map(|(k, (n, d))| (k, n, d)).collect())
}

/// A copy of the counters, to see what happened since.
pub fn snapshot() -> BTreeMap<&'static str, (u64, Duration)> {
    TIMES.with(|t| t.borrow().clone())
}

pub fn since(before: &BTreeMap<&'static str, (u64, Duration)>) -> Vec<(&'static str, u64, Duration)> {
    TIMES.with(|t| {
        t.borrow()
            .iter()
            .filter_map(|(k, (n, d))| {
                let (n0, d0) = before.get(k).copied().unwrap_or_default();
                (*n > n0).then(|| (*k, n - n0, *d - d0))
            })
            .collect()
    })
}
