//! What can be attached to what.

use forge_cards::CoreType;

use crate::rules::{Filter, Prop, Zone};
use crate::state::{CardId, Ctx, Game, PlayerId};

impl Filter {
    /// Whether it asks for cards in this zone.
    pub(crate) fn names_zone(&self, zone: Zone) -> bool {
        self.0.iter().flat_map(|a| &a.props).any(|(_, p)| *p == Prop::InZone(zone))
    }
}

impl Game {
    /// Whether the rules let `what` be attached to `host`; `stays` if it is already.
    ///
    /// Java: `GameEntity.cantBeAttachedMsg`.
    pub(crate) fn can_attach(&self, what: CardId, host: CardId, stays: bool) -> bool {
        self.can_attach_for(self.card(what).controller, what, host, stays)
    }

    /// Attaches something to the first permanent that can have it, its controller's if there is one, while
    /// setting up a position.
    pub fn attach_somewhere(&mut self, what: CardId) {
        let you = self.card(what).controller;
        let mut hosts = self.battlefield.clone();
        hosts.retain(|host| self.can_attach(what, *host, false));
        hosts.sort_by_key(|host| self.card(*host).controller != you);
        self.card_mut(what).attached_to = hosts.first().copied();
        self.refresh();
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
        // an Aura says so if it enchants something in a graveyard
        let there = h.zone == Zone::Battlefield || c.rules.enchant.as_ref().is_some_and(|f| f.names_zone(h.zone));
        if what == host || c.rules.is(CoreType::Creature) || !there {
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
