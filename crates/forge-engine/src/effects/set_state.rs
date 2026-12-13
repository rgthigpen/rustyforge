//! Turning a permanent to another face. Java: `SetStateEffect` and `Card.changeCardState`.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::Question;
use crate::events::Arrival;
use crate::faces::Looks;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Face, Op, Zone};
use crate::state::{Ctx, Game, Paid, Step, Target};
use crate::turn::Stop;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Transform,
    Flip,
    Up,
    Down,
    Specialize,
    Unspecialize,
}

#[derive(Debug)]
struct SetState {
    what: Defined,
    mode: Mode,
    optional: bool,
    remember: bool,
    looks: Looks,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::SetState {
        return Ok(None);
    }
    let mode = match r.need("Mode")? {
        "Transform" => Mode::Transform,
        "Flip" => Mode::Flip,
        "TurnFaceUp" => Mode::Up,
        "TurnFaceDown" => Mode::Down,
        "Specialize" => Mode::Specialize,
        "Unspecialize" => Mode::Unspecialize,
        m => return Err(r.bad("Mode", m)),
    };
    let what = aim.who("Self")?;
    let (optional, remember) = (r.flag("Optional")?, r.flag("RememberChanged")?);
    Ok(Some(Op::Act(Arc::new(SetState { what, mode, optional, remember, looks: l.looks(r)? }))))
}

impl Act for SetState {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.what, ctx, steps) {
            let specializes = matches!(self.mode, Mode::Specialize | Mode::Unspecialize);
            // in Java something that died only finds itself as the card that triggered, not as `Self`
            if specializes && self.what == Defined::Source && !g.is_current(ctx.source.obj) {
                continue;
            }
            // cards elsewhere can be turned over as well
            let anywhere = (specializes || matches!(self.mode, Mode::Up | Mode::Down)) && g.is_current(o);
            let here = g.on_battlefield(o);
            if !here && !anywhere {
                continue;
            }
            if self.mode == Mode::Transform {
                let stale = o == ctx.source.obj && g.card(o.id).transformed != ctx.source.transformed;
                if !g.can_transform(o.id, false) || stale {
                    continue;
                }
            }
            if self.optional {
                let question = Question::May(format!("Transform {}", g.name(o.id)));
                if !g.ask_yes(io, ctx.you, question, Some(ctx.source.obj.id))? {
                    return Ok(());
                }
            }
            let changed = match self.mode {
                Mode::Transform => g.transform(o.id, false),
                Mode::Flip => g.show_face(o.id, Face::Flipped),
                // an instant or sorcery can only be shown, and stays as it is
                Mode::Up => (!here || g.card(o.id).whole.is_permanent()) && g.turn_up(io, o.id, false)?,
                Mode::Down => {
                    g.set_looks(o.id, &self.looks);
                    g.turn_down(o.id)
                }
                Mode::Specialize => {
                    let color = g.chosen_mut(ctx).colors.take();
                    color.is_some_and(|c| g.specialize(o.id, c))
                }
                Mode::Unspecialize => g.unspecialize(o.id),
            };
            if changed && self.remember {
                g.remember(ctx, [Target::Card(o)]);
            }
        }
        Ok(())
    }
}

/// Brings the source back from exile with its other face up, under its owner's control.
#[derive(Debug)]
pub(crate) struct Craft;

impl Act for Craft {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let id = ctx.source.obj.id;
        // it was exiled as a cost, so it is one step on from the source
        if g.card(id).zone == Zone::Exile && g.can_transform(id, false) {
            g.arrive(io, &[id], Zone::Battlefield, Arrival { face: Some(Face::Backside), ..Arrival::default() })?;
            // Java: `Card.retainPaidList`. What was exiled for it is exiled with what it has become
            let now = g.obj(id);
            let others = ctx.paid.iter().filter(|(how, s)| *how == Paid::Exiled && s.obj.id != id && !s.token);
            for other in others.map(|(_, s)| s.obj.id).collect::<Vec<_>>() {
                if g.card(other).zone == Zone::Exile {
                    g.card_mut(other).exiled_with = Some(now);
                }
            }
        }
        Ok(())
    }
}
