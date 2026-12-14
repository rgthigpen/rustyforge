//! Cards that are thrown onto the battlefield: Chaos Orb and Falling Star.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Op, Zone};
use crate::state::{CardId, Ctx, Game, Snap, Step, Target};
use crate::turn::Stop;

/// Who draws random numbers for this in Java.
const BY: &str = "FlipOntoBattlefieldEffect";

/// Java: `FlipOntoBattlefieldEffect`, as it is where nobody knows how the cards lie.
#[derive(Debug)]
struct FlipOnto;

pub(super) fn lower(_: Lower<'_>, api: ApiType, r: &Reader<'_>, _: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::FlipOntoBattlefield {
        return Ok(None);
    }
    r.get("AllowRandom");
    Ok(Some(Op::Act(Arc::new(FlipOnto))))
}

fn shares_type(a: &Snap, b: &Snap) -> bool {
    a.types().core.iter().any(|t| b.types().is(*t))
}

impl Game {
    /// Java: `getNeighboringCard`. The next one of its kind, on the left or the right.
    fn neighbor(&self, at: CardId, left: bool) -> CardId {
        let card = self.snap(at);
        let is = |t| card.types().is(t);
        let other = |s: &Snap| {
            // Java asks whether the chosen card is an enchantment, not whether the other one is
            let enchantment = is(CoreType::Enchantment) && !card.types().has_subtype("Aura");
            if s.attached_to.is_some_and(|h| h == card.obj.id) {
                true
            } else if is(CoreType::Creature) {
                s.types().is(CoreType::Creature)
            } else if is(CoreType::Planeswalker) || is(CoreType::Artifact) || enchantment {
                s.types().is(CoreType::Planeswalker) || s.types().is(CoreType::Artifact) || enchantment
            } else if is(CoreType::Land) {
                s.types().is(CoreType::Land)
            } else if let Some(host) = card.attached_to {
                s.attached_to == Some(host)
            } else if let Some(player) = self.card(at).marks.enchants {
                self.card(s.obj.id).marks.enchants == Some(player)
            } else {
                shares_type(s, &card)
            }
        };
        let row =
            self.cards_in(Zone::Battlefield).into_iter().filter(|id| self.card(*id).controller == card.controller);
        let row: Vec<_> = row.filter(|id| other(&self.snap(*id))).collect();
        let attached: Vec<_> = row.iter().copied().filter(|id| self.card(*id).attached_to == Some(at)).collect();
        if !attached.is_empty() && left && self.roll_float(BY) <= 0.5 {
            return self.random_one(BY, &attached).unwrap_or(at);
        }
        let Some(place) = row.iter().position(|id| *id == at) else { return at };
        let next = if left { place.checked_sub(1) } else { Some(place + 1) };
        next.and_then(|i| row.get(i)).copied().unwrap_or(at)
    }
}

impl Act for FlipOnto {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let all: Vec<_> = g.cards_in(Zone::Battlefield).into_iter().map(|id| Target::Card(g.obj(id))).collect();
        let chosen = g.choose_objects(io, ctx.you, ctx.source.obj.id, &all, (1, 1))?;
        let Some(Target::Card(at)) = chosen.first().copied() else { return Ok(()) };
        let there = g.snap(at.id);
        let side: Vec<_> =
            g.cards_in(Zone::Battlefield).into_iter().filter(|id| g.card(*id).controller == there.controller).collect();
        let row = side.iter().filter(|id| shares_type(&g.snap(**id), &there)).count();
        let hits_one = (0.45f32 + 0.07 * row as f32).min(1.0);
        let mut near = vec![at.id];
        for left in [true, false] {
            let next = g.neighbor(at.id, left);
            if !near.contains(&next) {
                near.push(next);
            }
        }
        let flipped = g.roll_float(BY) <= 0.85;
        let times = if flipped { g.roll(BY, 2) + 1 } else { 0 };
        ctx.set("TimesFlipped", times as i32);
        if !flipped {
            g.say(|g| format!("{} does not turn over", g.name(ctx.source.obj.id)));
            return Ok(());
        }
        let outcome = g.roll_float(BY);
        let wanted = match outcome {
            // only with a board that knows where cards meet
            o if o <= 0.0 => 3 + g.roll(BY, 2),
            o if o <= 0.2 => 2,
            o if o <= hits_one => 1,
            _ => 0,
        };
        let mut hit = Vec::new();
        if wanted == 1 {
            hit.extend(g.random_one(BY, &near));
        } else if wanted > 1 {
            hit.push(at.id);
            for id in near.into_iter().chain(side) {
                if hit.len() < wanted && !hit.contains(&id) {
                    hit.push(id);
                }
            }
        }
        let names: Vec<_> = hit.iter().map(|id| g.name(*id).to_owned()).collect();
        g.say(|g| {
            format!(
                "{} lands on {}",
                g.name(ctx.source.obj.id),
                if names.is_empty() { "nothing".to_owned() } else { names.join(", ") }
            )
        });
        let hit: Vec<_> = hit.into_iter().map(|id| Target::Card(g.obj(id))).collect();
        g.remember(ctx, hit);
        Ok(())
    }
}
