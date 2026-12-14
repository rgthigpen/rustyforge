//! Cards in exile that haunt a creature. Java: `HauntEffect` and the triggers that `CardFactoryUtil`
//! makes of the keyword.

use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::keyword::KeywordLine;

use super::{Act, Io};
use crate::lower::{Lower, Lowered, simple};
use crate::rules::{Amount, CardRules, Effect, Op, TargetSpec, Zone};
use crate::state::{Ctx, Game, Step, Target};
use crate::turn::Stop;

/// The source is exiled from the graveyard, haunting the target.
#[derive(Debug)]
struct Haunt;

impl Act for Haunt {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj;
        let Some(Target::Card(haunted)) = steps.last().and_then(|s| s.targets.first()).copied() else { return Ok(()) };
        let card = g.card(source.id);
        // for Java it is still the same card if it has returned from the graveyard to the battlefield
        // (`GameAction.changeZone` only copies what goes anywhere else), and is exiled from there
        let there = match card.zone {
            Zone::Graveyard => card.stay == source.stay || card.stay == source.stay + 1,
            Zone::Battlefield => card.stay == source.stay + 2,
            _ => false,
        };
        if there && !card.token {
            g.move_cards(io, &[source.id], Zone::Exile)?;
            g.card_mut(source.id).haunting = (g.card(source.id).zone == Zone::Exile).then_some(haunted);
        }
        Ok(())
    }
}

pub(crate) fn keyword(l: Lower<'_>, k: &KeywordLine, rules: &mut CardRules) -> Lowered<()> {
    let effect = l.sub(&k.details)?;
    let creature = l.script().types.is(CoreType::Creature);
    let moves = "Mode$ ChangesZone | ValidCard$";
    // as Java has it, with a word that should have been replaced
    let text = "TriggerDescription$ When CARDNAME enters or the creature it haunts dies, ABILITY";
    let dies = "Origin$ Battlefield | Destination$ Graveyard";
    let haunted = format!("{moves} Creature.HauntedBy | {dies} | TriggerZones$ Exile | {text}");
    rules.triggers.push(Arc::new(l.overridden(&haunted, Arc::clone(&effect))?));
    if creature {
        rules
            .triggers
            .push(Arc::new(l.overridden(&format!("{moves} Card.Self | Destination$ Battlefield | {text}"), effect)?));
    } else {
        // an instant or sorcery does the same as a spell
        rules.spell = Some(effect);
    }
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
    let gone = if creature { dies } else { "Origin$ Stack | Fizzle$ False | Destination$ Graveyard" };
    rules
        .triggers
        .push(Arc::new(l.overridden(&format!("{moves} Card.Self | {gone} | TriggerDescription$ Haunt"), haunt)?));
    Ok(())
}
