//! "Sacrifice it at the beginning of the next end step" and the like, the `AtEOT$` of effects that
//! make or change something for a short time.
//!
//! Java: `SpellAbilityEffect.registerDelayedTrigger`.

use std::sync::Arc;

use forge_cards::ApiType;

use crate::effects::{Act, Io};
use crate::lower::{Aim, Lower, Lowered, Reader, alternative, simple};
use crate::rules::{Amount, Base, Cmp, Condition, Defined, Effect, Event, Filter, Op, Phase, Trigger, Zone};
use crate::state::{Ctx, Game, Obj, Step, Target};
use crate::triggers::{Delayed, Starts};
use crate::turn::Stop;

/// What happens to the cards and when.
#[derive(Clone, Debug)]
pub struct AtEnd {
    trigger: Arc<Trigger>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    /// If the player who did this still controls it.
    Sacrifice,
    /// Whoever controls it.
    SacrificeByAnyone,
    Destroy,
    Move(Zone),
    /// Shuffled into its owner's library.
    Shuffle,
}

pub(crate) fn lower(l: Lower<'_>, r: &Reader<'_>) -> Lowered<Option<AtEnd>> {
    let Some(text) = r.get("AtEOT") else { return Ok(None) };
    let (yours, rest) = text.strip_prefix("Your").map_or((false, text), |rest| (true, rest));
    let (phase, name) = match (rest.strip_suffix("Combat"), rest.strip_suffix("Upkeep")) {
        (Some(name), _) => (Phase::EndCombat, name),
        (None, Some(name)) => (Phase::Upkeep, name),
        (None, None) => (Phase::End, rest),
    };
    let fate = match name {
        "Sacrifice" => Fate::Sacrifice,
        "SacrificeCtrl" => Fate::SacrificeByAnyone,
        "Destroy" => Fate::Destroy,
        "Exile" => Fate::Move(Zone::Exile),
        "Hand" => Fate::Move(Zone::Hand),
        "Library" => Fate::Shuffle,
        _ => return Err(r.bad("AtEOT", text)),
    };
    // only in a turn of the player who did this, or in any
    let player = Filter(vec![alternative(if yours { Base::You } else { Base::Player })]);
    let event = Event::Phase { phases: vec![phase], player, second_main: false, first_ever: false };
    let mut effect = Effect::new(Op::Act(Arc::new(fate)));
    if let Some(value) = r.get("AtEOTCondition") {
        effect.conditions.push(Condition { value: l.amount(value)?, cmp: Cmp::Ge, to: Amount::Fixed(1) });
    }
    let trigger = Trigger { zones: None, ..Trigger::new(event, Arc::new(effect), format!("{text} at {phase:?}")) };
    Ok(Some(AtEnd { trigger: Arc::new(trigger) }))
}

/// Java: `EndOfTurnEffect`, which does nothing else.
#[derive(Debug)]
struct Only {
    what: Defined,
    then: Option<AtEnd>,
}

pub(crate) fn effect(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::EndOfTurn {
        return Ok(None);
    }
    let then = lower(l, r)?;
    if then.is_none() {
        return Err("param EndOfTurn without AtEOT".to_owned());
    }
    Ok(Some(Op::Act(Arc::new(Only { what: aim.who("Self")?, then }))))
}

impl Act for Only {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let cards = g.defined_cards(&self.what, ctx, steps);
        if !cards.is_empty() {
            g.at_end(&self.then, &cards, ctx);
        }
        Ok(())
    }
}

/// The ability of a token to give itself up, from `AtEOTTrig$`. Java looks for `ValidPlayer$` but
/// writes `Player$`, so "your next end step" is any end step.
///
/// Java: `SpellAbilityEffect.addSelfTrigger`.
pub(crate) fn own_trigger(r: &Reader<'_>) -> Lowered<Option<Trigger>> {
    let Some(text) = r.get("AtEOTTrig") else { return Ok(None) };
    let fate = match text.strip_prefix("You_").unwrap_or(text) {
        "Sacrifice" => Own(Fate::Sacrifice),
        "Exile" => Own(Fate::Move(Zone::Exile)),
        _ => return Err(r.bad("AtEOTTrig", text)),
    };
    let anybody = Filter(vec![alternative(Base::Player)]);
    let event = Event::Phase { phases: vec![Phase::End], player: anybody, second_main: false, first_ever: false };
    Ok(Some(Trigger::new(event, simple(Op::Act(Arc::new(fate))), format!("{text} at the end step"))))
}

/// The same for the source of the ability.
#[derive(Debug)]
struct Own(Fate);

impl Act for Own {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        if g.on_battlefield(o) {
            match self.0 {
                Fate::Move(to) => drop(g.move_cards(io, &[o.id], to)?),
                _ if g.card(o.id).controller == ctx.you => g.sacrifice(io, &[o.id])?,
                _ => {}
            }
        }
        Ok(())
    }
}

impl Act for Fate {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let cards = g.defined_cards(&Defined::Recalled, ctx, &[]);
        let there = cards.iter().filter(|o| g.on_battlefield(**o)).map(|o| o.id);
        match self {
            Self::Sacrifice => {
                let own: Vec<_> = there.filter(|id| g.card(*id).controller == ctx.you).collect();
                let own = g.in_graveyard_order(io, &own);
                g.sacrifice(io, &own)?;
            }
            Self::SacrificeByAnyone => {
                let all = g.in_graveyard_order(io, &there.collect::<Vec<_>>());
                g.sacrifice(io, &all)?;
            }
            Self::Destroy => {
                let all = g.in_graveyard_order(io, &there.collect::<Vec<_>>());
                g.destroy(io, &all, true, Some(ctx.you))?;
            }
            Self::Move(to) => {
                let all: Vec<_> = there.filter(|id| *to != Zone::Exile || !g.cant_exile(*id)).collect();
                g.move_cards(io, &all, *to)?;
            }
            Self::Shuffle => {
                let all: Vec<_> = there.collect();
                let owners: Vec<_> = g.in_turn_order(g.alive(), None);
                let owns = |g: &Game, p| all.iter().any(|id| g.card(*id).owner == p);
                let owners: Vec<_> = owners.into_iter().filter(|p| owns(g, *p)).collect();
                g.move_cards(io, &all, Zone::Library)?;
                for p in owners {
                    g.shuffle(io, p);
                }
            }
        }
        Ok(())
    }
}

impl Game {
    /// Sets this up for these cards. `ctx` is that of the effect doing it.
    pub(crate) fn at_end(&mut self, what: &Option<AtEnd>, cards: &[Obj], ctx: &Ctx) {
        if let Some(what) = what {
            let recalled = cards.iter().copied().map(Target::Card).collect();
            let from = Ctx {
                recalled,
                targets: Vec::new(),
                root: None,
                item: 0,
                attempt: None,
                before_event: false,
                ..ctx.clone()
            };
            let trigger = Arc::clone(&what.trigger);
            let number = self.tick();
            self.delayed.push(Delayed { trigger, from, this_turn: false, starts: Starts::Now, number });
        }
    }
}
