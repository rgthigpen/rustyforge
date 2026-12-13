//! What the engine runs: card scripts with every string resolved to something typed.
//!
//! [`crate::lower`] builds these. A script that uses anything not represented here is rejected
//! as a whole, so a card in a game always does everything it says.

use std::sync::Arc;

use forge_cards::mana::{Colors, ManaCost};
use forge_cards::types::TypeLine;
use forge_cards::{CoreType, Supertype};

use crate::effects::Act;
use crate::replace::Replacement;
use crate::statics::Law;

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
    StaysTapped = "doesn't untap during its controller's next untap step",
    MayStayTapped = "may stay tapped",
    Lure = "all creatures able to block it do so",
    MustBeBlocked = "must be blocked if able",
    PreventTo = "damage that would be dealt to it is prevented",
    PreventBy = "damage that it would deal is prevented",
    PreventCombatTo = "combat damage that would be dealt to it is prevented",
    PreventCombatBy = "combat damage that it would deal is prevented",
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KwSet(u64);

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
    /// Where the effects that resolved spells and abilities leave behind are kept.
    Command,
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
    Named(Arc<str>),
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
    SelfCard,
    Other,
    YouControl,
    YouDontControl,
    YouOwn,
    YouDontOwn,
    IsYou,
    IsOpponent,
    /// For players: it is their turn.
    IsActive,
    /// For players: they control what the source is attached to.
    ControlsHost,
    OwnsSource,
    ControlsSource,
    Controls(Filter, Cmp, Amount),
    LifeTotal(Cmp, Amount),
    Remembered,
    /// What a delayed trigger remembers.
    Recalled,
    /// The card that the effect in the command zone comes from.
    EffectSource,
    /// It has a colour, or the type, that was chosen for the source.
    ChosenColor,
    ChosenType,
    /// Chosen for the source. `true` if it must not have moved since.
    ChosenCard(bool),
    Imprinted,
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
    Blocking,
    Kicked,
    Historic,
    InZone(Zone),
    ControlledBy(Whose),
    OwnedBy(Whose),
    ActivePlayerControls,
    ChosenPlayerControls,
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
}

/// Certain players, described or referred to.
#[derive(Clone, Debug, PartialEq)]
pub enum Whose {
    Filter(Filter),
    Defined(Box<Defined>),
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
    LifeLostThisWay,
    /// How many cards a delayed trigger remembers.
    Recalled,
    /// An amount it remembers.
    RecalledAmount,
    RecalledPower,
    RecalledToughness,
    RecalledManaValue,
    ChosenNumber,
    /// How many card types there are among the cards of yours in this zone.
    CardTypes(Zone),
    /// 1 during these phases, otherwise 0.
    PhaseIs(Vec<Phase>),
    /// Damage dealt to these players this turn.
    DamageTaken(Defined),
    /// 1 if a permanent you controlled left the battlefield this turn, otherwise 0.
    Revolt,
    /// What is left of a shield that starts with this much.
    Shield(i32),
    /// How much of something is about to happen, for what replaces it.
    Replaced,
    /// Cards and players among these that match.
    Matching(Defined, Filter),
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
    /// The card or player that the event a replacement effect changes is about.
    Replaced,
    /// Where the damage comes from.
    ReplacedSource,
    /// The card an effect in the command zone comes from.
    EffectSource,
    /// Cards in this zone that match.
    Valid(Zone, Filter),
    /// What a delayed trigger remembers, as it was then.
    Recalled,
    ChosenPlayer,
    ChosenCard,
    Imprinted,
    /// These cards wherever they are now, even if they have moved since.
    Now(Box<Defined>),
    /// Controllers of these cards.
    ControllerOf(Box<Defined>),
    OwnerOf(Box<Defined>),
    Both(Box<Defined>, Box<Defined>),
    /// These players, and the controllers of these cards.
    OrController(Box<Defined>),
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
    Token {
        token: Arc<CardRules>,
        amount: Amount,
        owner: Defined,
        tapped: bool,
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
        min: usize,
        max: usize,
    },
    /// Attach the source to the target.
    AttachSource,
    Mana(Produced),
    ForgetRemembered,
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
    pub sacrifice_source: bool,
    pub sacrifice: Option<(usize, Filter)>,
    pub discard: Option<(usize, Filter)>,
    pub remove_counters: Option<(CounterKind, i32)>,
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
    /// As soon as the stack is free, for triggers that a spell or ability makes while it resolves.
    Reflexive,
    /// Something its source remembers went from one of these zones to another, and became something
    /// else there.
    RememberedLeft {
        from: Vec<Zone>,
        to_any: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trigger {
    pub event: Event,
    pub effect: Arc<Effect>,
    pub optional: bool,
    /// Who decides whether an optional one does anything.
    pub decider: Defined,
    /// Paid as it resolves, or else nothing happens. Nobody has to.
    pub cost: Option<Cost>,
    /// Checked when the event happens and again on resolution.
    pub conditions: Vec<Condition>,
    pub per_turn: Option<u32>,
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
    pub fn new(event: Event, effect: Arc<Effect>, text: String) -> Self {
        Self {
            event,
            effect,
            optional: false,
            decider: Defined::You,
            cost: None,
            conditions: Vec::new(),
            per_turn: None,
            text,
            zones: Some(vec![Zone::Battlefield]),
            once: false,
            immediate: false,
        }
    }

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
    /// Something that is forbidden, allowed or required.
    Law(Law),
    Continuous {
        affected: Affected,
        modifiers: Modifiers,
        conditions: Vec<Condition>,
    },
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
    pub replacements: Vec<Arc<Replacement>>,
    pub enchant: Option<Filter>,
    pub oracle: String,
}

impl CardRules {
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
            Self::Reflexive => "Immediate",
        }
    }

    /// Whether an ability that triggers on this still does when its source has left too.
    pub fn looks_back(&self) -> bool {
        match self {
            Self::Sacrificed { .. } => true,
            Self::ZoneChange { from, to, .. } => {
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
