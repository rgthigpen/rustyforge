//! What becomes of a spell when it is done or countered.
//!
//! Flashback, buyback, Adventures and the like are replacement effects of the spell itself. They take
//! their turn with those of other cards, and whoever controls the spell chooses which comes first.
//! Java: the replacement effects with `ValidStackSa$`, such as `CardFactoryUtil.setupAdventureAbility`.

use std::sync::Arc;

use crate::effects::{Act, Io};
use crate::events::Arrival;
use crate::lower::simple;
use crate::replace::{Occasion, Replacement};
use crate::rules::{Alt, Op, Zone};
use crate::state::{CardId, Ctx, Game, Step};
use crate::turn::Stop;

#[derive(Clone, Copy, Debug)]
enum Exit {
    Exile,
    Adventure,
    Omen,
    Buyback,
    Rebound,
}

impl Act for Exit {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        if !g.is_current(o) || g.card(o.id).zone != Zone::Stack {
            return Ok(());
        }
        let (owner, controller) = (g.card(o.id).owner, g.card(o.id).controller);
        match self {
            Self::Exile => drop(g.move_cards(io, &[o.id], Zone::Exile)?),
            Self::Adventure => {
                g.move_cards(io, &[o.id], Zone::Exile)?;
                if g.card(o.id).zone == Zone::Exile {
                    g.card_mut(o.id).adventurer = Some(controller);
                }
            }
            Self::Omen => {
                g.move_cards(io, &[o.id], Zone::Library)?;
                g.shuffle(io, owner);
            }
            Self::Buyback => drop(g.move_cards(io, &[o.id], Zone::Hand)?),
            Self::Rebound => g.rebound(io, o.id, controller)?,
        }
        Ok(())
    }
}

impl Exit {
    /// Instead of going to one zone, or to any but exile.
    fn instead_of(self, to: Option<Zone>, text: &str) -> Arc<Replacement> {
        let on = Occasion::Moved {
            card: None,
            was: None,
            from: Some(vec![Zone::Stack]),
            to: to.map(|z| vec![z]),
            not_to: (to.is_none() && !matches!(self, Self::Omen)).then(|| vec![Zone::Exile]),
            fizzled: None,
            discarded: None,
            cycled: None,
            by: None,
        };
        let effect = Some(simple(Op::Act(Arc::new(self))));
        Arc::new(Replacement { effect, ..Replacement::new(on, text.to_owned()) })
    }
}

impl Game {
    /// Puts a spell where it goes when it is done or countered, which `failed` says, unless something
    /// else happens to it instead.
    pub(crate) fn leave_stack(
        &mut self,
        io: Io<'_, '_>,
        id: CardId,
        to: Zone,
        failed: bool,
        how: &Arrival,
    ) -> Result<(), Stop> {
        self.offer_exits(id, failed);
        self.move_cards_with(io, &[id], to, &Arrival { with_spell: true, ..how.clone() })?;
        self.exits.clear();
        Ok(())
    }

    /// Until something clears them.
    pub(crate) fn offer_exits(&mut self, id: CardId, failed: bool) {
        let exits = self.exits_of(id, failed);
        self.exits.extend(exits.into_iter().map(|r| (id, r)));
    }

    fn exits_of(&self, id: CardId, failed: bool) -> Vec<Arc<Replacement>> {
        let card = self.card(id);
        let (rules, alt) = (&card.rules, card.cast.and_then(|c| c.alt));
        let grave = Some(Zone::Graveyard);
        let mut out = Vec::new();
        // Java: `PlayEffect.addReplaceGraveyardEffect`
        if card.exile_after {
            let text = "If that card would be put into your graveyard this turn, exile it instead.";
            out.push(Exit::Exile.instead_of(grave, text));
        }
        // together with another cost
        let jumps = card.cast.is_some_and(|c| !c.copied && c.from == Zone::Graveyard && c.way.permit.is_none())
            && alt != Some(Alt::Retrace)
            && rules.ways.iter().any(|w| w.alt == Alt::JumpStart);
        match alt {
            Some(alt @ (Alt::BeamMeUp | Alt::Flashback | Alt::Harmonize | Alt::JumpStart)) => {
                out.push(Exit::Exile.instead_of(None, &format!("{alt:?}")));
            }
            _ if jumps => out.push(Exit::Exile.instead_of(None, "Jump-start")),
            _ => {}
        }
        if rules.aftermath {
            let name = if rules.types.has_subtype("Vengeance") { "Vengeance" } else { "Aftermath" };
            out.push(Exit::Exile.instead_of(None, name));
        }
        if failed {
            return out;
        }
        if rules.types.has_subtype("Adventure") {
            out.push(Exit::Adventure.instead_of(None, "Adventure"));
        }
        if rules.types.has_subtype("Omen") {
            out.push(Exit::Omen.instead_of(None, "Omen"));
        }
        if alt == Some(Alt::Buyback) {
            out.push(Exit::Buyback.instead_of(grave, "Buyback"));
        }
        if rules.rebound
            && card.cast.is_some_and(|c| !c.copied && c.from == Zone::Hand)
            && card.owner == card.controller
        {
            out.push(Exit::Rebound.instead_of(grave, "Rebound"));
        }
        out
    }
}
