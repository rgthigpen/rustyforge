//! What can be attached to what.

use forge_cards::CoreType;

use crate::rules::{Face, Filter, Prop, Zone};
use crate::state::{CardId, Ctx, Game, PlayerId};

/// Where what this Aura enchants is: some enchant a card in a graveyard.
pub(crate) fn zone_enchanted(enchant: &Filter) -> Zone {
    let mut zones = enchant.0.iter().flat_map(|a| &a.props).filter_map(|(negated, p)| match p {
        Prop::InZone(z) if !negated => Some(*z),
        _ => None,
    });
    zones.next().unwrap_or(Zone::Battlefield)
}

impl Game {
    /// Whether the rules let `what` be attached to `host`; `stays` if it is already.
    ///
    /// Java: `GameEntity.cantBeAttachedMsg`.
    pub(crate) fn can_attach(&self, what: CardId, host: CardId, stays: bool) -> bool {
        self.can_attach_for(self.card(what).controller, what, host, stays)
    }

    /// The same for something that `you` are about to control.
    pub(crate) fn can_attach_for(&self, you: PlayerId, what: CardId, host: CardId, stays: bool) -> bool {
        self.attachable(you, what, host, stays, false)
    }

    /// The same for an equip ability, which goes by what it can target. That need not be a creature.
    ///
    /// Java: `Card.cantBeEquippedByMsg`.
    pub(crate) fn can_equip(&self, what: CardId, host: CardId) -> bool {
        self.attachable(self.card(what).controller, what, host, false, true)
    }

    fn attachable(&self, you: PlayerId, what: CardId, host: CardId, stays: bool, equips: bool) -> bool {
        let (c, h) = (self.card(what), self.card(host));
        let is = |subtype: &str| c.rules.types.has_subtype(subtype);
        let zone = c.rules.enchant.as_ref().filter(|_| is("Aura")).map_or(Zone::Battlefield, zone_enchanted);
        if what == host || c.rules.is(CoreType::Creature) || h.zone != zone {
            return false;
        }
        let enchants = || {
            let allowed = |f| self.matches(f, &self.snap(host), &Ctx { you, ..self.ctx(what) });
            c.rules.enchant.as_ref().is_some_and(allowed)
        };
        (is("Aura") || is("Equipment") || is("Fortification"))
            && (!is("Aura") || enchants())
            && (!is("Equipment") || equips || h.rules.is(CoreType::Creature))
            && !self.guarded_from_attachment(host, what, stays)
            && !self.cant_attach(what, host, stays)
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
                let c = self.card(id);
                if c.rules.types.has_subtype("Aura") && c.face != Face::Bestowed {
                    // abilities that look back still see it attached
                    fallen.push(id);
                    continue;
                }
                self.detach(id, self.snap(host));
                changed = true;
            }
            let c = self.card(id);
            let enchants = |p: PlayerId| {
                let fits = |f| self.player_matches(f, p, &self.ctx(id));
                !self.player(p).lost && c.rules.enchant.as_ref().is_some_and(fits)
            };
            let cursed = c.marks.enchants.is_some_and(enchants);
            if c.attached_to.is_none() && !cursed && c.rules.types.has_subtype("Aura") {
                fallen.push(id);
            }
        }
        (fallen, changed)
    }
}
