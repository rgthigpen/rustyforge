//! Earthbending, and exchanging control.

use std::sync::Arc;

use forge_cards::ApiType;
use forge_cards::params::Params;

use super::{Act, Io};
use crate::decide::Question;
use crate::events::Arrival;
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader, simple};
use crate::rules::{Defined, Event, Filter, Op, Phase, Trigger, Zone};
use crate::state::{Cause, Ctx, Game, LeaveWatch, Obj, Step, Target};
use crate::turn::Stop;

/// Java: `EarthbendEffect`. The target is part of the effect and not in the script.
#[derive(Debug)]
struct Earthbend {
    /// It becomes a 0/0 creature with haste, and gets its counters.
    parts: [Op; 2],
}

/// The trigger that returns it.
#[derive(Debug)]
struct Return;

/// Java: `ControlExchangeEffect`.
#[derive(Debug)]
struct Exchange {
    with: Option<Defined>,
    targets: bool,
    never_fizzles: bool,
    optional: bool,
    remember: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    Ok(Some(Op::Act(match api {
        ApiType::Earthbend => {
            aim.mark();
            let part = |api: ApiType, line: &str| {
                let (params, _) = Params::parse(line);
                l.op(api, &Reader::new(api.name(), &params), true)
            };
            let counters = format!("CounterType$ P1P1 | CounterNum$ {}", r.get("Num").unwrap_or("1"));
            let animate = "Power$ 0 | Toughness$ 0 | Types$ Creature | Keywords$ Haste | Duration$ Permanent";
            Arc::new(Earthbend { parts: [part(ApiType::Animate, animate)?, part(ApiType::PutCounter, &counters)?] })
        }
        ApiType::ExchangeControl => {
            if aim.targets {
                aim.mark();
            }
            Arc::new(Exchange {
                with: r.get("Defined").map(|d| l.defined_with(d, aim.targets)).transpose()?,
                targets: aim.targets,
                // Java: `MagicStack.hasFizzled`
                never_fizzles: r.flag("CantFizzle")?,
                optional: r.flag("Optional")?,
                remember: r.flag("RememberExchanged")?,
            })
        }
        _ => return Ok(None),
    })))
}

impl Act for Earthbend {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let lands = g.defined_cards(&Defined::Targets, ctx, steps);
        for part in &self.parts {
            g.run(io, part, ctx, steps)?;
            g.refresh();
        }
        for land in lands {
            let trigger = Trigger::new(
                Event::Phase {
                    phases: vec![Phase::End],
                    player: Filter(Vec::new()),
                    second_main: false,
                    first_ever: false,
                },
                simple(Op::Act(Arc::new(Return))),
                "When it dies or is exiled, return it to the battlefield tapped.".to_owned(),
            );
            g.leave_watches.push(LeaveWatch { card: land, trigger: Arc::new(trigger), ctx: ctx.clone() });
        }
        g.bent(ctx.you, crate::annals::Bend::Earth);
        Ok(())
    }
}

impl Act for Return {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        // only if it has not moved again since
        let Some(o) = ctx.cause.as_ref().and_then(|c| c.moved).filter(|o| g.is_current(*o)) else { return Ok(()) };
        let how = Arrival { tapped: true, controller: Some(ctx.you), ..Arrival::default() };
        g.arrive(io, &[o.id], Zone::Battlefield, how)?;
        Ok(())
    }
}

impl Act for Exchange {
    fn never_fizzles(&self) -> bool {
        self.never_fizzles
    }

    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let targets = if self.targets { g.defined_cards(&Defined::Targets, ctx, steps) } else { Vec::new() };
        let (mut one, mut two) = (targets.first().copied(), None);
        match &self.with {
            Some(d) => {
                let cards = g.defined_cards(d, ctx, steps);
                two = cards.first().copied();
                if cards.len() > 1 && !self.targets {
                    one = Some(cards[1]);
                }
            }
            None => two = targets.get(1).copied().or(two),
        }
        let (Some(one), Some(two)) = (one, two) else { return Ok(()) };
        if !g.on_battlefield(one) || !g.on_battlefield(two) {
            return Ok(());
        }
        let question = || Question::May(format!("exchange control of {} and {}", g.name(one.id), g.name(two.id)));
        if self.optional && !g.ask_yes(io, ctx.you, question(), Some(ctx.source.obj.id))? {
            return Ok(());
        }
        let (a, b) = (g.card(one.id).controller, g.card(two.id).controller);
        if !g.can_be_controlled(two.id, a) || !g.can_be_controlled(one.id, b) {
            return Ok(());
        }
        let time = g.tick();
        let give = |g: &mut Game, o: Obj, p| g.alter_at(time, vec![o], vec![What::Control(p)], Vec::new());
        give(g, two, a);
        give(g, one, b);
        g.refresh();
        if self.remember {
            g.remember(ctx, [Target::Card(one), Target::Card(two)]);
        }
        Ok(())
    }
}

impl Game {
    /// Triggers what waited for this permanent to die or be exiled.
    pub(crate) fn watch_leaving(&mut self, old: Obj, new: Obj, to: Zone) {
        if !self.leave_watches.iter().any(|w| w.card == old) {
            return;
        }
        let (due, kept) = std::mem::take(&mut self.leave_watches).into_iter().partition(|w| w.card == old);
        self.leave_watches = kept;
        let due: Vec<LeaveWatch> = due;
        for LeaveWatch { trigger, ctx, .. } in due {
            if matches!(to, Zone::Graveyard | Zone::Exile) {
                let cause = Cause { card: self.known(old), moved: Some(new), ..Cause::default() };
                let ctx = Ctx { cause: Some(Arc::new(cause)), targets: Vec::new(), ..ctx };
                self.pending.push(crate::state::PendingTrigger { trigger, ctx, ability: None, ask_first: false });
            }
        }
    }
}
