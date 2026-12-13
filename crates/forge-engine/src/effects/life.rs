//! Setting life, and poison.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::counters::Puts;
use crate::layers::What as Change;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Defined, Op};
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
    /// Java: `LifeExchangeEffect`.
    Exchange { remember_loss: bool, remember_difference: bool },
    /// Java: `LifeExchangeVariantEffect`, with the power or toughness of the source.
    Trade { toughness: bool },
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let what = match api {
        ApiType::SetLife => What::Set(l.amount(r.need("LifeAmount")?)?),
        ApiType::Poison => What::Poison(l.amount(r.need("Num")?)?),
        ApiType::ExchangeLife => What::Exchange {
            remember_loss: r.flag("RememberOwnLoss")?,
            remember_difference: r.flag("RememberDifference")?,
        },
        ApiType::ExchangeLifeVariant => What::Trade {
            toughness: match r.need("Mode")? {
                "Power" => false,
                "Toughness" => true,
                m => return Err(r.bad("Mode", m)),
            },
        },
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(Arc::new(Life { who: aim.who("You")?, what }))))
}

impl Act for Life {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let players = g.in_turn_order(g.defined_players(&self.who, ctx, steps), None);
        match &self.what {
            What::Set(n) => {
                let n = g.amount(n, ctx, steps);
                for p in players {
                    let now = g.player(p).life;
                    if now > n {
                        g.lose_life(io, p, now - n)?;
                    } else {
                        g.gain_life(io, p, n - now)?;
                    }
                }
            }
            What::Poison(n) => {
                let n = g.amount(n, ctx, steps);
                let kind = crate::poison::poison();
                if n < 0 {
                    for p in players {
                        g.remove_player_counters(p, &kind, -n);
                    }
                } else {
                    let puts: Puts = players.into_iter().map(|p| (Target::Player(p), kind.clone(), n)).collect();
                    g.put_counters(io, puts, ctx.you)?;
                }
            }
            What::Trade { toughness } => {
                let (o, Some(&p)) = (ctx.source.obj, players.first()) else { return Ok(()) };
                if !g.on_battlefield(o) || !g.card(o.id).rules.is(CoreType::Creature) {
                    return Ok(());
                }
                let (now, life) = (g.card(o.id).now, g.player(p).life);
                let n = if *toughness { now.toughness } else { now.power };
                if life > n && g.cant_lose_life(p) || n > life && g.cant_gain_life(p) {
                    return Ok(());
                }
                let time = g.tick();
                if life > n {
                    g.lose_life(io, p, life - n)?;
                } else if n > life {
                    g.gain_life(io, p, n - life)?;
                }
                let size =
                    if *toughness { Change::SetSize(None, Some(life)) } else { Change::SetSize(Some(life), None) };
                g.alter_at(time, vec![o], vec![size], Vec::new());
                g.refresh();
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
                    g.lose_life(io, high, n)?;
                    g.gain_life(io, low, n)?;
                    if *remember_loss && high == ctx.you {
                        g.chosen_mut(ctx).numbers.push(n);
                    }
                }
                if *remember_difference {
                    let n = g.player(high).life - g.player(low).life;
                    g.chosen_mut(ctx).numbers.push(n);
                }
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}
