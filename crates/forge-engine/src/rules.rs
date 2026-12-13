//! What the engine runs: card scripts with every string resolved to something typed.
//!
//! [`crate::lower`] builds these. A script that uses anything not represented here is rejected
//! as a whole, so a card in a game always does everything it says.

use std::sync::Arc;

use forge_cards::mana::{Colors, ManaCost};
use forge_cards::script::Layout;
use forge_cards::types::TypeLine;
use forge_cards::{CoreType, Supertype, TriggerType};

use crate::amounts::Measured;
use crate::effects::Act;
use crate::filters::Fact;
pub use crate::layers::{
    AbilityChange, Blocks, ColorChange, CopiedAbilities, Gained, LandPlays, Losing, MaxHand, Modifiers, Named,
};
use crate::protection::Guard;
use crate::replace::Replacement;
use crate::state::CardId;
use crate::statics::Law;
use crate::watched::{Key, Test};

macro_rules! evergreen {
    ($($name:ident = $text:literal),* $(,)?) => {
        /// Keywords that are only a yes or no.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub enum Kw { $($name),* }

        impl Kw {
            pub const ALL: &'static [Self] = &[$(Self::$name),*];
            pub const fn name(self) -> &'static str {
                match self { $(Self::$name => $text),* }
            }
        }
    };
}

evergreen! {
    Flying = "Flying",
    Reach = "Reach",
    Trample = "Trample",
    Haste = "Haste",
    Vigilance = "Vigilance",
    FirstStrike = "First Strike",
    DoubleStrike = "Double Strike",
    Deathtouch = "Deathtouch",
    Lifelink = "Lifelink",
    Defender = "Defender",
    Menace = "Menace",
    Flash = "Flash",
    Hexproof = "Hexproof",
    Shroud = "Shroud",
    Indestructible = "Indestructible",
    Fear = "Fear",
    Intimidate = "Intimidate",
    Skulk = "Skulk",
    Shadow = "Shadow",
    Horsemanship = "Horsemanship",
    Ascend = "Ascend",
    Phasing = "Phasing",
    SplitSecond = "Split second",
    Enlist = "Enlist",
    StartYourEngines = "Start your engines",
    Infect = "Infect",
    Banding = "Banding",
    Wither = "Wither",
    CantBlock = "can't block",
    CantAttack = "can't attack",
    MustBlock = "CARDNAME blocks each combat if able.",
    MustAttack = "attacks if able",
    Unblockable = "can't be blocked",
    MayStayTapped = "may stay tapped",
    MustBeBlocked = "must be blocked if able",
    Lure = "all creatures able to block it do so",
    StaysTapped = "doesn't untap during your next untap step",
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KwSet(u64);

impl KwSet {
    pub const EMPTY: Self = Self(0);

    pub const fn has(self, k: Kw) -> bool {
        self.0 & (1 << k as u64) != 0
    }

    pub const fn with(self, k: Kw) -> Self {
        Self(self.0 | 1 << k as u64)
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub fn iter(self) -> impl Iterator<Item = Kw> {
        Kw::ALL.iter().copied().filter(move |k| self.has(*k))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Zone {
    Library,
    Hand,
    Battlefield,
    Graveyard,
    Exile,
    Stack,
    /// Objects that are no cards, such as the monarch.
    Command,
    PhasedOut,
    /// Where tokens and finished copies go.
    Nowhere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Phase {
    Untap,
    Upkeep,
    Draw,
    Main1,
    BeginCombat,
    DeclareAttackers,
    DeclareBlockers,
    CombatDamage,
    EndCombat,
    Main2,
    End,
    Cleanup,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CounterKind {
    P1P1,
    M1M1,
    Loyalty,
    Lore,
    Stun,
    /// Gives the permanent this keyword.
    Keyword(Kw),
    Named(Arc<str>),
}

impl CounterKind {
    /// What one adds to power and toughness.
    pub fn size(&self) -> (i32, i32) {
        match self {
            Self::P1P1 => (1, 1),
            Self::M1M1 => (-1, -1),
            Self::Named(n) => match n.as_bytes() {
                [a @ (b'P' | b'M'), p @ b'0'..=b'9', b @ (b'P' | b'M'), t @ b'0'..=b'9'] => {
                    let signed = |sign: &u8, n: &u8| i32::from(n - b'0') * if *sign == b'P' { 1 } else { -1 };
                    (signed(a, p), signed(b, t))
                }
                _ => (0, 0),
            },
            _ => (0, 0),
        }
    }

    /// As Forge writes it.
    pub fn name(&self) -> &str {
        match self {
            Self::P1P1 => "P1P1",
            Self::M1M1 => "M1M1",
            Self::Loyalty => "LOYALTY",
            Self::Lore => "LORE",
            Self::Stun => "STUN",
            Self::Keyword(k) => k.name(),
            Self::Named(n) => n,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Cmp {
    pub const fn test(self, a: i32, b: i32) -> bool {
        match self {
            Self::Eq => a == b,
            Self::Ne => a != b,
            Self::Lt => a < b,
            Self::Le => a <= b,
            Self::Gt => a > b,
            Self::Ge => a >= b,
        }
    }
}

impl Filter {
    /// `Card.IsRemembered`
    pub fn remembered() -> Self {
        Self(vec![Alternative { negated: false, base: Base::Card, props: vec![(false, Prop::Remembered)] }])
    }
}

/// Any alternative may match.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter(pub Vec<Alternative>);

#[derive(Clone, Debug, PartialEq)]
pub struct Alternative {
    pub negated: bool,
    pub base: Base,
    pub props: Vec<(bool, Prop)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Base {
    Card,
    /// An effect in the command zone that lasts for the rest of the game.
    Emblem,
    Permanent,
    Spell,
    /// Anything damage can be dealt to.
    Any,
    Core(CoreType),
    Super(Supertype),
    Sub(String),
    Player,
    You,
    Opponent,
}

/// A property of a card, or of a player for `YouCtrl`-like ones after a player base.
#[derive(Clone, Debug, PartialEq)]
pub enum Prop {
    /// The same card as the source, even if it has moved since.
    SelfCard,
    /// The source, and it has not been anywhere else since.
    Strictly,
    Other,
    YouControl,
    YouDontControl,
    YouOwn,
    YouDontOwn,
    IsYou,
    IsOpponent,
    OwnsSource,
    ControlsSource,
    Controls(Filter, Cmp, Amount),
    LifeTotal(Cmp, Amount),
    Remembered,
    /// What a delayed trigger remembers.
    Recalled,
    /// The card that the effect in the command zone comes from.
    EffectSource,
    /// Chosen for the source. `true` if it must not have moved since.
    ChosenCard(bool),
    /// For players: chosen for the source.
    ChosenPlayer,
    Core(CoreType),
    Super(Supertype),
    Sub(String),
    Color(Colors),
    Colorless,
    Multicolor,
    Monocolor,
    Kw(Kw),
    Tapped,
    Token,
    Attacking,
    /// Attacking, and nothing was declared to block it.
    Unblocked,
    Blocking,
    Kicked,
    Historic,
    /// Its controller is the player the source attacks.
    DefenderControls,
    /// The source is attached to it.
    HasSourceAttached,
    Enchanted,
    Equipped,
    EnteredThisTurn,
    Power(Cmp, Amount),
    Toughness(Cmp, Amount),
    ManaValue(Cmp, Amount),
    Counters(CounterKind, Cmp, i32),
    HasCounters,
    ChosenType,
    /// Of the first chosen colour, or of any of them.
    ChosenColor(bool),
    Fact(Fact),
    /// It shows its back.
    BackSide,
    Transformed,
    /// It has two faces that count one at a time.
    DoubleFaced,
    CanTransform,
    AdventureCard,
    Prepared,
    WasCast,
    /// Cast from this zone, belonging to `you` or else to its controller, if that matters.
    CastFrom {
        zone: Zone,
        yours: Option<bool>,
        by_you: bool,
    },
    CastByYou,
    /// Foretold and in exile, or cast from there.
    Foretold,
    FaceDown,
    /// It has a keyword that starts like this, and that is more than a yes or no.
    Keyword(&'static str),
    CastFor(Alt),
    ControlledBy(Whose),
    OwnedBy(Whose),
    /// Attached to something that matches, or that this refers to.
    AttachedTo(Box<Whose>),
    /// Is one of the cards this refers to.
    In(Defined),
    /// Matches a filter about the first of these cards, in place of the source.
    About(Defined, Filter),
    /// A player who had a permanent card put into their graveyard this turn.
    Descended,
    Tributed,
    RingBearer,
    /// Its gift was promised.
    Gifted,
    /// A spell with exactly one target.
    SingleTarget,
    Toxic,
    /// Paired with something, or with the source.
    Paired,
    PairedWithSource,
    Monarch,
    Blessed,
    /// A player with at least so many poison counters.
    HasPoison(i32),
    ExiledWithSource,
    /// This player, as someone else refers to them.
    Is(Box<Defined>),
    ActivePlayer,
    /// Has at least one card there.
    HasCardsIn(Zone),
    InZone(Zone),
    /// Has this name. Cards in a deck have one name, so nothing else is needed yet.
    Named(String),
    /// Shares something with the source, or with any of the cards this refers to.
    Shares(Shared, Option<Defined>),
    /// Shares something with a matching card in one of these zones.
    SharesWithAny(Shared, Zone, Filter),
    /// The top card of its owner's library.
    TopLibrary,
    TopGraveyard,
    /// Put into its zone this turn from that one.
    EnteredFrom(Zone),
    Milled,
    Discarded,
    Surveilled,
    HasBasicLandType,
    HasXCost,
    PermanentCard,
}

/// Players or cards, by a filter or by name.
#[derive(Clone, Debug, PartialEq)]
pub enum Whose {
    Matching(Filter),
    Defined(Defined),
}

/// What two cards can have in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shared {
    Name,
    Color,
    CreatureType,
    CardType,
    ManaValue,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Amount {
    Fixed(i32),
    Count(Box<Count>),
    /// A value changed by arithmetic, applied left to right.
    Math(Box<Amount>, Vec<MathOp>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Count {
    /// X as chosen when the spell or ability was put on the stack.
    XPaid,
    Cards(Zone, Filter),
    /// The greatest power or toughness among matching permanents.
    GreatestPower(Filter),
    Life(Defined),
    CardsInHand(Defined),
    SourcePower,
    SourceToughness,
    SourceCounters(CounterKind),
    AllSourceCounters,
    TriggerCardPower,
    /// Damage dealt, life gained, ... in the event that triggered.
    TriggerAmount,
    Remembered,
    /// A number an effect has given a name, and what the script says it is otherwise.
    Var(String, Option<Amount>),
    Compare {
        a: Amount,
        cmp: Cmp,
        b: Amount,
        yes: Amount,
        no: Amount,
    },
    /// How often this ability has resolved this turn.
    Resolved,
    /// The numbers among what is remembered.
    RememberedNumber,
    /// Damage the source has dealt this turn.
    DamageDealt,
    Crimes,
    /// Things remembered, players included.
    RememberedSize,
    ChosenSize,
    ImprintedSize,
    /// Something about groups of cards or players.
    Measured(Measured),
    /// How many of these match.
    Matching(Defined, Filter),
    /// Card types among matching cards.
    TypesAmong(Zone, Filter),
    LifeLostThisWay,
    /// How many cards a delayed trigger remembers.
    Recalled,
    /// An amount it remembers.
    RecalledAmount,
    RecalledPower,
    RecalledToughness,
    RecalledManaValue,
    ChosenNumber,
    /// Damage dealt to these players this turn.
    DamageTaken(Defined),
    /// What is left of a shield that starts with this much.
    Shield(i32),
    /// How much damage the source prevented the last time it did.
    Prevented,
    /// How much of something is about to happen, for what replaces it.
    Replaced,
    /// In a static: the amount with the affected card in place of the source.
    ForAffected(Amount),
    /// 1 if the creature that the event is about has more power or toughness than the source.
    Outgrown,
    /// 1 during the controller's turn, otherwise 0.
    YourTurn,
    /// How many combat phases of this turn are over.
    CombatsOver,
    Kicked(Amount, Amount),
    /// Whether the source matches chooses between the two.
    SourceIs(Filter, Amount, Amount),
    /// Whether a gift was promised.
    Gifted(Amount, Amount),
    /// Levels a Class has beyond the first.
    LevelsGained,
    /// Whether a creature died this turn chooses between the two.
    Morbid(Amount, Amount),
    /// Something about several cards or players.
    Of(Group, Measure),
    /// How many of the cards in a zone share their most frequent name.
    MostCardName(Vec<Zone>, Filter),
    /// A number these players have, put together.
    OfPlayers(PlayerFold, Defined, PlayerTrait),
    /// What a player has done or reached: cards of that kind in a zone, at least so many.
    Reached(Milestone),
    Players(Defined),
    /// 1 during one of these phases, otherwise 0.
    During(Vec<Phase>),
}

/// How the numbers of several players make one. Without any player it is always 0.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerFold {
    Sum,
    Highest,
    Lowest,
    /// How many players have a number like that.
    Like(Cmp, Amount),
}

/// A number every player has.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerTrait {
    Life,
    CardsIn(Zone),
    /// Cards that match, as seen by the player.
    Valid(Vec<Zone>, Filter),
    Entered {
        to: Zone,
        from: Option<Zone>,
        card: Filter,
    },
    Drawn,
    Discarded,
    LandsPlayed,
    TopManaValue,
    Descended,
    Counters(CounterKind),
    /// How often the Ring tempted them.
    Tempted,
    Speed,
}

/// Something a player has or has not, that cards ask about by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Milestone {
    Threshold,
    Metalcraft,
    Delirium,
    Hellbent,
    Monarch,
    Blessing,
    MaxSpeed,
    Night,
    /// A land entered under your control this turn.
    Landfall,
    /// A permanent you controlled left the battlefield this turn.
    Revolt,
}

/// Cards or players to be counted or measured.
#[derive(Clone, Debug, PartialEq)]
pub enum Group {
    Defined(Defined),
    /// The card in the event that triggered, as it was then or still is.
    TriggerCard,
    Cards(Vec<Zone>, Filter),
    /// Cards put into a zone this turn, as they were then.
    Entered {
        to: Zone,
        from: Option<Zone>,
        card: Filter,
    },
    /// Cards that left a zone this turn, as they were before.
    Left(Zone, Filter),
    /// Those that match.
    Where(Box<Group>, Filter),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Measure {
    Count,
    /// The same without players, who are no cards.
    Cards,
    Each(Fold, Trait),
    /// How many different ones they have together.
    Colors,
    Names,
    CardTypes {
        permanent: bool,
    },
    CreatureTypes,
    BasicLandTypes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    Sum,
    Greatest,
    Least,
    Different,
}

/// A number every card has.
#[derive(Clone, Debug, PartialEq)]
pub enum Trait {
    Power,
    Toughness,
    ManaValue,
    Colors,
    Counters(CounterKind),
    AllCounters,
    /// The X paid for it.
    X,
    /// Symbols of any of these colors in its mana cost.
    Symbols(Colors),
}

#[derive(Clone, Debug, PartialEq)]
pub enum MathOp {
    Plus(Amount),
    Minus(Amount),
    /// `n - value`
    From(Amount),
    Times(Amount),
    HalfUp,
    HalfDown,
    Max(Amount),
    Min(Amount),
    /// Nothing, if divided by zero.
    DivideUp(Amount),
    DivideDown(Amount),
    Remainder(Amount),
    ThirdUp,
    ThirdDown,
    Absolute,
    NotNegative,
    Negate,
}

/// Players or cards an effect refers to without targeting them.
#[derive(Clone, Debug, PartialEq)]
pub enum Defined {
    Source,
    You,
    Opponents,
    Players,
    /// The nearest targets: this effect's, or else those of an effect before it.
    Targets,
    /// Everything the whole spell or ability targets.
    AllTargets,
    /// The nearest targets that are players, or those that are cards.
    TargetedPlayers,
    TargetedCards,
    /// Targets of the nearest effect before this one that has any.
    ParentTargets,
    Remembered,
    /// Remembered cards as they were, not wherever they are now.
    RememberedLki,
    /// Cards the source has imprinted.
    Imprinted,
    /// Cards exiled with the source.
    ExiledWith,
    /// Cards from the top of your library, or the bottom one.
    TopOfLibrary(Box<Amount>),
    /// The top third of your library, rounded up or down.
    TopThird {
        down: bool,
    },
    BottomOfLibrary,
    TopOfGraveyard,
    /// Matching cards in a zone.
    Valid(Zone, Filter),
    /// Those of them that match.
    Where(Box<Defined>, Filter),
    /// All of these.
    All(Vec<Defined>),
    /// What something is attached to.
    HostOf(Box<Defined>),
    /// What is attached to something.
    AttachmentsOf(Box<Defined>),
    /// What the source is attached to.
    AttachedTo,
    /// The player it enchants.
    EnchantedPlayer,
    /// Who gets its gift.
    Promised,
    TriggerCard,
    /// The other object of the event: what was damaged, the blocker, ...
    TriggerTarget,
    TriggerPlayer,
    DefendingPlayer,
    /// What the event has under this name.
    Event(Key),
    ActivePlayer,
    ChosenCards,
    ChosenPlayer,
    /// All players without some of them.
    Except(Box<Defined>, Box<Defined>),
    /// The first card among them.
    First(Box<Defined>),
    /// The card or player that the event a replacement effect changes is about.
    Replaced,
    /// Where the damage comes from.
    ReplacedSource,
    /// The card an effect in the command zone comes from.
    EffectSource,
    /// What a delayed trigger remembers, as it was then.
    Recalled,
    /// These cards wherever they are now, even if they have moved since.
    Now(Box<Defined>),
    /// Controllers of these cards.
    ControllerOf(Box<Defined>),
    OwnerOf(Box<Defined>),
}

impl Defined {
    /// Whether this can only ever be players.
    pub fn is_player(&self) -> bool {
        match self {
            Self::You
            | Self::Opponents
            | Self::Players
            | Self::TriggerPlayer
            | Self::DefendingPlayer
            | Self::ControllerOf(_)
            | Self::OwnerOf(_) => true,
            Self::Now(d) => d.is_player(),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub value: Amount,
    pub cmp: Cmp,
    pub to: Amount,
}

impl Condition {
    pub(crate) fn kicked() -> Self {
        let value = Amount::Count(Box::new(Count::Kicked(Amount::Fixed(1), Amount::Fixed(0))));
        Self { value, cmp: Cmp::Ge, to: Amount::Fixed(1) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TargetSpec {
    pub filter: Filter,
    pub zones: Vec<Zone>,
    pub min: Amount,
    pub max: Amount,
    /// Not something an earlier part of the same spell targets.
    pub unique: bool,
    /// How much the targets share between them, each getting at least one.
    pub divide: Option<Amount>,
    /// Who chooses them, if that is not whoever the spell or ability belongs to.
    pub chooser: Option<Defined>,
    /// A spell only counts if it targets something like this.
    pub targeting: Option<Filter>,
    pub limits: Vec<TargetLimit>,
}

/// A rule about which targets go together.
#[derive(Clone, Debug, PartialEq)]
pub enum TargetLimit {
    /// Controlled, or owned outside the battlefield, by one of these players.
    ControllerIn(Defined),
    SameController,
    DifferentControllers,
    /// One for each player. A target whose controller changes is no longer legal.
    EachPlayer,
    /// The mana values add up to no more than this.
    TotalManaValue(Amount),
    TotalPower(Amount),
    DifferentManaValue,
    DifferentNames,
    SameCreatureType,
    NoSharedCreatureType,
    SameToughness,
    SameCardType,
    /// Has a card type in common with these, maybe only one of some.
    TypeOf(Defined, Vec<CoreType>),
    /// Also matches this.
    Kind(Filter),
}

/// One step of a spell or ability, with whatever follows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    pub op: Op,
    pub target: Option<TargetSpec>,
    pub conditions: Vec<Condition>,
    pub unless: Option<Unless>,
    /// Later effects can refer to what this one targeted, and maybe to nothing else.
    pub remember_targets: bool,
    pub forget_others: bool,
    pub next: Option<Arc<Effect>>,
}

/// The effect does not happen if this is paid, or only then if `switched`.
#[derive(Clone, Debug, PartialEq)]
pub struct Unless {
    pub cost: Cost,
    pub payer: Defined,
    pub switched: bool,
}

/// How long a change from a spell or ability lasts. `You` is its controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Duration {
    EndOfTurn,
    /// The end of the turn after this one.
    EndOfNextTurn,
    Permanent,
    /// Even after the card has moved to another zone.
    Perpetual,
    EndOfCombat,
    /// Until the beginning of the next end step, whose ever it is.
    NextEndStep,
    YourNextTurn,
    YourNextUpkeep,
    YourNextEndStep,
    EndOfYourNextUntap,
    EndOfYourNextTurn,
    /// Phasing out does not end these.
    HostLeaves,
    HostLeavesOrEndOfTurn,
    HostLeavesOrEndOfCombat,
    ControlLost,
    /// As long as the source is on the battlefield.
    WhileThere,
    /// As long as you control the source.
    WhileControlled,
    /// As long as the source is tapped.
    WhileTapped,
    /// As long as the source is attached to what it is attached to now.
    WhileAttached,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Produced {
    /// Each colour that can be made; `COLORLESS_MANA` for colourless.
    pub kinds: u8,
    pub amount: Amount,
}

pub const COLORLESS_MANA: u8 = 32;
pub const ANY_COLOR: u8 = 31;

/// As the least number of modes of a [`Op::Charm`]: every mode that is possible.
pub const ALL_MODES: i32 = i32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fresh {
    ThisTurn,
    EverSince,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Only there to choose targets or to group other effects.
    Nothing,
    // `whose` limits an effect to the permanents or cards of these players
    Damage {
        to: Defined,
        amount: Amount,
        divided: bool,
        /// Who deals it, if not the source.
        by: Option<Defined>,
        /// Dealt later, at the same time as what effects after this one add to it.
        gather: bool,
    },
    DamageAll {
        whose: Option<Defined>,
        cards: Option<Filter>,
        players: Option<Defined>,
        amount: Amount,
    },
    Draw {
        who: Defined,
        amount: Amount,
    },
    GainLife {
        who: Defined,
        amount: Amount,
    },
    LoseLife {
        who: Defined,
        amount: Amount,
    },
    Pump {
        what: Defined,
        power: Amount,
        toughness: Amount,
        kws: KwSet,
        duration: Duration,
    },
    PutCounters {
        what: Defined,
        kind: CounterKind,
        amount: Amount,
    },
    PutCountersAll {
        whose: Option<Defined>,
        filter: Filter,
        kind: CounterKind,
        amount: Amount,
    },
    Destroy {
        what: Defined,
        regenerate: bool,
    },
    DestroyAll {
        whose: Option<Defined>,
        filter: Filter,
        regenerate: bool,
    },
    Sacrifice {
        who: Defined,
        filter: Filter,
        amount: Amount,
    },
    SacrificeSource,
    Tap {
        what: Defined,
    },
    Untap {
        what: Defined,
    },
    TapAll {
        whose: Option<Defined>,
        filter: Filter,
        untap: bool,
    },
    CounterSpell,
    Charm {
        modes: Vec<(Arc<Effect>, String)>,
        min: Amount,
        max: Amount,
        /// The same mode may be chosen more than once.
        repeat: bool,
        /// Not a mode that was chosen before, this turn or ever.
        fresh: Option<Fresh>,
    },
    /// Attach the source to the target.
    AttachSource,
    Mana(Produced),
    /// An effect from one of the files in `effects/`.
    Act(Arc<dyn Act>),
}

/// Only the same one; nothing needs to compare what is inside.
impl PartialEq for dyn Act {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::addr_eq(self, other)
    }
}

/// A cost, or an amount of mana that is worked out when it is paid.
#[derive(Clone, Debug, PartialEq)]
pub enum Price {
    Cost(Box<Cost>),
    Mana(Amount),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cost {
    pub mana: ManaCost,
    pub tap: bool,
    pub life: Option<Amount>,
    pub energy: Option<Amount>,
    pub sacrifice_source: bool,
    pub sacrifice: Option<(usize, Filter)>,
    pub exile_source: bool,
    /// Exile so many others, permanents you control or cards from your graveyard.
    pub exile_either: Option<(usize, Filter)>,
    pub discard: Option<(usize, Filter)>,
    pub remove_counters: Option<(CounterKind, i32)>,
    pub add_counters: Option<(CounterKind, i32)>,
    pub exile_from_grave: bool,
    /// Exile so many matching cards from your graveyard.
    pub exile_graves: Option<(usize, Filter)>,
    /// Exile so many matching cards from your hand.
    pub exile_hand: Option<(usize, Filter)>,
    /// Return so many matching permanents you control to their owners' hands.
    pub returns: Option<(usize, Filter)>,
    /// Whatever has to be paid besides that in a way that the rest already uses.
    pub also: Option<Box<Cost>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Activated {
    pub cost: Cost,
    pub effect: Arc<Effect>,
    pub zone: Zone,
    pub discard_source: bool,
    pub sorcery_speed: bool,
    pub your_turn: bool,
    pub per_turn: Option<u32>,
    /// A planeswalker's: only one of them each turn.
    pub loyalty: bool,
    /// It works once for as long as the card stays.
    pub once: bool,
    /// It costs that much less in the turn the card entered.
    pub power_up: bool,
    /// Not once a later combat phase of the turn has begun.
    pub first_combat: bool,
    pub conditions: Vec<Condition>,
    /// The cost as the script has it.
    pub cost_text: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    ZoneChange {
        from: Option<Vec<Zone>>,
        to: Option<Vec<Zone>>,
        card: Filter,
    },
    Attacks {
        card: Filter,
        alone: bool,
    },
    Blocks {
        card: Filter,
        attacker: Option<Filter>,
    },
    Blocked {
        card: Filter,
    },
    Phase {
        phases: Vec<Phase>,
        player: Filter,
        /// Only in the second main phase of a turn.
        second_main: bool,
    },
    SpellCast {
        card: Option<Filter>,
        player: Option<Filter>,
    },
    Damage {
        source: Option<Filter>,
        target: Option<Filter>,
        combat: Option<bool>,
    },
    LifeGained {
        player: Option<Filter>,
    },
    Drawn {
        card: Option<Filter>,
        player: Option<Filter>,
        /// Only the card that is this many-th the player draws in a turn.
        number: Option<i32>,
        /// Only the first card drawn in the player's draw step, or only others.
        first: Option<bool>,
    },
    Sacrificed {
        card: Option<Filter>,
        player: Option<Filter>,
    },
    Tapped {
        card: Filter,
    },
    Discarded {
        card: Option<Filter>,
        player: Option<Filter>,
        /// Who controls the spell or ability that says so.
        by: Option<Filter>,
    },
    /// Someone else got control of it.
    ChangedSides {
        card: Option<Filter>,
        from: Option<Filter>,
    },
    /// Whenever its conditions hold, unless it is on the stack already.
    State,
    /// Cards that one effect moved together.
    Moves {
        from: Option<Vec<Zone>>,
        to: Option<Vec<Zone>>,
    },
    /// Described by [`Trigger::tests`] alone.
    Watched(TriggerType),
    /// As soon as the stack is free, for triggers that a spell or ability makes while it resolves.
    Reflexive,
    /// Something its source remembers went from one of these zones to another, and became something
    /// else there.
    RememberedLeft {
        from: Vec<Zone>,
        to_any: bool,
    },
    Transformed {
        card: Filter,
    },
    TurnedUp {
        card: Filter,
    },
    /// A door of a Room opens, a particular one if `door` is set.
    Unlocked {
        card: Option<Filter>,
        player: Option<Filter>,
        door: Option<Face>,
    },
    /// Both doors of a Room are open now.
    FullyUnlocked {
        card: Option<Filter>,
        player: Option<Filter>,
    },
    /// A player has finished doing something with cards.
    Did {
        deed: Deed,
        player: Option<Filter>,
        /// At least one of the cards is like this.
        card: Option<Filter>,
        first: bool,
    },
    /// A creature sacrificed or tapped for another one, which is `by`.
    Used {
        how: Use,
        by: Option<Filter>,
        card: Option<Filter>,
    },
    Explored {
        explorer: Option<Filter>,
        found: Option<Filter>,
    },
    /// The source becomes the target of something an opponent controls.
    TargetedByOpponent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    Scry,
    Surveil,
    Shuffle,
    Seek,
    /// Milled everything that had to be.
    MillAll,
    BecomeMonarch,
    /// Day became night, or night day.
    ChangeTime,
    /// One or more players lost life.
    LoseLife,
    /// A Class reached this level.
    GainLevel(i32),
    /// The Ring tempts a player, who may have chosen a bearer.
    Tempt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Exploit,
    Enlist,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trigger {
    pub event: Event,
    pub effect: Arc<Effect>,
    /// Who controls the triggered ability, if not who controls its source.
    pub controller: Option<Defined>,
    /// Who may decide that it does nothing.
    pub optional: Option<Defined>,
    /// Checked when the event happens and, with `recheck`, again on resolution.
    pub conditions: Vec<Condition>,
    pub recheck: bool,
    pub per_turn: Option<u32>,
    /// How often it may resolve each turn.
    pub resolves_per_turn: Option<u32>,
    pub tests: Vec<Test>,
    /// Which chapter of a Saga it is.
    pub chapter: Option<i32>,
    /// What the script calls its ability. Triggers that share it share its limits.
    pub name: String,
    /// Paid when it resolves, or nothing happens.
    pub cost: Option<Cost>,
    pub text: String,
    /// Where the card has to be. `None` is anywhere.
    pub zones: Option<Vec<Zone>>,
    /// Whether the effect in the command zone that has it is over once it has triggered.
    pub once: bool,
    /// Happens at once instead of using the stack. Not a triggered ability as far as the rules go.
    pub immediate: bool,
}

impl Trigger {
    /// An ability of a permanent that triggers every time.
    pub fn new(event: Event, effect: Arc<Effect>, text: impl Into<String>) -> Self {
        Self {
            event,
            effect,
            optional: None,
            controller: None,
            conditions: Vec::new(),
            recheck: true,
            per_turn: None,
            resolves_per_turn: None,
            tests: Vec::new(),
            zones: Some(vec![Zone::Battlefield]),
            chapter: None,
            name: String::new(),
            cost: None,
            text: text.into(),
            once: false,
            immediate: false,
        }
    }

    /// Whether it does anything while its card is in this zone.
    pub fn works_in(&self, zone: Zone) -> bool {
        self.zones.as_ref().is_none_or(|z| z.contains(&zone))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Affected {
    /// Cards, players or both.
    Filter(Filter),
    /// The source, if the filter matches it.
    Source(Option<Filter>),
    /// The permanent the source is attached to.
    AttachedTo(Option<Filter>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Static {
    /// Something that is forbidden, allowed or required.
    Law(Law),
    MayPlay(Box<MayPlay>),
    /// Shows hidden cards to its controller, or to everyone.
    Look {
        affected: Filter,
        zones: Vec<Zone>,
        everyone: bool,
        conditions: Vec<Condition>,
    },
    Continuous {
        affected: Affected,
        modifiers: Box<Modifiers>,
        conditions: Vec<Condition>,
        /// Where the source has to be.
        zones: Vec<Zone>,
        /// Where the cards are that a filter can find.
        affected_zones: Vec<Zone>,
        /// Defines what the card itself is, wherever it is.
        cda: bool,
    },
    /// What it costs to attack this player, or anyone.
    AttackCost {
        attacker: Filter,
        defender: Option<Filter>,
        cost: Price,
        conditions: Vec<Condition>,
    },
    /// What it costs to block this attacker, or anything.
    BlockCost {
        blocker: Filter,
        attacker: Option<Filter>,
        cost: Price,
        conditions: Vec<Condition>,
    },
    /// Keeps something away from the card that has it.
    Guard(Guard),
}

/// Which face of a card counts. Java: `CardStateName`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Face {
    /// The front, or both halves of a split card together.
    #[default]
    Original,
    /// The back of a double-faced card.
    Backside,
    Flipped,
    LeftSplit,
    RightSplit,
    /// The other spell on the card: an Adventure or Omen.
    Secondary,
    PreparedSpell,
    /// A 2/2 creature without anything else.
    FaceDown,
    /// A Room with both doors locked.
    EmptyRoom,
    /// The front as an Aura. Java has no such state, but changes the types of the card.
    Bestowed,
    /// The front with other numbers and colours.
    Prototype,
}

/// Other ways to cast a card than for its mana cost. Java: `AlternativeCost`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Alt {
    /// Not an alternative cost in Java, but a second spell that does what both halves do.
    Fuse,
    /// Cast face down.
    FaceDown,
    /// A static ability of the card itself offers another cost.
    AltCost,
    Bestow,
    Blitz,
    Buyback,
    Dash,
    Disturb,
    Entwine,
    Escape,
    Evoke,
    Flashback,
    Foretold,
    JumpStart,
    Madness,
    Mayhem,
    MTMtE,
    /// As if it had flash, for more.
    MayFlash,
    Overload,
    Plotted,
    Prototype,
    Retrace,
    Sneak,
    Spectacle,
    Surge,
    /// Not an alternative cost in Java, which only lets it be cast when the time has come.
    Suspended,
    Warp,
    WebSlinging,
}

/// Things to do with a card that neither use the stack nor cast it. Java: `AbilityStatic`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Special {
    TurnUp,
    /// Turn a manifested creature face up for its mana cost.
    Unmanifest,
    Foretell,
    Plot,
    Suspend,
    /// Open the other door of a Room.
    UnlockLeft,
    UnlockRight,
}

/// How the cost of an [`AltCast`] combines with what the spell costs anyway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pays {
    /// It is all there is to pay. Java: `copyWithDefinedCost`.
    Only,
    /// Instead of the mana cost. Java: `copyWithManaCostReplaced`.
    WithExtras,
    /// On top of everything else. Java: an `OptionalCost`.
    Adds,
}

/// A way to cast a card that its rules list.
#[derive(Clone, Debug, PartialEq)]
pub struct AltCast {
    pub alt: Alt,
    pub cost: Cost,
    pub pays: Pays,
    pub from: Zone,
    /// The face it is cast as, if it is another one.
    pub face: Option<Face>,
    /// What it does instead when cast like this.
    pub instead: Option<Arc<Effect>>,
    pub conditions: Vec<Condition>,
}

/// Tokens made of a card in the graveyard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mummy {
    /// A white Zombie.
    Embalm,
    /// A black 4/4 Zombie.
    Eternalize,
    /// A copy for each opponent to attack.
    Encore,
}

/// What allows playing a card that its owner could not play otherwise. Java: `CardPlayOption`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permit {
    /// It went on an adventure.
    Adventure,
    Warped,
    /// It is the spell of a prepared permanent.
    Prepared,
    /// Something lets it be played while it resolves.
    Effect,
    /// A [`Static::MayPlay`] of this card, by its position.
    Static(CardId, usize),
}

/// Lets its controller play cards. Java: `StaticAbilityContinuous` with `MayPlay$`.
#[derive(Clone, Debug, PartialEq)]
pub struct MayPlay {
    pub affected: Filter,
    /// Where those cards have to be.
    pub zones: Vec<Zone>,
    /// Where the card with this ability has to be.
    pub active: Zone,
    /// Whether it allows more than playing for another cost from where it is possible anyway.
    pub elsewhere: bool,
    pub conditions: Vec<Condition>,
    /// Uses each turn.
    pub limit: Option<u32>,
    pub free: bool,
    pub cost: Option<Cost>,
    /// Paid in addition.
    pub raise: Option<Cost>,
    pub flash: bool,
    /// What the spell has to be.
    pub spell: Option<Filter>,
    pub exile: bool,
    /// Whether it also shows those cards, and if so whether to everyone.
    pub look: Option<bool>,
    /// Java: not `MayPlay$` but `Mode$ AlternativeCost` for spells of other cards.
    pub instead_of_mana: bool,
}

/// One way to play a card. The default is to cast its front for its mana cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Way {
    /// The face whose rules count.
    pub face: Face,
    /// Which of the [`CardRules::ways`] of that face.
    pub alt: Option<usize>,
    pub permit: Option<Permit>,
}

/// Something that is settled before a permanent begins to enter, or that only a few cards do. The rest
/// are replacement effects.
#[derive(Clone, Debug, PartialEq)]
pub enum Enters {
    Prepared,
    /// A counter or haste.
    Riot,
    /// It becomes day if it is neither day nor night.
    Day,
    /// So many counters if an opponent likes.
    Tribute(i32),
    /// So many counters for each of these sacrificed.
    Devour(Filter, i32),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardRules {
    pub name: String,
    /// `None` if it cannot be cast.
    pub mana_cost: Option<ManaCost>,
    pub colors: Colors,
    pub types: Arc<TypeLine>,
    pub power: i32,
    pub toughness: i32,
    /// Whether it has a power and toughness at all.
    pub sized: bool,
    pub kws: KwSet,
    /// Keywords that are more than a yes or no, such as those for abilities in the lists below.
    pub named: Vec<Named>,
    /// What the card does as a spell. Auras have an attach effect here, other permanents nothing.
    pub spell: Option<Arc<Effect>>,
    /// When it can be cast at all. Java: `SpellAbilityRestriction`.
    pub cast_only: Vec<Condition>,
    /// Paid in addition to the mana cost.
    pub extra_cost: Cost,
    pub ways: Vec<Arc<AltCast>>,
    /// Cast from the graveyard instead of the hand, and then exiled.
    pub aftermath: bool,
    /// What it costs to turn it face up, and whether it then gets a +1/+1 counter.
    pub turn_up: Option<(Cost, bool)>,
    pub foretell: bool,
    pub plot: Option<Cost>,
    pub madness: Option<Cost>,
    pub miracle: Option<Cost>,
    pub rebound: bool,
    /// How many times it has cascade.
    pub cascade: u32,
    /// What it costs to make a token of it from the graveyard.
    pub mummy: Option<(Cost, Mummy)>,
    /// The mana cost, power and toughness of its smaller version.
    pub prototype: Option<(ManaCost, i32, i32)>,
    /// Time counters and cost.
    pub suspend: Option<(Amount, Cost)>,
    /// Exiled instead of going to a graveyard.
    pub exiled_instead: bool,
    pub daybound: bool,
    pub nightbound: bool,
    pub kicker: Option<Cost>,
    /// What an opponent gets if the player promises it while casting this.
    pub gift: Option<Arc<Effect>>,
    pub activated: Vec<Arc<Activated>>,
    pub triggers: Vec<Arc<Trigger>>,
    pub statics: Vec<Arc<Static>>,
    pub replacements: Vec<Arc<Replacement>>,
    pub enters: Vec<Enters>,
    /// The last chapter of a Saga.
    pub chapters: i32,
    /// What it may do from an opening hand, and whether only for a player who does not go first.
    pub opening: Vec<(Arc<Effect>, bool)>,
    pub enchant: Option<Filter>,
    /// What it can be spliced onto, and for how much.
    pub splice: Option<(Filter, Cost)>,
    /// Whether a static ability functions somewhere else than on the battlefield.
    pub works_elsewhere: bool,
    pub oracle: String,
    pub layout: Layout,
    /// The face this describes.
    pub face: Face,
    /// The other faces. Only the front has them.
    pub faces: Vec<Arc<CardRules>>,
    /// Set where the mana value does not come from the mana cost: the back of a transforming card has
    /// that of its front.
    pub mana_value: Option<i32>,
}

impl CardRules {
    /// The rules of a face. A card without that face only has its front.
    pub fn face(self: &Arc<Self>, face: Face) -> Option<&Arc<Self>> {
        if face == Face::FaceDown {
            return Some(&crate::faces::FACE_DOWN);
        }
        if face == Face::EmptyRoom {
            return Some(&crate::faces::EMPTY_ROOM);
        }
        if self.face == face { Some(self) } else { self.faces.iter().find(|f| f.face == face) }
    }

    pub fn is(&self, t: CoreType) -> bool {
        self.types.is(t)
    }

    pub fn can_be_damaged(&self) -> bool {
        use CoreType as T;
        self.is(T::Creature) || self.is(T::Planeswalker) || self.is(T::Battle)
    }

    pub fn is_permanent(&self) -> bool {
        use CoreType as T;
        [T::Artifact, T::Creature, T::Enchantment, T::Land, T::Planeswalker, T::Battle].iter().any(|t| self.is(*t))
    }
}

impl Event {
    /// What scripts call this kind of event.
    pub fn mode(&self) -> &'static str {
        match self {
            Self::ZoneChange { .. } | Self::RememberedLeft { .. } => "ChangesZone",
            Self::Attacks { .. } => "Attacks",
            Self::Blocks { .. } => "Blocks",
            Self::Blocked { .. } => "AttackerBlocked",
            Self::Phase { .. } => "Phase",
            Self::SpellCast { .. } => "SpellCast",
            Self::Damage { .. } => "DamageDone",
            Self::LifeGained { .. } => "LifeGained",
            Self::Drawn { .. } => "Drawn",
            Self::Sacrificed { .. } => "Sacrificed",
            Self::Tapped { .. } => "Taps",
            Self::Discarded { .. } => "Discarded",
            Self::ChangedSides { .. } => "ChangesController",
            Self::TargetedByOpponent => "BecomesTarget",
            Self::Did { deed, .. } => match deed {
                Deed::Scry => "Scry",
                Deed::Surveil => "Surveil",
                Deed::Shuffle => "Shuffled",
                Deed::Seek => "SeekAll",
                Deed::MillAll => "MilledAll",
                Deed::BecomeMonarch => "BecomeMonarch",
                Deed::ChangeTime => "DayTimeChanges",
                Deed::LoseLife => "LifeLostAll",
                Deed::GainLevel(_) => "ClassLevelGained",
                Deed::Tempt => "RingTemptsYou",
            },
            Self::Transformed { .. } => "Transformed",
            Self::TurnedUp { .. } => "TurnFaceUp",
            Self::Unlocked { .. } => "UnlockDoor",
            Self::FullyUnlocked { .. } => "FullyUnlock",
            Self::Used { how: Use::Exploit, .. } => "Exploited",
            Self::Used { how: Use::Enlist, .. } => "Enlisted",
            Self::Explored { .. } => "Explores",
            Self::Reflexive => "Immediate",
            Self::State => "Always",
            Self::Moves { .. } => "ChangesZoneAll",
            Self::Watched(mode) => mode.name(),
        }
    }

    /// Whether an ability that triggers on this still does when its source has left too.
    pub fn looks_back(&self) -> bool {
        match self {
            Self::Sacrificed { .. } | Self::Used { how: Use::Exploit, .. } => true,
            Self::ZoneChange { from, to, .. } | Self::Moves { from, to } => {
                let has = |zones: &Option<Vec<Zone>>, z| zones.as_ref().is_some_and(|l| l.contains(&z));
                has(from, Zone::Battlefield)
                    || has(from, Zone::Graveyard) && to.as_deref() != Some(&[Zone::Battlefield])
                    || has(to, Zone::Library)
                    || has(to, Zone::Hand)
            }
            _ => false,
        }
    }
}

impl Op {
    /// What is divided among the targets, if anything is.
    pub(crate) fn divided(&self) -> Option<&Amount> {
        match self {
            Self::Damage { amount, divided: true, .. } => Some(amount),
            Self::Act(act) => act.divided(),
            _ => None,
        }
    }
}

impl Effect {
    /// Whether it has modes that all happen.
    pub(crate) fn is_all_modes(&self) -> bool {
        matches!(&self.op, Op::Charm { min: Amount::Fixed(ALL_MODES), .. })
    }

    /// This effect with another one after everything that is chained to it.
    pub(crate) fn then(&self, last: &Arc<Self>) -> Arc<Self> {
        let next = self.next.as_ref().map_or_else(|| Arc::clone(last), |next| next.then(last));
        Arc::new(Self { next: Some(next), ..self.clone() })
    }

    /// This effect and everything chained after it.
    pub fn chain(&self) -> impl Iterator<Item = &Self> {
        std::iter::successors(Some(self), |e| e.next.as_deref())
    }
}

impl Effect {
    /// Whether this is bad for what it targets. Only a hint for players choosing targets.
    pub fn is_harmful(&self) -> bool {
        let negative = |a: &Amount| match a {
            Amount::Fixed(n) => *n < 0,
            Amount::Math(_, ops) => ops.contains(&MathOp::Negate),
            Amount::Count(_) => false,
        };
        match &self.op {
            Op::Damage { .. }
            | Op::LoseLife { .. }
            | Op::Destroy { .. }
            | Op::Sacrifice { .. }
            | Op::Tap { .. }
            | Op::CounterSpell => true,
            Op::Pump { power, toughness, kws, .. } => {
                negative(power) || negative(toughness) || kws.has(Kw::CantBlock) || kws.has(Kw::CantAttack)
            }
            Op::Act(act) => act.is_harmful(),
            Op::PutCounters { kind, .. } => *kind == CounterKind::M1M1,
            _ => false,
        }
    }
}
