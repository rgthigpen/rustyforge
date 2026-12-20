//! Commanders and the command zone (CR 903).
//!
//! Java: `Player.addCommander` and what is next to it, `GameAction.stateBasedAction_Commander`,
//! `CostAdjustment.adjust` for the tax and `Player.checkLoseCondition` for the damage.

use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::mana::Colors;

use crate::decide::Question;
use crate::effects::Io;
use crate::log::Kind;
use crate::rules::{CardRules, Zone};
use crate::state::{CardId, Game, PlayerId, Snap};
use crate::turn::Stop;

/// Which game with commanders is played. Java: `GameType`, as `Rules.hasAppliedVariant` asks about it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Variant {
    #[default]
    Commander,
    Brawl,
    Oathbreaker,
    TinyLeaders,
    DuelCommander,
}

impl Variant {
    /// What a player with a commander starts with. Java: `RegisteredPlayer.forVariants`.
    fn life(self, players: usize) -> i32 {
        match self {
            Variant::Commander => 40,
            Variant::TinyLeaders => 25,
            Variant::DuelCommander | Variant::Oathbreaker => 20,
            Variant::Brawl if players == 2 => 25,
            Variant::Brawl => 30,
        }
    }
}

/// Java: `CardRules.canBeSignatureSpell`, which an oathbreaker deck has next to its oathbreaker.
pub fn can_be_signature_spell(c: &CardRules) -> bool {
    c.is(CoreType::Instant) || c.is(CoreType::Sorcery)
}
/// This much combat damage by one commander loses the game.
const DAMAGE: i32 = 21;

/// CR 903.4: the colours of its cost, of the symbols in its text, and what it says about its colour.
///
/// Java: `CardRules.calculateColorIdentity`.
pub fn identity(c: &CardRules) -> Colors {
    let mut all = c.colors;
    let (mut reminder, mut symbol) = (false, false);
    for (i, letter) in c.oracle.char_indices() {
        match letter {
            // text that is nothing but a reminder counts, as on basic lands
            '(' => reminder = i > 0,
            ')' => reminder = false,
            '{' => symbol = true,
            '}' => symbol = false,
            _ if symbol && !reminder => {
                all = all.union(Colors::from_name(letter.encode_utf8(&mut [0; 4])).unwrap_or(Colors::NONE));
            }
            _ => {}
        }
    }
    all
}

impl Game {
    /// Gives a player commanders before the game begins. For an oathbreaker deck, the oathbreaker comes first and
    /// then the signature spell. Set [`Game::variant`] first.
    pub fn add_commanders(&mut self, p: PlayerId, commanders: Vec<Arc<CardRules>>) {
        for rules in commanders {
            let signature = self.variant == Variant::Oathbreaker && can_be_signature_spell(&rules);
            let id = self.create(rules, p, Zone::Command, false);
            // each goes in front of what is there, a signature spell behind the oathbreaker (Java: `Zone.add`)
            let at = usize::from(signature && self.card_in_command_is_commander(p));
            self.player_mut(p).command.insert(at, id);
            self.make_commander(id);
        }
    }

    fn card_in_command_is_commander(&self, p: PlayerId) -> bool {
        self.player(p).command.first().is_some_and(|id| self.card(*id).commander)
    }

    /// Makes a card its owner's commander before the game begins.
    pub fn make_commander(&mut self, id: CardId) {
        let card = self.card_mut(id);
        card.commander = true;
        let owner = card.owner;
        let life = self.variant.life(self.players.len());
        let player = self.player_mut(owner);
        player.commanders.push(id);
        (player.life, player.starting_life) = (life, life);
        self.allow_commanders(owner);
    }

    /// Makes a card its owner's commander during the game, or ends that. Java: `AlterAttributeEffect`.
    pub(crate) fn set_commander(&mut self, id: CardId, on: bool) {
        if self.card(id).commander == on {
            return;
        }
        let owner = self.card(id).owner;
        self.card_mut(id).commander = on;
        if on {
            self.player_mut(owner).commanders.push(id);
            self.allow_commanders(owner);
            self.note(Kind::Game, |s| s.card(id).verb("is").t(" a commander now"));
        } else {
            self.player_mut(owner).commanders.retain(|c| *c != id);
        }
    }

    /// The colours that a player's commanders allow. `None` without a commander.
    pub fn commander_identity(&self, p: PlayerId) -> Option<Colors> {
        let commanders = &self.player(p).commanders;
        let all = commanders.iter().map(|id| identity(&self.card(*id).printed));
        all.reduce(Colors::union)
    }

    /// How often it was cast from the command zone.
    pub(crate) fn commander_casts(&self, id: CardId) -> i32 {
        self.card(id).commander_casts
    }

    /// CR 903.8: what casting it from the command zone costs on top.
    pub(crate) fn commanders_of(&self, p: PlayerId) -> Vec<CardId> {
        let own = self.cards.iter().enumerate().filter(|(_, c)| c.commander && c.owner == p);
        own.map(|(i, _)| CardId(i as u32)).collect()
    }

    /// Java: `Player.isCommanderLockedInCommandZone`, which only Duel Commander lets matter: once another of the
    /// player's commanders was cast from the command zone, this one can't be.
    pub fn locked_in_command_zone(&self, id: CardId) -> bool {
        let owner = self.card(id).owner;
        self.variant == Variant::DuelCommander
            && self.commanders_of(owner).iter().map(|c| self.card(*c).commander_casts).sum::<i32>()
                > self.card(id).commander_casts
    }

    pub(crate) fn commander_tax(&self, id: CardId) -> i32 {
        let c = self.card(id);
        if c.commander { 2 * c.commander_casts } else { 0 }
    }

    /// CR 903.10a
    pub(crate) fn commander_damage(&mut self, source: &Snap, p: PlayerId, n: i32) {
        // Java: `Player.addDamage`; only Commander has commander damage
        if source.commander && self.variant == Variant::Commander {
            let dealt = &mut self.player_mut(p).commander_damage;
            match dealt.iter_mut().find(|(id, _)| *id == source.obj.id) {
                Some((_, sum)) => *sum += n,
                None => dealt.push((source.obj.id, n)),
            }
        }
    }

    pub(crate) fn has_lost_to_commander(&self, p: PlayerId) -> bool {
        self.player(p).commander_damage.iter().any(|(_, n)| *n >= DAMAGE)
    }

    /// CR 903.9a: a commander that has just gone to a graveyard or to exile can go back to the
    /// command zone. True if one did.
    pub(crate) fn return_commanders(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        // Java: `GameAction.checkStateEffects`; the others do it with a replacement effect
        if !matches!(self.variant, Variant::Commander | Variant::Brawl | Variant::DuelCommander) {
            return Ok(false);
        }
        for p in self.player_ids().filter(|p| !self.player(*p).lost).collect::<Vec<_>>() {
            let player = self.player(p);
            let there = player.graveyard.iter().chain(&player.exile).copied();
            let there: Vec<_> = there.filter(|id| self.card(*id).commander).collect();
            let mut moved = false;
            for id in there {
                if std::mem::take(&mut self.card_mut(id).just_moved) {
                    let question = Question::May(format!("Put {} into the command zone", self.name(id)));
                    if self.ask_yes(io, p, question, Some(id))? {
                        self.move_cards(io, &[id], Zone::Command)?;
                        moved = true;
                    }
                }
            }
            if moved {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
