//! What every card currently is: changes to types, colours, abilities, size and control.
//!
//! Java keeps each change in a table on the card it applies to, ordered by timestamp, and works
//! out the result when asked (`Card.java`). Changes from spells and abilities that resolved stay
//! until they end; those from static abilities are taken away and applied again, layer by layer,
//! in `GameAction.checkStaticAbilities`. [`Game::refresh`] does the same with [`Card::changes`].

use std::sync::{Arc, LazyLock};

use forge_cards::mana::{Colors, ManaCost};
use forge_cards::types::{TypeChange, TypeLine};
use forge_cards::{CoreType, Supertype};

use crate::cost::{Bill, Of};
use crate::effects::stickers::{StickerKind, renamed};
use crate::lasting::Until;
use crate::log::Kind;
use crate::lower::{activated, simple};
use crate::replace::Replacement;
use crate::rules::{
    Activated, Affected, Alt, AltCast, Alternative, Amount, Base, CardRules, Cmp, Cost, Count, Defined, Enters, Event,
    Extra, Face, Filter, Kinds, Kw, KwSet, Mummy, Op, PaysWith, Produced, Prop, SaFilter, SpendAs, Static, Trigger,
    Zone,
};
use crate::state::{Card, CardId, Chars, Ctx, Game, Obj, PlayerId, Snap, Target};
use crate::words::{ANY, Reworded};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorChange {
    pub colors: Colors,
    /// In addition to the colours it has.
    pub add: bool,
    /// The color that the source has chosen, whatever `colors` says.
    pub chosen: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Losing {
    #[default]
    Nothing,
    NonMana,
    All,
}

/// A keyword that is more than a yes or no, with the abilities that it stands for. Those are also
/// in the lists of [`CardRules`]; this says which to take away if the keyword is lost.
#[derive(Clone, Debug, PartialEq)]
pub struct Named {
    /// As the script has it.
    pub name: Arc<str>,
    /// Whether having it twice is the same as having it once.
    pub redundant: bool,
    pub gain: Gained,
}

/// Abilities that a card gets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gained {
    pub kws: KwSet,
    pub named: Vec<Named>,
    pub activated: Vec<Arc<Activated>>,
    pub triggers: Vec<Arc<Trigger>>,
    pub statics: Vec<Arc<Static>>,
    pub replacements: Vec<Arc<Replacement>>,
    pub casting: Casting,
    /// More about some of the activated ones.
    pub borrowed: Vec<Borrowed>,
}

/// Abilities that matter where a card can be cast, while it is, or as it enters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Casting {
    pub ways: Vec<Arc<AltCast>>,
    pub when_cast: Vec<Arc<Trigger>>,
    pub mummy: Option<(Cost, Mummy)>,
    pub cascade: u32,
    pub rebound: bool,
    pub foretell: bool,
    pub has_suspend: bool,
    pub plot: Option<Cost>,
    pub turn_up: Option<(Cost, bool)>,
    pub madness: Option<Cost>,
    pub miracle: Vec<Cost>,
    pub enchant: Option<Filter>,
    pub pays_with: PaysWith,
    /// What can be paid in addition.
    pub optional: Vec<(Extra, Cost)>,
    /// What it decides as it enters: a spell that is given devour while it is on the stack still has it then.
    pub enters: Vec<Enters>,
}

impl Casting {
    /// Takes all of it out of these rules.
    pub(crate) fn take(rules: &mut CardRules) -> Self {
        use std::mem::take;
        Self {
            ways: take(&mut rules.ways),
            when_cast: take(&mut rules.when_cast),
            mummy: rules.mummy.take(),
            cascade: take(&mut rules.cascade),
            rebound: take(&mut rules.rebound),
            foretell: take(&mut rules.foretell),
            has_suspend: take(&mut rules.has_suspend),
            plot: rules.plot.take(),
            turn_up: rules.turn_up.take(),
            madness: rules.madness.take(),
            miracle: take(&mut rules.miracle),
            enchant: rules.enchant.take(),
            pays_with: take(&mut rules.pays_with),
            optional: take(&mut rules.optional),
            enters: take(&mut rules.enters),
        }
    }

    /// These and those.
    pub(crate) fn add(&mut self, more: Self) {
        let mut rules = CardRules::default();
        self.add_to(&mut rules);
        more.add_to(&mut rules);
        *self = Self::take(&mut rules);
    }

    pub(crate) fn add_to(&self, rules: &mut CardRules) {
        let Self {
            ways,
            when_cast,
            mummy,
            cascade,
            rebound,
            foretell,
            has_suspend,
            plot,
            turn_up,
            madness,
            miracle,
            enchant,
            pays_with,
            optional,
            enters,
        } = self;
        rules.ways.extend(ways.iter().cloned());
        rules.when_cast.extend(when_cast.iter().cloned());
        if mummy.is_some() {
            rules.mummy.clone_from(mummy);
        }
        rules.cascade += cascade;
        rules.rebound |= rebound;
        rules.foretell |= foretell;
        rules.has_suspend |= has_suspend;
        let first = |have: &mut Option<Cost>, new: &Option<Cost>| *have = have.take().or_else(|| new.clone());
        if rules.turn_up.is_none() {
            rules.turn_up.clone_from(turn_up);
        }
        first(&mut rules.plot, plot);
        first(&mut rules.madness, madness);
        rules.miracle.extend(miracle.iter().cloned());
        if enchant.is_some() {
            rules.enchant.clone_from(enchant);
        }
        rules.pays_with = rules.pays_with.and(*pays_with);
        rules.optional.extend(optional.iter().cloned());
        rules.enters.extend(enters.iter().cloned());
    }

    fn take_from(&self, rules: &mut CardRules) {
        let Self {
            ways,
            when_cast,
            mummy,
            cascade,
            rebound,
            foretell,
            has_suspend,
            plot,
            turn_up,
            madness,
            miracle,
            enchant,
            pays_with,
            optional,
            enters,
        } = self;
        rules.ways.retain(|w| !ways.iter().any(|lost| Arc::ptr_eq(w, lost)));
        rules.when_cast.retain(|t| !when_cast.iter().any(|lost| Arc::ptr_eq(t, lost)));
        if mummy.is_some() && rules.mummy == *mummy {
            rules.mummy = None;
        }
        rules.cascade = rules.cascade.saturating_sub(*cascade);
        rules.rebound &= !rebound;
        rules.foretell &= !foretell;
        rules.has_suspend &= !has_suspend;
        let lose = |have: &mut Option<Cost>, lost: &Option<Cost>| {
            if lost.is_some() && have == lost {
                *have = None;
            }
        };
        if turn_up.is_some() && rules.turn_up == *turn_up {
            rules.turn_up = None;
        }
        lose(&mut rules.plot, plot);
        lose(&mut rules.madness, madness);
        for lost in miracle {
            if let Some(i) = rules.miracle.iter().position(|have| have == lost) {
                rules.miracle.remove(i);
            }
        }
        if enchant.is_some() && rules.enchant == *enchant {
            rules.enchant = None;
        }
        rules.pays_with = rules.pays_with.without(*pays_with);
        for lost in optional {
            if let Some(i) = rules.optional.iter().position(|have| have == lost) {
                rules.optional.remove(i);
            }
        }
        for lost in enters {
            if let Some(i) = rules.enters.iter().position(|have| have == lost) {
                rules.enters.remove(i);
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AbilityChange {
    pub lose: Losing,
    /// Only this ability, the same one and not just one like it.
    pub lose_this: Option<Arc<Activated>>,
    pub lose_kws: KwSet,
    /// How the names of other keywords that it loses begin.
    pub lose_named: Vec<String>,
    /// It also does not get these from anything else.
    pub cant_have: KwSet,
    pub gain: Gained,
}

impl AbilityChange {
    pub fn keywords(kws: KwSet) -> Self {
        Self { gain: Gained { kws, ..Gained::default() }, ..Self::default() }
    }

    /// Whether it touches more than yes-or-no keywords.
    fn changes_rules(&self) -> bool {
        let Gained { kws: _, named, activated, triggers, statics, replacements, casting, borrowed: _ } = &self.gain;
        self.lose != Losing::Nothing
            || self.lose_this.is_some()
            || !self.lose_named.is_empty()
            || *casting != Casting::default()
            || !(named.is_empty()
                && activated.is_empty()
                && triggers.is_empty()
                && statics.is_empty()
                && replacements.is_empty())
    }
}

/// What a continuous static ability changes about what it affects.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Modifiers {
    pub name: Option<Arc<str>>,
    /// The whole text of this card, if it is one of these, and these abilities.
    pub text: Option<(Defined, Filter, Arc<Gained>)>,
    /// Who controls it.
    pub control: Option<Defined>,
    pub types: Option<Arc<TypeChange>>,
    /// Also the type that the source has chosen, or the second one.
    pub chosen_type: Option<bool>,
    /// The name that the source has chosen.
    pub chosen_name: bool,
    /// All color words in its text become the color that the source has chosen.
    pub chosen_words: bool,
    /// The names of all creature cards that are not legendary, in addition to its own.
    pub creature_names: bool,
    /// Also the creature types of the card that was imprinted last.
    pub imprinted_types: bool,
    pub colors: Option<ColorChange>,
    pub abilities: Option<Arc<AbilityChange>>,
    pub copies: Option<CopiedAbilities>,
    /// All abilities of the ability stickers on these cards. Java: `GainsStickerAbilitiesOf`.
    pub stickers: Option<CopiedFrom>,
    pub shared: Option<SharedKeywords>,
    /// Instead one of these, by a number that is worked out each time. Java: `CalcKeywordN`.
    pub by_number: Option<(Amount, Vec<Arc<AbilityChange>>)>,
    pub set_power: Option<Amount>,
    pub set_toughness: Option<Amount>,
    pub power: Option<Amount>,
    pub toughness: Option<Amount>,
    pub hidden: KwSet,
    pub blocks: Option<Blocks>,
    /// The controller of the source goads it.
    pub goad: bool,
    pub max_hand: Option<MaxHand>,
    /// More lands that affected players can play each turn.
    pub land_plays: Option<LandPlays>,
    pub untap_limit: Option<UntapLimit>,
    pub untap_kinds: Vec<String>,
    pub votes: Votes,
    /// Who declares attacks and blocks for the affected players.
    pub declares_attackers: Option<Defined>,
    pub declares_blockers: Option<Defined>,
    /// Who decides for the affected players while they search their library.
    pub searches: Option<Defined>,
}

/// How many more votes a player has, and whether their controller votes for everybody.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Votes {
    pub more: i32,
    pub optional: i32,
    pub controls: bool,
    /// How many more times they face a villainous choice.
    pub villainous: i32,
}

/// Affected players untap only so many permanents of a kind in their untap step.
#[derive(Clone, Debug, PartialEq)]
pub struct UntapLimit {
    /// The kind as the script has it. Only the lowest limit of each counts.
    pub name: String,
    pub kind: Filter,
    pub number: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LandPlays {
    More(Amount),
    Any,
}

/// Keywords that something has too if one of some cards has them.
///
/// Java: `CardFactoryUtil.sharedKeywords`.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedKeywords {
    pub kws: KwSet,
    /// How the names of other keywords begin, whatever they go on with.
    pub named: Vec<String>,
    /// Protection from each colour that one of them has it from, however that is written. Java: `ProtectionColor`.
    pub colors: Vec<Named>,
    pub by: Filter,
    pub zones: Vec<Zone>,
}

/// Cards whose activated or triggered abilities something has too.
#[derive(Clone, Debug, PartialEq)]
pub struct CopiedAbilities {
    pub of: CopiedFrom,
    /// Activated abilities that fit one of these.
    pub activated: Option<Vec<SaFilter>>,
    pub triggered: bool,
    /// How often each activated one can be used in a turn.
    pub limit: Option<u32>,
    /// What can be spent on them.
    pub spend_as: Option<SpendAs>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CopiedFrom {
    Cards(Filter, Vec<Zone>),
    Defined(Defined),
}

/// An activated ability of another card, to which something applies that does not there.
#[derive(Clone, Debug, PartialEq)]
pub struct Borrowed {
    pub ability: Arc<Activated>,
    pub limit: Option<u32>,
    pub spend_as: Option<SpendAs>,
}

impl Borrowed {
    pub(crate) fn is(&self, a: &Activated) -> bool {
        std::ptr::eq(Arc::as_ptr(&self.ability), a)
    }
}

/// How many more attackers than one it can block.
#[derive(Clone, Debug, PartialEq)]
pub enum Blocks {
    More(Amount),
    Any,
}

/// The maximum hand size of affected players.
#[derive(Clone, Debug, PartialEq)]
pub enum MaxHand {
    Unlimited,
    Set(Amount),
    Raise(Amount),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Layer {
    Copy,
    Control,
    /// Names, the only text that changes.
    Names,
    Types,
    Colors,
    Abilities,
    /// Power and toughness that a card defines for itself.
    Characteristic,
    SetSize,
    ChangeSize,
    Rules,
}

const LAYERS: [Layer; 9] = [
    Layer::Control,
    Layer::Names,
    Layer::Types,
    Layer::Colors,
    Layer::Abilities,
    Layer::Characteristic,
    Layer::SetSize,
    Layer::ChangeSize,
    Layer::Rules,
];

impl Modifiers {
    fn has(&self, layer: Layer, cda: bool) -> bool {
        match layer {
            Layer::Copy => false,
            Layer::Control => self.control.is_some(),
            Layer::Names => {
                self.name.is_some()
                    || self.chosen_name
                    || self.text.is_some()
                    || self.creature_names
                    || self.chosen_words
            }
            Layer::Types => self.types.is_some(),
            Layer::Colors => self.colors.is_some(),
            Layer::Abilities => {
                self.abilities.is_some()
                    || self.copies.is_some()
                    || self.stickers.is_some()
                    || self.shared.is_some()
                    || self.by_number.is_some()
            }
            Layer::Characteristic => cda && (self.set_power.is_some() || self.set_toughness.is_some()),
            Layer::SetSize => !cda && (self.set_power.is_some() || self.set_toughness.is_some()),
            Layer::ChangeSize => self.power.is_some() || self.toughness.is_some(),
            Layer::Rules => {
                self.hidden != KwSet::EMPTY
                    || self.blocks.is_some()
                    || self.goad
                    || self.max_hand.is_some()
                    || self.land_plays.is_some()
                    || self.untap_limit.is_some()
                    || !self.untap_kinds.is_empty()
                    || self.votes != Votes::default()
                    || self.declares_attackers.is_some()
                    || self.declares_blockers.is_some()
                    || self.searches.is_some()
            }
        }
    }
}

/// What a card had remembered and imprinted before it became a copy.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    pub remembered: Vec<Target>,
    pub imprinted: Vec<Target>,
    /// The card that the abilities of the copy still belong to. Java: `CardTraitBase.copyHelper` keeps the
    /// `CardState` of the card that was copied, and `getOriginalHost` is its card.
    pub host: Option<Obj>,
}

/// What some cards became, for others that are the same and are changed in the same way: hundreds of tokens, for example.
#[derive(Default)]
struct Twins(Vec<Twin>);

/// What it was, the changes to it and whether each defines the card itself, and what that makes of it.
type Twin = (Arc<CardRules>, Vec<(bool, What)>, Arc<CardRules>);

/// How many different ones are kept. There is nothing to gain if all are different.
const MOST_TWINS: usize = 8;

impl Twins {
    /// The same as [`Card::changed_rules`].
    fn rules_of(&mut self, card: &Card) -> Arc<CardRules> {
        // these are not among the changes
        if card.marks.ring_bearer || !card.stickers.is_empty() {
            return card.changed_rules();
        }
        let base = card.worded();
        let changes = || card.in_order().filter(|a| a.what.is_about_rules());
        let like = |(of, then, _): &&Twin| {
            let same = |(a, (cda, what)): (&Applied, &(bool, What))| a.cda == *cda && a.what.is_same(what);
            Arc::ptr_eq(of, base) && changes().count() == then.len() && changes().zip(then).all(same)
        };
        if let Some((.., rules)) = self.0.iter().find(like) {
            return Arc::clone(rules);
        }
        let rules = card.changed_rules();
        if self.0.len() < MOST_TWINS {
            let changes = changes().map(|a| (a.cda, a.what.clone())).collect();
            self.0.push((Arc::clone(base), changes, Arc::clone(&rules)));
        }
        rules
    }
}

/// One change to one card.
#[derive(Clone, Debug)]
pub enum What {
    /// It is a copy of this, which has all the faces that were copied. What it remembered comes back when that ends.
    Copy(Arc<CardRules>, Memory),
    Control(PlayerId),
    Name(Arc<str>),
    /// More names.
    Names(Arc<std::collections::BTreeSet<String>>),
    /// Everything that another card says, which is nothing that a copy gets.
    Text(Arc<CardRules>),
    /// A word in its text became another one.
    Words(Arc<crate::words::Reworded>),
    /// Another mana cost, or with `true` this in addition, which also adds its colors. Java: `PerpetualManaCost`
    /// and `PerpetualIncorporate`.
    Mana(Arc<ManaCost>, bool),
    Types(Arc<TypeChange>),
    Colors(ColorChange),
    Abilities(Arc<AbilityChange>),
    SetSize(Option<i32>, Option<i32>),
    Size(i32, i32),
    /// Rules that are not abilities, so losing all abilities does not end them. Java: hidden
    /// keywords.
    Hidden(KwSet),
    /// Power and toughness trade places.
    Switch,
    /// Can block this many more creatures.
    Blocks(i32),
    BlocksAny,
    Goad(PlayerId),
}

impl What {
    /// Whether `Card::changed_rules` looks at it.
    fn is_about_rules(&self) -> bool {
        matches!(self, Self::Name(_) | Self::Mana(..) | Self::Types(_) | Self::Colors(_) | Self::Abilities(_))
    }

    /// Whether it surely does the same. Only for what is about rules, and whatever is shared is not looked into.
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Name(a), Self::Name(b)) => a == b,
            (Self::Mana(a, more), Self::Mana(b, others)) => more == others && Arc::ptr_eq(a, b),
            (Self::Types(a), Self::Types(b)) => Arc::ptr_eq(a, b),
            (Self::Colors(a), Self::Colors(b)) => a == b,
            (Self::Abilities(a), Self::Abilities(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// A change together with its place in the order of changes.
#[derive(Clone, Debug)]
pub struct Applied {
    pub time: u64,
    /// Orders changes with the same timestamp; 0 for what came from a spell or ability.
    order: u32,
    /// From an ability that defines what the card itself is. These come first.
    cda: bool,
    pub what: What,
}

/// Changes to particular cards from a spell or ability that has resolved.
#[derive(Clone, Debug)]
pub struct Lasting {
    pub affected: Vec<Obj>,
    /// Players can have some keywords too.
    pub players: Vec<PlayerId>,
    pub time: u64,
    pub what: Vec<What>,
    /// Whatever happens first ends it. Without any it stays.
    pub until: Vec<Until>,
}

impl Lasting {
    /// Whether it still counts for this card, which can have moved since.
    pub(crate) fn is_about(&self, g: &Game, o: Obj) -> bool {
        g.is_current(o) || self.until.contains(&Until::Never)
    }
}

impl Game {
    /// Whether this gives something the name that is chosen for it.
    pub fn gives_chosen_name(&self, id: CardId) -> bool {
        let gives = |s: &Arc<Static>| matches!(&**s, Static::Continuous { modifiers, .. } if modifiers.chosen_name);
        self.card(id).whole.statics.iter().chain(&self.card(id).rules.statics).any(gives)
    }
}

/// Ends a change of control as soon as a number of the card compares like this to one of the permanent that did it.
/// It only looks while that is there. Java: `Card.getStaticCommandList`.
#[derive(Clone, Debug)]
pub struct Watch {
    pub source: Obj,
    pub card: Obj,
    /// The time of the change.
    pub time: u64,
    pub value: Amount,
    pub cmp: Cmp,
    pub to: Amount,
}

/// A static ability that applies now.
struct Live {
    host: CardId,
    ability: Arc<Static>,
    /// Which of several identical ones this is.
    nth: usize,
    time: u64,
    order: u32,
    cda: bool,
    /// CR 613.6: what it applies to stays the same once it has started.
    affects: Option<Vec<CardId>>,
}

impl Live {
    fn modifiers(&self) -> &Modifiers {
        match &*self.ability {
            Static::Continuous { modifiers, .. } => modifiers,
            _ => unreachable!("only continuous ones are listed"),
        }
    }
}

/// CR 305.6: basic land types come with a mana ability.
pub(crate) fn is_land_mana(a: &Arc<Activated>) -> bool {
    LAND_MANA.iter().any(|(_, mana)| Arc::ptr_eq(a, mana))
}

static LAND_MANA: LazyLock<[(&str, Arc<Activated>); 5]> = LazyLock::new(|| {
    [
        ("Plains", Colors::WHITE),
        ("Island", Colors::BLUE),
        ("Swamp", Colors::BLACK),
        ("Mountain", Colors::RED),
        ("Forest", Colors::GREEN),
    ]
    .map(|(name, color)| {
        let made = Produced {
            kinds: Kinds::One(color.0),
            amount: Amount::Fixed(1),
            each: None,
            who: Defined::You,
            chooser: None,
            firebends: false,
            spec: None,
        };
        let symbol = ["W", "U", "B", "R", "G"][color.0.trailing_zeros() as usize];
        let ability = activated(Cost::tap(), simple(Op::Mana(made)), format!("Add {{{symbol}}}."));
        (name, Arc::new(Activated { is_mana: true, ..ability }))
    })
});

static HASTE: LazyLock<Arc<AbilityChange>> =
    LazyLock::new(|| Arc::new(AbilityChange::keywords(KwSet::EMPTY.with(Kw::Haste))));

/// What a creature that was cast for its blitz cost has, although the spell was only given blitz while it was on the
/// stack (The Caldaia): Java draws when it dies (game 44 of seed 97400).
static BLITZED: LazyLock<Arc<Trigger>> = LazyLock::new(|| {
    let this = Alternative {
        negated: false,
        base: Base::Card,
        props: vec![(false, Prop::SelfCard), (false, Prop::CastFor(Alt::Blitz))],
    };
    let event = Event::ZoneChange {
        from: Some(vec![Zone::Battlefield]),
        to: Some(vec![Zone::Graveyard]),
        card: Filter(vec![this]),
    };
    let draw = simple(Op::Draw { who: Defined::You, amount: Amount::Fixed(1) });
    Arc::new(Trigger::new(event, draw, "When this creature dies, draw a card.".to_owned()))
});

impl CardRules {
    fn add_land_mana(&mut self) {
        if self.types.is(CoreType::Land) {
            let types = &self.types;
            let mana = LAND_MANA.iter().filter(|(name, _)| types.has_subtype(name));
            self.activated.extend(mana.map(|(_, mana)| Arc::clone(mana)));
        }
    }

    /// Works out again what follows from the types and abilities.
    pub(crate) fn complete(&mut self) {
        self.activated.retain(|a| !LAND_MANA.iter().any(|(_, mana)| Arc::ptr_eq(a, mana)));
        self.add_land_mana();
        self.works_elsewhere = self
            .statics
            .iter()
            .any(|s| matches!(&**s, Static::Continuous { zones, cda, .. } if *cda || zones[..] != [Zone::Battlefield]));
    }

    /// Takes away a keyword and the abilities that it stands for.
    pub(crate) fn lose_named(&mut self, lost: impl Fn(&str) -> bool) {
        let (gone, kept) = std::mem::take(&mut self.named).into_iter().partition(|n| lost(&n.name));
        self.named = kept;
        for Named { gain, .. } in gone {
            self.activated.retain(|a| !gain.activated.iter().any(|g| Arc::ptr_eq(a, g)));
            self.triggers.retain(|a| !gain.triggers.iter().any(|g| Arc::ptr_eq(a, g)));
            self.statics.retain(|a| !gain.statics.iter().any(|g| Arc::ptr_eq(a, g)));
            gain.casting.take_from(self);
            self.replacements.retain(|a| !gain.replacements.iter().any(|g| Arc::ptr_eq(a, g)));
        }
    }

    /// Takes away everything CR 613.1f calls abilities, or everything but mana abilities.
    fn lose_abilities(&mut self, lose: Losing) {
        match lose {
            Losing::Nothing => return,
            Losing::NonMana => self.activated.retain(|a| a.is_mana),
            Losing::All => self.activated.clear(),
        }
        self.kws = KwSet::EMPTY;
        self.named.clear();
        self.triggers.clear();
        self.statics.clear();
        self.replacements.clear();
        self.enters.clear();
        // Java: `CardState.hasChapter` looks for the triggers
        self.chapters = 0;
        self.ways.clear();
        (self.daybound, self.nightbound, self.rebound, self.aftermath) = (false, false, false, false);
        (self.foretell, self.cascade, self.has_suspend) = (false, 0, false);
        (self.divides_damage, self.hits_creatures, self.loyalty_is) = (false, false, None);
        (self.colors_of_x, self.changes_rolls, self.cast_when_searching) = (false, None, false);
        (self.sculptor, self.rolls_again) = (false, None);
        (self.plot, self.madness, self.suspend, self.turn_up) = (None, None, None, None);
        self.miracle.clear();
        self.intensity = 0;
        self.enchant = None;
    }

    /// Adds every ability of another card.
    pub(crate) fn gain_all(&mut self, other: &Self) {
        let mut rest = other.clone();
        // the same keyword twice is only there once, if that is how Java has it (`Keyword.isMultipleRedundant`)
        rest.ways.retain(|w| w.alt != Alt::Mutate || !self.ways.iter().any(|o| o.alt == w.alt && o.cost == w.cost));
        Casting::take(&mut rest).add_to(self);
        self.kws = self.kws.union(rest.kws);
        self.named.extend(rest.named);
        self.activated.extend(rest.activated);
        self.triggers.extend(rest.triggers);
        self.statics.extend(rest.statics);
        self.replacements.extend(rest.replacements);
    }

    pub(crate) fn gain(&mut self, gain: &Gained) {
        let Gained { kws, named, activated, triggers, statics, replacements, casting, borrowed } = gain;
        self.borrowed.extend(borrowed.iter().cloned());
        casting.add_to(self);
        self.kws = self.kws.union(*kws);
        self.activated.extend(activated.iter().cloned());
        self.triggers.extend(triggers.iter().cloned());
        self.statics.extend(statics.iter().cloned());
        self.replacements.extend(replacements.iter().cloned());
        for n in named {
            if !(n.redundant && self.named.iter().any(|have| have.name == n.name)) {
                self.gain(&n.gain);
                self.named.push(n.clone());
            }
        }
    }
}

impl Card {
    /// What it would be if it had never mutated.
    pub(crate) fn before_mutating(&self) -> &Arc<CardRules> {
        let ours = self.mutated.as_ref().map(|(_, rules)| rules);
        let copy = self.changes.iter().rev().find_map(|a| match &a.what {
            What::Copy(rules, _) if !ours.is_some_and(|ours| Arc::ptr_eq(ours, rules)) => Some(rules),
            _ => None,
        });
        let original = copy.unwrap_or(&self.whole);
        original.face(self.face).unwrap_or(original)
    }

    /// The card with all its faces that this is, or is a copy of.
    pub fn original(&self) -> &Arc<CardRules> {
        let copy = self.changes.iter().rev().find_map(|a| match &a.what {
            What::Copy(rules, _) => Some(rules),
            _ => None,
        });
        copy.unwrap_or(&self.whole)
    }

    /// What it says before anything but copying changes it. A copy that does not have the face this
    /// shows is the front. Java: `CardCloneStates.get`.
    pub fn base(&self) -> &Arc<CardRules> {
        // a copy that is turned face down is what the effect says as well
        let original = if self.face.is_down() { &self.whole } else { self.original() };
        let closed = self.face == Face::EmptyRoom && !original.types.has_subtype("Room");
        original.face(self.face).filter(|_| !closed).unwrap_or(original)
    }

    /// The same with the words that were changed, which is nothing that a copy gets.
    fn worded(&self) -> &Arc<CardRules> {
        let text = self.changes.iter().rev().find_map(|a| if let What::Text(t) = &a.what { Some(t) } else { None });
        if let Some(text) = text {
            return text;
        }
        let base = self.base();
        match &self.reworded {
            Some((from, _, to)) if !self.face.is_down() && Arc::ptr_eq(from, self.original()) => {
                let closed = Arc::ptr_eq(base, from) && self.face != from.face;
                to.face(self.face).filter(|_| !closed).unwrap_or(to)
            }
            _ => base,
        }
    }

    /// Haste from the way it was cast or came back.
    fn is_quick(&self) -> bool {
        self.unearthed
            || self.cast.is_some_and(|cast| match cast.alt {
                Some(Alt::Dash | Alt::Blitz) => true,
                // what suspend plays gets it, and a copy is not that
                Some(Alt::Suspended) => !cast.copied && !self.changed_sides && self.base().is(CoreType::Creature),
                _ => false,
            })
    }

    /// Changes in the order in which they count.
    fn in_order(&self) -> impl Iterator<Item = &Applied> {
        self.changes.iter().filter(|a| a.cda).chain(self.changes.iter().filter(|a| !a.cda))
    }

    /// Java: `Card.getController`.
    pub(crate) fn apply_control(&mut self) {
        if self.zone == Zone::Battlefield {
            let last = self.changes.iter().rev().find_map(|a| match a.what {
                What::Control(p) if a.time > self.controlled_since => Some(p),
                _ => None,
            });
            self.controller = last.unwrap_or(self.own_controller);
        }
    }

    pub(crate) fn apply_changes(&mut self) {
        self.apply_changes_like(&mut Twins::default());
    }

    fn apply_changes_like(&mut self, twins: &mut Twins) {
        self.rules = twins.rules_of(self);
        // it dies for blitz even if the keyword was only given to the spell and is gone from the permanent
        let blitzed = self.cast.is_some_and(|cast| cast.alt == Some(Alt::Blitz) && !cast.copied);
        if self.zone == Zone::Battlefield && blitzed && !self.rules.named.iter().any(|n| n.name.starts_with("Blitz")) {
            let mut rules = CardRules::clone(&self.rules);
            rules.triggers.push(Arc::clone(&BLITZED));
            self.rules = Arc::new(rules);
        }
        self.apply_keywords();
        self.apply_size();
    }

    /// The card as it would be with another face up, with all the changes to it.
    pub(crate) fn with_face(&self, face: Face) -> Self {
        let mut card = Self { face, ..self.clone() };
        card.apply_changes();
        card
    }

    fn changed_rules(&self) -> Arc<CardRules> {
        let base = self.worded();
        let named = renamed(&base.name, &self.stickers);
        let matters = |w: &What| match w {
            What::Name(_) | What::Names(_) | What::Mana(..) | What::Types(_) | What::Colors(_) => true,
            What::Abilities(a) => a.changes_rules(),
            _ => false,
        };
        if !self.marks.ring_bearer && named.is_none() && !self.changes.iter().any(|a| matters(&a.what)) {
            return Arc::clone(base);
        }
        let mut rules = CardRules::clone(base);
        rules.name = named.unwrap_or(rules.name);
        let mut types: Option<(TypeLine, &TypeChange)> = None;
        let mut lost_land_types = false;
        for a in self.in_order() {
            match &a.what {
                What::Types(change) => {
                    let line = types.take().map_or_else(|| TypeLine::clone(&base.types), |(line, _)| line);
                    let (line, _) = types.insert((line, change));
                    change.apply(line);
                    // CR 305.7
                    lost_land_types |= change.clear.lands && !a.cda;
                }
                // Java: `Card.hasNonLegendaryCreatureNames`, which ends with a new name
                What::Name(name) => (rules.name, rules.also_called) = (name.to_string(), None),
                What::Names(all) => rules.also_called = Some(Arc::clone(all)),
                What::Mana(mana, false) => rules.mana_cost = Some(ManaCost::clone(mana)),
                What::Mana(more, true) => {
                    if let Some(mana) = &mut rules.mana_cost {
                        mana.generic += more.generic;
                        mana.symbols.extend(&more.symbols);
                    }
                    rules.colors = more.symbols.iter().fold(rules.colors, |all, s| all.union(s.colors()));
                }
                What::Colors(c) => rules.colors = if c.add { Colors(rules.colors.0 | c.colors.0) } else { c.colors },
                _ => {}
            }
        }
        if let Some((mut line, last)) = types {
            line.drop_unfit_subtypes(&last.lists);
            rules.types = Arc::new(line);
            if lost_land_types {
                rules.lose_abilities(Losing::All);
            } else {
                rules.activated.retain(|a| !LAND_MANA.iter().any(|(_, mana)| Arc::ptr_eq(a, mana)));
            }
            rules.add_land_mana();
        }
        // the first thing that the Ring does. Java: `Player.setRingLevel`
        if self.marks.ring_bearer && !rules.types.supertypes.contains(&Supertype::Legendary) {
            Arc::make_mut(&mut rules.types).supertypes.push(Supertype::Legendary);
        }
        for a in self.in_order() {
            if let What::Abilities(change) = &a.what {
                rules.lose_abilities(change.lose);
                if let Some(gone) = &change.lose_this {
                    rules.activated.retain(|a| !Arc::ptr_eq(a, gone));
                }
                rules.kws = rules.kws.without(change.lose_kws);
                rules.lose_named(|name| change.lose_named.iter().any(|lost| name.starts_with(lost)));
                rules.gain(&change.gain);
            }
        }
        // the tokens copy the card and nothing that changes it
        if let Some((cost, kind)) = rules.mummy.take() {
            rules.activated.push(Arc::new(crate::ways::mummy(base, cost, kind)));
        }
        Arc::new(rules)
    }

    fn apply_keywords(&mut self) {
        let mut kws = self.worded().kws;
        let (mut cant_have, mut hidden) = (KwSet::EMPTY, KwSet::EMPTY);
        if self.changes.iter().any(|a| !a.cda && matches!(&a.what, What::Types(t) if t.clear.lands)) {
            kws = KwSet::EMPTY;
        }
        (self.now.more_blocks, self.now.blocks_any, self.now.goaded_by) = (0, false, 0);
        let changes = std::mem::take(&mut self.changes);
        for a in &changes {
            match &a.what {
                What::Abilities(change) => {
                    if change.lose != Losing::Nothing {
                        kws = KwSet::EMPTY;
                    }
                    kws = kws.without(change.lose_kws).union(change.gain.kws);
                    cant_have = cant_have.union(change.cant_have);
                }
                What::Hidden(more) => hidden = hidden.union(*more),
                What::Blocks(n) => self.now.more_blocks += n,
                What::BlocksAny => self.now.blocks_any = true,
                What::Goad(p) => self.now.goaded_by |= 1 << p.0,
                _ => {}
            }
        }
        self.changes = changes;
        self.now.kws = kws.without(cant_have).union(hidden);
    }

    fn apply_size(&mut self) {
        let base = self.worded();
        let (mut power, mut toughness) = (base.power, base.toughness);
        let (mut more, mut switched) = ((0, 0), false);
        let mut lone = power;
        for a in self.in_order() {
            match a.what {
                What::SetSize(Some(p), _) if a.order == 0 => lone = p,
                What::Size(p, _) if a.order == 0 => lone += p,
                _ => {}
            }
            match a.what {
                What::SetSize(p, t) => (power, toughness) = (p.unwrap_or(power), t.unwrap_or(toughness)),
                What::Size(p, t) => more = (more.0 + p, more.1 + t),
                What::Switch => switched = !switched,
                _ => {}
            }
        }
        self.now.own_size = (power, toughness);
        if self.zone == Zone::Battlefield && !self.rules.is(CoreType::Creature) {
            // CR 208.3
            (self.now.power, self.now.toughness) = (0, 0);
            return;
        }
        for (kind, n) in &self.counters {
            let (p, t) = kind.size();
            more = (more.0 + p * n, more.1 + t * n);
            lone += p * n;
        }
        self.now.lone_power = lone;
        (power, toughness) = (power + more.0, toughness + more.1);
        (self.now.power, self.now.toughness) = if switched { (toughness, power) } else { (power, toughness) };
    }

    /// Like a change by something that resolved at that time.
    pub(crate) fn change(&mut self, time: u64, what: What) {
        self.put(Applied { time, order: 0, cda: false, what });
    }

    fn put(&mut self, new: Applied) {
        let kind = std::mem::discriminant(&new.what);
        let same = |a: &&mut Applied| a.order == new.order && std::mem::discriminant(&a.what) == kind;
        if new.order > 0
            && let Some(old) = self.changes.iter_mut().find(same)
        {
            *old = new;
            return;
        }
        let at = self.changes.partition_point(|a| (a.time, a.order) <= (new.time, new.order));
        self.changes.insert(at, new);
    }
}

impl Game {
    /// Works out again what every card is.
    pub fn refresh(&mut self) {
        self.shaken();
        let known = self.known_triggers();
        self.end_stale();
        let before = self.sayings();
        // again if something changed sides, which can end other changes
        for _ in 0..10 {
            self.start_over();
            self.apply_statics();
            let ended = self.look_at_watches();
            if !self.correct_controllers() && !ended {
                break;
            }
        }
        for (id, rules) in before {
            self.reword_stack(id, &rules);
        }
        self.twisted = self.odd_sum(crate::quirks::Quirk::TurnsReversed, self.active).1 % 2 == 1;
        self.part_pairs();
        self.follow_the_sun();
        self.note_lost_triggers(known);
    }

    /// Everything as it is without static abilities.
    fn start_over(&mut self) {
        for i in 0..self.cards.len() {
            let id = CardId(i as u32);
            let c = &self.cards[i];
            if c.zone != Zone::Battlefield && c.changes.is_empty() && c.stickers.is_empty() {
                continue;
            }
            let c = self.card_mut(id);
            c.changes.clear();
            if let Some((time, rules)) = c.mutated.clone() {
                c.put(Applied { time, order: 0, cda: false, what: What::Copy(rules, Memory::default()) });
            }
            for s in std::mem::take(&mut c.stickers) {
                let what = s.sticker.change().into_iter();
                what.for_each(|what| c.put(Applied { time: s.time, order: 0, cda: false, what }));
                c.stickers.push(s);
            }
            if c.zone == Zone::Battlefield && c.is_quick() {
                let what = What::Abilities(Arc::clone(&HASTE));
                c.put(Applied { time: c.timestamp, order: 0, cda: false, what });
            }
        }
        let lasting = std::mem::take(&mut self.lasting);
        for l in &lasting {
            for o in &l.affected {
                if !l.is_about(self, *o) || self.card(o.id).zone == Zone::Nowhere {
                    continue;
                }
                for what in &l.what {
                    let new = Applied { time: l.time, order: 0, cda: false, what: what.clone() };
                    self.card_mut(o.id).put(new);
                }
            }
        }
        for p in &mut self.players {
            (p.kws, p.max_hand, p.land_plays) = (KwSet::EMPTY, Some(p.hand_size), Some(1));
            p.guards.clear();
            p.untap_limits.clear();
            p.untap_kinds.clear();
            p.votes = Votes::default();
            (p.attacks_by, p.blocks_by, p.searches_by) = (None, None, None);
        }
        for l in &lasting {
            for (p, what) in l.players.iter().flat_map(|p| l.what.iter().map(move |w| (*p, w))) {
                if let What::Abilities(change) = what {
                    self.player_mut(p).kws = self.player(p).kws.union(change.gain.kws);
                    self.player_mut(p).guards.extend(change.gain.protections().cloned());
                }
            }
        }
        self.lasting = lasting;
        let said = |c: &Card| c.reworded.is_some() || c.changes.iter().any(|a| matches!(a.what, What::Words(_)));
        for i in 0..self.cards.len() {
            if said(&self.cards[i]) {
                self.reword(CardId(i as u32));
            }
        }
        self.apply_counters();
        let mut twins = Twins::default();
        for c in &mut self.cards {
            if c.zone == Zone::Battlefield {
                c.apply_control();
                c.apply_changes_like(&mut twins);
            } else if c.altered || !c.changes.is_empty() || !c.counters.is_empty() {
                // counters change the size of a card wherever it is. Java: `Card.getNetPower`
                c.altered = !c.changes.is_empty() || !c.counters.is_empty();
                c.apply_changes();
            }
        }
    }

    /// Java: `GameAction.checkStaticAbilities`.
    fn apply_statics(&mut self) {
        let mut live = self.live_statics();
        if live.is_empty() {
            return;
        }
        for layer in LAYERS {
            let in_layer = |l: &Live| l.modifiers().has(layer, l.cda);
            let mut todo: Vec<usize> = (0..live.len()).filter(|i| in_layer(&live[*i])).collect();
            let mut added: Vec<Live> = Vec::new();
            while !todo.is_empty() {
                // a card's own definition of itself does not depend on anything
                let next = if live[todo[0]].cda { 0 } else { self.next_static(layer, &todo, &live) };
                let next = todo.remove(next);
                let start = live[next].affects.is_none();
                if !self.static_applies(&live[next]) || start && !self.is_there(&live[next]) {
                    continue;
                }
                if start {
                    live[next].affects = Some(self.affected_cards(&live[next]));
                }
                let affects = live[next].affects.clone().unwrap_or_default();
                if !affects.is_empty() {
                    crate::seen::worked(&*live[next].ability);
                }
                self.apply_to_players(&live[next], layer);
                let words = layer == Layer::Names && live[next].modifiers().chosen_words;
                let said = |id: &CardId| (*id, Arc::clone(&self.card(*id).rules));
                let before: Vec<_> = affects.iter().filter(|_| words).map(said).collect();
                self.apply_static(&live[next], layer, &affects);
                // they are still the same abilities, that say something else now
                for (id, old) in before {
                    let now = Arc::clone(&self.card(id).rules);
                    let place = |l: &Live| old.statics.iter().position(|s| Arc::ptr_eq(s, &l.ability));
                    for l in live.iter_mut().filter(|l| l.host == id) {
                        if let Some(new) = place(l).and_then(|i| now.statics.get(i)) {
                            l.ability = Arc::clone(new);
                        }
                    }
                }
                let gives = |l: &Live| match layer {
                    Layer::Names => l.modifiers().text.is_some(),
                    Layer::Abilities => l.modifiers().abilities.as_ref().is_some_and(|a| gives_statics(&a.gain)),
                    _ => false,
                };
                if !matches!(layer, Layer::Abilities | Layer::Names) || added.is_empty() && !gives(&live[next]) {
                    continue;
                }
                for id in affects {
                    for mut new in self.statics_of(id) {
                        let same =
                            |l: &Live| l.host == new.host && Arc::ptr_eq(&l.ability, &new.ability) && l.nth == new.nth;
                        if live.iter().any(same) {
                            continue;
                        }
                        let order = added.iter().find(|l| same(l)).map(|l| l.order);
                        new.order = order.unwrap_or((live.len() + added.len()) as u32 + 1);
                        if in_layer(&new) && self.static_applies(&new) {
                            let affects = self.affected_cards(&new);
                            self.apply_static(&new, layer, &affects);
                        }
                        if order.is_none() {
                            added.push(new);
                        }
                    }
                }
            }
            live.extend(added);
        }
    }

    fn live_statics(&self) -> Vec<Live> {
        let mut live: Vec<Live> = Vec::new();
        for (i, c) in self.cards.iter().enumerate() {
            let counts = c.zone == Zone::Battlefield || c.altered || c.rules.works_elsewhere;
            if counts && c.zone != Zone::Nowhere && !(c.rules.statics.is_empty() && c.counters.is_empty()) {
                live.extend(self.statics_of(CardId(i as u32)));
            }
        }
        live.sort_by_key(|l| (!l.cda, l.time));
        for (i, l) in live.iter_mut().enumerate() {
            l.order = i as u32 + 1;
        }
        live
    }

    /// A card's continuous abilities that work where it is.
    fn statics_of(&self, id: CardId) -> Vec<Live> {
        let c = self.card(id);
        let mut out: Vec<Live> = Vec::new();
        for s in &c.rules.statics {
            if let Static::Continuous { zones, cda, .. } = &**s
                // Java: `StaticAbility.zonesCheck`
                && (*cda && c.zone != Zone::PhasedOut || zones.contains(&c.zone))
            {
                let nth = out.iter().filter(|l| Arc::ptr_eq(&l.ability, s)).count();
                let ability = Arc::clone(s);
                out.push(Live { host: id, ability, nth, time: c.timestamp, order: 0, cda: *cda, affects: None });
            }
        }
        out
    }

    /// Whether its host still has it. An earlier layer can take it away.
    fn is_there(&self, l: &Live) -> bool {
        self.card(l.host).rules.statics.iter().filter(|s| Arc::ptr_eq(s, &l.ability)).count() > l.nth
    }

    fn static_applies(&self, l: &Live) -> bool {
        let Static::Continuous { conditions, .. } = &*l.ability else { return false };
        conditions.is_empty() || self.all_hold(conditions, &self.ctx(l.host))
    }

    fn affected_cards(&self, l: &Live) -> Vec<CardId> {
        let Static::Continuous { affected, affected_zones, .. } = &*l.ability else { return Vec::new() };
        let ctx = || self.ctx(l.host);
        let defined = |id: Option<CardId>, f: &Option<Filter>| {
            let fits = |id: &CardId| f.as_ref().is_none_or(|f| self.matches(f, &self.look(*id), &ctx()));
            id.filter(fits).into_iter().collect()
        };
        match affected {
            Affected::Source(f) => defined(Some(l.host), f),
            Affected::AttachedTo(f) => {
                let host = self.card(l.host).attached_to;
                defined(host.filter(|h| self.card(*h).zone == Zone::Battlefield), f)
            }
            Affected::Filter(f) => {
                let player =
                    |a: &crate::rules::Alternative| matches!(a.base, Base::Player | Base::You | Base::Opponent);
                let called_you = || self.battlefield.iter().any(|id| self.card(*id).rules.types.has_subtype("You"));
                if f.0.iter().all(player) && !called_you() {
                    return Vec::new();
                }
                let ctx = ctx();
                // a spell that is resolving is no longer listed, but still there
                let on_stack = || (0..self.cards.len()).map(|i| CardId(i as u32));
                let all = affected_zones.iter().flat_map(|z| match z {
                    Zone::Stack => on_stack().filter(|id| self.card(*id).zone == Zone::Stack).collect(),
                    z => self.cards_in(*z),
                });
                all.filter(|id| !self.is_ruled_out(*id, f, &ctx) && self.matches(f, &self.look(*id), &ctx)).collect()
            }
        }
    }

    fn apply_to_players(&mut self, l: &Live, layer: Layer) {
        let m = l.modifiers();
        let Static::Continuous { affected: Affected::Filter(f), .. } = &*l.ability else { return };
        if !matches!(layer, Layer::Abilities | Layer::Rules) {
            return;
        }
        let ctx = self.ctx(l.host);
        let players: Vec<_> =
            self.player_ids().filter(|p| !self.player(*p).lost && self.player_matches(f, *p, &ctx)).collect();
        if !players.is_empty() {
            crate::seen::worked(&*l.ability);
        }
        for p in players {
            if layer == Layer::Abilities {
                let kws = m.abilities.as_ref().map_or(KwSet::EMPTY, |a| a.gain.kws);
                self.player_mut(p).kws = self.player(p).kws.union(kws);
                if let Some(change) = &m.abilities {
                    let own = self.given_by(change, self.obj(l.host));
                    self.player_mut(p).guards.extend(own.gain.protections().cloned());
                }
                continue;
            }
            let votes = &mut self.player_mut(p).votes;
            votes.more += m.votes.more;
            votes.optional += m.votes.optional;
            votes.villainous += m.votes.villainous;
            // the newest one counts, and they come in that order
            if m.votes.controls {
                self.players.iter_mut().for_each(|q| q.votes.controls = false);
                self.player_mut(p).votes.controls = true;
            }
            let who = |g: &Self, d: &Option<Defined>| {
                d.as_ref().and_then(|d| g.defined_players(d, &ctx, &[]).first().copied())
            };
            if let Some(by) = who(self, &m.declares_attackers) {
                self.player_mut(p).attacks_by = Some(by);
            }
            if let Some(by) = who(self, &m.declares_blockers) {
                self.player_mut(p).blocks_by = Some(by);
            }
            if !m.untap_kinds.is_empty() {
                self.player_mut(p).untap_kinds.push(m.untap_kinds.clone());
            }
            if let Some(by) = who(self, &m.searches) {
                self.player_mut(p).searches_by = Some(by);
            }
            if let Some(limit) = &m.untap_limit {
                let limits = &mut self.player_mut(p).untap_limits;
                match limits.iter_mut().find(|l| l.name == limit.name) {
                    Some(l) => l.number = l.number.min(limit.number),
                    None => limits.push(limit.clone()),
                }
            }
            match &m.land_plays {
                Some(LandPlays::Any) => self.player_mut(p).land_plays = None,
                Some(LandPlays::More(n)) => {
                    let n = self.amount(n, &ctx, &[]);
                    self.player_mut(p).land_plays = self.player(p).land_plays.map(|now| now + n);
                }
                None => {}
            }
            if let Some(max) = &m.max_hand {
                let now = self.player(p).max_hand;
                self.player_mut(p).max_hand = match max {
                    MaxHand::Unlimited => None,
                    MaxHand::Set(n) => Some(self.amount(n, &ctx, &[])),
                    MaxHand::Raise(n) => now.map(|now| now + self.amount(n, &ctx, &[])),
                };
            }
        }
    }

    /// Makes the changes that belong to this layer.
    fn apply_static(&mut self, l: &Live, layer: Layer, affects: &[CardId]) {
        let m = l.modifiers();
        let new = |what| Applied { time: l.time, order: l.order, cda: l.cda, what };
        match layer {
            // only spells and abilities that resolve make copies
            Layer::Copy => {}
            Layer::Control => {
                let Some(who) = &m.control else { return };
                let Some(p) = self.defined_players(who, &self.ctx(l.host), &[]).first().copied() else { return };
                for &id in affects {
                    self.card_mut(id).put(new(What::Control(p)));
                    self.card_mut(id).apply_control();
                }
            }
            Layer::Names => {
                if m.creature_names {
                    let names = self.library.creature_names();
                    for &id in affects {
                        self.card_mut(id).put(new(What::Names(Arc::clone(&names))));
                        self.card_mut(id).apply_changes();
                    }
                }
                let color = self.chosen(&self.ctx(l.host)).colors.filter(|_| m.chosen_words);
                if let Some(color) = color.and_then(crate::words::color_word) {
                    let word = Arc::new(Reworded { color: true, old: ANY.to_owned(), new: color.to_owned() });
                    for &id in affects {
                        self.card_mut(id).put(new(What::Words(Arc::clone(&word))));
                        self.reword(id);
                        self.card_mut(id).apply_changes();
                    }
                }
                if let Some((of, filter, gain)) = &m.text {
                    let ctx = self.ctx(l.host);
                    let found = self.defined_cards(of, &ctx, &[]).first().copied();
                    let Some(card) = found.filter(|o| self.matches(filter, &self.snap(o.id), &ctx)) else { return };
                    let mut rules = CardRules::clone(self.card(card.id).base());
                    rules.gain(gain);
                    let rules = Arc::new(rules);
                    for &id in affects {
                        self.card_mut(id).put(new(What::Text(Arc::clone(&rules))));
                        self.card_mut(id).apply_changes();
                    }
                }
                let chosen = || {
                    self.chosen(&self.ctx(l.host)).names.last().filter(|n| !n.is_empty()).map(|n| Arc::from(n.as_str()))
                };
                let Some(name) = m.name.clone().or_else(|| if m.chosen_name { chosen() } else { None }) else { return };
                let mut twins = Twins::default();
                for &id in affects {
                    self.card_mut(id).put(new(What::Name(Arc::clone(&name))));
                    self.card_mut(id).apply_changes_like(&mut twins);
                }
            }
            Layer::Types => {
                let Some(change) = &m.types else { return };
                let mut change = Arc::clone(change);
                if m.chosen_type.is_some() {
                    change = self.with_chosen_type(&change, m.chosen_type, &self.ctx(l.host));
                }
                // Java: `StaticAbilityContinuous`, which takes the last of them
                if m.imprinted_types {
                    let cards = self.defined(&Defined::Imprinted, &self.ctx(l.host), &[]);
                    if let Some(Target::Card(o)) = cards.last() {
                        let card = self.snap(o.id);
                        let add = &mut Arc::make_mut(&mut change).add;
                        crate::chars::creature_types(&card).into_iter().for_each(|t| add.add(t));
                    }
                }
                // and which overwrites nothing if there is nothing new yet
                if (m.chosen_type.is_some() || m.imprinted_types) && change.add == TypeLine::default() {
                    Arc::make_mut(&mut change).clear = Default::default();
                }
                let mut twins = Twins::default();
                for &id in affects {
                    self.card_mut(id).put(new(What::Types(Arc::clone(&change))));
                    self.card_mut(id).apply_changes_like(&mut twins);
                }
            }
            Layer::Colors => {
                let Some(change) = m.colors else { return };
                // before one is chosen this does nothing
                let Some(change) = self.with_chosen_color(change, &self.ctx(l.host)) else { return };
                let mut twins = Twins::default();
                for &id in affects {
                    self.card_mut(id).put(new(What::Colors(change)));
                    self.card_mut(id).rules = twins.rules_of(self.card(id));
                }
            }
            Layer::Abilities => {
                let change = match &m.copies {
                    Some(copies) => {
                        let mut change = m.abilities.as_deref().cloned().unwrap_or_default();
                        self.copy_abilities(copies, &self.ctx(l.host), &mut change.gain);
                        Arc::new(change)
                    }
                    None => match &m.abilities {
                        Some(change) => self.given_by(change, self.obj(l.host)),
                        None if m.shared.is_some() || m.by_number.is_some() || m.stickers.is_some() => Arc::default(),
                        None => return,
                    },
                };
                let change = match &m.stickers {
                    Some(from) => {
                        let mut change = AbilityChange::clone(&change);
                        self.sticker_abilities(from, &self.ctx(l.host), &mut change.gain);
                        Arc::new(change)
                    }
                    None => change,
                };
                let change = match &m.by_number {
                    Some((n, each)) => {
                        let n = usize::try_from(self.amount(n, &self.ctx(l.host), &[])).unwrap_or(0);
                        Arc::clone(&each[n.min(each.len() - 1)])
                    }
                    None => change,
                };
                let change = match &m.shared {
                    Some(shared) => {
                        let mut change = AbilityChange::clone(&change);
                        change.gain.add(self.shared_keywords(shared, &self.ctx(l.host)));
                        Arc::new(change)
                    }
                    None => change,
                };
                let mut twins = Twins::default();
                for &id in affects {
                    let c = self.card_mut(id);
                    c.put(new(What::Abilities(Arc::clone(&change))));
                    if change.changes_rules() {
                        c.rules = twins.rules_of(c);
                    }
                    c.apply_keywords();
                }
            }
            Layer::Characteristic | Layer::SetSize => {
                let sizes = self.pairs(&m.set_power, &m.set_toughness, l.host, affects);
                for (&id, (p, t)) in affects.iter().zip(sizes) {
                    self.card_mut(id).put(new(What::SetSize(p, t)));
                    self.card_mut(id).apply_size();
                }
            }
            Layer::ChangeSize => {
                let sizes = self.pairs(&m.power, &m.toughness, l.host, affects);
                for (&id, (p, t)) in affects.iter().zip(sizes) {
                    self.card_mut(id).put(new(What::Size(p.unwrap_or(0), t.unwrap_or(0))));
                    self.card_mut(id).apply_size();
                }
            }
            Layer::Rules => {
                let ctx = self.ctx(l.host);
                let blocks = m.blocks.as_ref().map(|b| match b {
                    Blocks::Any => What::BlocksAny,
                    Blocks::More(n) => What::Blocks(self.amount(n, &ctx, &[])),
                });
                for &id in affects {
                    if m.hidden != KwSet::EMPTY {
                        self.card_mut(id).put(new(What::Hidden(m.hidden)));
                    }
                    if let Some(blocks) = &blocks {
                        self.card_mut(id).put(new(blocks.clone()));
                    }
                    if m.goad {
                        self.card_mut(id).put(new(What::Goad(ctx.you)));
                    }
                    self.card_mut(id).apply_keywords();
                }
            }
        }
        for &id in affects {
            let c = self.card_mut(id);
            c.altered |= c.zone != Zone::Battlefield;
        }
    }

    pub(crate) fn shared_keywords(&self, shared: &SharedKeywords, ctx: &Ctx) -> Gained {
        let mut gain = Gained::default();
        for id in shared.zones.iter().flat_map(|z| self.cards_in(*z)) {
            let card = self.snap(id);
            if !self.matches(&shared.by, &card, ctx) {
                continue;
            }
            for k in card.now.kws.iter().filter(|k| shared.kws.has(*k)) {
                gain.kws = gain.kws.with(k);
            }
            let wanted = |n: &&Named| shared.named.iter().any(|w| n.name.starts_with(w.as_str()));
            for n in card.rules.named.iter().filter(wanted) {
                if !gain.named.iter().any(|have| have.name == n.name) {
                    gain.named.push(n.clone());
                }
            }
            for (color, word) in shared.colors.iter().zip(crate::effects::protect::COLORS) {
                let long = format!("{}{}:{word}", word[..1].to_uppercase(), &word[1..]);
                let has =
                    |n: &Named| n.name == color.name || n.name.starts_with("Protection") && n.name.contains(&long);
                if card.rules.named.iter().any(has) && !gain.named.iter().any(|have| have.name == color.name) {
                    gain.named.push(color.clone());
                }
            }
        }
        gain
    }

    /// What the ability stickers on some cards give. Java: `StaticAbilityContinuous.cardsGainedFrom`, which does not
    /// look at the zones for a defined card, and what is done with each of its `AppliedSticker`s.
    fn sticker_abilities(&self, from: &CopiedFrom, ctx: &Ctx, gain: &mut Gained) {
        let cards: Vec<CardId> = match from {
            CopiedFrom::Cards(filter, zones) => {
                let there = zones.iter().flat_map(|z| self.cards_in(*z)).map(|id| self.look(id));
                there.filter(|card| self.matches(filter, card, ctx)).map(|card| card.obj.id).collect()
            }
            CopiedFrom::Defined(d) => self.defined_cards(d, ctx, &[]).into_iter().map(|o| o.id).collect(),
        };
        for id in cards {
            let stickers = self.card(id).stickers.iter().map(|s| &s.sticker);
            for change in stickers.filter(|s| s.kind == StickerKind::Ability).filter_map(|s| s.gain.as_ref()) {
                gain.add(change.gain.clone());
            }
        }
    }

    fn copy_abilities(&self, copies: &CopiedAbilities, ctx: &Ctx, gain: &mut Gained) {
        let cards: Vec<_> = match &copies.of {
            CopiedFrom::Cards(filter, zones) => {
                let there = zones.iter().flat_map(|z| self.cards_in(*z)).map(|id| self.look(id));
                there.filter(|card| self.matches(filter, card, ctx)).collect()
            }
            // what has left since is as it was then
            CopiedFrom::Defined(d) => {
                let then = &self.card(ctx.source.obj.id).remembered_as;
                let seen = |o: Obj| then.iter().find(|s| s.obj == o).cloned().or_else(|| self.known(o));
                self.defined_cards(d, ctx, &[]).into_iter().filter_map(seen).collect()
            }
        };
        for card in cards {
            let own = self.ctx_of(Arc::clone(&card));
            let fits = |a: &&Arc<Activated>| {
                let bill = Bill { ctx: &own, payer: own.you, of: Of::Ability(a), steps: None };
                let these = copies.activated.as_ref();
                these.is_some_and(|f| f.is_empty() || f.iter().any(|f| self.sa_matches(f, &bill, ctx)))
            };
            for ability in card.rules.activated.iter().filter(fits) {
                gain.activated.push(Arc::clone(ability));
                if copies.limit.is_some() || copies.spend_as.is_some() {
                    let ability = Arc::clone(ability);
                    gain.borrowed.push(Borrowed { ability, limit: copies.limit, spend_as: copies.spend_as });
                }
            }
            if copies.triggered {
                gain.triggers.extend(card.rules.triggers.iter().cloned());
            }
        }
    }

    /// Takes the changes in this layer back.
    fn unapply(&mut self, l: &Live, layer: Layer, affects: &[CardId]) {
        let mut twins = Twins::default();
        for &id in affects {
            let c = self.card_mut(id);
            c.changes.retain(|a| a.order != l.order || a.what.layer(a.cda) != layer);
            c.apply_changes_like(&mut twins);
            c.apply_control();
        }
    }

    /// A pair of amounts for each affected card.
    fn pairs(
        &self,
        p: &Option<Amount>,
        t: &Option<Amount>,
        source: CardId,
        affects: &[CardId],
    ) -> Vec<(Option<i32>, Option<i32>)> {
        // such amounts are worked out with the affected card in place of the source
        let each = |a: &Amount| matches!(a, Amount::Count(c) if matches!(**c, Count::ForAffected(_)));
        let ctx = self.ctx(source);
        let once = |a: &Option<Amount>| a.as_ref().filter(|a| !each(a)).map(|a| self.amount(a, &ctx, &[]));
        let shared = (once(p), once(t));
        let own = |a: &Option<Amount>, id| a.as_ref().filter(|a| each(a)).map(|a| self.amount(a, &self.ctx(id), &[]));
        affects.iter().map(|id| (own(p, *id).or(shared.0), own(t, *id).or(shared.1))).collect()
    }

    /// CR 613.8: which of the abilities left in a layer comes next. Usually the oldest, but one
    /// that would change what another applies to goes first.
    ///
    /// Java: `GameAction.findStaticAbilityToApply`.
    fn next_static(&mut self, layer: Layer, todo: &[usize], live: &[Live]) -> usize {
        if todo.len() == 1 || matches!(layer, Layer::Colors | Layer::ChangeSize | Layer::Rules) {
            return 0;
        }
        // what each depends on
        let mut edges: Vec<(usize, usize)> = Vec::new();
        for (i, a) in todo.iter().map(|i| &live[*i]).enumerate() {
            let others: Vec<_> = (0..todo.len()).filter(|j| *j != i && can_matter(layer, a, &live[todo[*j]])).collect();
            if !others.is_empty() {
                let there = self.is_there(a);
                let affects = if a.affects.is_none() { Some(self.affected_cards(a)) } else { None };
                let gets_control = |g: &Self| {
                    let who = a.modifiers().control.as_ref().filter(|_| layer == Layer::Control);
                    who.map(|who| g.defined_players(who, &g.ctx(a.host), &[]))
                };
                let result = gets_control(self);
                for j in others {
                    let b = &live[todo[j]];
                    if !self.static_applies(b) || b.affects.is_none() && !self.is_there(b) {
                        continue;
                    }
                    let on = b.affects.clone().unwrap_or_else(|| self.affected_cards(b));
                    self.apply_static(b, layer, &on);
                    let depends = there != self.is_there(a)
                        || affects.as_ref().is_some_and(|before| *before != self.affected_cards(a))
                        || result != gets_control(self);
                    self.unapply(b, layer, &on);
                    if depends {
                        edges.push((i, j));
                    }
                }
            }
            if i == 0 && edges.is_empty() {
                return 0;
            }
        }
        // CR 613.8b: a loop means that none of them counts as dependent
        let reaches = |from: usize, to: usize| {
            let (mut seen, mut open) = (vec![false; todo.len()], vec![from]);
            while let Some(at) = open.pop() {
                for (_, next) in edges.iter().filter(|(a, _)| *a == at) {
                    if *next == to {
                        return true;
                    }
                    if !std::mem::replace(&mut seen[*next], true) {
                        open.push(*next);
                    }
                }
            }
            false
        };
        let waits = |i: usize| edges.iter().any(|(a, b)| *a == i && !reaches(*b, *a));
        (0..todo.len()).filter(|i| !waits(*i)).min_by_key(|i| live[todo[*i]].time).unwrap_or(0)
    }

    /// Java: `GameAction.checkStaticAbilities`, after all static abilities were applied. True if something ended.
    fn look_at_watches(&mut self) -> bool {
        if self.watches.is_empty() {
            return false;
        }
        let mut watches = std::mem::take(&mut self.watches);
        watches.retain(|w| self.has_stayed(w.source) && self.has_stayed(w.card));
        let (over, left): (Vec<_>, _) = watches.into_iter().partition(|w| {
            let (value, to) = (self.ctx(w.card.id), self.ctx(w.source.id));
            self.on_battlefield(w.source)
                && w.cmp.test(self.amount(&w.value, &value, &[]), self.amount(&w.to, &to, &[]))
        });
        self.watches = left;
        over.iter().for_each(|w| self.end_changes_of(w.time));
        !over.is_empty()
    }

    /// Java: `GameAction.controllerChangeZoneCorrection`, for everything whose controller is no
    /// longer the player on whose side it is. True if there was anything.
    fn correct_controllers(&mut self) -> bool {
        let mut moved: Vec<_> =
            self.battlefield.iter().copied().filter(|id| self.card(*id).controller != self.card(*id).side).collect();
        moved.sort_by_key(|id| self.card(*id).side);
        for &id in &moved {
            let o = self.obj(id);
            self.end(|u| *u == Until::ControlOf(o));
            let c = self.card_mut(id);
            let from = c.side;
            (c.side, c.settled) = (c.controller, false);
            (c.new_since_upkeep, c.changed_sides) = (true, true);
            // it stops being the Ring-bearer until it is chosen again
            c.marks.ring_bearer = false;
            c.marks.sprocket = if c.marks.sprocket == 0 { 0 } else { -1 };
            // it goes after everything else that its new controller has
            self.battlefield.retain(|b| *b != id);
            self.battlefield.push(id);
            if let Some(combat) = &mut self.combat {
                combat.withdraw(o);
            }
            let new = self.card(id).controller;
            self.note(Kind::Other, |s| s.player(new).verb("gets").t(" control of ").card(id));
            self.changed_sides_event(id, from);
        }
        !moved.is_empty()
    }

    // --- changes that last ---

    /// Changes these cards from now on, until whatever ends it.
    pub(crate) fn alter(&mut self, affected: Vec<Obj>, what: Vec<What>, until: Vec<Until>) {
        let time = self.tick();
        self.alter_at(time, affected, what, until);
    }

    pub(crate) fn alter_at(&mut self, time: u64, affected: Vec<Obj>, what: Vec<What>, until: Vec<Until>) {
        if !affected.is_empty() && !what.is_empty() {
            self.lasting.push(Lasting { affected, players: Vec::new(), time, what, until });
        }
    }

    /// Gives players keywords.
    pub(crate) fn alter_players(&mut self, players: Vec<PlayerId>, gain: &Arc<AbilityChange>, until: Vec<Until>) {
        if !players.is_empty() {
            let (time, what) = (self.tick(), vec![What::Abilities(Arc::clone(gain))]);
            self.lasting.push(Lasting { affected: Vec::new(), players, time, what, until });
        }
    }

    /// What something remembered as itself counts again once it is no longer a copy.
    pub(crate) fn forget_copies(&mut self, over: Vec<Lasting>) {
        for l in over {
            for o in l.affected.iter().filter(|o| self.card(o.id).stay == o.stay).copied().collect::<Vec<_>>() {
                for w in &l.what {
                    if let What::Copy(_, memory) = w {
                        let card = self.card_mut(o.id);
                        card.remembered.clone_from(&memory.remembered);
                        card.imprinted.clone_from(&memory.imprinted);
                    }
                }
            }
        }
    }

    /// Ends what was changed at this time.
    pub(crate) fn end_changes_of(&mut self, time: u64) {
        let (over, kept) = std::mem::take(&mut self.lasting).into_iter().partition(|l| l.time == time);
        self.lasting = kept;
        self.forget_copies(over);
    }

    /// After a player's untap step: what kept their permanents tapped during it is over.
    pub(crate) fn untapped(&mut self, p: PlayerId) {
        let of_p: Vec<_> = self.battlefield.iter().filter(|id| self.card(**id).controller == p).copied().collect();
        let stays = KwSet::EMPTY.with(Kw::StaysTapped);
        let mut rest = Vec::new();
        for l in &mut self.lasting {
            let over = |w: &What| matches!(w, What::Hidden(k) if k.has(Kw::StaysTapped));
            if l.what.iter().any(over) {
                let (now, later) = l.affected.iter().partition(|o| of_p.contains(&o.id));
                rest.push(Lasting { affected: later, ..l.clone() });
                l.affected = now;
                for w in &mut l.what {
                    if let What::Hidden(k) = w {
                        *k = k.without(stays);
                    }
                }
            }
        }
        self.lasting.extend(rest);
    }

    /// What `giver` gives, with itself in it where that matters. The same each time.
    fn given_by(&mut self, change: &Arc<AbilityChange>, giver: Obj) -> Arc<AbilityChange> {
        // What it gives says "ORIGINALHOST" about the card that gives it. A Masterwork of Ingenuity that copied Shuriken
        // gives "unattach Masterwork of Ingenuity" and not another Shuriken (CR 707.2: it has the copiable values of what
        // it copied, but it is still the permanent that has the ability). Java's `getOriginalHost` is the card that was
        // copied (recordings `rec-unused2`, game 238)
        let host = giver;
        let known = |(c, o, h, _): &&(Arc<AbilityChange>, Obj, Obj, Arc<AbilityChange>)| {
            Arc::ptr_eq(c, change) && *o == giver && *h == host
        };
        if let Some((.., own)) = self.given.iter().find(known) {
            return Arc::clone(own);
        }
        let Some(gain) = change.gain.given_by(host, giver.id) else { return Arc::clone(change) };
        if self.trait_host(giver) != giver {
            self.java_mistake("what a copy gives says \"original host\" about the card that it copied");
        }
        let own = Arc::new(AbilityChange { gain, ..AbilityChange::clone(change) });
        self.given.push((Arc::clone(change), giver, host, Arc::clone(&own)));
        own
    }

    /// The card that the abilities of this one belong to for Java: itself, unless it became a copy of another.
    pub(crate) fn trait_host(&self, o: Obj) -> Obj {
        let mut copies = self.card(o.id).changes.iter().rev();
        copies.find_map(|a| if let What::Copy(_, m) = &a.what { m.host } else { None }).unwrap_or(o)
    }

    /// What a card that is about to be cast would be on the stack, if something gives spells abilities.
    /// `spell` is how it would look otherwise.
    pub(crate) fn rules_on_stack(&self, id: CardId, spell: &Snap) -> Option<Arc<CardRules>> {
        let gives = |s: &Arc<Static>| match &**s {
            Static::Continuous { affected_zones, .. } => affected_zones.contains(&Zone::Stack),
            _ => false,
        };
        if self.card(id).zone == Zone::Stack || !self.cards.iter().any(|c| c.rules.statics.iter().any(gives)) {
            return None;
        }
        let mut ahead = self.clone();
        ahead.combat = None;
        let time = ahead.tick();
        let face = spell.rules.face;
        ahead.show_face(id, face);
        let card = ahead.card_mut(id);
        (card.zone, card.timestamp, card.cast, card.controller) = (Zone::Stack, time, spell.cast, spell.controller);
        if let Some(cast) = spell.cast {
            card.controller = cast.by;
        }
        ahead.refresh();
        Some(Arc::clone(&ahead.card(id).rules))
    }

    /// With the color that was chosen, if it is about that. `None` if none was.
    pub(crate) fn with_chosen_color(&self, change: ColorChange, ctx: &Ctx) -> Option<ColorChange> {
        if !change.chosen {
            return Some(change);
        }
        let colors = self.chosen_colors(ctx);
        (colors != Colors::NONE).then_some(ColorChange { colors, chosen: false, ..change })
    }

    /// With the type that was chosen, if there is one.
    pub(crate) fn with_chosen_type(
        &self,
        change: &Arc<TypeChange>,
        second: Option<bool>,
        ctx: &Ctx,
    ) -> Arc<TypeChange> {
        let mut change = Arc::clone(change);
        let chosen = self.chosen(ctx);
        if let Some(t) = if second == Some(true) { &chosen.second_type } else { &chosen.types } {
            Arc::make_mut(&mut change).add.add(t);
        }
        change
    }

    /// What a card would be on the battlefield, which decides how it enters (CR 614.12).
    pub(crate) fn rules_on_arrival(&self, id: CardId, controller: PlayerId) -> Arc<CardRules> {
        self.rules_as_it_arrives(id, controller, &self.card(id).rules, None)
    }

    /// The same for a card that has these rules at the moment, and for which this has been chosen.
    pub(crate) fn rules_as_it_arrives(
        &self,
        id: CardId,
        controller: PlayerId,
        rules: &Arc<CardRules>,
        chosen: Option<&crate::state::Chosen>,
    ) -> Arc<CardRules> {
        let gives = |s: &Arc<Static>| match &**s {
            Static::Continuous { modifiers: m, .. } => {
                m.abilities.as_ref().is_some_and(|a| gives_replacements(&a.gain))
            }
            _ => false,
        };
        // only worth trying if something could make it another kind of card or give it what decides how it
        // enters, and if something asks for that
        let changes = |s: &Arc<Static>| match &**s {
            Static::Continuous { modifiers: m, .. } => {
                m.types.is_some()
                    || m.colors.is_some()
                    || m.abilities.as_ref().is_some_and(|a| a.lose != Losing::Nothing)
                    || gives(s)
            }
            _ => false,
        };
        let about_entering =
            |c: &Card| c.rules.replacements.iter().any(|r| r.is_about_entering()) || c.rules.statics.iter().any(gives);
        let counts = |(i, c): &(usize, &Card)| {
            *i == id.0 as usize || matches!(c.zone, Zone::Battlefield | Zone::Command) && !c.rules.statics.is_empty()
        };
        // while a crowd enters, only the cards that could matter (see `crowd`)
        let all = || (0..self.cards.len()).map(|i| CardId(i as u32)).collect();
        let ids: Vec<CardId> = self.could_matter(&[id]).unwrap_or_else(all);
        let cards = || ids.iter().map(|i| (i.0 as usize, self.card(*i)));
        let mut could = cards().filter(counts);
        let asks = !rules.enters.is_empty() || cards().any(|(_, c)| about_entering(c));
        if !asks || !could.any(|(_, c)| c.rules.statics.iter().any(changes)) {
            return Arc::clone(rules);
        }
        let mut ahead = self.clone();
        ahead.combat = None;
        let time = ahead.tick();
        let card = ahead.card_mut(id);
        (card.zone, card.timestamp) = (Zone::Battlefield, time);
        (card.controller, card.own_controller, card.side) = (controller, controller, controller);
        if let Some(chosen) = chosen {
            card.chosen = chosen.clone();
        }
        ahead.battlefield.push(id);
        ahead.refresh();
        Arc::clone(&ahead.card(id).rules)
    }
}

pub(crate) const HAND_SIZE: i32 = 7;

impl What {
    fn layer(&self, cda: bool) -> Layer {
        match self {
            Self::Copy(..) => Layer::Copy,
            Self::Control(_) => Layer::Control,
            Self::Name(_) | Self::Names(_) | Self::Text(_) | Self::Words(_) | Self::Mana(..) => Layer::Names,
            Self::Types(_) => Layer::Types,
            Self::Colors(_) => Layer::Colors,
            Self::Abilities(_) => Layer::Abilities,
            Self::SetSize(..) if cda => Layer::Characteristic,
            Self::SetSize(..) => Layer::SetSize,
            Self::Size(..) => Layer::ChangeSize,
            Self::Hidden(_) | Self::Switch | Self::Blocks(_) | Self::BlocksAny | Self::Goad(_) => Layer::Rules,
        }
    }
}

fn gives_replacements(gain: &Gained) -> bool {
    !gain.replacements.is_empty() || gain.named.iter().any(|n| gives_replacements(&n.gain))
}

fn gives_statics(gain: &Gained) -> bool {
    !gain.statics.is_empty() || gain.named.iter().any(|n| gives_statics(&n.gain))
}

/// Whether applying `b` in this layer could change whether `a` exists or what it applies to. Only
/// saves trying it; when in doubt this says yes.
fn can_matter(layer: Layer, a: &Live, b: &Live) -> bool {
    let removes = match layer {
        Layer::Types => b.modifiers().types.as_ref().is_some_and(|t| t.clear.lands),
        Layer::Abilities => b.modifiers().abilities.as_ref().is_some_and(|x| x.lose != Losing::Nothing),
        _ => false,
    };
    if removes || layer == Layer::Control {
        return true;
    }
    if a.affects.is_some() {
        return false;
    }
    let Static::Continuous { affected, .. } = &*a.ability else { return false };
    match affected {
        Affected::Filter(f) => reads(layer, f),
        Affected::Source(f) | Affected::AttachedTo(f) => f.as_ref().is_some_and(|f| reads(layer, f)),
    }
}

/// Whether what a filter matches can depend on something this layer changes.
fn reads(layer: Layer, f: &Filter) -> bool {
    f.0.iter().any(|a| {
        let base = match a.base {
            Base::Card | Base::Spell | Base::Player | Base::You | Base::Opponent => false,
            _ => layer == Layer::Types,
        };
        base || a.props.iter().any(|(_, p)| match p {
            Prop::SelfCard
            | Prop::Other
            | Prop::Strictly
            | Prop::YouOwn
            | Prop::YouDontOwn
            | Prop::YouControl
            | Prop::YouDontControl
            | Prop::Remembered
            | Prop::Tapped
            | Prop::Token
            | Prop::Attacking
            | Prop::Blocking
            | Prop::Kicked
            | Prop::HasSourceAttached
            | Prop::EnteredThisTurn
            | Prop::Commander
            | Prop::Color(_)
            | Prop::Colorless
            | Prop::Multicolor
            | Prop::Monocolor
            | Prop::Counters(..)
            | Prop::HasCounters => false,
            Prop::Core(_) | Prop::Super(_) | Prop::Sub(_) | Prop::Historic | Prop::Enchanted | Prop::Equipped => {
                layer == Layer::Types
            }
            Prop::Kw(_) => layer == Layer::Abilities,
            Prop::Power(_, Amount::Fixed(_)) | Prop::Toughness(_, Amount::Fixed(_)) => {
                matches!(layer, Layer::Types | Layer::Characteristic | Layer::SetSize)
            }
            Prop::ManaValue(_, Amount::Fixed(_)) => false,
            _ => true,
        })
    })
}

impl Chars {
    pub(crate) fn of(rules: &CardRules) -> Self {
        let (power, toughness) = (rules.power, rules.toughness);
        Self { power, toughness, own_size: (power, toughness), lone_power: power, kws: rules.kws, ..Self::default() }
    }
}
