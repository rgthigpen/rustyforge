//! Effects that only very few cards have.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question, Wanted};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Defined, Effect, Filter, Op, Zone};
use crate::state::{Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;

/// Java: `BidLifeEffect`.
#[derive(Debug)]
struct BidLife {
    /// The first bid. Nothing here is any number that the player who starts likes.
    start: Option<Amount>,
    /// Who else bids, instead of everybody.
    other: Option<Defined>,
    then: Option<Arc<Effect>>,
}

/// Java: `DrainManaEffect`.
#[derive(Debug)]
struct DrainMana {
    who: Defined,
}

/// Java: `ReverseTurnOrderEffect`.
#[derive(Debug)]
struct Reverse;

/// Java: `ChooseDirectionEffect`.
#[derive(Debug)]
struct ChooseDirection;

/// Java: `TapAllEffect` with parameters that are rare.
#[derive(Debug)]
struct TapAll {
    whose: Option<Defined>,
    filter: Filter,
    remember: bool,
    /// Whoever controls a permanent taps it.
    by_controller: bool,
}

/// Java: `UntapAllEffect` with parameters that are rare.
#[derive(Debug)]
struct UntapAll {
    whose: Option<Defined>,
    filter: Filter,
    remember: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let act: Arc<dyn Act> = match api {
        ApiType::BidLife => {
            aim.mark();
            Arc::new(BidLife {
                start: match r.get("StartBidding") {
                    Some("Any") => None,
                    Some(n) => Some(l.amount(n)?),
                    None => Some(Amount::Fixed(0)),
                },
                other: r.get("OtherBidder").map(|d| l.defined_with(d, aim.targets)).transpose()?,
                then: r.get("BidSubAbility").map(|name| l.nested(name)).transpose()?,
            })
        }
        ApiType::DrainMana => Arc::new(DrainMana { who: aim.targets_first("You")? }),
        ApiType::ReverseTurnOrder => Arc::new(Reverse),
        ApiType::ChooseDirection => Arc::new(ChooseDirection),
        ApiType::TapAll if r.peek("RememberTapped").is_some() || r.peek("TapperController").is_some() => {
            Arc::new(TapAll {
                whose: aim.whose()?,
                filter: l.filter_by_type(r.need("ValidCards")?)?,
                remember: r.get("RememberTapped").is_some(),
                by_controller: r.get("TapperController").is_some(),
            })
        }
        ApiType::UntapAll if r.peek("RememberUntapped").is_some() || r.peek("ControllerUntaps").is_some() => {
            // only matters to abilities that ask who untapped something
            r.get("ControllerUntaps");
            Arc::new(UntapAll {
                whose: aim.whose()?,
                filter: l.filter_by_type(r.need("ValidCards")?)?,
                remember: r.get("RememberUntapped").is_some(),
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(act)))
}

impl Act for BidLife {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj.id;
        let mut bid = match &self.start {
            Some(n) => g.amount(n, ctx, steps),
            // Java has no limit, not even the bidder's life. More than anybody has makes no difference
            None => {
                let most = g.alive().into_iter().map(|p| g.player(p).life).max().unwrap_or(0).max(20);
                g.choose_number(io, ctx.you, source, (0..=most).collect())?
            }
        };
        let mut bidders: Vec<PlayerId> = match &self.other {
            Some(d) => std::iter::once(ctx.you).chain(g.defined_players(d, ctx, steps)).collect(),
            None => g.in_turn_order(g.alive(), Some(ctx.you)),
        };
        let mut seen = Vec::new();
        bidders.retain(|p| !seen.contains(p) && (seen.push(*p), true).1);
        let mut winner = ctx.you;
        loop {
            let mut more = false;
            for p in &bidders {
                // Java knows no end, but whoever always bids more would never be done
                if bid < 1000 && g.ask_yes(io, *p, Question::May(format!("bid more than {bid} life")), Some(source))? {
                    bid += g.choose_number(io, *p, source, (1..=9).collect())?;
                    winner = *p;
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
        g.chosen_mut(ctx).number = Some(bid);
        g.remember(ctx, [Target::Player(winner)]);
        if let Some(effect) = &self.then {
            g.run_nested(io, effect, ctx, steps)?;
        }
        g.forget_all(ctx);
        Ok(())
    }
}

impl Act for UntapAll {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for id in g.find_of(Zone::Battlefield, &self.whose, &self.filter, ctx, steps) {
            if g.untap(id, None) && self.remember {
                g.remember(ctx, [Target::Card(g.obj(id))]);
            }
        }
        Ok(())
    }
}

impl Act for DrainMana {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.who, ctx, steps) {
            g.player_mut(p).pool.clear();
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Act for Reverse {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, _: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        g.reversed = !g.reversed;
        Ok(())
    }
}

impl Act for ChooseDirection {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let choices = vec![Choice::Text("left".to_owned()), Choice::Text("right".to_owned())];
        let picked = g.ask(io, ctx.you, Question::Choose(Wanted::Either), Some(ctx.source.obj.id), choices, 1, 1)?;
        g.chosen_mut(ctx).left = Some(picked == [0]);
        Ok(())
    }
}

impl Act for TapAll {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if self.remember {
            g.forget_all(ctx);
        }
        let mut cards = g.find_of(Zone::Battlefield, &self.whose, &self.filter, ctx, steps);
        if self.remember {
            // those that were tapped before as well
            let all: Vec<_> = cards.iter().map(|id| Target::Card(g.obj(*id))).collect();
            g.remember(ctx, all);
        }
        cards.retain(|id| {
            let by = if self.by_controller { g.card(*id).controller } else { ctx.you };
            g.tap_by(*id, Some(by))
        });
        g.tapped_together(&cards);
        Ok(())
    }
}
