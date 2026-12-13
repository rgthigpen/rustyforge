//! Protection for a while, often from something chosen then.

use std::sync::Arc;

use forge_cards::ApiType;
use forge_cards::mana::Colors;

use super::pump::On;
use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{AbilityChange, Defined, Duration, Op, Zone};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// In the order of [`forge_cards::mana::Colors`].
pub(super) const COLORS: [&str; 5] = ["white", "blue", "black", "red", "green"];

/// Java: `ProtectEffect` and `ProtectAllEffect`.
#[derive(Debug)]
struct Protect {
    on: On,
    gain: Vec<(String, Arc<AbilityChange>)>,
    /// Only one of them.
    choice: bool,
    /// Those of the colors that the targets have.
    targeted: bool,
    /// Those of the colours that were chosen before.
    chosen: bool,
    /// The controller of the first creature chooses.
    theirs: bool,
    duration: Duration,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let on = match api {
        ApiType::Protection => On::These(aim.targets_first("Self")?),
        ApiType::ProtectionAll => On::All(None, l.filter(r.need("ValidCards")?)?),
        _ => return Ok(None),
    };
    let gains = r.need("Gains")?;
    if gains == "TargetedCardColor" {
        aim.mark();
    }
    let choice = gains == "Choice";
    let list = if choice { r.need("Choices")? } else { gains };
    let names = list.split(',').flat_map(|name| match name {
        "AnyColor" | "TargetedCardColor" | "ChosenColor" => COLORS.to_vec(),
        "CardType" => forge_cards::CoreType::ALL.iter().map(|t| t.name()).collect(),
        name => vec![name],
    });
    let each = |name: &str| {
        // Java only asks whether it is a card type for single cards
        let card_type = api == ApiType::Protection && forge_cards::CoreType::from_script(name).is_some();
        let keyword = if card_type { format!("Protection:{name}") } else { format!("Protection from {name}") };
        let gain = l.granted(&keyword)?.gain;
        Ok((name.to_owned(), Arc::new(AbilityChange { gain, ..AbilityChange::default() })))
    };
    Ok(Some(Op::Act(Arc::new(Protect {
        on,
        gain: names.map(each).collect::<Lowered<_>>()?,
        choice,
        targeted: gains == "TargetedCardColor",
        chosen: gains == "ChosenColor",
        theirs: match r.get("Choser") {
            None => false,
            Some("Controller") if api == ApiType::Protection => true,
            Some(c) => return Err(r.bad("Choser", c)),
        },
        duration: l.duration(r)?,
    }))))
}

impl Act for Protect {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut cards = self.on.cards(&[Zone::Battlefield], g, ctx, steps);
        let mut gain: Vec<_> = self.gain.iter().map(|(_, g)| Arc::clone(g)).collect();
        if self.chosen {
            let colors = g.chosen(ctx).colors.unwrap_or_default();
            let of = |i: &usize| colors.0 & 1 << i != 0;
            gain = (0..gain.len()).filter(of).map(|i| Arc::clone(&gain[i])).collect();
        }
        if self.choice {
            let first = cards.first().filter(|_| self.theirs);
            let chooser = first.map_or(ctx.you, |o| g.card(o.id).controller);
            let choices = self.gain.iter().map(|(name, _)| Choice::Text(name.clone())).collect();
            let picked = g.ask(io, chooser, Question::Protection, Some(ctx.source.obj.id), choices, 1, 1)?;
            gain = picked.into_iter().map(|i| gain[i].clone()).collect();
        }
        if self.targeted {
            let targets = g.as_they_were(&Defined::AllTargets, ctx, steps);
            let colors = targets.iter().fold(Colors::NONE, |all, c| all.union(c.rules.colors));
            let has = |name: &str| Colors::from_name(name).is_some_and(|c| colors.intersects(c));
            gain = self.gain.iter().filter(|(name, _)| has(name)).map(|(_, g)| Arc::clone(g)).collect();
        }
        cards.retain(|o| g.on_battlefield(*o));
        if let Some(until) = g.until(self.duration, ctx) {
            g.alter(cards, gain.into_iter().map(What::Abilities).collect(), until);
        }
        Ok(())
    }
}
