//! Questions the engine asks players.
//!
//! Every choice in the game is a pick from a list, answered with indices into it. That keeps
//! players, automatic players, recordings and replays all the same shape.

use crate::rules::{Special, Way};
use crate::state::{CardId, Game, PlayerId, Target};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// What to do with priority.
    Priority,
    Mulligan,
    /// Cards to put on the bottom after a mulligan.
    Bottom,
    Mode,
    X,
    Kick,
    /// What to get protection from.
    Protection,
    /// Cards to splice onto a spell.
    Splice,
    /// Whether to pay for this creature's attack or block.
    PayAttack(CardId),
    /// What to tap to enlist it for this attacker.
    Enlist(CardId),
    /// What to target instead of this, if anything.
    NewTarget(String),
    /// Which opponent to promise a gift, if any.
    Gift,
    /// Choose targets. `harmful` says whether the effect is bad for what it targets.
    Target {
        what: String,
        /// How many parts of the spell or ability already have targets.
        part: usize,
        /// Targets this part has already, if it is asked about one at a time.
        chosen: usize,
        harmful: bool,
    },
    /// How much of a divided effect this target gets.
    Share(String),
    Attack,
    /// Which of these attackers this one forms a band with.
    Band(CardId),
    /// Which attacker this creature blocks.
    Block(CardId),
    /// How much combat damage the first card deals to the second, or else to the defender. Asked
    /// once for each creature an attacker has to choose between.
    CombatDamage(CardId, CardId),
    OrderTriggers,
    /// Whether to use a "may" ability.
    May(String),
    /// Whether to reveal a card that was just drawn, for its miracle cost.
    Miracle,
    PayUnless(String),
    /// Whether to pay for what a triggered ability does, if that has a cost.
    PayTrigger(String),
    Discard,
    Sacrifice,
    /// How to play a card that an effect lets a player play. Nothing to leave it.
    PlayAs,
    /// Cards to exile for a cost.
    Exile,
    /// Permanents to return to hand for a cost.
    Return,
    Find(String),
    /// Cards to reveal from a hand.
    Reveal,
    /// A card to make, by name.
    CardName,
    /// How many cards to draw, up to some number.
    DrawUpTo,
    /// Whether to discard one card of a certain kind instead of the usual number.
    DiscardInstead,
    /// Whether the effect that let a spell be cast exiles it, instead of what its own text does with it.
    ExileInstead,
    /// Who chooses, or is chosen.
    Who,
    /// Cards to put into the graveyard; the rest stay on top of the library in order.
    Surveil,
    /// Cards to put on the bottom of the library; the rest stay on top in order.
    ScryBottom,
    /// The order of the cards kept on top, the first on top.
    ScryTop,
    /// What an Aura that was not cast enters attached to.
    AttachTo,
    /// The order in which cards are put into a library or graveyard.
    Arrange,
    ManaColor,
    /// Any other choice an effect asks for.
    Choose(Wanted),
    /// Something that could deal damage, for the card that asks.
    Source,
    /// Which permanents to untap.
    UntapSome,
    /// Whether to untap a permanent that may stay tapped.
    Untap,
    /// Whose damage a shield that can't take all of it takes first.
    DamageSource,
    /// Which of several replacement effects is applied first.
    Replacement,
    /// Which keyword an effect gives.
    Keyword,
    /// Which of several legendary permanents with one name to keep.
    KeepLegend,
}

/// What kind of thing to choose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// Cards or players.
    Objects,
    Number,
    /// A card type or subtype.
    Type,
    Counter,
    /// The name of a card.
    Name,
    Colors,
    /// One of several things to do.
    Ability,
    Vote,
    /// Between two things, the first of them as "yes".
    Either,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Pass,
    PlayLand(CardId),
    Cast(CardId),
    /// Like `PlayLand` and `Cast`, with another face or for another cost.
    PlayLandAs(CardId, Way),
    CastAs(CardId, Way),
    Special(CardId, Special),
    Activate(CardId, usize),
    /// Use a mana ability now, for mana that stays in the pool.
    MakeMana(CardId, usize),
    Card(CardId),
    Player(PlayerId),
    /// The attacker, and the player or planeswalker it attacks.
    Attack(CardId, Target),
    Number(i32),
    Text(String),
    Mode(String),
    /// A triggered ability waiting to go on the stack.
    Trigger {
        source: CardId,
        /// What the event was about.
        about: Vec<Target>,
        text: String,
    },
    /// A replacement effect and the card it is on.
    Replacement {
        source: CardId,
        text: String,
    },
    Yes,
    No,
}

#[derive(Clone, Debug)]
pub struct Decision {
    pub player: PlayerId,
    pub question: Question,
    /// The card that asks, if any.
    pub source: Option<CardId>,
    pub choices: Vec<Choice>,
    /// How many different choices to pick.
    pub min: usize,
    pub max: usize,
}

impl Decision {
    /// Whether `answer` picks an allowed number of different choices.
    pub fn allows(&self, answer: &[usize]) -> bool {
        (self.min..=self.max).contains(&answer.len())
            && answer.iter().enumerate().all(|(i, a)| *a < self.choices.len() && !answer[..i].contains(a))
    }

    /// The answer, if there is only one.
    pub(crate) fn forced(&self) -> Option<Vec<usize>> {
        if self.max == 0 || self.choices.is_empty() {
            return Some(Vec::new());
        }
        (self.choices.len() == 1 && self.min == 1).then(|| vec![0])
    }
}

/// Makes a player's decisions. Agents see the whole game; not peeking is up to them.
pub trait Agent {
    /// Returns indices into `decision.choices`. An answer that is not allowed ends the game
    /// with an error, so people should be asked again before this returns.
    fn decide(&mut self, game: &Game, decision: &Decision) -> Vec<usize>;

    /// This player has priority. Called before any question about it, even if there is none.
    /// True if every other player has to pass again before anything resolves.
    fn has_priority(&mut self, _game: &Game, _player: PlayerId, _choices: &[Choice]) -> bool {
        false
    }

    /// Whether to be offered mana abilities as something to do with priority.
    fn offer_mana(&self) -> bool {
        false
    }

    /// Whether this triggered ability is left out instead of going on the stack. The rules never
    /// allow it; it exists to follow recordings of players that do it anyway.
    fn leaves_out(&mut self, _game: &Game, _source: CardId, _text: &str) -> bool {
        false
    }

    /// The order in which several of this player's cards reach the graveyard together, or `None` to
    /// keep the order they are in. Few games care, so nobody is asked.
    fn graveyard_order(&mut self, _game: &Game, _player: PlayerId, _cards: &[CardId]) -> Option<Vec<CardId>> {
        None
    }

    /// The mana left in the pool after paying, if the player wants to spend particular mana.
    fn mana_left(&mut self, _game: &Game, _player: PlayerId) -> Option<[i32; 6]> {
        None
    }

    /// There was only one way to answer, so nobody was asked.
    fn settled(&mut self, _game: &Game, _decision: &Decision, _answer: &[usize]) {}

    /// The result of a die with this many sides, or `None` to leave it to the engine.
    fn die(&mut self, _game: &Game, _sides: i32) -> Option<i32> {
        None
    }

    /// Whether a coin this player flips comes up heads, or `None` to leave it to the engine.
    fn coin(&mut self, _game: &Game, _player: PlayerId) -> Option<bool> {
        None
    }

    /// A copy of a spell was made and is about to go on the stack.
    fn copied(&mut self, _game: &Game, _copy: CardId) {}

    /// The order in which cards move that Forge puts in no particular order, or `None` to keep the
    /// order they are in. As with graveyards, nobody is asked.
    fn move_order(&mut self, _game: &Game, _cards: &[CardId]) -> Option<Vec<CardId>> {
        None
    }

    /// Something this player controls went on top of the stack. A number is the X it has from now on, which no rule
    /// allows; it is there to follow a game in which Forge's AI did that.
    fn stacked(&mut self, _game: &Game, _player: PlayerId) -> Option<i32> {
        None
    }

    /// What to tap for the mana this player is about to pay, or `None` to leave it to the engine.
    fn mana_sources(&mut self, _game: &Game, _player: PlayerId) -> Option<Vec<ManaSource>> {
        None
    }

    /// `n` of these cards of this player in a random order, or `None` to leave it to the engine.
    fn random_cards(&mut self, _game: &Game, _player: PlayerId, _from: &[CardId], _n: usize) -> Option<Vec<CardId>> {
        None
    }

    /// The card made at random out of these, or `None` to leave it to the engine.
    fn random_name(&mut self, _game: &Game, _player: PlayerId, _names: &[&str]) -> Option<usize> {
        None
    }

    /// `n` of these cards, revealed at random, or `None` to leave it to the engine.
    fn revealed(&mut self, _game: &Game, _player: PlayerId, _from: &[CardId], _n: usize) -> Option<Vec<CardId>> {
        None
    }

    /// The order of this player's library after shuffling, top card first, or `None` for a
    /// random one.
    fn shuffled(&mut self, _game: &Game, _player: PlayerId) -> Option<Vec<CardId>> {
        None
    }
}

/// A permanent to tap for mana, and which of its abilities to use for that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManaSource {
    pub card: CardId,
    /// 0 to 4 for WUBRG, 5 for colorless.
    pub kind: usize,
    /// Whether the ability sacrifices the permanent.
    pub sacrificed: bool,
    /// Only the ability that makes the most, where several make this.
    pub most: bool,
}
