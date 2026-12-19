//! A log of the AI's decisions, for reading and for finding the ones that no sensible player would make.
//!
//! Switched on with [`enable`] (`--log-decisions DIR --sample N` on `forge bench` and `forge ai-vs`). Every Nth decision
//! is written as a readable record, and every decision that trips one of the simple rules below is written whatever
//! the sample (up to [`MOST_FLAGGED`]), with the rule's name on its `flags:` line. [`report`] counts them and shows
//! examples. The rules are deliberately crude: they point at plays to look at, not at plays that are wrong.
//!
//! Flags: [`PASSED`], [`CHUMP`], [`MISSED_LETHAL`], [`BAD_ATTACK`].

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use forge_engine::rules::Kw;
use forge_engine::state::{CardId, Game, PlayerId};

/// Passed on its own turn with an affordable spell it could cast, and no instant held up.
pub const PASSED: &str = "passed-with-affordable-spell";
/// Blocked with a creature that dies without killing the attacker, at high life.
pub const CHUMP: &str = "chump-block-at-high-life";
/// Did something else although an option that was tried kills an opponent.
pub const MISSED_LETHAL: &str = "missed-lethal";
/// Attacked with a creature into a blocker that kills it and survives it.
pub const BAD_ATTACK: &str = "attacked-into-losing-trade";
pub const ALL: [&str; 4] = [PASSED, CHUMP, MISSED_LETHAL, BAD_ATTACK];

/// Life above which a chump block is a mistake.
pub const HIGH_LIFE: i32 = 15;
/// The most flagged records that are written.
pub const MOST_FLAGGED: u64 = 4000;

struct Log {
    file: Mutex<File>,
    every: u64,
    seen: AtomicU64,
    flagged: AtomicU64,
}

static LOG: OnceLock<Log> = OnceLock::new();

/// Starts logging into `dir/decisions.txt`, one record in `every`.
pub fn enable(dir: &Path, every: u64) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let file = OpenOptions::new().create(true).write(true).truncate(true).open(dir.join("decisions.txt"))?;
    let _ = LOG.set(Log {
        file: Mutex::new(file),
        every: every.max(1),
        seen: AtomicU64::new(0),
        flagged: AtomicU64::new(0),
    });
    Ok(())
}

pub fn on() -> bool {
    LOG.get().is_some()
}

/// A decision that the log looks at: counts it, and says whether it is in the sample.
pub fn look() -> Option<(u64, bool)> {
    let log = LOG.get()?;
    let n = log.seen.fetch_add(1, Ordering::Relaxed) + 1;
    Some((n, n % log.every == 0))
}

/// Writes a record if it is in the sample or flagged.
#[allow(clippy::too_many_arguments)]
pub fn write(kind: &str, game: i64, g: &Game, me: PlayerId, seen: u64, sampled: bool, flags: &[&str], body: &str) {
    let Some(log) = LOG.get() else { return };
    if !flags.is_empty() {
        if log.flagged.fetch_add(1, Ordering::Relaxed) >= MOST_FLAGGED && !sampled {
            return;
        }
    } else if !sampled {
        return;
    }
    let mut text = format!("=== {kind}, game {game}, turn {}, {:?}, player {}, seen={seen}\n", g.turn, g.phase, me.0);
    text.push_str(&summary(g, me));
    text.push_str(body);
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let _ = writeln!(text, "flags: {}", flags.join("; "));
    if let Ok(mut f) = log.file.lock() {
        let _ = f.write_all(text.as_bytes());
    }
}

/// The table in a few lines: life, hands, and the permanents (equal ones counted).
pub fn summary(g: &Game, me: PlayerId) -> String {
    let mut out = String::new();
    for p in g.alive() {
        let pl = g.player(p);
        let who = if p == me { "me" } else { "opp" };
        let _ = write!(out, "{who} {}: life {}, hand {}, library {}", p.0, pl.life, pl.hand.len(), pl.library.len());
        if p == me {
            let names: Vec<&str> = pl.hand.iter().map(|id| g.card(*id).whole.name.as_str()).collect();
            let _ = write!(out, " [{}]", names.join(", "));
        }
        out.push('\n');
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        for id in g.battlefield.iter().copied().filter(|id| g.card(*id).controller == p) {
            let c = g.card(id);
            let creature = c.rules.is(forge_cards::CoreType::Creature);
            let stats = if creature { format!(" {}/{}", c.now.power, c.now.toughness) } else { String::new() };
            let tapped = if c.tapped { " (tapped)" } else { "" };
            *count.entry(format!("{}{stats}{tapped}", c.whole.name)).or_default() += 1;
        }
        let board: Vec<String> = count.into_iter().map(|(k, n)| if n > 1 { format!("{n} x {k}") } else { k }).collect();
        let _ = writeln!(out, "  board: {}", board.join(", "));
    }
    out
}

/// A creature kills another in a fight, as far as power and toughness say.
pub fn kills(g: &Game, a: CardId, b: CardId) -> bool {
    let (x, y) = (g.card(a), g.card(b));
    if y.now.kws.has(Kw::Indestructible) {
        return false;
    }
    x.now.power > 0 && (x.now.power >= y.now.toughness || x.now.kws.has(Kw::Deathtouch))
}

/// Counts the flags in `dir/decisions.txt` and shows `examples` records of each.
pub fn report(dir: &Path, examples: usize) -> io::Result<String> {
    let text = std::fs::read_to_string(dir.join("decisions.txt"))?;
    let records: Vec<&str> = text.split("=== ").filter(|r| !r.trim().is_empty()).collect();
    let seen = records
        .iter()
        .filter_map(|r| r.lines().next()?.rsplit("seen=").next()?.trim().parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    let flags_of = |r: &str| -> Vec<String> {
        r.lines()
            .rev()
            .find_map(|l| l.strip_prefix("flags:"))
            .map(|f| f.split(';').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default()
    };
    let mut out = format!("{} records written, {seen} decisions looked at\n", records.len());
    for flag in ALL {
        let hits: Vec<&&str> = records.iter().filter(|r| flags_of(r).iter().any(|f| f == flag)).collect();
        let _ = writeln!(
            out,
            "\n## {flag}: {} ({:.2}% of the decisions looked at)",
            hits.len(),
            100.0 * hits.len() as f64 / seen.max(1) as f64
        );
        let step = (hits.len() / examples.max(1)).max(1);
        for r in hits.iter().step_by(step).take(examples) {
            let _ = writeln!(out, "--- {}", r.trim_end());
        }
    }
    Ok(out)
}
