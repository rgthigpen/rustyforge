//! Sacrificing certain permanents, and things that are only there until the end of turn or combat.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::lower::{Aim, Lower, Lowered, Reader, simple};
use crate::rules::{Defined, Event, Filter, Op, Phase, Trigger, Zone};
use crate::state::{Ctx, Game, Step, Target};
use crate::triggers::Delayed;
use crate::turn::Stop;

/// Java: `SacrificeAllEffect`.
#[derive(Debug)]
struct SacrificeAll {
    what: Which,
    /// Only those that these players control.
    whose: Option<Defined>,
}

#[derive(Debug)]
enum Which {
    Defined(Defined),
    Matching(Option<Filter>),
}

/// An effect after which something happens to the same cards when a phase begins. Java:
/// `SpellAbilityEffect.registerDelayedTrigger`.
#[derive(Debug)]
struct ThenLater {
    first: Op,
    cards: Defined,
    trigger: Arc<Trigger>,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::SacrificeAll {
        return Ok(None);
    }
    if aim.targets {
        return Err("param SacrificeAll ValidTgts".to_owned());
    }
    let what = match r.get("Defined") {
        Some(d) => Which::Defined(l.defined(d)?),
        None => Which::Matching(r.get("ValidCards").map(|f| l.filter(f)).transpose()?),
    };
    let whose = r.get("Controller").map(|d| l.defined(d)).transpose()?;
    Ok(Some(Op::Act(Arc::new(SacrificeAll { what, whose }))))
}

/// `AtEOT$ Sacrifice`, `Destroy`, `Exile`, with `Your` before and `Combat` or `Upkeep` after it.
pub(crate) fn then_later(l: Lower<'_>, first: Op, cards: Defined, when: &str, desc: Option<&str>) -> Lowered<Op> {
    let (your, what) = when.strip_prefix("Your").map_or((false, when), |w| (true, w));
    let (phase, what) = match (what.strip_suffix("Combat"), what.strip_suffix("Upkeep")) {
        (Some(what), _) => (Phase::EndCombat, what),
        (_, Some(what)) => (Phase::Upkeep, what),
        _ => (Phase::End, what),
    };
    let them = Defined::Recalled;
    let effect = match what {
        "Sacrifice" | "SacrificeCtrl" => {
            let whose = (what == "Sacrifice").then_some(Defined::You);
            Op::Act(Arc::new(SacrificeAll { what: Which::Defined(them), whose }))
        }
        "Destroy" => Op::Destroy { what: them, regenerate: true },
        "Exile" => {
            let text = "Origin$ Battlefield | Destination$ Exile | Defined$ DelayTriggerRememberedLKI";
            l.recalling().scripted(ApiType::ChangeZone, text)?.op.clone()
        }
        _ => return Err(format!("value AtEOT$ {when}")),
    };
    let event = Event::Phase {
        phases: vec![phase],
        player: l.filter(if your { "You" } else { "Player" })?,
        second_main: false,
    };
    let text = desc.map_or_else(|| format!("{what} it at the beginning of the next {phase:?} step."), str::to_owned);
    let trigger = Arc::new(Trigger { zones: None, ..Trigger::new(event, simple(effect), text) });
    Ok(Op::Act(Arc::new(ThenLater { first, cards, trigger })))
}

impl Act for SacrificeAll {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut cards = match &self.what {
            Which::Defined(d) => {
                let cards = g.defined_cards(d, ctx, steps).into_iter();
                cards.filter(|o| g.on_battlefield(*o)).map(|o| o.id).collect()
            }
            Which::Matching(Some(f)) => g.find(Zone::Battlefield, f, ctx),
            Which::Matching(None) => g.battlefield.clone(),
        };
        if let Some(whose) = &self.whose {
            let players = g.defined_players(whose, ctx, steps);
            cards.retain(|id| players.contains(&g.card(*id).controller));
        }
        cards.retain(|id| !g.cant_sacrifice(*id));
        let cards = g.in_graveyard_order(io, &cards);
        g.sacrifice(io, &cards)
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Act for ThenLater {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let cards: Vec<_> = g.defined_cards(&self.cards, ctx, steps).into_iter().map(Target::Card).collect();
        g.run(io, &self.first, ctx, steps)?;
        if !cards.is_empty() {
            let from =
                Ctx { x: 0, recalled: cards, targets: Vec::new(), attempt: None, before_event: false, ..ctx.clone() };
            let trigger = Arc::clone(&self.trigger);
            g.delayed.push(Delayed { trigger, from, this_turn: false, next_turn: false });
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        false
    }
}
