//! Setting life, and poison.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::counters::Puts;
use crate::layers::What as Change;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Defined, Op};
use crate::state::{Ctx, Game, PlayerId, Step, Target};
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
        ApiType::SetLife if r.flag("Redistribute")? => {
            if r.get("ChoiceAmount") != Some("Any") {
                return Err("param SetLife Redistribute without ChoiceAmount$ Any".to_owned());
            }
            let among = l.defined(r.need("PlayerChoices")?)?;
            return Ok(Some(Op::Act(Arc::new(Redistribute { among }))));
        }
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

/// Any number of players trade their life totals as one player says. Java: `LifeSetEffect`.
#[derive(Debug)]
struct Redistribute {
    among: Defined,
}

/// Whether everybody can get one of these totals.
fn can_share(g: &Game, players: &[PlayerId], totals: &[i32]) -> bool {
    let Some((p, rest)) = players.split_first() else { return true };
    (0..totals.len()).any(|i| {
        let left: Vec<_> = totals.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, n)| *n).collect();
        can_have(g, *p, totals[i]) && can_share(g, rest, &left)
    })
}

fn can_have(g: &Game, p: PlayerId, n: i32) -> bool {
    let now = g.player(p).life;
    n == now || if n > now { !g.cant_gain_life(p) } else { !g.cant_lose_life(p) }
}

impl Act for Redistribute {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let open: Vec<_> = g.defined_players(&self.among, ctx, steps).into_iter().map(Target::Player).collect();
        let source = ctx.source.obj.id;
        let chosen = g.choose_objects(io, ctx.you, source, &open, (0, open.len()))?;
        let mut players: Vec<_> =
            chosen.into_iter().filter_map(|t| if let Target::Player(p) = t { Some(p) } else { None }).collect();
        let mut totals: Vec<_> = players.iter().map(|p| g.player(*p).life).collect();
        while let Some(p) = players.first().copied() {
            let rest = players.split_off(1);
            let fits = |i: &usize| {
                let left: Vec<_> = totals.iter().enumerate().filter(|(j, _)| j != i).map(|(_, n)| *n).collect();
                can_have(g, p, totals[*i]) && can_share(g, &rest, &left)
            };
            let mut valid: Vec<_> = (0..totals.len()).filter(fits).map(|i| totals[i]).collect();
            valid.sort_unstable();
            valid.dedup();
            if valid.is_empty() {
                return Ok(());
            }
            let n = g.choose_number(io, ctx.you, source, valid)?;
            let now = g.player(p).life;
            if now > n {
                g.lose_life(io, p, now - n)?;
            } else {
                g.gain_life(io, p, n - now)?;
            }
            if let Some(i) = totals.iter().position(|t| *t == n) {
                totals.remove(i);
            }
            players = rest;
        }
        Ok(())
    }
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
