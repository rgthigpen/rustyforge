//! Setting life, poison, and ending the game.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::counters::Puts;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, CounterKind, Defined, Op};
use crate::state::{Ctx, Game, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
struct Life {
    who: Defined,
    what: What,
}

#[derive(Debug)]
enum What {
    /// Java: `LifeSetEffect`.
    Set(Amount),
    /// Java: `PoisonEffect`.
    Poison(Amount),
    /// Java: `GameWinEffect`, `GameLossEffect`.
    Win,
    Lose,
    /// Java: `LifeExchangeEffect`.
    Exchange {
        remember_loss: bool,
        remember_difference: bool,
    },
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let what = match api {
        ApiType::SetLife => What::Set(l.amount(r.need("LifeAmount")?)?),
        ApiType::Poison => What::Poison(l.amount(r.need("Num")?)?),
        ApiType::WinsGame => What::Win,
        ApiType::LosesGame => What::Lose,
        ApiType::ExchangeLife => What::Exchange {
            remember_loss: r.flag("RememberOwnLoss")?,
            remember_difference: r.flag("RememberDifference")?,
        },
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(Arc::new(Life { who: aim.who("You")?, what }))))
}

impl Act for Life {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let players = g.in_turn_order(g.defined_players(&self.who, ctx, steps), None);
        match &self.what {
            What::Set(n) => {
                let n = g.amount(n, ctx, steps);
                for p in players {
                    let now = g.player(p).life;
                    if now > n {
                        g.lose_life(p, now - n);
                    } else {
                        g.gain_life(p, n - now);
                    }
                }
            }
            What::Poison(n) => {
                let n = g.amount(n, ctx, steps);
                let kind = CounterKind::Named("POISON".into());
                if n < 0 {
                    for p in players {
                        g.remove_player_counters(p, &kind, -n);
                    }
                } else {
                    let puts: Puts = players.into_iter().map(|p| (Target::Player(p), kind.clone(), n)).collect();
                    g.put_counters(puts, ctx.you);
                }
            }
            What::Exchange { remember_loss, remember_difference } => {
                let (one, two) = match players[..] {
                    [other] => (ctx.you, other),
                    [one, two, ..] => (one, two),
                    [] => return Ok(()),
                };
                let (a, b) = (g.player(one).life, g.player(two).life);
                let (high, low) = if b > a { (two, one) } else { (one, two) };
                let n = (a - b).abs();
                if n > 0 {
                    g.lose_life(high, n);
                    g.gain_life(low, n);
                    if *remember_loss && high == ctx.you {
                        g.chosen_mut(ctx).numbers.push(n);
                    }
                }
                if *remember_difference {
                    let n = g.player(high).life - g.player(low).life;
                    g.chosen_mut(ctx).numbers.push(n);
                }
            }
            What::Win => {
                for p in players {
                    g.say(|g| format!("{} wins the game", g.player(p).name));
                    g.player_mut(p).wins = true;
                }
            }
            What::Lose => {
                for p in players {
                    g.player_mut(p).loses = true;
                }
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        !matches!(self.what, What::Win)
    }
}
