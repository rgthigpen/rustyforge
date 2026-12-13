//! How a permanent enters, as decided by the replacement effects that apply to it.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::lower::{Lower, Lowered, Reader, counter_kind};
use crate::replace::{Attempt, What};
use crate::rules::{Amount, CounterKind, Op};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

#[derive(Debug)]
enum Enters {
    Tapped(bool),
    Counters(CounterKind, Amount),
    /// +1/+1 counters for a creature and charge counters for anything else.
    Sunburst(Amount),
}

/// Java: `TapEffect`, `UntapEffect` and `CountersPutEffect` with `ETB$ True`.
pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>) -> Lowered<Option<Op>> {
    if !matches!(api, ApiType::Tap | ApiType::Untap | ApiType::PutCounter) || !r.flag("ETB")? {
        return Ok(None);
    }
    match r.get("Defined") {
        Some("ReplacedCard") => {}
        None | Some("Self") if l.replaces_self => {}
        d => return Err(format!("value {api} ETB Defined$ {}", d.unwrap_or_default())),
    }
    Ok(Some(Op::Act(Arc::new(match api {
        ApiType::PutCounter => {
            Enters::Counters(counter_kind(r.need("CounterType")?)?, l.amount(r.get("CounterNum").unwrap_or("1"))?)
        }
        _ => Enters::Tapped(api == ApiType::Tap),
    }))))
}

impl Act for Enters {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = match self {
            Self::Counters(_, n) => g.amount(n, ctx, steps),
            Self::Sunburst(n) => g.amount(n, ctx, steps),
            Self::Tapped(_) => 0,
        };
        let creature = ctx.source.rules.is(CoreType::Creature);
        let Some(Attempt { what: What::Move { how, .. }, .. }) = ctx.attempt.as_deref_mut() else { return Ok(()) };
        match self {
            Self::Tapped(tapped) => how.tapped = *tapped,
            Self::Counters(..) | Self::Sunburst(_) if n <= 0 => {}
            Self::Counters(..) | Self::Sunburst(_) => {
                let kind = match self {
                    Self::Counters(kind, _) => kind.clone(),
                    _ if creature => CounterKind::P1P1,
                    _ => CounterKind::Named("CHARGE".into()),
                };
                match how.counters.iter_mut().find(|(k, _)| *k == kind) {
                    Some((_, have)) => *have += n,
                    None => how.counters.push((kind, n)),
                }
            }
        }
        Ok(())
    }
}

/// The same for cards that say so without a script for it.
pub(crate) fn enters_tapped() -> Arc<dyn Act> {
    Arc::new(Enters::Tapped(true))
}

pub(crate) fn enters_with(kind: CounterKind, n: Amount) -> Arc<dyn Act> {
    Arc::new(Enters::Counters(kind, n))
}

/// For each color of mana spent on it, whatever it is that has sunburst by then.
pub(crate) fn sunburst(colors: Amount) -> Arc<dyn Act> {
    Arc::new(Enters::Sunburst(colors))
}
