//! Planechase: planeswalking, rolling the planar die and chaos.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::Question;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::replace::{Attempt, Outcome, What};
use crate::rules::{Defined, Op};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// Java: `PlaneswalkEffect`.
#[derive(Debug)]
struct Planeswalk {
    /// The planar die makes them.
    die: bool,
    optional: bool,
    /// What is face up goes away first.
    away: bool,
    /// These planes, and not the top one.
    to: Option<Defined>,
}

/// Java: `RollPlanarDiceEffect`.
#[derive(Debug)]
struct RollPlanar {
    special: bool,
}

/// Java: `RunChaosEffect`: the chaos abilities of these cards trigger, wherever the cards are.
#[derive(Debug)]
struct RunChaos(Defined);

/// Java: `ChaosEnsuesEffect`.
#[derive(Debug)]
struct Chaos {
    only: Option<Defined>,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, _: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let act: Arc<dyn Act> = match api {
        ApiType::Planeswalk => Arc::new(Planeswalk {
            die: match r.get("Cause") {
                None => false,
                Some("PlanarDie") => true,
                Some(other) => return Err(r.bad("Cause", other)),
            },
            optional: r.get("Optional").is_some(),
            away: r.get("DontPlaneswalkAway").is_none(),
            to: r.get("Defined").map(|d| l.defined(d)).transpose()?,
        }),
        ApiType::RollPlanarDice => Arc::new(RollPlanar { special: r.get("SpecialAction").is_some() }),
        ApiType::RunChaos => Arc::new(RunChaos(l.defined(r.need("Defined")?)?)),
        ApiType::ChaosEnsues => Arc::new(Chaos { only: r.get("Defined").map(|d| l.defined(d)).transpose()? }),
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(act)))
}

impl Act for Planeswalk {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        // not a game of Planechase, nothing happens
        if !g.planechase {
            return Ok(());
        }
        let you = ctx.you;
        if self.optional && !g.ask_yes(io, you, Question::May("planeswalk".to_owned()), Some(ctx.source.obj.id))? {
            return Ok(());
        }
        let mut event = Attempt::about_player(you, What::Planeswalk { die: self.die });
        if g.replace(io, &mut event)? == Some(Outcome::Replaced) {
            return Ok(());
        }
        if self.away {
            for p in g.alive() {
                g.leave_current_plane(io, p)?;
            }
        }
        match &self.to {
            Some(to) => {
                let planes: Vec<_> = g.defined_cards(to, ctx, steps).into_iter().map(|o| o.id).collect();
                g.planeswalk_to(io, you, &planes)
            }
            None => g.planeswalk(io, you),
        }
    }
}

impl Act for RollPlanar {
    fn rolls_planar_die(&self) -> bool {
        true
    }

    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        if !g.planechase {
            return Ok(());
        }
        if self.special {
            g.planar_rolls += 1;
        }
        g.roll_planar(io, ctx.you)?;
        Ok(())
    }
}

impl Act for Chaos {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if !g.planechase {
            return Ok(());
        }
        let only = match &self.only {
            None => None,
            Some(d) => {
                let chaotic = |id: crate::state::CardId| {
                    let rules = &g.card(id).rules;
                    rules
                        .triggers
                        .iter()
                        .any(|t| t.event == crate::rules::Event::Watched(forge_cards::TriggerType::ChaosEnsues))
                };
                let cards: Vec<_> = g.defined_cards(d, ctx, steps).into_iter().filter(|o| chaotic(o.id)).collect();
                // with nothing that has a chaos ability, nothing triggers
                if cards.is_empty() {
                    return Ok(());
                }
                Some(cards.into_iter().map(|o| g.snap(o.id)).collect())
            }
        };
        g.chaos_ensues(ctx.you, only);
        Ok(())
    }
}

impl Act for RunChaos {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        // each of them on its own: they are the abilities of different cards
        for o in g.defined_cards(&self.0, ctx, steps) {
            let chaotic = g
                .card(o.id)
                .rules
                .triggers
                .iter()
                .any(|t| t.event == crate::rules::Event::Watched(forge_cards::TriggerType::ChaosEnsues));
            if chaotic {
                let snap = g.snap(o.id);
                g.chaos_ensues_asking(ctx.you, Some(vec![snap]), true);
            }
        }
        Ok(())
    }
}
