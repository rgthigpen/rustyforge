//! What a player can be or have, such as the monarch, and the objects in the command zone that stand
//! for it. Their abilities are the ones Java gives them in `Player.createMonarchEffect` and the like.

use std::sync::{Arc, OnceLock};

use forge_cards::Supertype;
use forge_cards::compile::compile;
use forge_cards::script::RawCard;
use forge_cards::types::TypeLists;

use crate::effects::{Act, named};
use crate::lower::{Lower, simple};
use crate::rules::{CardRules, Deed, Kw, Op, Zone};
use crate::state::{CardId, Game, PendingTrigger, PlayerId};

const MONARCH: &str = "Name:The Monarch
T:Mode$ Phase | Phase$ End of Turn | TriggerZones$ Command | ValidPlayer$ You | Execute$ Draw \
| TriggerDescription$ At the beginning of your end step, draw a card.
SVar:Draw:DB$ Draw | Defined$ You
T:Mode$ DamageDone | ValidSource$ Creature | ValidTarget$ You | CombatDamage$ True | TriggerZones$ Command \
| Execute$ Usurp | TriggerDescription$ Whenever a creature deals combat damage to you, its controller becomes the monarch.
SVar:Usurp:DB$ BecomeMonarch | Defined$ TriggeredSourceController";

/// The abilities the Ring gains with each level. The first level is a rule about its bearer.
const RING: [&str; 4] = [
    "Name:The Ring",
    "T:Mode$ Attacks | ValidCard$ Card.YouCtrl+IsRingbearer | TriggerZones$ Command | Execute$ Draw \
| TriggerDescription$ Whenever your ring-bearer attacks, draw a card, then discard a card.
SVar:Draw:DB$ Draw | Defined$ You | NumCards$ 1 | SubAbility$ Discard
SVar:Discard:DB$ Discard | Defined$ You | NumCards$ 1 | Mode$ TgtChoose",
    "",
    "T:Mode$ DamageDone | ValidSource$ Card.YouCtrl+IsRingbearer | ValidTarget$ Player | CombatDamage$ True \
| TriggerZones$ Command | Execute$ Lose | TriggerDescription$ Whenever your Ring-bearer deals combat damage to a \
player, each opponent loses 3 life.
SVar:Lose:DB$ LoseLife | Defined$ Opponent | LifeAmount$ 3",
];

/// What the Ring gains third. Its effect is in `effects/named.rs`.
const BLOCKED: &str = "Mode$ Blocks | ValidCard$ Creature | ValidBlocked$ Card.YouCtrl+IsRingbearer \
| TriggerZones$ Command | TriggerDescription$ Whenever your Ring-bearer becomes blocked a creature, that creature's \
controller sacrifices it at the end of combat.";

const BLESSING: &str = "Name:City's Blessing";

/// What lasts for a player as long as they are in the game.
#[derive(Clone, Debug, Default)]
pub struct Standing {
    /// How often the Ring has tempted them.
    pub tempted: i32,
    pub blessed: bool,
    /// Objects that stand for something in the command zone, also while they are not there.
    pub tokens: Vec<CardId>,
}

/// Rules for an object in the command zone, maybe with a trigger whose effect is not in the script.
fn rules(script: &str, extra: Option<(&str, Arc<dyn Act>)>) -> Arc<CardRules> {
    let types = TypeLists::default();
    let (raw, _) = RawCard::parse(script);
    let (card, _) = compile(&raw, &types, |_| None);
    let face = card.face(0).expect("a face");
    let none = |name: &str| Err(format!("token {name}"));
    let l = Lower { face, types: &types, tokens: &none, trigger: None, in_effect: true };
    let mut rules = l.face().unwrap_or_else(|m| panic!("{}: {m:?}", face.name));
    rules.triggers.extend(extra.map(|(line, act)| {
        let trigger = l.overridden(line, simple(Op::Act(act)));
        Arc::new(trigger.unwrap_or_else(|m| panic!("{}: {m}", face.name)))
    }));
    Arc::new(rules)
}

fn ring(level: usize) -> Arc<CardRules> {
    static LEVELS: OnceLock<Vec<Arc<CardRules>>> = OnceLock::new();
    let levels = LEVELS.get_or_init(|| {
        let blocked = |n| (n >= 3).then(|| (BLOCKED, named::doom()));
        (1..=RING.len()).map(|n| rules(&RING[..n].join("\n"), blocked(n))).collect()
    });
    Arc::clone(&levels[level.clamp(1, levels.len()) - 1])
}

fn monarch() -> Arc<CardRules> {
    static RULES: OnceLock<Arc<CardRules>> = OnceLock::new();
    Arc::clone(RULES.get_or_init(|| rules(MONARCH, None)))
}

impl Game {
    /// Puts an object with these rules into a player's command zone, always the same one for the
    /// same name.
    fn designate(&mut self, p: PlayerId, rules: Arc<CardRules>) {
        let known = self.player(p).standing.tokens.iter().copied().find(|id| self.name(*id) == rules.name);
        let id = known.unwrap_or_else(|| {
            let id = self.create(Arc::clone(&rules), p, Zone::Nowhere, false);
            self.player_mut(p).standing.tokens.push(id);
            id
        });
        let card = self.card_mut(id);
        (card.printed, card.rules) = (Arc::clone(&rules), rules);
        if card.zone != Zone::Command {
            card.zone = Zone::Command;
            self.player_mut(p).command.push(id);
        }
    }

    fn lose_designation(&mut self, p: PlayerId, name: &str) {
        let tokens = self.player(p).standing.tokens.clone();
        for id in tokens.into_iter().filter(|id| self.name(*id) == name).collect::<Vec<_>>() {
            self.card_mut(id).zone = Zone::Nowhere;
            self.player_mut(p).command.retain(|c| *c != id);
        }
    }

    /// Java: `GameAction.becomeMonarch`.
    pub(crate) fn become_monarch(&mut self, p: PlayerId) {
        if self.monarch == Some(p) || self.player(p).lost {
            return;
        }
        if let Some(previous) = self.monarch {
            self.lose_designation(previous, "The Monarch");
        }
        self.designate(p, monarch());
        self.monarch = Some(p);
        self.say(|g| format!("{} becomes the monarch", g.player(p).name));
        self.deed_event(Deed::BecomeMonarch, p, &[], 0);
    }

    /// CR 724.4: if the monarch leaves, the active player becomes the monarch, or else the next one.
    pub(crate) fn replace_lost_monarch(&mut self) {
        if let Some(p) = self.monarch.filter(|p| self.player(*p).lost) {
            let next = if self.active == p { self.next_player(p) } else { self.active };
            self.become_monarch(next);
        }
    }

    /// The Ring gains its next ability. Java: `Player.setRingLevel`.
    pub(crate) fn raise_ring(&mut self, p: PlayerId) {
        let standing = &mut self.player_mut(p).standing;
        standing.tempted += 1;
        let level = usize::try_from(standing.tempted).unwrap_or(1);
        self.designate(p, ring(level));
    }

    /// Ring-bearers are legendary. Part of [`Game::refresh`].
    pub(crate) fn mark_ring_bearers(&mut self) {
        for id in self.battlefield.clone() {
            let card = self.card_mut(id);
            if card.marks.ring_bearer && !card.rules.types.supertypes.contains(&Supertype::Legendary) {
                let rules = Arc::make_mut(&mut card.rules);
                Arc::make_mut(&mut rules.types).supertypes.push(Supertype::Legendary);
            }
        }
    }

    /// Players with ten permanents, one of them with ascend, get the city's blessing.
    pub(crate) fn bless(&mut self) {
        for p in self.alive() {
            let own = |g: &Self, id: &CardId| g.card(*id).controller == p;
            let ascends = self.battlefield.iter().any(|id| own(self, id) && self.has(*id, Kw::Ascend));
            if ascends && !self.player(p).standing.blessed {
                self.try_bless(p);
            }
        }
    }

    pub(crate) fn try_bless(&mut self, p: PlayerId) {
        let permanents = self.battlefield.iter().filter(|id| self.card(**id).controller == p).count();
        if permanents >= 10 && !self.player(p).standing.blessed {
            self.designate(p, rules(BLESSING, None));
            self.player_mut(p).standing.blessed = true;
            self.say(|g| format!("{} gets the city's blessing", g.player(p).name));
            self.refresh();
        }
    }

    /// Abilities that trigger at the end of this combat.
    pub(crate) fn combat_ends(&mut self) {
        let due: Vec<PendingTrigger> = std::mem::take(&mut self.at_end_of_combat);
        self.pending.extend(due);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_playable() {
        assert_eq!(monarch().triggers.len(), 2);
        assert_eq!([1, 2, 3, 4, 9].map(|n| ring(n).triggers.len()), [0, 1, 2, 3, 3]);
        assert!(rules(BLESSING, None).triggers.is_empty());
    }
}
