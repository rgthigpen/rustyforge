//! What the engine runs: card scripts with every string resolved to something typed.
//!
//! [`crate::lower`] builds these. A script that uses anything not represented here is rejected
//! as a whole, so a card in a game always does everything it says.

use std::sync::Arc;

use forge_cards::mana::{Colors, ManaCost};
use forge_cards::types::TypeLine;
use forge_cards::{CoreType, Supertype, TriggerType};

use crate::amounts::Measured;
use crate::effects::Act;
use crate::filters::Fact;
use crate::triggers::{Key, Test};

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
    CantBlock = "can't block",
    CantAttack = "can't attack",
    MustAttack = "attacks if able",
    Unblockable = "can't be blocked",
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KwSet(u32);

impl KwSet {
    pub const EMPTY: Self = Self(0);

    pub const fn has(self, k: Kw) -> bool {
        self.0 & (1 << k as u8) != 0
    }

    pub const fn with(self, k: Kw) -> Self {
        Self(self.0 | 1 << k as u8)
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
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
    Remembered,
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
    Blocking,
    Kicked,
    Historic,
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
    Imprinted,
    /// Chosen by the source, or of the chosen type.
    Chosen,
    ChosenType,
    /// Of the first chosen colour, or of any of them.
    ChosenColor(bool),
    ControlledBy(Box<Defined>),
    OwnedBy(Box<Defined>),
    In(Zone),
    Fact(Fact),
    /// The player whose turn it is.
    Active,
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
    TargetPower,
    TargetToughness,
    TargetManaValue,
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
    ChosenNumber,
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
    /// In a static: the amount with the affected card in place of the source.
    ForAffected(Amount),
    /// 1 during the controller's turn, otherwise 0.
    YourTurn,
    Kicked(Amount, Amount),
    /// Whether a creature died this turn chooses between the two.
    Morbid(Amount, Amount),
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
    /// Targets of the nearest effect before this one that has any.
    ParentTargets,
    Remembered,
    /// What the source is attached to.
    AttachedTo,
    TriggerCard,
    /// The other object of the event: what was damaged, the blocker, ...
    TriggerTarget,
    TriggerPlayer,
    DefendingPlayer,
    /// What the event has under this name.
    Event(Key),
    ActivePlayer,
    ChosenCards,
    Imprinted,
    ChosenPlayer,
    /// Those that match a filter.
    Only(Box<Defined>, Filter),
    Cards(Zone, Filter),
    Several(Vec<Defined>),
    /// All players without some of them.
    Except(Box<Defined>, Box<Defined>),
    /// The first card among them.
    First(Box<Defined>),
    /// These cards wherever they are now, even if they have moved since.
    Now(Box<Defined>),
    /// Controllers of these cards.
    ControllerOf(Box<Defined>),
    OwnerOf(Box<Defined>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub value: Amount,
    pub cmp: Cmp,
    pub to: Amount,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TargetSpec {
    pub filter: Filter,
    pub zone: Zone,
    pub min: Amount,
    pub max: Amount,
    /// Not something an earlier part of the same spell targets.
    pub unique: bool,
    /// How much the targets share between them, each getting at least one.
    pub divide: Option<Amount>,
    /// Cards only count if one of these controls them.
    pub whose: Option<Defined>,
    /// Who chooses them, if that is not whoever the spell or ability belongs to.
    pub chooser: Option<Defined>,
    /// A spell only counts if it targets something like this.
    pub targeting: Option<Filter>,
    /// What the targets have to have in common, or must not.
    pub together: Vec<Together>,
}

/// Java: `TargetsWithSameController$` and its relatives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Together {
    SameController,
    DifferentControllers,
    /// One for each player. Once chosen, they only have to stay with who had them.
    ForEachPlayer,
    DifferentNames,
    DifferentManaValues,
    SameToughness,
    ShareCardType,
    ShareCreatureType,
    NoSharedCreatureType,
}

/// One step of a spell or ability, with whatever follows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    pub op: Op,
    pub target: Option<TargetSpec>,
    pub conditions: Vec<Condition>,
    pub unless: Option<Unless>,
    /// Later effects can refer to what this one targeted.
    pub remember_targets: bool,
    pub next: Option<Arc<Effect>>,
}

/// The effect does not happen if this is paid, or only then if `switched`.
#[derive(Clone, Debug, PartialEq)]
pub struct Unless {
    pub cost: Cost,
    pub payer: Defined,
    pub switched: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Duration {
    EndOfTurn,
    Permanent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiscardMode {
    Choose,
    Random,
    WholeHand,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Produced {
    /// Each colour that can be made; `COLORLESS_MANA` for colourless.
    pub kinds: u8,
    pub amount: Amount,
}

pub const COLORLESS_MANA: u8 = 32;
pub const ANY_COLOR: u8 = 31;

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
    Discard {
        who: Defined,
        amount: Amount,
        mode: DiscardMode,
    },
    Mill {
        who: Defined,
        amount: Amount,
    },
    Scry {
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
    PumpAll {
        whose: Option<Defined>,
        filter: Filter,
        power: Amount,
        toughness: Amount,
        kws: KwSet,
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
    },
    DestroyAll {
        whose: Option<Defined>,
        filter: Filter,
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
    Move {
        what: Defined,
        from: Vec<Zone>,
        to: Zone,
        bottom: bool,
        tapped: bool,
        yours: Option<Defined>,
        remember: bool,
    },
    /// Look through one of your own zones and move some matching cards.
    Search {
        from: Zone,
        filter: Filter,
        amount: Amount,
        to: Zone,
        tapped: bool,
        mandatory: bool,
    },
    MoveAll {
        whose: Option<Defined>,
        filter: Filter,
        from: Zone,
        to: Zone,
    },
    Dig {
        who: Defined,
        look: Amount,
        take: Option<Amount>,
        filter: Option<Filter>,
        optional: bool,
        rest_bottom: bool,
        rest_random: bool,
        rest_grave: bool,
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cost {
    pub mana: ManaCost,
    pub tap: bool,
    pub life: Option<Amount>,
    pub energy: Option<Amount>,
    pub sacrifice_source: bool,
    pub sacrifice: Option<(usize, Filter)>,
    pub discard: Option<(usize, Filter)>,
    pub remove_counters: Option<(CounterKind, i32)>,
    pub add_counters: Option<(CounterKind, i32)>,
    pub exile_from_grave: bool,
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
    /// Only then, if it says when.
    pub phases: Option<Vec<Phase>>,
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
        phase: Phase,
        player: Filter,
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trigger {
    pub event: Event,
    pub effect: Arc<Effect>,
    /// Who may decide that it does nothing.
    pub optional: Option<Defined>,
    /// Checked when the event happens and, with `recheck`, again on resolution.
    pub conditions: Vec<Condition>,
    pub recheck: bool,
    pub per_turn: Option<u32>,
    /// How often it may resolve each turn.
    pub resolves_per_turn: Option<u32>,
    pub tests: Vec<Test>,
    /// Where the card has to be, if that matters.
    pub zones: Option<Vec<Zone>>,
    /// Which chapter of a Saga it is.
    pub chapter: Option<i32>,
    /// What the script calls its ability. Triggers that share it share its limits.
    pub name: String,
    /// Paid when it resolves, or nothing happens.
    pub cost: Option<Cost>,
    pub text: String,
}

impl Trigger {
    pub fn new(event: Event, effect: Arc<Effect>, text: &str) -> Self {
        Self {
            event,
            effect,
            optional: None,
            conditions: Vec::new(),
            recheck: true,
            per_turn: None,
            resolves_per_turn: None,
            tests: Vec::new(),
            zones: Some(vec![Zone::Battlefield]),
            chapter: None,
            name: String::new(),
            cost: None,
            text: text.to_owned(),
        }
    }

    /// Whether it does anything while its card is in this zone.
    pub fn works_in(&self, zone: Zone) -> bool {
        self.zones.as_ref().is_none_or(|z| z.contains(&zone))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Affected {
    Filter(Filter),
    Source,
    /// The source while it matches.
    SourceIf(Filter),
    /// The permanent the source is attached to, if the filter matches it.
    AttachedTo(Filter),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Modifiers {
    pub set_power: Option<Amount>,
    pub set_toughness: Option<Amount>,
    pub power: Option<Amount>,
    pub toughness: Option<Amount>,
    pub kws: KwSet,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Static {
    /// Something creatures must or can't do.
    Rule {
        rule: Kw,
        affected: Filter,
        conditions: Vec<Condition>,
    },
    Continuous {
        affected: Affected,
        modifiers: Modifiers,
        conditions: Vec<Condition>,
    },
    CantBlockBy {
        attacker: Filter,
        blocker: Filter,
        conditions: Vec<Condition>,
    },
}

/// Something that happens to a permanent as it enters.
#[derive(Clone, Debug, PartialEq)]
pub enum Enters {
    Tapped(Vec<Condition>),
    Counters(CounterKind, Amount, Vec<Condition>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CardRules {
    pub name: String,
    /// `None` if it cannot be cast.
    pub mana_cost: Option<ManaCost>,
    pub colors: Colors,
    pub types: Arc<TypeLine>,
    pub power: i32,
    pub toughness: i32,
    pub kws: KwSet,
    /// What the card does as a spell. Auras have an attach effect here, other permanents nothing.
    pub spell: Option<Arc<Effect>>,
    /// Paid in addition to the mana cost.
    pub extra_cost: Cost,
    pub kicker: Option<Cost>,
    pub activated: Vec<Arc<Activated>>,
    pub triggers: Vec<Arc<Trigger>>,
    pub statics: Vec<Arc<Static>>,
    pub enters: Vec<Enters>,
    /// The last chapter of a Saga.
    pub chapters: i32,
    pub enchant: Option<Filter>,
    pub cant_be_countered: bool,
    pub oracle: String,
}

impl CardRules {
    pub fn is(&self, t: CoreType) -> bool {
        self.types.is(t)
    }

    pub fn is_permanent(&self) -> bool {
        use CoreType as T;
        [T::Artifact, T::Creature, T::Enchantment, T::Land, T::Planeswalker, T::Battle].iter().any(|t| self.is(*t))
    }
}

impl Event {
    /// Whether an ability that triggers on this still does when its source has left too.
    pub fn looks_back(&self) -> bool {
        match self {
            Self::Sacrificed { .. } => true,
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

impl Effect {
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
            | Op::Discard { .. }
            | Op::Mill { .. }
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
            Op::Move { from, yours, .. } => from.contains(&Zone::Battlefield) && yours.is_none(),
            _ => false,
        }
    }
}
