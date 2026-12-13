//! Creatures that only attack or block together with others, or only without them.
//!
//! Java: `AttackRestriction.getViolation` and the end of `PhaseHandler.declareBlockersTurnBasedAction`.

use forge_cards::mana::Colors;

use crate::rules::Kw;
use crate::state::{CardId, Combat, Game, PlayerId};

impl Game {
    /// Whether every attacker has the company it needs.
    pub(crate) fn attackers_have_company(&self, attacks: &[(CardId, PlayerId)]) -> bool {
        let mut kept = attacks.to_vec();
        self.keep_attackers_with_company(&mut kept);
        kept.len() == attacks.len()
    }

    /// Takes back the attacks of creatures that do not have the company they need.
    pub(crate) fn keep_attackers_with_company(&self, attacks: &mut Vec<(CardId, PlayerId)>) {
        loop {
            let all: Vec<_> = attacks.iter().map(|(id, _)| *id).collect();
            let before = attacks.len();
            attacks.retain(|(id, _)| {
                let has = |k| self.is_under(*id, k);
                let other = |fits: &dyn Fn(CardId) -> bool| all.iter().any(|o| o != id && fits(*o));
                let power = self.card(*id).now.power;
                !(has(Kw::AttacksOnlyAlone) && all.len() > 1
                    || has(Kw::NotAttackingAlone) && all.len() < 2
                    || has(Kw::AttacksWithTwo) && all.len() < 3
                    || has(Kw::AttacksWithStronger) && !other(&|o| self.card(o).now.power > power)
                    || has(Kw::AttacksWithBlackOrGreen)
                        && !other(&|o| self.card(o).rules.colors.intersects(Colors::BLACK.union(Colors::GREEN))))
            });
            if attacks.len() == before {
                return;
            }
        }
    }

    /// The same for blocks of this player's creatures.
    pub(crate) fn keep_blockers_with_company(&self, p: PlayerId, combat: &mut Combat) {
        loop {
            let mut all: Vec<CardId> = Vec::new();
            for b in combat.attacks.iter().flat_map(|a| &a.blockers) {
                if self.card(b.id).controller == p && !all.contains(&b.id) {
                    all.push(b.id);
                }
            }
            let lonely = |id: &CardId| {
                let has = |k| self.is_under(*id, k);
                let power = self.card(*id).now.power;
                has(Kw::NotBlockingAlone) && all.len() < 2
                    || has(Kw::BlocksWithTwo) && all.len() < 3
                    || has(Kw::BlocksWithStronger) && !all.iter().any(|o| self.card(*o).now.power > power)
            };
            let Some(gone) = all.iter().copied().find(lonely) else { return };
            combat.attacks.iter_mut().for_each(|a| a.blockers.retain(|b| b.id != gone));
        }
    }
}
