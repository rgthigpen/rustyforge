//! Two cards trade their text boxes. Java: `TextBoxExchangeEffect`.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::layers::{Memory, What};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{CardRules, Defined, Duration, Op};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

#[derive(Debug)]
struct Exchange {
    what: Defined,
    duration: Duration,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::ExchangeTextBox {
        return Ok(None);
    }
    // without a duration it stays, which is not what others do
    let duration = if r.peek("Duration").is_some() { l.duration(r)? } else { Duration::Permanent };
    Ok(Some(Op::Act(Arc::new(Exchange { what: aim.who("Self")?, duration }))))
}

impl CardRules {
    /// This card with everything in the text box of another one instead of its own.
    fn with_text_of(&self, other: &Self) -> Self {
        let mut rules = Self {
            name: self.name.clone(),
            mana_cost: self.mana_cost.clone(),
            mana_value: self.mana_value,
            colors: self.colors,
            types: Arc::clone(&self.types),
            power: self.power,
            toughness: self.toughness,
            sized: self.sized,
            layout: self.layout,
            face: self.face,
            faces: self.faces.clone(),
            stickers: self.stickers.clone(),
            lights: self.lights.clone(),
            other_lights: self.other_lights.clone(),
            needs_decks: self.needs_decks.clone(),
            ..other.clone()
        };
        // what makes a basic land tap for mana is its type
        rules.activated.retain(|a| !crate::layers::is_land_mana(a));
        rules.activated.extend(self.activated.iter().filter(|a| crate::layers::is_land_mana(a)).cloned());
        rules
    }
}

impl Act for Exchange {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let cards = g.defined_cards(&self.what, ctx, steps);
        let (Some(until), [a, b, ..]) = (g.until(self.duration, ctx), &cards[..]) else { return Ok(()) };
        let text = |o: &crate::state::Obj| Arc::clone(g.card(o.id).base());
        let (of_a, of_b) = (text(a), text(b));
        let time = g.tick();
        for (o, own, other) in [(a, &of_a, &of_b), (b, &of_b, &of_a)] {
            let card = g.card(o.id);
            let memory = Memory { remembered: card.remembered.clone(), imprinted: card.imprinted.clone(), host: None };
            let what = vec![What::Copy(Arc::new(own.with_text_of(other)), memory)];
            g.alter_at(time, vec![*o], what, until.clone());
        }
        Ok(())
    }
}
