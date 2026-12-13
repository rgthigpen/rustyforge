//! "Sacrifice it at the beginning of the next end step" and the like, the `AtEOT$` of effects that
//! make or change something for a short time.
//!
//! Java: `SpellAbilityEffect.registerDelayedTrigger`.

use std::sync::Arc;

use crate::effects::{Act, Io};
use crate::lower::{Lowered, Reader, alternative, simple};
use crate::rules::{Base, Event, Filter, Op, Phase, Trigger, Zone};
use crate::state::{Cause, Ctx, Game, Obj, PendingTrigger, PlayerId, Step};
use crate::turn::Stop;

/// What happens to the cards and when.
#[derive(Clone, Debug)]
pub struct AtEnd {
    phase: Phase,
    /// Only in a turn of the player who did this.
    yours: bool,
    trigger: Arc<Trigger>,
}

/// An [`AtEnd`] that waits for its time.
#[derive(Clone, Debug)]
pub struct Waiting {
    what: AtEnd,
    ctx: Ctx,
}

impl Waiting {
    pub(crate) fn by(&self) -> PlayerId {
        self.ctx.you
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    /// If the player who did this still controls it.
    Sacrifice,
    /// Whoever controls it.
    SacrificeByAnyone,
    Destroy,
    Move(Zone),
}

pub(crate) fn lower(r: &Reader<'_>) -> Lowered<Option<AtEnd>> {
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
        _ => return Err(r.bad("AtEOT", text)),
    };
    let trigger = Trigger {
        // it waits outside of any card, so this is never looked at
        event: Event::Phase { phase, player: Filter(Vec::new()) },
        effect: simple(Op::Act(Arc::new(fate))),
        optional: false,
        conditions: Vec::new(),
        per_turn: None,
        text: format!("{text} at {phase:?}"),
    };
    Ok(Some(AtEnd { phase, yours, trigger: Arc::new(trigger) }))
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
    Ok(Some(Trigger {
        event: Event::Phase { phase: Phase::End, player: anybody() },
        effect: simple(Op::Act(Arc::new(fate))),
        optional: false,
        conditions: Vec::new(),
        per_turn: None,
        text: format!("{text} at the end step"),
    }))
}

fn anybody() -> Filter {
    Filter(vec![alternative(Base::Player)])
}

/// The same for the source of the ability.
#[derive(Debug)]
struct Own(Fate);

impl Act for Own {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        if g.on_battlefield(o) {
            match self.0 {
                Fate::Move(to) => drop(g.move_cards(&[o.id], to)),
                _ if g.card(o.id).controller == ctx.you => g.sacrifice(&[o.id]),
                _ => {}
            }
        }
        Ok(())
    }
}

impl Act for Fate {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let cards = ctx.cause.as_ref().map_or(&[][..], |c| &c.remembered);
        let there = cards.iter().filter(|o| g.on_battlefield(**o)).map(|o| o.id);
        match self {
            Self::Sacrifice => {
                let own: Vec<_> = there.filter(|id| g.card(*id).controller == ctx.you).collect();
                let own = g.in_graveyard_order(io, &own);
                g.sacrifice(&own);
            }
            Self::SacrificeByAnyone => {
                let all = g.in_graveyard_order(io, &there.collect::<Vec<_>>());
                g.sacrifice(&all);
            }
            Self::Destroy => {
                let all = g.in_graveyard_order(io, &there.collect::<Vec<_>>());
                g.destroy(&all);
            }
            Self::Move(to) => {
                let all: Vec<_> = there.collect();
                g.move_cards(&all, *to);
            }
        }
        Ok(())
    }
}

impl Game {
    /// Sets this up for these cards. `ctx` is that of the effect doing it.
    pub(crate) fn at_end(&mut self, what: &Option<AtEnd>, cards: &[Obj], ctx: &Ctx) {
        if let Some(what) = what {
            let cause = Cause { remembered: cards.to_vec(), ..Cause::default() };
            let ctx = Ctx { cause: Some(Arc::new(cause)), targets: Vec::new(), root: None, item: 0, ..ctx.clone() };
            self.waiting.push(Waiting { what: what.clone(), ctx });
        }
    }

    /// Triggers what was waiting for this phase of this player.
    pub(crate) fn end_waiting(&mut self, phase: Phase, player: PlayerId) {
        let now = |w: &Waiting| w.what.phase == phase && (!w.what.yours || w.ctx.you == player);
        let (over, kept) = std::mem::take(&mut self.waiting).into_iter().partition(now);
        self.waiting = kept;
        for Waiting { what, ctx } in over {
            self.pending.push(PendingTrigger { trigger: what.trigger, ctx, ask_first: false });
        }
    }
}
