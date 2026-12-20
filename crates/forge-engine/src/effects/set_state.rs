//! Turning a permanent to another face. Java: `SetStateEffect` and `Card.changeCardState`.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::Question;
use crate::events::Arrival;
use crate::faces::Looks;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Defined, Face, Filter, Op, Zone};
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
    /// Permanents to choose from instead: which, how many at least and at most, and whether the player
    /// has to.
    choices: Option<(Filter, Amount, Amount, bool)>,
    mode: Mode,
    optional: bool,
    remember: bool,
    looks: Looks,
    /// It is revealed first, and nothing else happens if its front is not like that.
    shown: Option<Option<Filter>>,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::SetState {
        return Ok(None);
    }
    // Java: `Card.changeCardState` without a mode
    let turns_down = r.peek("Mode").is_none() && r.get("NewState") == Some("FaceDown");
    let mode = match if turns_down { "TurnFaceDown" } else { r.need("Mode")? } {
        "Transform" => Mode::Transform,
        "Flip" => Mode::Flip,
        "TurnFaceUp" => Mode::Up,
        "TurnFaceDown" => Mode::Down,
        "Specialize" => Mode::Specialize,
        "Unspecialize" => Mode::Unspecialize,
        m => return Err(r.bad("Mode", m)),
    };
    let choices = match r.get("Choices") {
        None => None,
        Some(f) => {
            // only for people
            r.get("ChoiceTitle");
            let most = l.amount(r.get("Amount").unwrap_or("1"))?;
            let least = r.get("MinAmount").map_or(Ok(most.clone()), |n| l.amount(n))?;
            Some((l.filter(f)?, least, most, r.flag("Mandatory")?))
        }
    };
    let what = if choices.is_some() { Defined::Source } else { aim.who("Self")? };
    let shown = match (r.flag("RevealFirst")?, r.get("ValidNewFace")) {
        (false, None) => None,
        (true, f) => Some(f.map(|f| l.filter(f)).transpose()?),
        (false, Some(f)) => return Err(r.bad("ValidNewFace", f)),
    };
    let (optional, remember) = (r.flag("Optional")?, r.flag("RememberChanged")?);
    Ok(Some(Op::Act(Arc::new(SetState { what, choices, mode, optional, remember, looks: l.looks(r)?, shown }))))
}

impl Act for SetState {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let cards = match &self.choices {
            None => g.defined_cards(&self.what, ctx, steps),
            Some((filter, least, most, mandatory)) => {
                let count = |n| usize::try_from(g.amount(n, ctx, steps)).unwrap_or(0);
                let (least, most) = (count(least), count(most));
                if most == 0 {
                    return Ok(());
                }
                let all = g.find(Zone::Battlefield, filter, ctx).into_iter().map(|id| Target::Card(g.obj(id)));
                let all: Vec<_> = all.collect();
                let least = if *mandatory { least.min(all.len()) } else { 0 };
                let chosen = g.choose_objects(io, ctx.you, ctx.source.obj.id, &all, (least, most))?;
                chosen.into_iter().filter_map(|t| if let Target::Card(o) = t { Some(o) } else { None }).collect()
            }
        };
        for o in cards {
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
            if let Some(only) = &self.shown {
                let shown = g.as_face(o.id, Face::Original);
                g.reveal_cards(&[o.id]);
                g.note(Kind::Other, |s| s.player(ctx.you).verb("reveals").t(" ").named(o.id, &shown.rules.name));
                if only.as_ref().is_some_and(|f| !g.matches(f, &shown, ctx)) {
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
                Mode::Transform => {
                    let changed = g.transform(o.id, false);
                    g.as_they_transform(io)?;
                    changed
                }
                Mode::Flip => g.show_face(o.id, Face::Flipped),
                // an instant or sorcery can only be shown, and stays as it is
                Mode::Up => (!here || g.card(o.id).whole.is_permanent()) && g.turn_up(io, o.id, ctx.you, false)?,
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
