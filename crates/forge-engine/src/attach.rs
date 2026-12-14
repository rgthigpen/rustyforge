//! What can be attached to what.

use std::sync::Arc;

use forge_cards::CoreType;

use crate::effects::effect_rules;
use crate::lasting::Until;
use crate::layers::What;
use crate::rules::{Face, Filter, Kw, Prop, Zone};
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
        self.can_attach_for(self.card(what).controller, what, None, host, stays)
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

    /// The same for something that `you` are about to control, showing this face if not the one it shows.
    pub(crate) fn can_attach_for(
        &self,
        you: PlayerId,
        what: CardId,
        face: Option<Face>,
        host: CardId,
        stays: bool,
    ) -> bool {
        self.attachable(you, (what, face), host, stays, false)
    }

    /// The same for an equip ability, which goes by what it can target. That need not be a creature.
    ///
    /// Java: `Card.cantBeEquippedByMsg`.
    pub(crate) fn can_equip(&self, what: CardId, host: CardId) -> bool {
        self.attachable(self.card(what).controller, (what, None), host, false, true)
    }

    fn attachable(
        &self,
        you: PlayerId,
        (what, face): (CardId, Option<Face>),
        host: CardId,
        stays: bool,
        equips: bool,
    ) -> bool {
        let h = self.card(host);
        let rules =
            face.map_or_else(|| Arc::clone(&self.card(what).rules), |f| Arc::clone(&self.as_face(what, f).rules));
        let is = |subtype: &str| rules.types.has_subtype(subtype);
        // an Aura says so if it enchants something in a graveyard
        let there = h.zone == Zone::Battlefield || rules.enchant.as_ref().is_some_and(|f| f.names_zone(h.zone));
        if what == host || rules.is(CoreType::Creature) && !self.has(what, Kw::Reconfigure) || !there {
            return false;
        }
        let enchants = || {
            let allowed = |f| self.matches(f, &self.snap(host), &Ctx { you, ..self.ctx(what) });
            rules.enchant.as_ref().is_some_and(allowed)
        };
        (is("Aura") || is("Equipment") || is("Fortification"))
            && (!is("Aura") || enchants())
            && (!is("Equipment") || equips || h.rules.is(CoreType::Creature))
            && !self.guarded_from_attachment(host, what, stays)
            && !self.cant_attach(what, host, stays)
            && (!is("Fortification") || h.rules.is(CoreType::Land) && !rules.is(CoreType::Land))
    }

    /// Whether an Aura with this face could enchant a player. Java: `GameEntity.canBeAttached`.
    pub(crate) fn can_enchant(&self, you: PlayerId, what: CardId, face: Option<Face>, p: PlayerId) -> bool {
        let rules =
            face.map_or_else(|| Arc::clone(&self.card(what).rules), |f| Arc::clone(&self.as_face(what, f).rules));
        let fits = |f| self.player_matches(f, p, &Ctx { you, ..self.ctx(what) });
        let creature = rules.is(CoreType::Creature);
        !creature
            && !self.player(p).lost
            && !self.is_safe_from(p, you)
            && !self.guarded_player(p, &self.snap(what))
            && rules.enchant.as_ref().is_some_and(fits)
    }

    /// Moves an Aura to a player. Java: `Card.attachToEntity`.
    pub(crate) fn attach_to_player(&mut self, id: CardId, p: PlayerId) {
        if !self.can_enchant(self.card(id).controller, id, None, p) || self.card(id).marks.enchants == Some(p) {
            return;
        }
        self.unattach(id);
        let time = self.tick();
        let card = self.card_mut(id);
        (card.marks.enchants, card.timestamp) = (Some(p), time);
        self.refresh();
    }

    /// This has just been attached to something by `you`, in whatever way. With reconfigure it is no creature
    /// until it comes off again. Java: `Card.attachToEntity`.
    pub(crate) fn reconfigured(&mut self, id: CardId, you: PlayerId) {
        let Some(host) = self.card(id).attached_to.filter(|_| self.has(id, Kw::Reconfigure)) else { return };
        let Some(change) = self.card(id).whole.no_creature.clone() else { return };
        let o = self.obj(id);
        let until = vec![Until::Leaves(o), Until::Unattached(o, host)];
        let source = self.snap(id);
        self.add_effect(Arc::new(effect_rules("Reconfigure Effect".to_owned())), you, &source, until.clone());
        self.alter(vec![o], vec![What::Types(change)], until);
    }

    /// State-based actions for everything that is attached. Returns the Auras that have to go to
    /// the graveyard, and whether anything came loose.
    ///
    /// Java: `GameAction.stateBasedAction704_attach` and the cleanup of Auras after it.
    pub(crate) fn loose_attachments(&mut self) -> (Vec<CardId>, bool) {
        let (mut fallen, mut changed) = (Vec::new(), false);
        for id in self.battlefield.clone() {
            if let Some(host) = self.card(id).attached_to
                // whatever becomes a creature comes off, reconfigure or not
                && (self.card(id).rules.is(CoreType::Creature) || !self.can_attach(id, host, true))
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
            // the same on a player, as a Curse that turns into a creature
            let c = self.card(id);
            let off = |p| c.rules.is(CoreType::Creature) || !self.can_enchant(c.controller, id, None, p);
            if c.marks.enchants.is_some_and(off) && !c.rules.types.has_subtype("Aura") {
                self.card_mut(id).marks.enchants = None;
                changed = true;
            }
            let c = self.card(id);
            // what has become something else does not enchant anybody
            if c.marks.enchants.is_some() && (c.rules.is(CoreType::Creature) || !c.rules.types.has_subtype("Aura")) {
                self.card_mut(id).marks.enchants = None;
                changed = true;
            }
            let c = self.card(id);
            let cursed = c.marks.enchants.is_some_and(|p| self.can_enchant(c.controller, id, None, p));
            if c.attached_to.is_none() && !cursed && c.rules.types.has_subtype("Aura") {
                fallen.push(id);
            }
        }
        (fallen, changed)
    }
}
