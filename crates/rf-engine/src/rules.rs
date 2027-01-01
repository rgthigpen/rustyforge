//! What the engine runs: card scripts with every string resolved to something typed.
//!
//! [`crate::lower`] builds these. A script that uses anything not represented here is rejected
//! as a whole, so a card in a game always does everything it says.

use std::sync::Arc;

use rf_cards::mana::{Colors, ManaCost, ManaSymbol};
use rf_cards::script::Layout;
use rf_cards::types::{TypeChange, TypeLine};
use rf_cards::{CoreType, Supertype, TriggerType};

use crate::amounts::Measured;
use crate::crew::Ridden;
use crate::effects::Act;
use crate::effects::dungeon::Room;
use crate::filters::Fact;
pub use crate::layers::{
    AbilityChange, Blocks, Borrowed, Casting, ColorChange, CopiedAbilities, CopiedFrom, Gained, LandPlays, Losing,
    MaxHand, Modifiers, Named, SharedKeywords, UntapLimit, Votes,
};
use crate::protection::Guard;
use crate::replace::Replacement;
use crate::state::{CardId, Obj, Paid};
use crate::statics::Law;
use crate::watched::{Key, SpellFilter, Test};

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
    TramplesOver = "tramples over planeswalkers",
    Shadow = "Shadow",
    Horsemanship = "Horsemanship",
    Ascend = "Ascend",
    Storied = "Storied",
    Phasing = "Phasing",
    SplitSecond = "Split second",
    Enlist = "Enlist",
    StartYourEngines = "Start your engines",
    Infect = "Infect",
    Banding = "Banding",
    Reconfigure = "can be taken off again",
    Wither = "Wither",
    CantBlock = "can't block",
    CantAttack = "can't attack",
    MustAttack = "attacks if able",
    Unblockable = "can't be blocked",
    MayStayTapped = "may stay tapped",
    MustBeBlocked = "must be blocked if able",
    Lure = "all creatures able to block it do so",
    MustBeBlockedByOne = "must be blocked by exactly one creature if able",
    MustBeBlockedByTwo = "must be blocked by two or more creatures if able",
    StaysTapped = "doesn't untap during your next untap step",
    AttacksOnlyAlone = "can only attack alone",
    NotAttackingAlone = "can't attack alone",
    NotBlockingAlone = "can't block alone",
    AttacksWithTwo = "can't attack unless two others do",
    BlocksWithTwo = "can't block unless two others do",
    DiesToOneSource = "can't be destroyed by lethal damage from several sources",
    AttacksWithStronger = "can't attack unless one with greater power does",
    BlocksWithStronger = "can't block unless one with greater power does",
    AttacksWithBlackOrGreen = "can't attack unless a black or green creature does",
    FlameBurst = "counts as Flame Burst",
    MuscleBurst = "counts as Muscle Burst",
    ReturnsAsItUntaps = "is returned to its owner's hand as your permanents untap",
    NotRedirected = "damage to it can't be redirected",
    BuysCounters = "lets more mana be paid for creature spells, for a +1/+1 counter each",
    DiesByPower = "dies to as much damage as its power",
    // these are for players
    AssignsDamageOfAttackers = "assigns the combat damage of creatures attacking them",
    PaysLifeForBlack = "may pay 2 life instead of {B}",
    // Java: `GameActionUtil.getAlternativeCosts`
    Piracy = "may tap lands they don't control for mana, to cast spells",
    // Java: `SpellAbilityRestriction.checkZoneRestrictions`
    ShamansTrance = "may play lands and cast spells from all graveyards",
    // only to be seen: Raging River's piles
    LeftPile = "\"Left\" pile",
    RightPile = "\"Right\" pile",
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
    /// Where commanders wait, and objects that are no cards, such as the monarch.
    Command,
    PhasedOut,
    /// Java keeps these apart from the command zone, which they belong to.
    AttractionDeck,
    ContraptionDeck,
    /// Planes and phenomena, face down, in the order they will be met.
    PlanarDeck,
    StickerSheets,
    Junkyard,
    /// What a player owns outside the game.
    Sideboard,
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
    Defense,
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

    /// The kind with this name.
    pub fn named(name: &str) -> Self {
        crate::lower::counter_kind(name).unwrap_or_else(|_| Self::Named(name.into()))
    }

    /// As people say it: "+1/+1", "loyalty", "stun".
    pub fn said(&self) -> String {
        match self {
            Self::P1P1 => "+1/+1".to_owned(),
            Self::M1M1 => "-1/-1".to_owned(),
            Self::Named(n) => match n.as_bytes() {
                [a @ (b'P' | b'M'), p @ b'0'..=b'9', b @ (b'P' | b'M'), t @ b'0'..=b'9'] => {
                    let sign = |s: &u8| if *s == b'P' { '+' } else { '-' };
                    format!("{}{}/{}{}", sign(a), char::from(*p), sign(b), char::from(*t))
                }
                _ => n.to_lowercase(),
            },
            other => other.name().to_lowercase().replace('_', " "),
        }
    }

    /// As Forge writes it.
    pub fn name(&self) -> &str {
        match self {
            Self::P1P1 => "P1P1",
            Self::M1M1 => "M1M1",
            Self::Loyalty => "LOYALTY",
            Self::Defense => "DEFENSE",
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
    /// Both even or both odd.
    SameParity,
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
            Self::SameParity => a % 2 == b % 2,
        }
    }
}

impl Filter {
    /// `Card`
    pub fn any_card() -> Self {
        Self(vec![Alternative { negated: false, base: Base::Card, props: Vec::new() }])
    }

    /// `Card.Self`
    pub fn itself() -> Self {
        Self(vec![Alternative { negated: false, base: Base::Card, props: vec![(false, Prop::SelfCard)] }])
    }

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
    /// An effect that is called that.
    Boon,
    /// Anything that is only there to have an effect, emblems included.
    Effect,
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
    /// One of these colors, as a source of damage.
    SourceColor(Colors),
    /// The same card as the source, even if it has moved since.
    SelfCard,
    /// The source, and it has not been anywhere else since.
    Strictly,
    Other,
    /// It is about to enter the battlefield together with the source.
    EntersNow,
    /// The source haunts it.
    Haunted,
    /// It has cycling or typecycling.
    Cycles,
    /// A battle that one of these players protects, or an opponent.
    ProtectedBy(Option<Box<Defined>>),
    /// The source is encoded on it.
    Encoded,
    /// In exile with suspend and a time counter.
    Suspended,
    /// Owned by the owner of the source.
    SharesOwner,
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
    /// One particular kicker was paid, or it was bargained.
    Paid(Extra),
    /// Its controller has not had an upkeep with it yet.
    NewSinceUpkeep,
    Historic,
    /// Its controller is the player the source attacks.
    DefenderControls,
    /// The source is attached to it.
    HasSourceAttached,
    Enchanted,
    Equipped,
    EnteredThisTurn,
    Commander,
    InZone(Zone),
    Power(Cmp, Amount),
    Toughness(Cmp, Amount),
    ManaValue(Cmp, Amount),
    Counters(CounterKind, Cmp, i32),
    HasCounters,
    ChosenType,
    CopiedSpell,
    /// This player and no other. Only written by the engine itself.
    Seat(u8),
    /// Its mode with this name was chosen as it entered.
    ChosenMode(String),
    /// Of the first chosen colour, or of any of them.
    ChosenColor(bool),
    /// What a keyword says about the card that gives it.
    Given(OfGiver),
    /// With the basic land type of the chosen colour. Java: `AssociatedWithChosenColor`.
    ChosenLand,
    Fact(Fact),
    /// It shows its back.
    BackSide,
    Transformed,
    /// It has two faces that count one at a time.
    DoubleFaced,
    CanTransform,
    AdventureCard,
    /// The oldest edition that has a card with this name is this one, or no edition has any. Java: `set...`.
    FirstIn(String),
    /// Can be returned to cast the source for "beam me up". Java: `StaticAbilityCantBeBeamedUp`.
    CanBeBeamedUp,
    /// Could have been declared as one more attacker. Java: `CombatUtil.couldAttackButNotAttacking`.
    CouldAttack,
    /// Java: `BorderColor...`. Basic lands are black there.
    Border(rf_cards::editions::Border),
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
    /// The source let it be cast. Java: `Spell.MayPlaySource`.
    CastThanksToSource,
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
    /// It can make mana of one of these kinds.
    Makes(u8),
    /// It has an activated ability that makes mana, or one that does not.
    ActivatedForMana(bool),
    Saddled,
    Suspected,
    Solved,
    Harnessed,
    Diving,
    /// Crewed or saddled the source this turn.
    CrewedThisTurn,
    SaddledThisTurn,
    /// The source crewed it this turn.
    CrewedBySource,
    /// Its gift was promised.
    Gifted,
    /// A spell with exactly one target.
    SingleTarget,
    Toxic,
    /// Paired with something, or with the source.
    Paired,
    PairedWithSource,
    Monarch,
    Initiative,
    /// Has a color that no other is more common than among permanents.
    SharesMostCommonColor,
    /// The spell or ability that the event is about could target it with everything that has targets.
    FitsSpell(Defined),
    /// Has a color of the mana that the event made.
    SharesMadeColor,
    /// Whether this color is the most common one among permanents, whatever the card is.
    MostCommonColor(Colors),
    /// For players: has noted the source under this name.
    Noted(String),
    /// For players: was attacked in this combat.
    Attacked,
    /// Has ventured into a dungeon this turn.
    Ventured,
    Blessed,
    /// A player with at least so many poison counters.
    HasPoison(i32),
    ExiledWithSource,
    /// By the card that made the effect.
    ExiledWithEffectSource,
    /// As a spell.
    CastThisTurn,
    /// It is the spell that the source is or was.
    SameCast,
    /// An Aura that can enchant just this.
    Enchants(Filter),
    /// By the script name of the keyword.
    Landwalk(String),
    /// This player, as someone else refers to them.
    Is(Box<Defined>),
    ActivePlayer,
    /// Has at least one card there.
    HasCardsIn(Zone),
    /// A card like that.
    Look(Box<crate::looks::Look>),
    /// A player like that.
    Player(Box<crate::players::PlayerIs>),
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

/// Parts of keywords that are put in when they are given. Java: `StaticAbilityContinuous`, where `AddKeyword$` is
/// read.
#[derive(Clone, Debug, PartialEq)]
pub enum OfGiver {
    /// Has one of the colors of the permanents you control, or none if they have none.
    ColorsYouCtrl,
    /// Has a color that your commanders do not have. Colorless if they have them all.
    NotIdentity,
    /// You control a land of this type.
    YourBasic(String),
    /// Its mana value is not the number that was chosen.
    NotChosenNumber,
    /// It has a color of the card that has the keyword.
    CardColors,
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
    /// Unspent mana of yours of these kinds.
    Unspent(u8),
    /// Counters that were removed to pay for this.
    CountersPaid,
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
    /// How many cards went to the bottom of the library in it.
    ScriedAway,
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
    /// This amount, where the engine does as the rules say and Java's code does not (see `Game::java_bug`).
    Marked(&'static str, Amount),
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
    LifeLostThisWay,
    /// How many cards a delayed trigger remembers.
    Recalled,
    /// An amount it remembers.
    RecalledAmount,
    RecalledPower,
    RecalledToughness,
    RecalledManaValue,
    ChosenNumber,
    /// The same to compare something with, which nothing is equal to if there is none.
    ChosenToCompare,
    /// How often you scried this turn.
    Scried,
    Surveilled,
    /// Damage dealt to the source this turn.
    DamageReceived,
    /// Damage dealt to these players this turn.
    DamageTaken(Defined),
    /// What is left of a shield that starts with this much.
    Shield(Amount),
    /// How much damage the source prevented the last time it did.
    Prevented,
    /// How much of something is about to happen, for what replaces it.
    Replaced,
    /// In a static: the amount with the affected card in place of the source.
    ForAffected(Amount),
    /// 1 if the creature that the event is about has more power or toughness than the source.
    Outgrown,
    /// 1 if more mana was spent on the spell that triggered this than the source's power or toughness.
    Outspent,
    /// 1 if any of these holds.
    AnyHolds(Vec<Condition>),
    /// How often the source has mutated.
    TimesMutated,
    /// 1 during the controller's turn, otherwise 0.
    YourTurn,
    /// How many combat phases of this turn are over.
    CombatsOver,
    /// How many have begun.
    Combats,
    /// Spells cast in the turn before this one: all of them, or the most by one player.
    SpellsLastTurn {
        by_one: bool,
    },
    /// How many players have the most life, or the most cards in hand.
    Leaders {
        hand: bool,
    },
    /// How many of the lowest dice will not count.
    IgnoredRolls,
    /// The highest of the dice that were just rolled.
    HighestRoll,
    Stickers(crate::effects::stickers::Stickers),
    Kicked(Amount, Amount),
    /// How often the kicker was paid.
    TimesKicked,
    /// How often this was paid for.
    Extra(Extra),
    /// About the mana that was spent to cast the source.
    SpentToCast(Spent),
    /// About the mana that was spent on this spell or ability.
    SpentOnThis(Spent),
    /// One of two amounts, depending on whether the first is at least that much.
    AtLeast(Amount, i32, Amount, Amount),
    /// Whether it is one of your main phases.
    OwnMain,
    Energy(Defined),
    /// Something about the cards the cost was paid with.
    PaidWith(Paid, OfCards),
    /// The second most common color among these permanents.
    SecondColor(Filter),
    /// Something about the dungeons you have completed.
    Dungeons(OfCards),
    /// The mana value of the source.
    SourceManaValue,
    /// Of the spell that is cast, as it is cast.
    SpellManaValue,
    /// Of the card that is played, with the face that is played.
    PlayedManaValue,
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
    /// Whether the player has planeswalked to a plane of this name this turn: 1 or 0.
    Planeswalked(String),
    /// What `StoreSVar` has kept for the player.
    Stored,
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
    AttractionsVisited,
    Rolls,
    TopManaValue,
    Descended,
    /// How often commanders were cast from the command zone.
    CommanderCasts,
    StartingLife,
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
    Initiative,
    Blessing,
    /// Has bent all four elements in this turn.
    AllBent,
    EnduringStory,
    MaxSpeed,
    Night,
    /// A land entered under your control this turn.
    Landfall,
    /// A permanent you controlled left the battlefield this turn.
    Revolt,
    /// The same for any player.
    SomeRevolt,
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
    /// What its power and toughness stickers say.
    StickerPower,
    StickerToughness,
    /// How many supertypes, card types and subtypes it has.
    AllTypes,
    /// The X paid for it.
    X,
    /// The mana spent to cast it.
    ManaSpent,
    /// Symbols of any of these colors in its mana cost.
    /// Such symbols of the color that was chosen.
    ChosenSymbols,
    Symbols(Colors),
    /// How often it was cast from the command zone as a commander.
    CommanderCasts,
    Intensity,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Spent {
    All,
    /// Mana made by matching cards.
    From(Filter),
    Colors,
    OfKind(u8),
    /// How many of these colors there were.
    Among(u8),
}

/// What to count about the cards a cost was paid with.
#[derive(Clone, Debug, PartialEq)]
pub enum OfCards {
    Number,
    Matching(Filter),
    Power,
    /// The power of each counts as at least zero.
    TapPower,
    Toughness,
    ManaValue,
    Counters(CounterKind),
    /// Different card types.
    Types,
    /// Colors of each, added up.
    Colors,
    DifferentNames,
}

/// Something extra that can be paid while casting a spell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    Kicker,
    SecondKicker,
    Multikicker,
    Bargain,
    /// A cost that the card's text offers.
    Generic,
    Replicate,
    Squad,
    Offspring,
    Conspire,
    Casualty,
    /// Casualty with a number that its player names: one more than that number, or nothing.
    CasualtyX,
    Teamwork,
    /// The cost of another card, to pay one mana of this color less.
    Reduce(Pip),
    /// A number that is named before X, the first or the second one of the spell. Java: `Announce$`.
    Announced(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pip {
    W,
    U,
    B,
    R,
    G,
}

impl Extra {
    /// The name in recordings of Forge's games.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Kicker => "Kicker1",
            Self::SecondKicker => "Kicker2",
            Self::Multikicker => "MULTIKICKER",
            Self::Bargain => "Bargain",
            Self::Generic => "Generic",
            Self::Replicate => "REPLICATE",
            Self::Squad => "SQUAD",
            Self::Offspring => "OFFSPRING",
            Self::Conspire => "CONSPIRE",
            Self::Casualty => "CASUALTY",
            Self::CasualtyX => "CASUALTYX",
            Self::Teamwork => "Teamwork",
            Self::Reduce(Pip::W) => "ReduceW",
            Self::Reduce(Pip::U) => "ReduceU",
            Self::Reduce(Pip::B) => "ReduceB",
            Self::Reduce(Pip::R) => "ReduceR",
            Self::Reduce(Pip::G) => "ReduceG",
            Self::Announced(_) => "Announced",
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Kicker => 0,
            Self::SecondKicker => 1,
            Self::Multikicker => 2,
            Self::Bargain => 3,
            Self::Generic => 4,
            Self::Replicate => 5,
            Self::Squad => 6,
            Self::Offspring => 7,
            Self::Conspire => 8,
            Self::Casualty => 9,
            Self::Teamwork => 10,
            Self::Reduce(pip) => 11 + pip as usize,
            Self::Announced(n) => 16 + n as usize,
            Self::CasualtyX => 18,
        }
    }

    /// Whether it can be paid any number of times.
    pub const fn repeats(self) -> bool {
        matches!(self, Self::Multikicker | Self::Replicate | Self::Squad | Self::CasualtyX)
    }
}

/// How often each [`Extra`] was paid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extras([u8; 19]);

impl Extras {
    pub fn get(self, e: Extra) -> i32 {
        i32::from(self.0[e.index()])
    }

    pub fn with(mut self, e: Extra, n: i32) -> Self {
        self.0[e.index()] = u8::try_from(n).unwrap_or(u8::MAX);
        self
    }

    /// Java: `getKickerMagnitude`.
    pub fn times_kicked(self) -> i32 {
        self.get(Extra::Multikicker) + self.get(Extra::Kicker) + self.get(Extra::SecondKicker)
    }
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
    /// That many times with itself.
    Power(Amount),
    NotNegative,
    Negate,
}

/// Players or cards an effect refers to without targeting them.
#[derive(Clone, Debug, PartialEq)]
pub enum Defined {
    /// Of these, but not the players among them.
    OnlyCards(Box<Defined>),
    /// Of what was on the battlefield before the player lost who triggered this.
    LastField(Filter),
    Source,
    You,
    Opponents,
    /// Also those who have lost. Java: `Game.getRegisteredPlayers`.
    RegisteredOpponents,
    /// The player next to you, to the left if this is true.
    NextTo(bool),
    Players,
    /// The nearest targets: this effect's, or else those of an effect before it.
    Targets,
    /// Everything the whole spell or ability targets.
    AllTargets,
    /// The players among all of them.
    AllTargetedPlayers,
    /// The nearest targets that are players, or those that are cards.
    TargetedPlayers,
    TargetedCards,
    /// Targets of the nearest effect before this one that has any.
    ParentTargets,
    /// What the part itself targets that is carried out now, where a filter asks.
    ThisTargets,
    Remembered,
    /// Remembered cards as they were, not wherever they are now.
    RememberedLki,
    /// The players among what is remembered.
    RememberedPlayers,
    /// What the spell in the event targets.
    SpellTargets,
    /// The players who have paid for some of it.
    SpellPayers,
    /// Imprinted cards as they were, if they are not there any more.
    ImprintedLki,
    /// What the spell that the source was was paid with in this way.
    PaidWhenCast(Paid),
    /// What the spell or ability that the event is about was paid with in this way.
    PaidForEvent(Paid),
    /// The creatures that convoked the source.
    Convoked,
    /// Cards the source has imprinted.
    Imprinted,
    /// Cards exiled with the source.
    ExiledWith,
    /// Cards from the top of your library, or the bottom one.
    TopOfLibrary(Box<Amount>),
    /// The top card of every library. Java: `sharesCardTypeWith EachTopLibrary`.
    EachTopLibrary,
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
    /// The same where it is now, with everything else it was made of. Java: `TriggeredNewCard`.
    NewTriggerCard,
    /// The card that moved, as it was before that.
    TriggerCardBefore,
    /// The card that gives the ability, or the source itself.
    OriginalHost,
    /// The card that was remembered last.
    LastRemembered,
    /// Whoever cast the source.
    Caster,
    /// What that remembers.
    OriginalHostRemembered,
    /// The other object of the event: what was damaged, the blocker, ...
    TriggerTarget,
    TriggerPlayer,
    /// Who chose the modes, if that was an opponent.
    ModeChooser,
    DefendingPlayer,
    /// Whoever attacks, or whose creature the source blocks. Java: `AbilityUtils.getDefinedPlayers`.
    AttackingPlayer,
    /// Whom the source, or what it is attached to, is attacking.
    AttackedBySource,
    /// What the event has under this name.
    Event(Key),
    /// The same, asked about the event that led to a delayed trigger. Java: `Spawner>`.
    Spawned(Box<Defined>),
    ActivePlayer,
    ChosenCards,
    ChosenPlayer,
    /// All players without some of them.
    Except(Box<Defined>, Box<Defined>),
    /// The first card among them.
    First(Box<Defined>),
    /// The cards that targeted spells and abilities come from.
    TargetedSources,
    /// These, and whatever else could be targeted and shares a color with one of them. Java:
    /// `CardUtil.getRadiance`.
    Radiant(Box<Defined>),
    /// The cards the cost was paid with, as they were then.
    PaidWith(Paid),
    /// The card or player that the event a replacement effect changes is about.
    Replaced,
    /// Where the damage comes from.
    ReplacedSource,
    /// All the cards that the event is about.
    ReplacedCards,
    /// The card an effect in the command zone comes from.
    EffectSource,
    /// What a delayed trigger remembers, as it was then.
    Recalled,
    /// Opponents who voted for something that you voted for, or for something else.
    Voters {
        same: bool,
    },
    /// These cards wherever they are now, even if they have moved since.
    Now(Box<Defined>),
    /// Controllers of these cards.
    ControllerOf(Box<Defined>),
    OwnerOf(Box<Defined>),
    /// Players whose last flip for the source was that.
    Flipped {
        heads: bool,
    },
}

impl Defined {
    /// Whether this can only ever be players.
    pub fn is_player(&self) -> bool {
        match self {
            Self::You
            | Self::Opponents
            | Self::NextTo(_)
            | Self::Players
            | Self::TriggerPlayer
            | Self::ModeChooser
            | Self::DefendingPlayer
            | Self::AttackingPlayer
            | Self::AttackedBySource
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
    /// Only asked as they are chosen.
    pub at_first: Option<Filter>,
    /// Not something an earlier part of the same spell targets.
    pub unique: bool,
    /// How much the targets share between them, each getting at least one.
    pub divide: Option<Amount>,
    /// Who chooses them, if that is not whoever the spell or ability belongs to.
    pub chooser: Option<Defined>,
    /// Nobody chooses them.
    pub at_random: bool,
    /// Nor how many there are.
    pub random_number: bool,
    /// Spells and abilities on the stack only count if they target something like this.
    pub targeting: Option<Filter>,
    /// The effect also happens to whatever else could be targeted and shares a color with a target.
    pub radiance: bool,
    /// What is targeted are spells and abilities like this.
    pub spells: Option<SpellFilter>,
    /// Abilities on the stack can be targeted too, by what their card is. Java: `SpellAbility.canTargetSpellAbility`
    /// only leaves them out if the script says `TargetType$ Spell`, although the card may say "spell".
    pub any_ability: bool,
    pub limits: Vec<TargetLimit>,
}

/// A rule about which targets go together.
#[derive(Clone, Debug, PartialEq)]
pub enum TargetLimit {
    /// No more than what the part before targets.
    PowerUpTo,
    ManaValueUpTo,
    /// No more than the cards in its controller's graveyard.
    ManaValueUpToGraveyard,
    PowerUpToGraveyard,
    /// Controlled, or owned outside the battlefield, by one of these players.
    ControllerIn(Defined),
    SameController,
    DifferentControllers,
    /// One for each player. A target whose controller changes is no longer legal.
    EachPlayer,
    /// Controlled by the player who chooses them, and still so later.
    Choosers,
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
    /// Not one of these cards.
    NoneOf(Defined),
    /// What the script says it may target, when that names a kind of card that a static ability asks for
    /// (`SourceCanOnlyTarget`). Only written for those.
    Written(String),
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
    /// The source only remembers the mana spent on it: that much, and X this many times.
    pub remember_mana: Option<(i32, i32)>,
    pub forget_others: bool,
    pub next: Option<Arc<Effect>>,
}

/// The effect does not happen if this is paid, or only then if `switched`.
#[derive(Clone, Debug, PartialEq)]
pub struct Unless {
    pub cost: Cost,
    /// The mana cost of this card instead, with more or less generic mana.
    pub cost_of: Option<(Defined, i32)>,
    pub payer: Defined,
    pub switched: bool,
    /// What follows only happens if it was paid, or only if it was not.
    pub then: Option<bool>,
    /// The source remembers what was discarded for it.
    pub remember: bool,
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
    EndOfYourNextUpkeep,
    /// Until it is turned face down.
    FaceUp,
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
    /// As long as what it targets is.
    WhileTargetTapped,
    /// The next time state-based actions have been checked.
    StateActions,
    /// For each card it is about: until that card is turned face up.
    WhileFaceDown,
    EndOfCombatYourNextTurn,
    /// As long as the source is attached to what it is attached to now.
    WhileAttached,
}

/// The mana an effect makes. Kinds of mana are numbered 0 to 4 in WUBRG order, 5 is colorless.
#[derive(Clone, Debug, PartialEq)]
pub struct Produced {
    pub kinds: Kinds,
    pub amount: Amount,
    /// Each choice is this much mana of that kind.
    pub each: Option<Amount>,
    pub who: Defined,
    /// Who chooses its color, if not whoever gets it.
    pub chooser: Option<Defined>,
    /// Whoever controls the ability bends fire with it.
    pub firebends: bool,
    /// What is special about this mana, if anything.
    pub spec: Option<Arc<ManaSpec>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kinds {
    /// All of it the same kind, one of this set.
    One(u8),
    /// Each chosen separately.
    Each(u8),
    /// Each chosen separately, and none twice.
    Different(u8),
    /// Exactly this, as often as the amount says.
    Fixed(Vec<u8>),
    /// Each a color of a commander's identity. There are no commanders yet, and then it is none.
    Identity,
    /// Each one of the colors that were marked on the card before the game, or colorless if there are none.
    Marked,
    /// All of it one kind that other cards have or could make.
    Like(Like),
    /// The same, with each chosen separately.
    LikeEach(Like),
    /// The chosen color, or one of these kinds. `each` is chosen separately.
    Chosen { or: u8, each: bool },
    /// One of each color among these cards.
    ColorsOf(Valid),
    /// As much of each kind as the player has already.
    Again,
    /// What was spent on another ability of the source.
    Noted,
    /// What the colored symbols in the mana costs of these cards ask for, and maybe the generic mana.
    Symbols { of: Defined, generic: bool },
}

/// Java: `ManaReflected`.
#[derive(Clone, Debug, PartialEq)]
pub enum Like {
    /// A color of these.
    ColorOf(Valid),
    /// What the lands among these could make; only colors, or colorless too.
    MadeBy { cards: Valid, colorless: bool },
    /// What was made by whatever triggered this.
    Made { colorless: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Valid {
    Cards(Zone, Filter),
    Defined(Defined),
}

/// How mana can be spent and what happens then.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManaSpec {
    /// It can only be spent on one of these, if there are any.
    pub only: Vec<SaFilter>,
    /// It cannot be spent on generic mana.
    pub colored_only: bool,
    /// It stays in the pool until the end of the turn.
    pub persistent: bool,
    /// It stays in the pool until the end of combat.
    pub combat: bool,
    /// What a matching spell it is spent on enters with.
    pub counters: Option<(Filter, CounterKind, Amount)>,
    /// The same as an effect about the card, for when it is spent on an ability of that card.
    pub counters_later: Option<Arc<Effect>>,
    /// What a matching spell it is spent on gains.
    pub keywords: Option<(SaFilter, Arc<AbilityChange>, Duration)>,
    /// Triggers on the spell it is spent on being cast.
    pub trigger: Option<Arc<Trigger>>,
    /// A matching spell it is spent on cannot be countered.
    pub no_counter: Option<Filter>,
    /// It counts as made by whatever something has to be paid with. No card makes any; see `Game::allowed`.
    pub from_anything: bool,
}

/// A filter for spells and abilities (Java: `SpellAbility.isValid`).
#[derive(Clone, Debug, PartialEq)]
pub struct SaFilter {
    pub negated: bool,
    pub base: SaBase,
    pub props: Vec<(bool, SaProp)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaBase {
    Any,
    Spell,
    Activated,
    NotSpell,
    /// Turning something face up, foretelling and the like. Java: `AbilityStatic`.
    Special,
    /// Cumulative upkeep.
    Upkeep,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SaProp {
    ManaAbility,
    Loyalty,
    /// Its cost has {T}.
    Taps,
    Boasts,
    /// It is not the one that asks.
    Other,
    Exhausts,
    PowersUp,
    Tag(Tag),
    Kicked,
    Paid(Extra),
    YouControl,
    OpponentControls,
    ManaValue(Cmp, Amount),
    /// Its mana cost has an X, or colorless mana.
    CostHas(ManaSymbol),
    CastFrom(Zone),
    CastFor(Alt),
    Special(SpecialFor),
    /// Something about its card.
    Card(Prop),
    /// One of its targets is one of these.
    Targeting(Defined),
    /// Something is being paid for, and this can make no mana for any part of its mana cost.
    CantPayFor,
}

impl SaFilter {
    /// Only spells.
    pub(crate) fn spell() -> Self {
        Self { negated: false, base: SaBase::Spell, props: Vec::new() }
    }

    pub(crate) fn asks_targets(&self) -> bool {
        self.props.iter().any(|(_, p)| matches!(p, SaProp::Targeting(_)))
    }
}

/// What a special action is for, as far as mana can be limited to it. Java: `SpellAbilityProperty`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialFor {
    Unlock,
    Foretell,
    Plot,
    /// In whatever way.
    TurnUp,
    /// For a morph or megamorph cost.
    MorphUp,
    /// Manifested, but not cloaked.
    ManifestUp,
}

pub const COLORLESS_MANA: u8 = 32;
pub const ANY_COLOR: u8 = 31;

/// Kinds of mana that can be spent as though they were others. Java: `ManaConversionMatrix`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpendAs {
    /// What each kind counts as, itself included.
    also: [u8; 6],
    /// The only thing that it can count as.
    only: [u8; 6],
    /// Snow mana counts as every color, whatever kind it is. Java: `ManaConversionMatrix.snowForColor`.
    snow: bool,
}

impl Default for SpendAs {
    fn default() -> Self {
        Self { also: std::array::from_fn(|kind| 1 << kind), only: [63; 6], snow: false }
    }
}

impl SpendAs {
    /// Java: `AbilityUtils.applyManaColorConversion`.
    pub fn read(text: &str) -> Option<Self> {
        let mut out = Self::default();
        for pair in text.split(' ') {
            let (from, to, more) = match pair.split_once("->") {
                Some((from, to)) => (from, to, true),
                None => pair.split_once("<-").map(|(from, to)| (from, to, false))?,
            };
            let (from, to) = (mana_named(from)?, mana_named(to)?);
            for kind in (0..6).filter(|kind| from & (1 << kind) != 0) {
                if more {
                    out.also[kind] |= to;
                } else {
                    out.only[kind] &= to;
                }
            }
        }
        Some(out)
    }

    /// Both at once. Java: `applyCardMatrix`.
    pub fn and(self, other: Self) -> Self {
        Self {
            also: std::array::from_fn(|kind| self.also[kind] | other.also[kind]),
            only: std::array::from_fn(|kind| self.only[kind] & other.only[kind]),
            snow: self.snow | other.snow,
        }
    }

    /// The same, and snow mana as mana of any color.
    pub fn snow_as_any(self) -> Self {
        Self { snow: true, ..self }
    }

    /// The kinds of snow mana that can pay for a symbol that asks for one of these.
    pub fn paying_snow(&self, wanted: u8) -> u8 {
        if self.snow && wanted & ANY_COLOR != 0 { 63 } else { self.paying(wanted) }
    }

    /// The kinds that can pay for a symbol that asks for one of these.
    pub fn paying(&self, wanted: u8) -> u8 {
        (0..6).filter(|kind| self.also[*kind] & self.only[*kind] & wanted != 0).fold(0, |set, kind| set | 1 << kind)
    }
}

/// Java: `ManaAtom.fromConversion`.
fn mana_named(text: &str) -> Option<u8> {
    Some(match text {
        "AnyColor" => ANY_COLOR,
        "AnyType" => ANY_COLOR | COLORLESS_MANA,
        "White" => 1,
        "Blue" => 2,
        "Black" => 4,
        "Red" => 8,
        "Green" => 16,
        "C" | "Colorless" => COLORLESS_MANA,
        _ => (ANY_COLOR | COLORLESS_MANA) ^ mana_named(text.strip_prefix("non")?)?,
    })
}

/// As the least number of modes of a [`Op::Charm`]: every mode that is possible.
pub const ALL_MODES: i32 = i32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fresh {
    ThisTurn,
    /// In the last combat on a turn of its controller.
    LastCombat,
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
        /// Nobody has to choose any.
        optional: bool,
        /// Nobody chooses them, if these conditions hold.
        random: Option<Vec<Condition>>,
        /// What each mode is worth, if all of them together can only be worth `max`.
        prints: Vec<usize>,
        /// An opponent does, whom the player chooses first.
        by_opponent: bool,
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
    /// As much mana as something about the creature itself says.
    OfAttacker(Amount),
}

/// What something costs. Mana is paid after the parts whose [`Pay::order`] is negative and before
/// the others, as in Forge.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cost {
    pub mana: ManaCost,
    /// What an X in the mana is if the script works it out. Otherwise the player chooses it.
    pub x: Option<Amount>,
    /// The smallest X that may be chosen.
    pub x_min: i32,
    /// X is chosen although neither the mana nor an amount has one.
    pub announces: bool,
    /// How much of the generic mana can be paid by tapping artifacts and creatures instead.
    pub waterbend: Option<Amount>,
    /// What mana can be spent for it as though it were other mana.
    pub spend_as: Option<SpendAs>,
    /// The mana cost of the card too, which can be a different one for every card that gets this.
    pub own_mana: bool,
    /// What the spell or ability itself takes off: generic mana, or this mana that many times.
    pub less: Vec<(Amount, Option<ManaCost>)>,
    /// What the spell or ability itself adds.
    pub more: Vec<More>,
    /// Everything that is not mana, in the order it is paid.
    pub parts: Vec<Part>,
    /// Nobody is asked whether to pay it.
    pub mandatory: bool,
    /// More mana, as many times as the player chooses. That number is X.
    pub times_x: Option<ManaCost>,
    /// The largest X, if there is one, and the kind of mana that X has to be paid with.
    pub x_max: Option<Amount>,
    pub x_kind: Option<ManaSymbol>,
    /// Only mana of the color that the source has chosen can be spent on it.
    pub chosen_only: bool,
    /// The mana cost of this card as well, with so much less generic mana.
    pub mana_of: Option<(Defined, i32)>,
    /// The mana cost of the card that is exiled to pay this has to be paid too, after everything else.
    pub mana_of_exiled: bool,
    /// An X in that mana cost is what was paid for it.
    pub with_x: bool,
}

/// Java: the parameter `RaiseCost$`.
#[derive(Clone, Debug, PartialEq)]
pub enum More {
    Generic(Amount),
    Cost(Box<Cost>),
    /// What each mode costs, by its text.
    Modes(Vec<(String, Cost)>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub pay: Pay,
    /// How many or how much.
    pub amount: Amount,
    /// What it is paid with, in words for people (see `describe::cost_words`).
    pub said: Said,
}

/// Words about a part of a cost, from its script: a verb of its own, if it has one, and what it is paid with. They are
/// never part of what a cost is.
#[derive(Clone, Debug, Default)]
pub struct Said(pub Option<Arc<(Option<&'static str>, String)>>);

impl PartialEq for Said {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Which cards a part of a cost is paid with.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Source,
    /// The card that gives this ability to its source, see [`GIVER`].
    This(CardId),
    /// The whole hand.
    Hand,
    Random,
    /// The card that the payer drew last.
    LastDrawn,
    /// Every card there.
    All,
    Cards(Filter),
    /// Only those on top of where they are.
    OnTop(Filter),
    /// Cards like this that all have the same name, or none of them the same as another.
    Named(Filter, bool),
    /// Cards that share a color with the first of them.
    LikeColored,
    /// The same in these zones, instead of the usual one.
    InZones(Vec<Zone>, Filter),
    /// Cards that also have to be something together.
    Set(Filter, Together),
    /// Cards that all have one of their card types in common.
    OneType(Filter),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Together {
    /// That many card types among them.
    Types(usize),
    /// So many symbols of these colors in their mana costs.
    Symbols(Colors, i32),
    /// Exactly this mana value.
    ManaValue(Amount),
}

impl Together {
    /// Whether the cost says how many cards there are. Otherwise it is any number, and at least one.
    pub(crate) fn counts(&self) -> bool {
        matches!(self, Self::Types(_))
    }
}

/// Owners cards a part of a cost can be paid with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owners {
    Payer,
    Anyone,
    /// Anyone, but all of them have to belong to the same player.
    OnePlayer,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pay {
    Tap,
    Untap,
    Life,
    Energy,
    Damage,
    Mill,
    Draw(Filter),
    /// This many players gain life.
    GainLife(Filter, usize),
    /// Tap other permanents: this many, or any number of them with this much power.
    TapOthers {
        what: Filter,
        source_too: bool,
        power: bool,
    },
    UntapOthers {
        what: Filter,
        source_too: bool,
    },
    /// Tap permanents that share a creature type with the first of them.
    TapAlike {
        what: Filter,
        source_too: bool,
    },
    Sacrifice(What),
    /// Everything that matches.
    SacrificeAll(Filter),
    /// Sacrifice or tap this one, which was chosen before anything was paid.
    SacrificeThis(CardId),
    TapThis(CardId),
    /// Take this one off what it is attached to.
    UnattachThis(CardId),
    Discard(What),
    Exile {
        from: Vec<Zone>,
        whose: Owners,
        what: What,
    },
    Return(What),
    /// Gain control of these permanents, for good. Java: `CostGainControl`.
    GainControl(What),
    /// Show cards from these zones.
    Reveal(Vec<Zone>, What),
    /// Remove counters of one kind from one permanent.
    Counters(Option<CounterKind>, What),
    /// Remove counters from any number of permanents.
    AnyCounters(Option<CounterKind>, What),
    PutCounters(CounterKind, What),
    ToLibrary {
        from: Zone,
        whose: Owners,
        what: What,
        bottom: bool,
    },
    ExiledToGraveyard(Filter),
    /// Exile cards from the graveyard with this much mana value together.
    Evidence,
    /// The same with such cards. Java: `CostExile` with `withTotalCMCGE`.
    ExileWorth(Filter),
    /// Exile three cards from the graveyard or sacrifice a Food.
    Forage,
    /// It does not untap in its controller's next untap step.
    Exert(What),
    ChooseColor,
    /// What was chosen in secret: a player, or else a type.
    RevealChosen {
        player: bool,
    },
    /// Carry out this effect, which chooses something for the source.
    Choose(Arc<Effect>),
    /// Takes an Equipment off what it is attached to.
    Unattach(What),
    /// Flip this many coins.
    Flip,
    /// Roll this many dice, and write the sum down under this name. Java: `CostRollDice`.
    Roll {
        sides: i32,
        name: String,
    },
    /// Something is done to the results of dice that are stored on the source, and what comes of it is written down
    /// under this name. Java: `CostRemoveStoredRoll`.
    StoredRoll {
        which: Stored,
        name: String,
    },
    /// Add mana of this kind.
    AddMana(usize),
    /// Half of the payer's life, rounded up.
    HalfLife,
    /// The payer gets counters.
    PlayerCounters(CounterKind),
}

/// What a cost does to results that are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stored {
    /// All of them go.
    All,
    /// One goes, which has to be this one if it says so.
    One(Option<i32>),
    /// One of a die with so many sides is rolled again or changed with something that does that to dice.
    Changed(i32),
}

impl Pay {
    /// Exile the source itself from this zone.
    pub(crate) fn exile_source(from: Zone) -> Self {
        Self::Exile { from: vec![from], whose: Owners::Payer, what: What::Source }
    }

    /// Forge's `paymentOrder`. Mana has 0.
    pub fn order(&self) -> i32 {
        match self {
            Self::Tap => -1,
            Self::Reveal(from, _) if from[0] != Zone::Hand => -1,
            // beheld and then exiled
            Self::Exile { from, .. } if from[..] == [Zone::Hand, Zone::Battlefield] => 5,
            Self::TapOthers { .. }
            | Self::TapAlike { .. }
            | Self::TapThis(_)
            | Self::Unattach(_)
            | Self::UnattachThis(_)
            | Self::GainLife(..)
            | Self::Reveal(..)
            | Self::Forage
            | Self::Exert(_) => 5,
            Self::AddMana(_) | Self::Choose(_) => 5,
            Self::PutCounters(..) | Self::PlayerCounters(_) => 6,
            Self::Flip => 22,
            Self::Roll { .. } | Self::StoredRoll { .. } => 5,
            Self::HalfLife | Self::Life | Self::Energy => 7,
            Self::Damage | Self::Counters(..) | Self::AnyCounters(..) | Self::GainControl(_) => 8,
            Self::ChooseColor => 8,
            Self::RevealChosen { .. } => 20,
            Self::Discard(_) | Self::Return(_) | Self::ToLibrary { .. } => 10,
            Self::Exile { from, .. } if from.contains(&Zone::Library) => 20,
            Self::Sacrifice(_)
            | Self::SacrificeAll(_)
            | Self::SacrificeThis(_)
            | Self::Exile { .. }
            | Self::ExiledToGraveyard(_)
            | Self::Evidence
            | Self::ExileWorth(_) => 15,
            Self::UntapOthers { .. } => 18,
            Self::Untap | Self::Mill | Self::Draw(_) => 20,
        }
    }
}

impl Cost {
    pub fn of(parts: Vec<Part>) -> Self {
        let mut cost = Self { parts, ..Self::default() };
        cost.sort();
        cost
    }

    /// Both costs. Java: `Cost.add`.
    pub(crate) fn and(&self, other: &Self) -> Self {
        let mut cost = self.clone();
        cost.add(other, true);
        cost
    }

    /// This and one more part.
    pub(crate) fn with(mut self, pay: Pay, n: i32) -> Self {
        self.parts.push(Part { pay, amount: Amount::Fixed(n), said: Said::default() });
        self.sort();
        self
    }

    pub fn tap() -> Self {
        Self::of(vec![Part { pay: Pay::Tap, amount: Amount::Fixed(1), said: Said::default() }])
    }

    pub fn sort(&mut self) {
        self.parts.sort_by_key(|p| p.pay.order());
    }

    pub fn has(&self, pay: &Pay) -> bool {
        self.parts.iter().any(|p| p.pay == *pay)
    }

    /// Whether paying moves the source somewhere else.
    pub fn uses_up_source(&self) -> bool {
        self.parts.iter().any(|p| {
            matches!(
                &p.pay,
                Pay::Sacrifice(What::Source)
                    | Pay::Discard(What::Source)
                    | Pay::Return(What::Source)
                    | Pay::Exile { what: What::Source, .. }
                    | Pay::ToLibrary { what: What::Source, .. }
            )
        })
    }

    /// Whether a player has to choose X for this.
    pub fn asks_x(&self) -> bool {
        let chosen = |a: &Amount| *a == Amount::Count(Box::new(Count::XPaid));
        self.announces
            || self.x.is_none() && self.mana.symbols.contains(&ManaSymbol::X)
            || self.times_x.is_some()
            || self.parts.iter().any(|p| chosen(&p.amount))
    }

    /// Whether X is how much life is paid.
    pub fn x_is_life(&self) -> bool {
        self.parts.iter().any(|p| p.pay == Pay::Life && p.amount == Amount::Count(Box::new(Count::XPaid)))
    }

    pub fn is_free(&self) -> bool {
        self.parts.is_empty()
            && self.mana.generic <= 0
            && self.mana.symbols.is_empty()
            && self.times_x.is_none()
            && self.mana_of.is_none()
    }

    /// Both costs together (Java: `Cost.add`). Only parts with a fixed amount can be merged into one.
    pub fn add(&mut self, other: &Self, merge: bool) {
        self.mana.generic += other.mana.generic;
        self.mana.symbols.splice(0..0, other.mana.symbols.iter().copied());
        self.x_min = self.x_min.max(other.x_min);
        self.announces |= other.announces;
        self.own_mana |= other.own_mana;
        self.spend_as = match (self.spend_as, other.spend_as) {
            (Some(a), Some(b)) => Some(a.and(b)),
            (a, b) => a.or(b),
        };
        if other.waterbend.is_some() {
            self.waterbend.clone_from(&other.waterbend);
        }
        self.less.extend(other.less.iter().cloned());
        self.more.extend(other.more.iter().cloned());
        if self.x.is_none() {
            self.x.clone_from(&other.x);
        }
        self.mandatory |= other.mandatory;
        self.times_x = self.times_x.take().or_else(|| other.times_x.clone());
        self.mana_of = self.mana_of.take().or_else(|| other.mana_of.clone());
        self.with_x |= other.with_x;
        self.x_max = self.x_max.take().or_else(|| other.x_max.clone());
        self.x_kind = self.x_kind.or(other.x_kind);
        self.chosen_only |= other.chosen_only;
        for part in &other.parts {
            let merges = match part.pay {
                Pay::PutCounters(..) => true,
                Pay::Discard(_)
                | Pay::Draw(_)
                | Pay::Life
                | Pay::Sacrifice(_)
                | Pay::TapOthers { .. }
                | Pay::Exile { .. } => merge,
                _ => false,
            };
            let same = |p: &&mut Part| p.pay == part.pay && matches!(p.amount, Amount::Fixed(_));
            match (self.parts.iter_mut().filter(|_| merges).find(same), &part.amount) {
                (Some(Part { amount: Amount::Fixed(have), .. }), Amount::Fixed(n)) => *have += n,
                _ => self.parts.push(part.clone()),
            }
        }
        self.sort();
    }
}

/// What kind of thing an ability is, where card text asks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tag {
    #[default]
    Plain,
    Equip,
    Cycling,
    Crew,
    Outlast,
    Saddle,
    Station,
    Ninjutsu,
    Unearth,
    Backup,
    /// Gives a Class its next level.
    Class,
    Embalm,
    Eternalize,
}

/// Stands for the card that gives an ability, which is only known once it does. Java: `getOriginalHost`.
pub const GIVER: Obj = Obj { id: CardId(u32::MAX), stay: 0 };

impl Cost {
    fn given_by(&mut self, giver: CardId) {
        for part in &mut self.parts {
            if let Pay::SacrificeThis(id)
            | Pay::TapThis(id)
            | Pay::UnattachThis(id)
            | Pay::Counters(_, What::This(id))
            | Pay::Exile { what: What::This(id), .. } = &mut part.pay
                && *id == GIVER.id
            {
                *id = giver;
            }
        }
    }
}

impl Activated {
    pub(crate) fn given_by(&mut self, giver: Obj) {
        self.giver = Some(giver);
        self.cost.given_by(giver.id);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Activated {
    /// Happens as soon as it is paid for instead of using the stack.
    pub immediate: bool,
    pub cost: Cost,
    /// The card that gives it, if it says something about that one. [`GIVER`] until it is given.
    pub giver: Option<Obj>,
    pub effect: Arc<Effect>,
    pub zone: Zone,
    /// Another zone that it can be activated from.
    pub also: Option<Zone>,
    pub tag: Tag,
    /// CR 605.1a: does not use the stack.
    pub is_mana: bool,
    pub sorcery_speed: bool,
    pub your_turn: bool,
    pub opponents_turn: bool,
    /// Not after the first combat of the turn.
    pub first_combat: bool,
    pub per_turn: Option<u32>,
    /// The same, if it has to be counted.
    pub per_turn_counted: Option<Amount>,
    /// A planeswalker's: only one of them each turn.
    pub loyalty: bool,
    /// It costs that much less in the turn the card entered.
    pub power_up: bool,
    /// Only once, unless something lets it be activated more often.
    pub exhaust: bool,
    /// Only once each turn, and only if it has attacked.
    pub boast: bool,
    pub per_game: Option<u32>,
    /// Who may activate it, if not just its controller.
    pub activator: Option<Filter>,
    /// A mana ability that cannot be used while paying for something.
    pub not_while_paying: bool,
    /// Creatures can be tapped instead of paying mana, as with convoke.
    pub with_creatures: bool,
    /// What is chosen before its targets are.
    pub chooses: Option<Arc<Effect>>,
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
        /// Only if no upkeep has begun in the game yet. Java: `FirstUpkeepThisGame$`.
        first_ever: bool,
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
        /// It shows the card, which has to wait if the card was drawn to pay for something.
        reveals: bool,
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
        /// Only if you did it, or a spell or ability that you control.
        by_you: bool,
    },
    /// An Aura or Equipment becomes attached to something.
    Attached {
        what: Option<Filter>,
        to: Option<Filter>,
        /// What it is attached to, as seen from what is attached.
        seen_from_it: Option<Filter>,
    },
    Unattached {
        what: Option<Filter>,
        from: Option<Filter>,
    },
    PhasedIn {
        card: Option<Filter>,
    },
    Plotted {
        card: Filter,
    },
    Mutated {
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
    /// It became crewed or saddled.
    Ridden(Box<Ridden>),
    /// A Case was solved.
    Solved {
        card: Option<Filter>,
        player: Option<Filter>,
    },
    Explored {
        explorer: Option<Filter>,
        found: Option<Filter>,
    },
    /// The source becomes the target of something an opponent controls.
    TargetedByOpponent,
    /// The player has spent this much mana on spells this turn.
    Expended {
        player: Option<Filter>,
        amount: i32,
    },
    Exerted {
        card: Option<Filter>,
        player: Option<Filter>,
    },
    /// `made` are the kinds of mana that count, or nothing if it has to be of the chosen color.
    TappedForMana {
        card: Option<Filter>,
        player: Option<Filter>,
        made: Option<u8>,
    },
    /// A player got mana from this, however it made it. `by_mana_ability` says whether only mana abilities count, or
    /// only everything else.
    ManaAdded {
        card: Option<Filter>,
        player: Option<Filter>,
        made: Option<u8>,
        by_mana_ability: Option<bool>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    Scry,
    Surveil,
    Shuffle,
    Seek,
    /// Milled everything that had to be.
    MillAll,
    Conjure,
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
    Crew,
    Saddle,
    Station,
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
    /// The phases in which it triggers. It can resolve in another one.
    pub phases: Option<Vec<Phase>>,
    pub per_turn: Option<u32>,
    /// What is checked again as it resolves, if not the conditions.
    pub resolving: Vec<Condition>,
    pub per_game: Option<u32>,
    /// The effect that has it is over once it has triggered that often. How often is counted if there is a number.
    pub lasts: Option<u32>,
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
    /// For a trigger of a mutated permanent: the one of the card on top whose effect has the same name.
    ///
    /// Java: `CardState.copyFrom` looks effects up by that name, and only finds those of the card on top. So
    /// whatever uses a copy, such as last known information, gets the wrong one: if Cubwarden is on top of
    /// Museum Nightwatch, the trigger that says that it makes a Detective makes two Cats.
    pub mixed_up: Option<Arc<Trigger>>,
    /// Whether an Aura that has it is looked for in the graveyard. Java goes by the words of the script.
    pub finds_aura: bool,
    /// As for [`Activated::giver`].
    pub giver: Option<Obj>,
    /// The keyword that it belongs to.
    pub tag: Tag,
    /// Set if Java's code has no such trigger and this one is here as the rules have it: which mistake of Java's that is.
    /// See [`crate::state::Game::java_bug`].
    pub java_fix: Option<&'static str>,
}

impl Trigger {
    pub(crate) fn given_by(&mut self, giver: Obj) {
        self.giver = Some(giver);
        self.cost.iter_mut().for_each(|c| c.given_by(giver.id));
    }

    /// What Java has of this in a copy of the card. See [`Trigger::mixed_up`].
    pub(crate) fn in_copies(this: &Arc<Self>) -> Arc<Self> {
        let Some(top) = &this.mixed_up else { return Arc::clone(this) };
        let (effect, cost) = (Arc::clone(&top.effect), top.cost.clone());
        let optional = this.optional.clone().or_else(|| cost.as_ref().map(|_| Defined::You));
        Arc::new(Self { effect, cost, optional, mixed_up: None, ..Self::clone(this) })
    }

    /// An ability of a permanent that triggers every time.
    pub fn new(event: Event, effect: Arc<Effect>, text: impl Into<String>) -> Self {
        Self {
            event,
            effect,
            optional: None,
            controller: None,
            conditions: Vec::new(),
            recheck: true,
            phases: None,
            per_turn: None,
            resolving: Vec::new(),
            per_game: None,
            lasts: None,
            resolves_per_turn: None,
            tests: Vec::new(),
            zones: Some(vec![Zone::Battlefield]),
            chapter: None,
            tag: Tag::Plain,
            name: String::new(),
            cost: None,
            text: text.into(),
            once: false,
            immediate: false,
            mixed_up: None,
            finds_aura: false,
            giver: None,
            java_fix: None,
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
    /// Shows hidden cards.
    Look {
        affected: Filter,
        zones: Vec<Zone>,
        to: Viewer,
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
    /// Can be in a band in which all are like this.
    BandsWith(Filter),
    Price(Box<PriceChange>),
    /// These creatures can tap for abilities as if they had haste.
    ActivateAsIfHaste(Filter, Vec<Condition>),
    /// These players keep mana of these kinds.
    KeepMana {
        player: Option<Filter>,
        kinds: u8,
        conditions: Vec<Condition>,
    },
    /// It can be exerted as it attacks, and then this happens.
    ExertToAttack {
        then: Option<Arc<Trigger>>,
        conditions: Vec<Condition>,
    },
}

/// Changes what spells or abilities cost (Java: `CostAdjustment`).
#[derive(Clone, Debug, PartialEq)]
pub struct PriceChange {
    pub change: Change,
    pub card: Option<Filter>,
    pub sa: Vec<SaFilter>,
    pub activator: Option<Filter>,
    /// Only spells, or only activated abilities.
    pub base: SaBase,
    /// Only the first such spell that a player casts each turn, or the first card they foretell.
    pub first: bool,
    /// Where the card has to be. A spell is judged by where it is cast from.
    pub from: Option<Vec<Zone>>,
    /// Something it has to target, or must not target if this is false.
    pub target: Option<(Filter, bool)>,
    /// Where the source has to be; anywhere if this is empty.
    pub zones: Vec<Zone>,
    pub conditions: Vec<Condition>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Pay this as well, this many times.
    More(Box<Cost>, Times),
    Less {
        by: Times,
        /// The mana taken off each time. Generic if there is none.
        mana: Option<ManaCost>,
        /// Symbols the cost does not have are not taken off the generic part.
        only_colored: bool,
        /// The least mana it can come to.
        least: i32,
    },
    /// At least this much mana.
    AtLeast(i32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Times {
    /// Worked out for the source of the change.
    Fixed(Amount),
    /// Worked out for the spell or ability, but still with the source of the change.
    Relative(Amount),
    /// The same, where it matters what is targeted. Before that is known it is the best there could be.
    AboutTarget(Amount),
    /// Worked out for the card that costs more or less.
    Affected(Amount),
    /// Once for each card type that it shares with these.
    TypesShared(Defined),
    /// Once for each of the chosen colors that it has.
    ChosenColors,
    Opponents,
    /// Once for each target beyond the first.
    Targets,
    /// Once for each mode beyond the first.
    Modes,
    /// Once for each symbol of these colors in the mana cost.
    Symbols(u8),
}

/// What else can help to pay for a spell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaysWith {
    pub convoke: bool,
    pub improvise: bool,
    pub delve: bool,
    /// Another player can pay for generic mana.
    pub assist: bool,
}

impl PaysWith {
    pub(crate) fn and(self, other: Self) -> Self {
        Self {
            convoke: self.convoke || other.convoke,
            improvise: self.improvise || other.improvise,
            delve: self.delve || other.delve,
            assist: self.assist || other.assist,
        }
    }

    pub(crate) fn without(self, lost: Self) -> Self {
        Self {
            convoke: self.convoke && !lost.convoke,
            improvise: self.improvise && !lost.improvise,
            delve: self.delve && !lost.delve,
            assist: self.assist && !lost.assist,
        }
    }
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
    /// What two cards become together.
    Meld,
    LeftSplit,
    RightSplit,
    /// The other spell on the card: an Adventure or Omen.
    Secondary,
    PreparedSpell,
    /// A 2/2 creature without anything else.
    FaceDown,
    /// The same with ward {2}.
    Cloaked,
    /// A Room with both doors locked.
    EmptyRoom,
    /// The front as an Aura. Java has no such state, but changes the types of the card.
    Bestowed,
    /// The front with other numbers and colours.
    Prototype,
    /// What the card becomes for good when it specializes into this colour, in WUBRG order.
    Specialized(u8),
}

impl Face {
    pub fn is_down(self) -> bool {
        matches!(self, Self::FaceDown | Self::Cloaked)
    }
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
    /// Not an alternative cost in Java, but a second spell with a cost of its own.
    Cleave,
    Awaken,
    BeamMeUp,
    Bestow,
    Blitz,
    Buyback,
    Dash,
    Disturb,
    Emerge,
    Entwine,
    Escape,
    Evoke,
    Flashback,
    Foretold,
    Freerunning,
    Harmonize,
    Impending,
    JumpStart,
    Madness,
    Mayhem,
    MTMtE,
    Mutate,
    /// As if it had flash, for more.
    MayFlash,
    /// Java: an `OptionalCost`.
    Offering,
    Overload,
    Plotted,
    Prototype,
    Prowl,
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
    /// The controller of an enchanted creature pays to ignore what the Aura does this turn.
    Ignore,
    /// Put a companion into the hand.
    Companion,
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
    /// On top of everything else too, but as an alternative cost, which excludes others.
    Same,
}

impl Pays {
    /// Whether the mana cost and everything else has to be paid too.
    pub(crate) fn is_more(self) -> bool {
        matches!(self, Self::Adds | Self::Same)
    }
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
    /// One of these has to be sacrificed, or can be tapped, to pay less.
    pub with_help: Option<Filter>,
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
    pub who: Permitted,
    /// Where the card with this ability has to be. `None` if that does not matter.
    pub active: Option<Zone>,
    /// Only when a sorcery could not be cast.
    pub untimely: bool,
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
    /// What mana can be spent as though it were other mana.
    pub spend_as: Option<SpendAs>,
    /// What the spell has to be.
    pub spell: Option<Filter>,
    /// The only way to cast it that this is about, if it is about one.
    pub only: Option<Alt>,
    pub exile: bool,
    /// Who may look at those cards as well.
    pub look: Option<Viewer>,
    /// Java: not `MayPlay$` but `Mode$ AlternativeCost` for spells of other cards.
    pub instead_of_mana: bool,
    /// It says `Affected$ Card.Self`, which a player with Shaman's Trance may use for it in any graveyard.
    pub itself: bool,
}

/// Who gets to see hidden cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Viewer {
    You,
    Everyone,
    /// Whoever controls the permanent that made the effect.
    ControllerOfSource,
    /// Whoever exiled the card.
    Exiler,
}

/// Who may play cards because of a [`MayPlay`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permitted {
    You,
    Anyone,
    Owner,
    /// Whoever has the turn.
    Active,
    /// Whoever exiled the card.
    Exiler,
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

impl Way {
    /// The card whose static ability allows it.
    pub fn allowed_by(self) -> Option<CardId> {
        match self.permit {
            Some(Permit::Static(id, _)) => Some(id),
            _ => None,
        }
    }
}

/// Something that is settled before a permanent begins to enter, or that only a few cards do. The rest
/// are replacement effects.
#[derive(Clone, Debug, PartialEq)]
pub enum Enters {
    Prepared,
    /// It becomes day if it is neither day nor night.
    Day,
    /// So many counters for each card in hand with one of its creature types that is revealed.
    Amplify(i32),
    /// With as many lore counters as its controller likes, up to its last chapter.
    ReadAhead,
    /// With fewer loyalty counters for the life that was paid for its mana.
    Compleated,
    /// An opponent has to protect it, or else its controller does.
    Protector(bool),
    /// So many counters if an opponent likes.
    Tribute(i32),
    /// So many counters for each of these sacrificed.
    /// `None` if the number of counters for each creature is that of creatures devoured. Java: `Devour` with X.
    Devour(Filter, Option<i32>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardRules {
    /// What a plane says to the AI about when to roll the planar die. Java: `AIRollPlanarDieParams`.
    pub roll_hint: Option<Arc<str>>,
    pub pays_with: PaysWith,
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
    /// With reconfigure: how it stops being a creature while it is attached.
    pub no_creature: Option<Arc<TypeChange>>,
    /// Keywords that are more than a yes or no, such as those for abilities in the lists below.
    pub named: Vec<Named>,
    /// What the card does as a spell. Auras have an attach effect here, other permanents nothing.
    pub spell: Option<Arc<Effect>>,
    /// What is chosen before its targets are. Java: `AnnounceType$`.
    pub chooses: Option<Arc<Effect>>,
    /// Numbers to name before it is cast, each with its limit if it has one.
    pub announced: Vec<Option<Amount>>,
    /// The question about each of those numbers, where the script says what is counted.
    pub announced_words: Vec<Option<String>>,
    /// When it can be cast at all. Java: `SpellAbilityRestriction`.
    pub cast_only: Vec<Condition>,
    /// Paid in addition to the mana cost.
    pub extra_cost: Cost,
    /// What can be paid for while casting it.
    pub optional: Vec<(Extra, Cost)>,
    /// One of these has to be paid as well, named as the script has them.
    pub one_of: Vec<(String, Cost)>,
    pub ways: Vec<Arc<AltCast>>,
    /// Cast from the graveyard instead of the hand, and then exiled.
    pub aftermath: bool,
    /// A token that came out of embalm.
    pub embalmed: bool,
    /// More about activated abilities that it has from other cards.
    pub borrowed: Vec<Borrowed>,
    /// What it costs to turn it face up, and whether it then gets a +1/+1 counter.
    pub turn_up: Option<(Cost, bool)>,
    pub foretell: bool,
    /// What a deck has to be like to start with this outside the game.
    pub companion: Option<crate::companion::Companion>,
    pub plot: Option<Cost>,
    pub madness: Option<Cost>,
    /// One for each time it has miracle.
    pub miracle: Vec<Cost>,
    pub rebound: bool,
    /// Abilities of the spell itself that trigger when it is cast.
    pub when_cast: Vec<Arc<Trigger>>,
    /// How many times it has cascade.
    pub cascade: u32,
    /// What it costs to make a token of it from the graveyard.
    pub mummy: Option<(Cost, Mummy)>,
    /// The mana cost, power and toughness of its smaller version.
    pub prototype: Option<(ManaCost, i32, i32)>,
    /// Time counters and cost, if it can be suspended from hand.
    pub suspend: Option<(Amount, Cost)>,
    /// Whether it has suspend, wherever that comes from.
    pub has_suspend: bool,
    pub daybound: bool,
    pub nightbound: bool,

    /// What an opponent gets if the player promises it while casting this.
    pub gift: Option<Arc<Effect>>,
    pub activated: Vec<Arc<Activated>>,
    pub triggers: Vec<Arc<Trigger>>,
    pub statics: Vec<Arc<Static>>,
    pub replacements: Vec<Arc<Replacement>>,
    pub enters: Vec<Enters>,
    /// How many loyalty counters it enters with.
    pub loyalty: Option<Amount>,
    /// The last chapter of a Saga.
    pub chapters: i32,
    /// What it may do from an opening hand, and whether only for a player who does not go first.
    /// What it does from the library before the game begins.
    pub from_deck: Vec<Arc<Effect>>,
    /// Its controller may divide its combat damage among the defending player and that player's creatures.
    pub divides_damage: bool,
    /// Unblocked it may deal its combat damage to a creature of the defending player.
    pub hits_creatures: bool,
    /// Only colored mana is spent on X, and one of each color.
    pub colors_of_x: bool,
    /// Its controller can cast it while searching a library that it is in.
    pub cast_when_searching: bool,
    /// It divides the battlefield into sectors.
    pub sculptor: bool,
    /// It has as many loyalty counters as there are of these.
    pub loyalty_is: Option<Filter>,
    pub opening: Vec<(Arc<Effect>, bool)>,
    pub enchant: Option<Filter>,
    /// For a dungeon.
    pub rooms: Vec<Room>,
    /// Whether something on it asks what was on the battlefield when it was cast.
    pub remembers_battlefield: bool,
    /// What it can be spliced onto, and for how much.
    pub splice: Option<(Filter, Cost)>,
    /// What it begins with.
    pub intensity: i32,
    /// Whether a static ability functions somewhere else than on the battlefield.
    pub works_elsewhere: bool,
    pub oracle: String,
    /// The script of a token. Cards are found by their name.
    pub script: Option<Arc<str>>,
    /// For something in the command zone that is no card: what its static abilities say. Its other abilities have
    /// their own words.
    pub says: Vec<String>,
    /// The picture that an emblem asks for. Java: `Image$`.
    pub emblem: Option<String>,
    /// What a spell costs if its script says something else than the card. Java goes by the script.
    pub cast_for: Option<ManaCost>,
    pub layout: Layout,
    /// The face this describes.
    pub face: Face,
    /// What is on this sheet of stickers.
    pub stickers: Vec<Arc<crate::effects::stickers::Sticker>>,
    /// The results that visit this Attraction, and those that its other printings have.
    pub lights: Vec<u8>,
    pub other_lights: Vec<Vec<u8>>,
    /// The decks that something in its script takes cards from, so that its player needs them.
    pub needs_decks: Vec<Zone>,
    /// Which editions have it. Tokens have none and count as black.
    pub printed: rf_cards::editions::Printed,
    /// All of these are its names as well. Java: `Card.hasNonLegendaryCreatureNames`.
    pub also_called: Option<Arc<std::collections::BTreeSet<String>>>,
    /// The other faces. Only the front has them.
    pub faces: Vec<Arc<CardRules>>,
    /// Set where the mana value does not come from the mana cost: the back of a transforming card has
    /// that of its front.
    pub mana_value: Option<i32>,
}

impl CardRules {
    /// Java: `Card.sharesNameWith(String)`. Something face down has no name.
    pub(crate) fn is_called(&self, name: &str) -> bool {
        !name.is_empty() && (self.name == name || self.also_called.as_ref().is_some_and(|all| all.contains(name)))
    }

    /// Java: `Card.sharesNameWith(Card)`.
    pub(crate) fn shares_name(&self, other: &Self) -> bool {
        self.is_called(&other.name)
            || other.is_called(&self.name)
            || self.also_called.is_some() && other.also_called.is_some()
    }

    /// Java: `Card.hasNoName`.
    pub(crate) fn is_nameless(&self) -> bool {
        self.name.is_empty() && self.also_called.is_none()
    }

    /// A plane or a phenomenon.
    pub fn is_planar(&self) -> bool {
        self.is(CoreType::Plane) || self.is(CoreType::Phenomenon)
    }

    /// The deck of its own that it is a card of. Java: `CardType.getGamePieceType`.
    pub fn own_deck(&self) -> Option<Zone> {
        if self.is(CoreType::Stickers) {
            return Some(Zone::StickerSheets);
        }
        if self.is(CoreType::Plane) || self.is(CoreType::Phenomenon) {
            return Some(Zone::PlanarDeck);
        }
        let decks = [("Attraction", Zone::AttractionDeck), ("Contraption", Zone::ContraptionDeck)];
        decks.into_iter().find(|(t, _)| self.types.has_subtype(t)).map(|(_, deck)| deck)
    }

    /// The rules of a face. A card without that face only has its front.
    pub fn face(self: &Arc<Self>, face: Face) -> Option<&Arc<Self>> {
        if face.is_down() {
            if let Some(own) = self.faces.iter().find(|f| f.face == face) {
                return Some(own);
            }
            return Some(if face == Face::Cloaked { &crate::faces::CLOAKED } else { &crate::faces::FACE_DOWN });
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
                Deed::Conjure => "ConjureAll",
                Deed::BecomeMonarch => "BecomeMonarch",
                Deed::ChangeTime => "DayTimeChanges",
                Deed::LoseLife => "LifeLostAll",
                Deed::GainLevel(_) => "ClassLevelGained",
                Deed::Tempt => "RingTemptsYou",
            },
            Self::Transformed { .. } => "Transformed",
            Self::TurnedUp { .. } => "TurnFaceUp",
            Self::Attached { .. } => "Attached",
            Self::PhasedIn { .. } => "PhaseIn",
            Self::Unattached { .. } => "Unattached",
            Self::Plotted { .. } => "BecomesPlotted",
            Self::Mutated { .. } => "Mutates",
            Self::Unlocked { .. } => "UnlockDoor",
            Self::FullyUnlocked { .. } => "FullyUnlock",
            Self::Used { how: Use::Exploit, .. } => "Exploited",
            Self::Used { how: Use::Enlist, .. } => "Enlisted",
            Self::Used { how: Use::Crew, .. } => "Crewed",
            Self::Used { how: Use::Saddle, .. } => "Saddled",
            Self::Used { how: Use::Station, .. } => "Stationed",
            Self::Ridden(r) => {
                if r.saddled {
                    "BecomesSaddled"
                } else {
                    "BecomesCrewed"
                }
            }
            Self::Solved { .. } => "CaseSolved",
            Self::Explored { .. } => "Explores",
            Self::Expended { .. } => "ManaExpend",
            Self::Exerted { .. } => "Exerted",
            Self::TappedForMana { .. } => "TapsForMana",
            Self::ManaAdded { .. } => "ManaAdded",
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
            Self::Watched(TriggerType::Destroyed | TriggerType::SacrificedOnce) => true,
            Self::ZoneChange { from, to, .. } | Self::Moves { from, to } => {
                // all zones without some are not what Java looks for here, and only then no zone is among them
                let named = |l: &Vec<Zone>, z| l.contains(&z) && !l.contains(&Zone::Nowhere);
                let has = |zones: &Option<Vec<Zone>>, z| zones.as_ref().is_some_and(|l| named(l, z));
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
