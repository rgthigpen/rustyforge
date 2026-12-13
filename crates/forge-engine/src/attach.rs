//! What can be attached to what.

use forge_cards::CoreType;

use crate::rules::Zone;
use crate::state::{CardId, Game};

impl Game {
    /// Whether the rules let `what` be attached to `host`; `stays` if it is already.
    ///
    /// Java: `GameEntity.cantBeAttachedMsg`.
    pub(crate) fn can_attach(&self, what: CardId, host: CardId, stays: bool) -> bool {
        let (c, h) = (self.card(what), self.card(host));
        let is = |subtype: &str| c.rules.types.has_subtype(subtype);
        if what == host || c.rules.is(CoreType::Creature) || h.zone != Zone::Battlefield {
            return false;
        }
        let enchants = || {
            let allowed = |f| self.matches(f, &self.snap(host), &self.ctx(what));
            c.rules.enchant.as_ref().is_some_and(allowed)
        };
        (is("Aura") || is("Equipment") || is("Fortification"))
            && (!is("Aura") || enchants())
            && (!is("Equipment") || h.rules.is(CoreType::Creature))
            && !self.guarded_from_attachment(host, what, stays)
            && (!is("Fortification") || h.rules.is(CoreType::Land) && !c.rules.is(CoreType::Land))
    }

    /// State-based actions for everything that is attached. Returns the Auras that have to go to
    /// the graveyard, and whether anything came loose.
    ///
    /// Java: `GameAction.stateBasedAction704_attach` and the cleanup of Auras after it.
    pub(crate) fn loose_attachments(&mut self) -> (Vec<CardId>, bool) {
        let (mut fallen, mut changed) = (Vec::new(), false);
        for id in self.battlefield.clone() {
            if let Some(host) = self.card(id).attached_to
                && !self.can_attach(id, host, true)
            {
                self.card_mut(id).attached_to = None;
                changed = true;
            }
            let c = self.card(id);
            if c.attached_to.is_none() && c.rules.types.has_subtype("Aura") {
                fallen.push(id);
            }
        }
        (fallen, changed)
    }
}
