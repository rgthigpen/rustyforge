//! How a permanent enters, as decided by the replacement effects that apply to it.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::lower::{Lower, Lowered, Reader, counter_kind};
use crate::replace::{Attempt, What};
use crate::rules::{Amount, CounterKind, Filter, Op};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

#[derive(Debug)]
enum Enters {
    Tapped(bool),
    /// Counters of each of these kinds, or of so many kinds that the player chooses, perhaps only if it
    /// is something like that.
    Counters {
        of: Vec<CounterKind>,
        chosen: Option<usize>,
        n: Amount,
        only: Option<Filter>,
        /// That many at most, as the player likes.
        up_to: bool,
    },
}

/// Java: `TapEffect`, `UntapEffect` and `CountersPutEffect` with `ETB$ True`.
pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>) -> Lowered<Option<Op>> {
    if !matches!(api, ApiType::Tap | ApiType::Untap | ApiType::PutCounter) || !r.flag("ETB")? {
        return Ok(None);
    }
    let defined = r.get("Defined");
    // only if it is something like that. Java: `AbilityUtils.filterByAdditionalConditions`
    let only = defined.and_then(|d| d.strip_prefix("ReplacedNewCard.").or_else(|| d.strip_prefix("ReplacedCard.")));
    let only = only.map(|f| l.filter(&format!("Card.{f}"))).transpose()?;
    match defined {
        Some(_) if only.is_some() => {}
        Some("ReplacedCard") => {}
        None | Some("Self") if l.replaces_self => {}
        d => return Err(format!("value {api} ETB Defined$ {}", d.unwrap_or_default())),
    }
    if api == ApiType::PutCounter
        && only.is_none()
        && let Some(op) = super::put_kinds::lower_entering(l, r)?
    {
        return Ok(Some(op));
    }
    Ok(Some(Op::Act(Arc::new(match api {
        ApiType::PutCounter => {
            let names = |list: &str| list.split(',').map(counter_kind).collect::<Lowered<Vec<_>>>();
            let (of, chosen) = match r.get("CounterTypes") {
                Some(list) => (names(list)?, None),
                None => {
                    let kinds = match r.get("ChooseDifferent") {
                        None => 1,
                        Some(n) => n.parse().map_err(|_| r.bad("ChooseDifferent", n))?,
                    };
                    (names(r.need("CounterType")?)?, Some(kinds))
                }
            };
            Enters::Counters {
                of,
                chosen,
                n: l.amount(r.get("CounterNum").unwrap_or("1"))?,
                only,
                up_to: r.get("UpTo").is_some(),
            }
        }
        _ => Enters::Tapped(api == ApiType::Tap),
    }))))
}

impl Act for Enters {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut chosen = Vec::new();
        let n = match self {
            Self::Counters { of, chosen: several, n, only, up_to } => {
                let card = ctx.attempt.as_ref().and_then(|e| e.card.clone());
                if !only.as_ref().is_none_or(|f| card.is_some_and(|c| g.matches(f, &c, ctx))) {
                    return Ok(());
                }
                let mut open = of.clone();
                if several.is_none() {
                    chosen = std::mem::take(&mut open);
                }
                for _ in 0..several.unwrap_or(0) {
                    let kind = match &open[..] {
                        [only] => Some(only.clone()),
                        _ => g.choose_counter(io, ctx.you, ctx, &open)?,
                    };
                    open.retain(|k| Some(k) != kind.as_ref());
                    chosen.extend(kind);
                }
                let n = g.amount(n, ctx, steps);
                if *up_to { g.choose_number(io, ctx.you, ctx.source.obj.id, (0..=n.max(0)).collect())? } else { n }
            }
            Self::Tapped(_) => 0,
        };
        let Some(Attempt { what: What::Move { how, .. }, .. }) = ctx.attempt.as_deref_mut() else { return Ok(()) };
        match self {
            Self::Tapped(tapped) => how.tapped = *tapped,
            Self::Counters { .. } => {
                for kind in chosen.into_iter().filter(|_| n > 0) {
                    match how.counters.iter_mut().find(|(k, _)| *k == kind) {
                        Some((_, have)) => *have += n,
                        None => how.counters.push((kind, n)),
                    }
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

pub(crate) fn enters_with(kinds: Vec<CounterKind>, n: Amount) -> Arc<dyn Act> {
    Arc::new(Enters::Counters { of: kinds, chosen: None, n, only: None, up_to: false })
}
