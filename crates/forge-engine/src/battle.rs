//! Battles: who protects them, and what happens when they are defeated. Attacking and damaging them is
//! the same as for planeswalkers. Java: `CardFactory.buildBattleAbilities`,
//! `CardFactoryUtil.setupSiegeAbilities` and `GameAction.stateBasedAction_Battle`.

use std::sync::Arc;

use crate::decide::Agent;
use crate::lower::{Lower, Lowered};
use crate::rules::{Amount, CardRules, CounterKind, Enters};
use crate::state::{CardId, Ctx, Game, PlayerId, Target};
use crate::turn::Stop;

const DEFEATED: &str = "Mode$ CounterRemovedOnce | ValidCard$ Card.Self | CounterType$ DEFENSE | Remaining$ 0 \
                        | TriggerZones$ Battlefield \
                        | TriggerDescription$ When CARDNAME is defeated, exile it, then cast it transformed.";
const CAST_BACK: &str = "DB$ ChangeZone | Defined$ Self | Origin$ Battlefield | Destination$ Exile \
                         | RememberChanged$ True | SubAbility$ KwCast\n\
                         SVar:KwCast:DB$ Play | Defined$ Remembered | WithoutManaCost$ True | Optional$ True \
                         | CastTransformed$ True";

impl Lower<'_> {
    /// What every battle has without saying so.
    pub(crate) fn battle(self, rules: &mut CardRules) -> Lowered<()> {
        let face = self.script();
        let defense = match &face.defense {
            Some(n) => self.amount(n)?,
            None => Amount::Fixed(0),
        };
        rules.replacements.push(Arc::new(self.enters_with_own(CounterKind::Defense, defense)?));
        let siege = face.types.has_subtype("Siege");
        rules.enters.push(Enters::Protector(siege));
        if siege {
            rules.triggers.push(Arc::new(self.scripted(DEFEATED, CAST_BACK)?));
        }
        Ok(())
    }
}

impl Game {
    /// Who protects a battle from now on: an opponent of its controller, or the controller.
    pub(crate) fn choose_protector(
        &self,
        io: &mut [Box<dyn Agent + '_>],
        you: PlayerId,
        id: CardId,
        opponent: bool,
    ) -> Result<Option<PlayerId>, Stop> {
        if !opponent {
            return Ok(Some(you));
        }
        let open: Vec<_> = self.opponents(you).into_iter().map(Target::Player).collect();
        if open.is_empty() {
            return Ok(None);
        }
        let chosen = self.choose_objects(io, you, id, &open, (1, 1))?;
        Ok(chosen.first().and_then(|t| if let Target::Player(p) = t { Some(*p) } else { None }))
    }

    /// CR 704.5w and 704.5x: a battle without a protector gets one unless it is being attacked, and so does a
    /// Siege whose controller protects it. True if anything was done.
    pub(crate) fn protect_battle(&mut self, io: &mut [Box<dyn Agent + '_>], id: CardId) -> Result<bool, Stop> {
        let card = self.card(id);
        let (you, protector) = (card.controller, card.marks.protector);
        let siege = card.rules.types.has_subtype("Siege");
        let alone = protector.is_none_or(|p| self.player(p).lost) && !self.is_attacked(id);
        if !alone && !(siege && protector == Some(you)) {
            return Ok(false);
        }
        let protector = self.choose_protector(io, you, id, siege)?;
        self.card_mut(id).marks.protector = protector;
        Ok(true)
    }

    fn is_attacked(&self, id: CardId) -> bool {
        let battle = Target::Card(self.obj(id));
        self.combat.iter().flat_map(|c| &c.attacks).any(|a| a.defender == battle && self.on_battlefield(a.attacker))
    }

    /// Whether a battle goes to the graveyard: nobody can protect it, or it has no defense left and none of its
    /// triggered abilities is still to come.
    pub(crate) fn battle_is_over(&self, id: CardId) -> bool {
        let of = |ctx: &Ctx| ctx.source.obj.id == id;
        let unprotected = self.card(id).marks.protector.is_none() && !self.is_attacked(id);
        unprotected
            || self.count_on(Target::Card(self.obj(id)), &CounterKind::Defense) <= 0
                && !self.stack.iter().any(|s| s.trigger.is_some() && of(&s.ctx))
                && !self.pending.iter().any(|t| of(&t.ctx))
                && !self.is_waiting(|t| of(&t.ctx))
    }
}
