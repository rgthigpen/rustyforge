//! Questions the engine asks players.
//!
//! Every choice in the game is a pick from a list, answered with indices into it. That keeps
//! players, automatic players, recordings and replays all the same shape.

use rf_cards::mana::ManaSymbol;

use crate::mana::ManaUse;
use crate::rules::{Extra, Special, Way, Zone};
use crate::state::{CardId, Game, PlayerId, Target};

/// `Decision.about` when several cards could roll dice again or change a result, and one is picked, if any.
pub const CHANGE_DICE: &str = "Change the dice with which card?";
/// What Serum Powder asks before each decision about a mulligan.
pub const SERUM_POWDER: &str = "exile your hand and draw that many cards";

/// The words of the choices of [`Question::PayMana`] that are not mana abilities.
pub const PAY_AUTO: &str = "Auto";
pub const PAY_CANCEL: &str = "Cancel";
/// Pays two life for one Phyrexian symbol (or black mana where that is allowed), as clicking one's own life total does.
pub const PAY_LIFE: &str = "Life";
/// [`Decision::about`] of a [`Wanted::Colors`] question that a mana ability asks: the color is that of the mana it
/// makes. Only for windows.
pub const FOR_MANA: &str = "mana";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// What to do with priority.
    Priority,
    /// Which mana ability to use next to pay for this card or its ability, or to pay the rest by itself ("Auto"), or
    /// to give up paying ("Cancel"). For a player who pays by hand ([`Agent::pays_by_hand`]). Java: `InputPayMana`.
    PayMana(CardId),
    /// Which untapped creatures to tap for convoke, to pay this card's generic mana or mana of their colors. For a
    /// player who pays by hand. Java: `chooseCardsForConvokeOrImprovise`.
    Convoke(CardId),
    /// Which untapped artifacts to tap for improvise, to pay this card's generic mana.
    Improvise(CardId),
    /// Which cards of the graveyard to exile for delve, to pay this card's generic mana. Java: `chooseCardsToDelve`.
    Delve(CardId),
    Mulligan,
    /// Cards to put on the bottom after a mulligan.
    Bottom,
    Mode,
    X,
    /// Whether to pay this as well.
    Extra(Extra),
    /// How often to pay this as well.
    Times(Extra),
    /// How much more to pay for a spell that usually costs this, for a counter each.
    MoreMana {
        usual: i32,
    },
    /// Whether to exert this creature as it attacks.
    Exert,
    /// Whose help to ask for to pay generic mana, if anyone's.
    Assist,
    /// How much of that mana to pay for someone else.
    Help,
    /// Which one of several costs to pay in addition.
    OneCost,
    /// Which dice to roll again, if any.
    RollAgain,
    /// Which result of a die to change by one, if any.
    ChangeRoll,
    /// What to get protection from.
    Protection,
    /// Which of these doors to lock or unlock.
    Door(Vec<crate::rules::Face>),
    /// Cards to splice onto a spell.
    Splice,
    /// Whether to pay for this creature's attack or block.
    PayAttack(CardId),
    /// What to tap to enlist it for this attacker.
    Enlist(CardId),
    /// Which of its targets a spell or ability loses to something else.
    OldTarget,
    /// What to target instead of `old`, after this many other new targets. Nothing at first keeps
    /// them all as they are.
    NewTarget {
        old: String,
        chosen: usize,
    },
    /// Whether a part of a copy keeps these targets although they are no longer legal, instead of new ones.
    /// `part` counts as for `Target`.
    KeepTargets {
        old: Vec<Target>,
        part: usize,
    },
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
    /// How much of a divided effect this target gets. Several targets can have the same name.
    Share {
        name: String,
        of: Target,
    },
    Attack,
    /// Which of these attackers this one forms a band with.
    Band(CardId),
    /// Which attacker this creature blocks.
    Block(CardId),
    /// How much combat damage the first card deals to the second, or else to the defender. Asked
    /// once for each creature an attacker has to choose between.
    CombatDamage(CardId, CardId),
    OrderTriggers,
    /// In which order copies that each have one of these targets go on the stack.
    OrderCopies,
    /// Whether to use a "may" ability.
    May(String),
    /// What to pay for an ability: its own cost, or what something else allows instead.
    AbilityCost,
    /// Whether to reveal a card that was just drawn, for its miracle cost.
    Miracle,
    PayUnless {
        text: String,
        /// Somebody else has paid already, which is enough.
        paid: bool,
        /// Paying makes the effect happen, where it usually stops it. Java: `UnlessSwitched`.
        switched: bool,
    },
    /// Whether to pay for what a triggered ability does, if that has a cost.
    PayTrigger(String),
    Discard,
    Sacrifice,
    /// Which cards to pay part of a cost with.
    Pay(Paying),
    /// Which kind of counter to remove from this permanent.
    CounterKind,
    /// How to play a card that an effect lets a player play. Nothing to leave it.
    PlayAs,
    Find(String),
    /// Cards to reveal from a hand.
    Reveal,
    /// A card to make, by name.
    CardName,
    /// A card to draft, by name.
    Draft,
    /// Cards in the opening hand to use, in this order.
    OpeningHand,
    /// How many cards to draw, up to some number.
    DrawUpTo,
    /// Whether to discard one card of a certain kind instead of the usual number.
    DiscardInstead,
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
    /// How much of a shield that can't take all the damage this player or permanent gets.
    Shield {
        name: String,
        of: Target,
    },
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
    /// One of the player's stickers, as `Sheet STK1: text`.
    Sticker,
    /// A sector of the battlefield.
    Sector,
    /// Between two things, the first of them as "yes".
    Either,
}

/// What happens to cards a cost is paid with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paying {
    Tap,
    Untap,
    Exile,
    Return,
    /// Which to take control of.
    GainControl,
    Reveal,
    /// It loses counters.
    Counters,
    PutCounters,
    ToLibrary,
    /// From exile.
    ToGraveyard,
    /// Whose cards these will be.
    Whose,
    /// What to do to forage.
    Forage,
    Exert,
    /// What to take off what it is attached to.
    Unattach,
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
        /// How much the event was about, such as life that was gained.
        amount: i32,
        text: String,
    },
    /// An ability on the stack.
    Ability {
        source: CardId,
        /// How many spells and abilities are below it.
        below: usize,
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
    /// A short plain description of what the question is about, from the point of view of the one who is
    /// asked. Never names a card that player cannot see. For words only: it changes no rule.
    pub about: Option<String>,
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
/// What to do about an attack or blocks that are not allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// They are changed until they are allowed.
    Change,
    /// Ask again, as Java asks a person (`InputAttack.onOk`, `InputBlock.onOk`).
    AskAgain,
    /// These blocks stay although the rules do not allow them, except that those of creatures without the company they
    /// need are still taken back. It only exists to follow recordings of Forge's AI, whose blocks
    /// `PhaseHandler.declareBlockersFor` takes without looking at them.
    Keep,
    /// Nobody has to block this attacker after all, for older recordings that do not say whether Java would have
    /// refused the blocks.
    LeaveUnblocked,
}

/// Why an attack or a block is not allowed: what this creature would have to do, or may not do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    MustAttack(CardId, Target),
    MayNotAttack(CardId),
    MustBlock { blocker: CardId, attacker: CardId },
    MayNotBlock { blocker: CardId, attacker: CardId },
}

impl Refusal {
    /// For people to read.
    pub fn text(&self, g: &Game) -> String {
        match self {
            Self::MustAttack(id, whom) => format!("{} has to attack {}", g.name(*id), g.target_name(*whom)),
            Self::MayNotAttack(id) => format!("{} can't attack like this", g.name(*id)),
            Self::MustBlock { blocker, attacker } => {
                format!("{} has to block {}", g.name(*blocker), g.name(*attacker))
            }
            Self::MayNotBlock { blocker, attacker } => {
                format!("{} can't block {} like this", g.name(*blocker), g.name(*attacker))
            }
        }
    }
}

pub trait Agent {
    /// Returns indices into `decision.choices`. An answer that is not allowed ends the game
    /// with an error, so people should be asked again before this returns.
    fn decide(&mut self, game: &Game, decision: &Decision) -> Vec<usize>;

    /// Several players are asked at the same time, and this is what this one will be asked: an agent that waits for a
    /// person shows it now. [`Agent::decide`] follows with the same question once the `before` players who are asked
    /// with it, and whose answers are written down first, have answered. The game stays as it is until all have.
    fn ahead(&mut self, _game: &Game, _decision: &Decision, _before: usize) {}

    /// This player has priority. Called before any question about it, even if there is none.
    /// True if every other player has to pass again before anything resolves.
    fn has_priority(&mut self, _game: &Game, _player: PlayerId, _choices: &[Choice]) -> bool {
        false
    }

    /// Whether the person who plays `player` gives up (rules 104.3a, 800.4a), which they can at any time. It is asked
    /// of the agent in their own seat, also while somebody else decides for them (Mindslaver and the like), and
    /// whenever state-based actions are checked, so it takes effect before anybody gets priority again.
    fn concedes(&mut self, _game: &Game, _player: PlayerId) -> bool {
        false
    }

    /// The rules do not allow the attack or the blocks that were just declared.
    fn refused(&mut self, _game: &Game, _why: &Refusal) -> Then {
        Then::Change
    }

    /// Whether to be offered mana abilities as something to do with priority.
    fn offer_mana(&self) -> bool {
        false
    }

    /// Whether this triggered ability is left out instead of going on the stack. The rules never
    /// allow it; it exists to follow recordings of players that do it anyway.
    fn leaves_out(&mut self, _game: &Game, _player: PlayerId, _source: CardId, _text: &str) -> bool {
        false
    }

    /// The order in which several of this player's cards reach the graveyard or exile together, or
    /// `None` to keep the order they are in. Few games care, so nobody is asked.
    fn zone_order(&mut self, _game: &Game, _p: PlayerId, _cards: &[CardId], _to: Zone) -> Option<Vec<CardId>> {
        None
    }

    /// There was only one way to answer, so nobody was asked.
    fn settled(&mut self, _game: &Game, _decision: &Decision, _answer: &[usize]) {}

    /// The result of a die with this many sides, or `None` to leave it to the engine.
    /// Which side of the planar die comes up for this player, 0 to 5: 0 is the planeswalker symbol, 1 the chaos symbol.
    fn planar_die(&mut self, _game: &Game, _player: PlayerId) -> Option<usize> {
        None
    }

    fn die(&mut self, _game: &Game, _sides: i32) -> Option<i32> {
        None
    }

    /// Whether a coin this player flips comes up heads, or `None` to leave it to the engine.
    fn coin(&mut self, _game: &Game, _player: PlayerId) -> Option<bool> {
        None
    }

    /// Whether this player chooses targets that should be random. Forge's AI does that.
    fn chooses_random_targets(&self) -> bool {
        false
    }

    /// Whether Java lets what triggers while a static triggered ability of this player resolves be put on the stack
    /// before the next one resolves. It does that for people (`PlaySpellAbility.playAbility` ends with `unfreezeStack`),
    /// and only its AI leaves it for later (`ComputerUtil.playNoStack`). The engine does it for everybody, as the
    /// rules have it; this is for a replay of Forge's AI to say that the game is not the same from there.
    fn settles_triggers(&self, _game: &Game, _p: PlayerId) -> bool {
        true
    }

    /// Whether this player divides creatures into piles for Camouflage, as Java has a person do it. Forge's AI declares
    /// blockers as usual instead, which are then made into piles (`CamouflageEffect` asks `Player.isAI`).
    fn makes_piles(&self, _game: &Game, _p: PlayerId) -> bool {
        true
    }

    /// In which order these creatures were declared as blockers, which is the order in which their costs are paid.
    /// `None` is the order in which they came to the battlefield.
    fn blockers_declared(&self, _game: &Game, _blockers: &[CardId]) -> Option<Vec<CardId>> {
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

    /// Whether this player pays mana by hand: asked [`Question::PayMana`] until what they made pays the cost, as Java
    /// asks a person (`InputPayMana`). Otherwise the engine works out what to tap.
    fn pays_by_hand(&mut self, _game: &Game, _player: PlayerId) -> bool {
        false
    }

    /// How this player pays the mana for a card or one of its abilities, or `None` to leave it to the
    /// engine.
    fn payment(&mut self, _game: &Game, _player: PlayerId, _source: CardId) -> Option<Payment> {
        None
    }

    /// Fills in the kinds of mana to choose when this player uses a mana ability on its own. What is
    /// left out is asked.
    fn mana_use(&mut self, _game: &Game, _player: PlayerId, _use: &mut ManaUse) {}

    /// `n` of these cards of this player in a random order, or `None` to leave it to the engine.
    fn random_cards(&mut self, _game: &Game, _player: PlayerId, _from: &[CardId], _n: usize) -> Option<Vec<CardId>> {
        None
    }

    /// The card made at random out of these, or `None` to leave it to the engine. So many others are made before it.
    /// A number past the last one if nothing is made at all.
    fn random_name(&mut self, _game: &Game, _player: PlayerId, _names: &[&str], _before: usize) -> Option<usize> {
        None
    }

    /// The `n` of these cards that can be drafted, or `None` to leave it to the engine.
    fn offered(&mut self, _game: &Game, _player: PlayerId, _names: &[&str], _n: usize) -> Option<Vec<usize>> {
        None
    }

    /// `n` of these cards, revealed at random, or `None` to leave it to the engine.
    fn revealed(&mut self, _game: &Game, _player: PlayerId, _from: &[CardId], _n: usize) -> Option<Vec<CardId>> {
        None
    }

    /// The order of this player's library after shuffling, top card first, or `None` for a
    /// random one.
    /// Cards that were picked at random for a player to choose one of.
    fn offered_cards(&mut self, _game: &Game, _player: PlayerId, _from: &[CardId], _n: usize) -> Option<Vec<CardId>> {
        None
    }

    fn shuffled(&mut self, _game: &Game, _player: PlayerId) -> Option<Vec<CardId>> {
        None
    }
}

/// How to pay for the mana part of a cost.
#[derive(Clone, Debug, Default)]
pub struct Payment {
    /// Cards to tap or exile instead of paying, each for a symbol or else for generic mana.
    pub helpers: Vec<(CardId, Option<ManaSymbol>)>,
    /// Mana abilities to use, in this order.
    pub uses: Vec<ManaUse>,
    /// The mana to spend: its kind and what made it.
    pub spent: Option<Vec<(usize, CardId)>>,
    /// If that is not known: the mana left afterwards.
    pub left: Option<[i32; 6]>,
}
