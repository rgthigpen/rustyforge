//! Cards in exile that haunt a creature. Java: `HauntEffect` and the triggers that `CardFactoryUtil`
//! makes of the keyword.

use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::keyword::KeywordLine;

use super::{Act, Io};
use crate::lower::{Lower, Lowered, simple};
use crate::rules::{Amount, CardRules, Defined, Effect, Op, TargetSpec, Zone};
use crate::state::{Ctx, Game, Step, Target};
use crate::turn::Stop;

/// The source is exiled from the graveyard, haunting the target.
#[derive(Debug)]
struct Haunt;

impl Act for Haunt {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = g.defined_cards(&Defined::Source, ctx, steps);
        let Some(source) = source.into_iter().find(|o| g.is_current(*o) && !g.card(o.id).token) else { return Ok(()) };
        let Some(Target::Card(haunted)) = steps.last().and_then(|s| s.targets.first()).copied() else { return Ok(()) };
        if g.card(source.id).zone == Zone::Graveyard {
            g.move_cards(io, &[source.id], Zone::Exile)?;
            g.card_mut(source.id).haunting = (g.card(source.id).zone == Zone::Exile).then_some(haunted);
        }
        Ok(())
    }
}

pub(crate) fn keyword(l: Lower<'_>, k: &KeywordLine, rules: &mut CardRules) -> Lowered<()> {
    if !l.script().types.is(CoreType::Creature) {
        // Java makes no spell of an instant or sorcery that only has this, so nobody can cast it
        return Err("keyword Haunt of a spell".to_owned());
    }
    let effect = l.sub(&k.details)?;
    let moves = "Mode$ ChangesZone | ValidCard$";
    let dies = "Origin$ Battlefield | Destination$ Graveyard";
    let haunted = format!("{moves} Creature.HauntedBy | {dies} | TriggerZones$ Exile");
    rules.triggers.push(Arc::new(l.overridden(&haunted, Arc::clone(&effect))?));
    rules.triggers.push(Arc::new(l.overridden(&format!("{moves} Card.Self | Destination$ Battlefield"), effect)?));
    let target = TargetSpec {
        filter: l.filter("Creature")?,
        zones: vec![Zone::Battlefield],
        min: Amount::Fixed(1),
        max: Amount::Fixed(1),
        at_first: None,
        unique: false,
        divide: None,
        chooser: None,
        at_random: false,
        random_number: false,
        radiance: false,
        targeting: None,
        spells: None,
        any_ability: false,
        limits: Vec::new(),
    };
    let haunt = Arc::new(Effect { target: Some(target), ..Effect::clone(&simple(Op::Act(Arc::new(Haunt)))) });
    rules.triggers.push(Arc::new(l.overridden(&format!("{moves} Card.Self | {dies}"), haunt)?));
    Ok(())
}
