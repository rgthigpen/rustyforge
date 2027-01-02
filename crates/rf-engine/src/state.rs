//! Everything there is to know about a game in progress.
//!
//! The whole state is plain data: cloning a [`Game`] gives an independent copy to search from.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use rf_cards::mana::Colors;
use rf_cards::types::TypeLine;

use crate::damage::Hit;
use crate::designations::Standing;
use crate::effects::stickers::Stuck;
use crate::events::{Batch, Table};
use crate::lasting::Until;
use crate::layers::Applied;
pub use crate::layers::Lasting;
use crate::mechanics::Marks;
use crate::replace::{Attempt, Replacement};
use crate::rng::{Given, JavaRandom};
use crate::rules::{
    Activated, Alt, CardRules, CounterKind, Effect, Event, Extras, Face, KwSet, ManaSpec, Phase, Trigger, UntapLimit,
    Votes, Way, Zone,
};
use crate::triggers::{Delayed, ExtraTurn, Waiting};
use crate::watched::{Flag, Key, Thing};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CardId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PlayerId(pub u8);

/// A card during one stay in a zone. CR 400.7: it becomes a new object when it moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Obj {
    pub id: CardId,
    pub stay: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Card(Obj),
    Player(PlayerId),
    /// An activated or triggered ability on the stack. Spells are cards.
    Ability(OnStack),
}

/// An ability on the stack, and what is still known about it once it has left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OnStack {
    /// See [`Ctx::item`].
    pub item: u64,
    pub you: PlayerId,
    pub source: Obj,
}

/// What a permanent currently is, after continuous effects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chars {
    pub power: i32,
    pub toughness: i32,
    /// Without counters and what only adds to them.
    pub own_size: (i32, i32),
    /// Power without what abilities of permanents change, which is what is left of it in Java once the
    /// card has moved.
    pub lone_power: i32,
    pub kws: KwSet,
    /// How many creatures it can block in addition to the usual one.
    pub more_blocks: i32,
    pub blocks_any: bool,
    /// The players who goaded it, as bits.
    pub goaded_by: u32,
}

/// How a spell was cast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cast {
    pub way: Way,
    pub alt: Option<Alt>,
    pub from: Zone,
    pub by: PlayerId,
    /// It is a copy of the spell that was cast like this.
    pub copied: bool,
}

#[derive(Clone, Debug)]
pub struct Card {
    /// The card with all its faces.
    pub whole: Arc<CardRules>,
    /// The face that counts now.
    pub face: Face,
    /// What that face says, before anything changes it.
    pub printed: Arc<CardRules>,
    /// What it is now: types, colours and abilities after continuous effects. [`Game::refresh`]
    /// starts over from `printed`, so a change has to be applied there.
    pub rules: Arc<CardRules>,
    /// The changes that make it what it is now, worked out by [`Game::refresh`].
    pub changes: Vec<Applied>,
    /// The colors that its player circled on it before the game.
    pub marked: Colors,
    /// What it would say, the words that were changed, and what it says with them.
    pub reworded: Option<(Arc<CardRules>, crate::words::Words, Arc<CardRules>)>,
    /// Whether it is changed although it is not on the battlefield.
    pub altered: bool,
    pub stickers: Vec<Stuck>,
    pub owner: PlayerId,
    /// Who controls it now.
    pub controller: PlayerId,
    /// Who controls it as long as nothing changes that, and since when if it is not the owner.
    pub own_controller: PlayerId,
    pub controlled_since: u64,
    /// On whose side of the battlefield it is. Follows `controller`.
    pub side: PlayerId,
    pub zone: Zone,
    pub stay: u32,
    pub token: bool,
    pub now: Chars,
    pub tapped: bool,
    /// Under its controller's control since their turn began.
    pub settled: bool,
    pub damage: i32,
    pub deathtouched: bool,
    /// What dealt damage to it this turn.
    pub damaged_by: Vec<Obj>,
    pub counters: Vec<(CounterKind, i32)>,
    /// When the last counter of each kind was put on it.
    pub counter_times: Vec<(CounterKind, u64)>,
    pub attached_to: Option<CardId>,
    pub entered_turn: u32,
    /// Who controlled it as it entered.
    pub entered_under: PlayerId,
    pub timestamp: u64,
    /// Whether it is its owner's commander, and how often it was cast from the command zone.
    pub commander: bool,
    pub commander_casts: i32,
    /// Whether its owner started with it as a companion.
    pub companion: bool,
    /// It has changed zones since its owner was last asked about the command zone.
    pub just_moved: bool,
    /// How much more intense it has become. That stays wherever it goes.
    pub intensity: i32,
    /// Since when it is a world permanent.
    pub world_since: Option<u64>,
    pub x_paid: i32,
    pub extras: Extras,
    /// For echo: whether its controller has not had an upkeep with it yet.
    pub new_since_upkeep: bool,
    /// What it gets when it enters because of the mana spent on it: counters, and keywords that may
    /// end with the turn.
    pub enters_with: Vec<(CounterKind, i32)>,
    pub gains: Vec<(KwSet, bool)>,
    /// Because of the mana spent on it.
    pub cant_be_countered: bool,
    /// The mana it was cast with.
    pub spent: Arc<Vec<Mana>>,
    /// It does not untap in the next untap step of these players.
    pub exerted_by: Vec<PlayerId>,
    /// What let it be cast wants it exiled instead of put into the graveyard.
    pub exile_after: bool,
    /// How it was cast, for a spell and the permanent it becomes.
    pub cast: Option<Cast>,
    /// Who may cast it after its adventure.
    pub adventurer: Option<PlayerId>,
    /// It was foretold or plotted, and can be cast from exile on a later turn.
    pub foretold: bool,
    pub plotted: bool,
    /// Exiled after it was cast for its warp cost.
    pub warped: bool,
    /// Someone else has had control of it since it entered.
    pub changed_sides: bool,
    /// Back from the graveyard for one turn, and then exiled wherever it would go.
    pub unearthed: bool,
    /// Whom it has to attack this turn if it can.
    pub must_attack: Option<PlayerId>,
    /// The creature that it is encoded on, from exile.
    pub encoded_on: Option<Obj>,
    /// The creature that it haunts from exile.
    pub haunting: Option<Obj>,
    /// Who may look at it while it is face down in exile.
    pub seen_by: Vec<PlayerId>,
    /// Which players know what this card is while it lies in a hidden zone, one bit for each (`knowledge.rs`).
    pub known: u32,
    /// Put onto the battlefield face down by an effect.
    pub manifested: bool,
    /// The cards that make up a melded or mutated permanent, this one included, the one on top first.
    pub merged: Vec<CardId>,
    /// Everything that the permanent was made of with which it left the battlefield, in the same order.
    /// Java: `AbilityKey.MergedCards`.
    pub parts: Vec<CardId>,
    /// What it is since it last mutated.
    pub mutated: Option<(u64, Arc<CardRules>)>,
    pub times_mutated: i32,
    /// Whether it would be a token by itself. Only set if it has mutated.
    pub own_token: bool,
    /// The copy of its other spell that can be cast, if it is prepared, and the way back from there.
    pub prepared: Option<CardId>,
    pub prepared_by: Option<CardId>,
    /// What it has specialized into, and what it was before.
    pub specialized: Option<(u8, Arc<CardRules>)>,
    /// When it last transformed.
    pub transformed: u64,
    /// Cards and players its abilities refer to later. Lasts while it stays in this zone.
    pub remembered: Vec<Target>,
    /// Some of that as it was then.
    pub remembered_as: Vec<Arc<Snap>>,
    /// A card made by an effect that counts as a token wherever that matters, and stays a card. Java:
    /// `Card.isTokenCard`.
    pub token_card: bool,
    /// What was chosen for its abilities. Lasts as long.
    pub chosen: Chosen,
    /// Players whose spells or abilities targeted it this turn.
    pub targeted_by: Vec<PlayerId>,
    /// Creatures tapped to cast it, and how much life was paid for Phyrexian mana in its cost.
    pub convoked: Vec<Obj>,
    /// What was exiled to cast it with delve.
    pub delved: Vec<CardId>,
    /// Damage on it by what dealt it. Only right while there is any.
    pub damage_from: Vec<(Obj, i32)>,
    /// The players since whose last upkeep it attacked, blocked or was blocked.
    pub fought_since: [Vec<PlayerId>; 3],
    /// Whether it enlisted something in this combat.
    pub enlisted: bool,
    pub compleated: i32,
    pub attacks_this_turn: u32,
    /// Players in whose last turn it attacked.
    pub attacked_last_turn_of: Vec<PlayerId>,
    pub taps_this_turn: u32,
    pub monstrous: bool,
    pub renowned: bool,
    /// Who detained it. That ends with their next turn.
    pub detained: Vec<PlayerId>,
    /// Kinds of counters put on it this turn.
    pub got_counters: Vec<CounterKind>,
    /// Cards its abilities have set aside to refer to later, apart from what it remembers.
    pub imprinted: Vec<Target>,
    /// What exiled it, for abilities about the cards exiled with something.
    pub exiled_with: Option<Obj>,
    /// The player who did that. Java: `Card.getExiledBy`.
    pub exiled_by: Option<PlayerId>,
    /// The zone it came from when it last moved, and how.
    pub came_from: Option<Zone>,
    pub how: Option<Moved>,
    /// Uses this turn of abilities that have a limit.
    pub uses: Vec<(AbilityRef, u32)>,
    /// Uses since it came here of abilities that have a limit per game.
    pub uses_ever: Vec<(AbilityRef, u32)>,
    /// Modes chosen for its abilities: of which, what, and in which turn.
    pub modes_chosen: Vec<(usize, String, u32)>,
    /// Those chosen in the last combat of its controller, and since then in another.
    pub combat_modes: [Vec<(usize, String)>; 2],
    /// What it was just before it last moved.
    pub last: Option<Arc<Snap>>,
    pub marks: Marks,
    /// Set for an effect in the command zone: the card it came from.
    pub effect_of: Option<Arc<Snap>>,
    /// What was on the battlefield just before it was cast, for cards that ask.
    pub battlefield_when_cast: Arc<Vec<Arc<Snap>>>,
    /// All graveyards then, for the same cards.
    pub graveyards_when_cast: Arc<Vec<Arc<Snap>>>,
    /// The cards that the spell it was was paid with.
    pub paid_when_cast: Vec<(Paid, Arc<Snap>)>,
    /// The spell or ability that made the effect. Java: `getEffectSourceAbility`.
    pub made_by: Option<Arc<StackItem>>,
    /// Spells that an effect remembers as they were on the stack. Java: `RememberSpell$` of `EffectEffect`.
    pub kept_spells: Vec<Arc<StackItem>>,
    /// Who decides for the controller of this spell while it resolves. Java: `SpellAbility.setControlledByPlayer`.
    pub decided_while_resolving: Option<PlayerId>,
    /// Two of its loyalty abilities were activated this turn because something allows two.
    pub loyal_twice: bool,
    /// What ends such an effect.
    pub until: Vec<Until>,
    /// What was resolving when such an effect was made.
    pub made_during: Option<u64>,
    /// A number that tokens have in common which were made at the same time from the same thing.
    pub batch: Option<u64>,
    /// A token that is a copy: of what, if that was a card in the game.
    pub copy_of: Option<Option<Obj>>,
    /// How much damage it can still take care of.
    pub shield: Option<i32>,
    /// An effect is over for cards that no longer have one of these counters.
    pub needs_counter: Option<CounterKind>,
    /// For an effect about what entered: it only remembers that as long as it stays.
    pub about_entered: bool,
    /// How much it prevented the last time. Java keeps that in the SVar `PreventedDamage`.
    pub prevented: i32,
}

impl Card {
    pub fn counters(&self, kind: &CounterKind) -> i32 {
        self.counters.iter().find(|(k, _)| k == kind).map_or(0, |(_, n)| *n)
    }
}

/// Choices that other abilities of a card refer to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chosen {
    pub cards: Vec<Obj>,
    pub player: Option<PlayerId>,
    /// The kinds of mana that were spent on an ability of it.
    pub mana: Vec<u8>,
    pub types: Option<String>,
    /// Whose coins came up heads for it, or tails.
    pub flips: Vec<(PlayerId, bool)>,
    /// Java: `Card.getChosenType2`.
    pub second_type: Option<String>,
    /// Types that were noted, one after the other.
    pub noted_types: Vec<String>,
    /// The cards that each player has chosen. Java: `Card.getChosenMap`.
    pub by_player: Vec<(PlayerId, Vec<Obj>)>,
    /// What counters something had, for an effect that brings it back with them.
    pub noted_counters: Vec<(CounterKind, i32)>,
    pub colors: Option<Colors>,
    pub number: Option<i32>,
    pub names: Vec<String>,
    /// One of the modes that it offers as it enters. Java: `Card.getChosenMode`.
    pub mode: Option<String>,
    /// Numbers an effect has stored under a name.
    pub vars: Vec<(String, i32)>,
    /// Numbers remembered along with cards and players.
    pub numbers: Vec<i32>,
    /// The direction: left, as turns usually go, or right.
    pub left: Option<bool>,
    /// Whether odd was chosen, or even.
    pub odd: Option<bool>,
}

/// A special way of reaching a graveyard or exile, which some cards ask about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
    Discarded,
    Milled,
    Surveilled,
    /// Exiled as a cost.
    Paid,
    /// A spell that did what it does, or one that had no legal target.
    Resolved,
    Fizzled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbilityRef {
    /// Where the ability itself is kept, which is the same for every card that has it.
    ability: usize,
    /// A card can have the same one several times.
    nth: usize,
}

impl AbilityRef {
    pub(crate) fn activated(rules: &CardRules, index: usize) -> Self {
        Self::of(&rules.activated, index)
    }

    pub(crate) fn trigger(rules: &CardRules, index: usize) -> Self {
        Self::of(&rules.triggers, index)
    }

    /// One that its card does not have any more.
    pub(crate) fn lost(ability: &Arc<crate::rules::Trigger>) -> Self {
        Self::of(std::slice::from_ref(ability), 0)
    }

    pub(crate) fn fixed(rules: &CardRules, index: usize) -> Self {
        Self::of(&rules.statics, index)
    }

    fn of<T>(list: &[Arc<T>], index: usize) -> Self {
        let nth = list[..index].iter().filter(|a| Arc::ptr_eq(a, &list[index])).count();
        Self { ability: Arc::as_ptr(&list[index]).addr(), nth }
    }
}

/// A card as it was at one moment, for "last known information".
#[derive(Clone, Debug)]
pub struct Snap {
    pub obj: Obj,
    pub rules: Arc<CardRules>,
    /// What it says, before anything but copying changes that.
    pub base: Arc<CardRules>,
    /// The same with all its faces.
    pub original: Arc<CardRules>,
    pub owner: PlayerId,
    pub controller: PlayerId,
    pub zone: Zone,
    pub token: bool,
    /// An effect in the command zone and no card.
    pub effect: bool,
    pub now: Chars,
    pub tapped: bool,
    pub counters: Vec<(CounterKind, i32)>,
    pub attached_to: Option<CardId>,
    /// Whether it is enchanted and whether it is equipped. `None` if that has to be looked up.
    pub attachments: Option<(bool, bool)>,
    /// All that was attached to it, if `attachments` is known.
    pub attached: Vec<CardId>,
    pub attacking: bool,
    pub blocking: bool,
    pub fight: Fight,
    /// Not under its controller's control since the turn began.
    pub new: bool,
    pub monstrous: bool,
    pub renowned: bool,
    pub damaged_by: Vec<Obj>,
    pub attacks_this_turn: u32,
    pub unblocked: bool,
    pub entered_this_turn: bool,
    pub entered_under: PlayerId,
    pub intensity: i32,
    pub commander: bool,
    pub x_paid: i32,
    pub extras: Extras,
    pub new_since_upkeep: bool,
    pub spent: Arc<Vec<Mana>>,
    pub cast: Option<Cast>,
    pub transformed: u64,
    pub prepared: bool,
    pub foretold: bool,
    pub remembered: Vec<Target>,
    pub chosen: Chosen,
    pub imprinted: Vec<Target>,
    pub exiled_with: Option<Obj>,
    pub came_from: Option<Zone>,
    pub how: Option<Moved>,
    pub uses: Vec<(AbilityRef, u32)>,
    pub marks: Marks,
    pub stickers: Vec<Stuck>,
}

/// What a creature does in combat.
#[derive(Clone, Debug, Default)]
pub struct Fight {
    pub defender: Option<Target>,
    /// Once blockers are declared.
    pub blocked: Option<bool>,
    pub blocks: Vec<Obj>,
    pub blocked_by: Vec<Obj>,
}

impl Snap {
    /// A token that could be made.
    pub(crate) fn imagined(rules: &Arc<CardRules>, controller: PlayerId) -> Self {
        Self {
            obj: Obj { id: CardId(u32::MAX), stay: 0 },
            rules: Arc::clone(rules),
            owner: controller,
            controller,
            zone: Zone::Nowhere,
            token: true,
            effect: false,
            entered_under: controller,
            now: Chars::of(rules),
            tapped: false,
            counters: Vec::new(),
            attached_to: None,
            base: Arc::clone(rules),
            attachments: Some((false, false)),
            attached: Vec::new(),
            attacking: false,
            blocking: false,
            fight: Fight::default(),
            new: true,
            monstrous: false,
            renowned: false,
            damaged_by: Vec::new(),
            attacks_this_turn: 0,
            entered_this_turn: false,
            x_paid: 0,
            extras: Extras::default(),
            new_since_upkeep: false,
            spent: Arc::default(),
            original: Arc::clone(rules),
            unblocked: false,
            cast: None,
            transformed: 0,
            prepared: false,
            foretold: false,
            intensity: rules.intensity,
            commander: false,
            marks: Marks::default(),
            stickers: Vec::new(),
            remembered: Vec::new(),
            chosen: Chosen::default(),
            imprinted: Vec::new(),
            exiled_with: None,
            came_from: None,
            how: None,
            uses: Vec::new(),
        }
    }

    pub fn types(&self) -> &TypeLine {
        &self.rules.types
    }

    pub fn counters(&self, kind: &CounterKind) -> i32 {
        self.counters.iter().find(|(k, _)| k == kind).map_or(0, |(_, n)| *n)
    }
}

/// One mana in a pool.
#[derive(Clone, Debug)]
pub struct Mana {
    /// 0 to 4 in WUBRG order, 5 for colorless.
    pub kind: usize,
    pub snow: bool,
    /// What made it, as it was then.
    pub source: Arc<Snap>,
    /// What is special about it.
    pub spec: Option<Arc<ManaSpec>>,
    /// Whose it is. Java: `Mana.getPlayer`.
    pub by: PlayerId,
}

impl PartialEq for Mana {
    fn eq(&self, other: &Self) -> bool {
        let spec = |m: &Self| (m.kind, m.snow, m.source.obj, m.spec.as_ref().map(Arc::as_ptr));
        spec(self) == spec(other)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Player {
    pub name: String,
    /// The card name that this player chose last, when nobody chose at random. Java: `Player.getNamedCard`.
    pub named: String,
    pub life: i32,
    /// Top card first, as in Forge.
    pub library: Vec<CardId>,
    pub hand: Vec<CardId>,
    pub graveyard: Vec<CardId>,
    pub exile: Vec<CardId>,
    /// Commanders, and objects that are no cards.
    pub command: Vec<CardId>,
    pub attraction_deck: Vec<CardId>,
    pub contraption_deck: Vec<CardId>,
    /// Java: `ZoneType.PlanarDeck`, top card first.
    pub planar_deck: Vec<CardId>,
    /// The planes and phenomena that are face up in the command zone because of this player. Java:
    /// `Player.currentPlanes`.
    pub planes: Vec<CardId>,
    /// What this player planeswalked to this turn. Java: `Player.planeswalkedToThisTurn`.
    pub planeswalked_to: Vec<CardId>,
    /// Of stickers.
    pub sheets: Vec<CardId>,
    /// The sprocket the CRANK! counter is on.
    pub crank: i32,
    pub junkyard: Vec<CardId>,
    /// Cards that are owned outside the game.
    pub sideboard: Vec<CardId>,
    pub attractions_visited: i32,
    /// Dice rolled this turn.
    pub rolls: i32,
    pub commanders: Vec<CardId>,
    /// Combat damage from each commander.
    pub commander_damage: Vec<(CardId, i32)>,
    pub standing: Standing,
    /// Who makes the decisions of this player now, the last one. See [`Reign`].
    pub reigns: Vec<Reign>,
    pub counters: Vec<(CounterKind, i32)>,
    pub pool: Vec<Mana>,
    pub lands_played: u32,
    /// Cards noted under some name.
    pub notes: Vec<(String, CardId)>,
    /// How often they ventured into a dungeon this turn.
    pub ventured: u32,
    /// Dungeons they have completed.
    pub completed: Vec<Arc<Snap>>,
    /// Mana spent on spells this turn.
    pub expended: i32,
    /// Life lost this turn, damage included.
    /// Cards drawn this turn, those in the draw step, and those discarded.
    pub drawn: i32,
    pub drawn_in_step: i32,
    /// Without the first one in each draw step, whoever's that is. Java: `numExtraDrawnThisTurn`.
    pub drawn_extra: i32,
    /// How many cards they foretold this turn.
    pub foretold: i32,
    /// Numbers that the player has noted for cards of a name.
    pub noted_numbers: Vec<(String, i32)>,
    pub surveilled: i32,
    pub scried: i32,
    pub discarded: i32,
    pub drew_from_empty: bool,
    pub life_gained_this_turn: i32,
    pub discarded_this_turn: Vec<Arc<Snap>>,
    pub sacrificed_this_turn: Vec<Arc<Snap>>,
    /// Damage dealt to this player this turn.
    pub damage_taken: i32,
    pub life_lost: i32,
    pub lost: bool,
    /// Whether everything of a player who lost has been taken out of the game.
    pub gone: bool,
    /// An effect said so. The rules look at it the next time they check.
    pub wins: bool,
    pub loses: bool,
    pub starting_life: i32,
    /// Turns begun.
    pub turns: i32,
    /// Crimes committed this turn.
    pub crimes: i32,
    /// What they have protection from.
    pub guards: Vec<crate::protection::Guard>,
    /// Keywords that the player has.
    pub kws: KwSet,
    /// How many cards they start with, which is also how many they can keep unless something changes that.
    pub hand_size: i32,
    /// `None` if there is no maximum.
    pub max_hand: Option<i32>,
    /// Lands the player can play each turn. `None` if any number.
    pub land_plays: Option<i32>,
    pub untap_limits: Vec<UntapLimit>,
    /// They untap only one of these kinds, which they choose, once for each list. Java: `OnlyUntapChosen`.
    pub untap_kinds: Vec<Vec<String>>,
    pub votes: Votes,
    /// Somebody else who declares this player's attacks or blocks.
    pub attacks_by: Option<PlayerId>,
    /// Who decides for them while they search their library.
    pub searches_by: Option<PlayerId>,
    pub blocks_by: Option<PlayerId>,
}

impl Player {
    /// How much mana there is of each kind: white, blue, black, red, green, colorless.
    pub fn mana(&self) -> [i32; 6] {
        let mut out = [0; 6];
        self.pool.iter().for_each(|m| out[m.kind] += 1);
        out
    }
}

/// A card that moved together with others: where from, where to, before and after.
pub type MovedTogether = (Zone, Zone, Arc<Snap>, Arc<Snap>);

/// What an ability remembers about the event that triggered it.
#[derive(Clone, Debug, Default)]
pub struct Cause {
    pub card: Option<Arc<Snap>>,
    /// The card after it moved, if the event was a move.
    pub moved: Option<Obj>,
    pub target: Option<Target>,
    pub target_snap: Option<Arc<Snap>>,
    /// The rest, if the event has several such objects.
    pub more_targets: Vec<Arc<Snap>>,
    pub player: Option<PlayerId>,
    pub defender: Option<PlayerId>,
    pub amount: i32,
    /// How many of the cards that were looked at went to the bottom.
    pub away: i32,
    /// What the event is about, by the names Java has for it. See [`crate::watched`].
    pub objects: Vec<(Key, Vec<(Thing, i32)>)>,
    pub flags: Vec<Flag>,
    pub die: Option<crate::watched::Die>,
    pub sticker: Option<crate::effects::stickers::StickerKind>,
    /// X of the spell or ability the event is about.
    pub x: Option<i32>,
    pub combat: bool,
    /// Java kept copies of the cards as they were, so later changes do not count.
    pub copies: bool,
    pub counter: Option<CounterKind>,
    /// Cards that moved together.
    pub moves: Vec<MovedTogether>,
    /// Every counter put on something by one effect.
    pub counters: Vec<(Target, CounterKind, i32)>,
    /// All damage dealt at once: by what, to what, and how much.
    pub damage: Vec<(Arc<Snap>, Thing, i32)>,
    /// The kinds of mana that were made, as a set.
    pub made: u8,
    /// The kinds of mana that something was paid with.
    pub spent: Vec<usize>,
    /// For a delayed trigger: the event that led to it.
    pub spawner: Option<Arc<Cause>>,
    /// Who voted for each choice that got votes.
    pub votes: Vec<Vec<PlayerId>>,
    /// The spell or ability on the stack that did it. See [`Ctx::item`].
    pub item: Option<u64>,
    /// What was resolving, as in [`Game::resolving`].
    pub by: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AbilityKind {
    /// Rules text outside any spell or ability.
    #[default]
    None,
    Spell,
    Activated,
    Triggered,
}

/// Who and what an effect, filter or amount is evaluated for.
#[derive(Clone, Debug)]
pub struct Ctx {
    pub kind: AbilityKind,
    pub source: Arc<Snap>,
    pub you: PlayerId,
    pub x: i32,
    /// That X was chosen for this triggered ability itself, and is not the one of its source.
    pub x_is_own: bool,
    pub extras: Extras,
    pub cause: Option<Arc<Cause>>,
    /// Life lost because of the last such effect of this spell or ability.
    pub life_lost: i32,
    /// Everything the spell or ability targets, once that is settled.
    pub targets: Vec<Target>,
    /// What this part itself targets, for filters.
    pub this: Vec<Target>,
    /// What the part before targets, while the targets of the next one are looked for.
    pub parent: Vec<Target>,
    /// Numbers effects have given a name, such as the result of a die.
    pub vars: Vec<(String, i32)>,
    /// What its cost was paid with.
    pub paid: Vec<(Paid, Arc<Snap>)>,
    /// The mana that was spent on it.
    pub spent: Arc<Vec<Mana>>,
    /// Who chose the modes, if that was an opponent.
    pub mode_chooser: Option<PlayerId>,
    /// For a mana ability being used while paying: the kinds of mana to choose.
    pub choose: Vec<usize>,
    /// For a mana ability: whether its cost included tapping.
    pub tapped_for_mana: bool,
    /// Cards whose text a spell has gained.
    pub spliced: Vec<CardId>,
    /// How much mana it has made so far.
    pub mana_made: i32,
    /// What was attached to the source before a mana ability was paid for.
    pub attached: Vec<CardId>,
    /// Damage that will be dealt at the same time by a later effect.
    pub gathered: Option<Vec<Hit>>,
    /// What a delayed trigger was told to remember.
    pub recalled: Vec<Target>,
    pub recalled_amount: i32,
    /// How cards among those were at that time, if the script wants to know that.
    pub recalled_then: Vec<Arc<Snap>>,
    /// How many votes each card or player got.
    pub votes: Vec<(Target, i32)>,
    /// While a replacement effect is applied: the event it changes.
    pub attempt: Option<Box<Attempt>>,
    /// Whether it counts cards as they were before the event that it changes.
    pub before_event: bool,
    /// Counters that were removed to pay for it.
    pub counters_paid: i32,
    /// Life that was paid for it. Java only knows of the last time, if there were several.
    pub life_paid: i32,
    /// A color that might still be chosen, to find out what would happen then.
    pub if_chosen: Option<Colors>,
    /// The ability itself, which a copy of something else can keep.
    pub root: Option<Root>,
    /// Tells things on the stack apart. 0 until something has to.
    pub item: u64,
    /// The ability whose cost is being worked out, which counts as activated. Java: `Game.costPaymentStack`.
    pub paying: Option<Arc<crate::annals::Used>>,
}

/// What happened to a card to pay a cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paid {
    Milled,
    Sacrificed,
    Discarded,
    Exiled,
    /// Exiled to collect evidence.
    Collected,
    Returned,
    Revealed,
    Tapped,
    Untapped,
    /// Counters were put on them.
    Countered,
}

#[derive(Clone, Debug)]
pub enum Root {
    Activated(Arc<Activated>),
    Trigger(Arc<Trigger>),
}

/// One effect of a spell or ability with the targets chosen for it.
#[derive(Clone, Debug)]
pub struct Step {
    pub effect: Arc<Effect>,
    pub targets: Vec<Target>,
    /// Who controlled the targets that are cards when they were chosen.
    pub controllers: Vec<(CardId, PlayerId)>,
    /// Shares of a divided effect, matching `targets`.
    pub shares: Vec<i32>,
    /// Who chose the modes, if that was an opponent.
    pub chooser: Option<PlayerId>,
}

#[derive(Clone, Debug)]
pub struct StackItem {
    /// The card, if this is a spell.
    pub spell: Option<CardId>,
    /// A spell whose card an effect put somewhere else without stopping it.
    pub lost_card: bool,
    pub ctx: Ctx,
    pub steps: Vec<Step>,
    /// Set for triggered abilities.
    pub trigger: Option<Arc<Trigger>>,
    /// A loyalty ability of a planeswalker.
    pub loyalty: bool,
    /// The keyword that the ability belongs to.
    pub tag: crate::rules::Tag,
    pub exhaust: bool,
    pub power_up: bool,
    /// A copy of the ability alone, without what its trigger asks, pays and checks.
    pub bare: bool,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct PendingTrigger {
    pub trigger: Arc<Trigger>,
    pub ctx: Ctx,
    /// Which ability of its source it is.
    pub ability: Option<AbilityRef>,
    /// Only goes on the stack if its controller wants that.
    pub ask_first: bool,
}

impl StackItem {
    /// The modes that were chosen for it, as they are printed. One that was chosen twice is there twice.
    pub fn modes(&self) -> Vec<&str> {
        crate::log::modes(&self.steps)
    }

    /// The one other card that a triggered ability is about, such as the creature that died.
    pub fn subject(&self) -> Option<CardId> {
        let cause = self.trigger.as_ref().and(self.ctx.cause.as_ref())?;
        let listed = cause.under(Key::Card).find_map(|t| if let Thing::Card(s) = t { Some(s) } else { None });
        let id = cause.card.as_ref().or(listed)?.obj.id;
        (id != self.ctx.source.obj.id).then_some(id)
    }

    /// This as a target.
    pub(crate) fn as_target(&self, g: &Game) -> Target {
        match self.spell {
            Some(id) => Target::Card(g.obj(id)),
            None => Target::Ability(OnStack { item: self.ctx.item, you: self.ctx.you, source: self.ctx.source.obj }),
        }
    }
}

impl StackItem {
    /// Whether an event is known that triggered it, and `about` says more than what it remembers.
    pub fn caused(&self) -> bool {
        self.ctx.cause.is_some() && self.ctx.recalled.is_empty()
    }

    /// What triggered it, to tell it from others of the same kind.
    pub fn about(&self, g: &Game) -> Vec<Target> {
        // what led to a reflexive trigger is not what it is about. Java: `ImmediateTriggerEffect`
        if self.trigger.as_ref().is_some_and(|t| matches!(t.event, Event::Reflexive)) && !self.ctx.recalled.is_empty() {
            return self.ctx.recalled.clone();
        }
        self.ctx.about(g)
    }
}

impl Ctx {
    fn about(&self, g: &Game) -> Vec<Target> {
        let cause = self.cause.as_deref();
        let card = cause.and_then(|c| c.card.as_ref()).map(|s| Target::Card(s.obj));
        let others = cause.into_iter().flat_map(|c| c.singles());
        let mut about: Vec<_> = card.into_iter().chain(cause.and_then(|c| c.target)).chain(others).collect();
        // ward can trigger for several spells and abilities at once
        let item = cause.and_then(|c| c.item);
        let on_stack = item.and_then(|n| g.stack.iter().find(|i| i.ctx.item == n));
        about.extend(on_stack.map(|i| Target::Card(i.ctx.source.obj)));
        if about.is_empty() {
            about.extend(self.recalled.iter().copied());
        }
        if about.is_empty() {
            about.extend(cause.and_then(|c| c.player).map(Target::Player));
        }
        about
    }
}

impl PendingTrigger {
    pub(crate) fn as_choice(&self, g: &Game) -> crate::Choice {
        let (source, about) = (self.ctx.source.obj.id, self.ctx.about(g));
        let amount = self.ctx.cause.as_ref().map_or(0, |c| c.amount);
        crate::Choice::Trigger { source, about, amount, text: self.trigger.text.clone() }
    }
}

/// Something that triggers once this permanent dies or is exiled.
#[derive(Clone, Debug)]
pub struct LeaveWatch {
    pub card: Obj,
    pub trigger: Arc<Trigger>,
    pub ctx: Ctx,
}

/// A permanent that is treated as though it does not exist.
#[derive(Clone, Debug)]
pub struct PhasedOut {
    pub card: CardId,
    /// It phases in as this player's turn begins, or with what it is attached to.
    pub by: PlayerId,
    pub direct: bool,
    /// Only an effect brings it back.
    pub stays: bool,
    /// The permanents that entered after it.
    pub after: Vec<CardId>,
}

/// A card that changed zones this turn.
#[derive(Clone, Debug)]
pub struct MoveNote {
    pub before: Arc<Snap>,
    pub after: Arc<Snap>,
    pub from: Zone,
    pub to: Zone,
}

/// What happens once a card is back, and for whom.
pub type Afterwards = (Arc<Effect>, Ctx);

/// Cards moved "until this leaves the battlefield", each with the zone it goes back to.
#[derive(Clone, Debug)]
pub struct UntilLeft {
    pub host: Obj,
    pub cards: Vec<(Obj, Zone)>,
    /// What waits for a card to come back, for each of them.
    pub then: Option<Afterwards>,
}

#[derive(Clone, Debug)]
pub struct Attack {
    pub attacker: Obj,
    /// A player or a planeswalker.
    pub defender: Target,
    /// Attackers with the same number are a band and get blocked together.
    pub band: usize,
    pub blocked: bool,
    /// In the order damage is assigned.
    pub blockers: Vec<Obj>,
}

/// The question of a combat that a player is being asked now, where a copy of the game can be played on from.
#[derive(Clone, Debug)]
pub enum Asking {
    /// Which creatures attack, whom: the first time it is asked.
    Attack,
    /// What to block with: the first time it is asked of this player. `asked`: how many creatures were asked already
    /// (zero at the first question), `combat` what the combat was when the player began to declare.
    Blocks { player: PlayerId, combat: Box<Combat>, asked: usize },
}

/// How many cards a player had in each place when the first hands were dealt.
#[derive(Clone, Copy, Debug)]
pub struct Unrevealed {
    pub hand: usize,
    pub library: usize,
    pub exile: usize,
}

/// A vote, as those who vote may know it.
#[derive(Clone, Debug)]
pub struct Voting {
    /// Whose spell or ability it is.
    pub by: PlayerId,
    /// What the script tells Forge's AI about it. Java: `AILogic`, which `ComputerUtil.vote` reads.
    pub logic: Option<String>,
    /// The votes until now, unless they are secret.
    pub cast: Vec<(crate::decide::Choice, PlayerId)>,
}

/// What a number that a player names is about, as far as the AI needs to know it.
#[derive(Clone, Debug, Default)]
pub struct Naming {
    /// What the script tells Forge's AI about it. Java: `AILogic`, which `AiController.chooseNumber` reads.
    pub logic: Option<String>,
    /// It is X, and the player pays that much life.
    pub life: bool,
}

/// Where a play-out goes on from, and with what answer to the question that it began at.
#[derive(Clone, Debug)]
pub enum Midway {
    /// Priority, with this player first.
    Priority(PlayerId),
    /// The attack that is declared: `Choice::Attack`s as the question offers them.
    Attack(Vec<crate::decide::Choice>),
    /// The blocks of the player that is being asked: each blocker and what it blocks.
    Blocks(Vec<(CardId, Vec<CardId>)>),
}

#[derive(Clone, Debug, Default)]
pub struct Combat {
    pub attacks: Vec<Attack>,
    pub blocks_declared: bool,
    pub dealt_first_strike: Vec<Obj>,
    /// Players whom creatures were declared to attack.
    pub attacked: Vec<PlayerId>,
    /// Creatures that were declared as attackers, and those that blocked.
    pub declared: Vec<Obj>,
    pub blocking: Vec<Obj>,
    /// Attackers that nobody has to block, whatever says so. Only to follow recordings; see `Then::LeaveUnblocked`.
    pub excused: Vec<CardId>,
    /// What attacked until an effect removed it from combat.
    pub removed: Vec<Attack>,
    /// What had to attack when attackers were declared.
    pub obliged: Vec<Obj>,
    /// Whom the attacker attacked that was returned for this spell or ability.
    pub stand_ins: Vec<(Obj, Target)>,
}

/// CR 723: a player who makes the decisions of another, in their next turn or their next combat phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reign {
    pub by: PlayerId,
    pub combat: bool,
    pub begun: bool,
    /// It does not end with the turn: in a puzzle with `HumanControl`.
    pub for_good: bool,
}

impl Combat {
    /// Takes a creature out of combat. Java still finds what it attacked and what blocked it
    /// (`Combat.lkiCache`), as it makes copies of cards all the time that say so.
    pub(crate) fn withdraw(&mut self, o: Obj) {
        let (gone, stay) = std::mem::take(&mut self.attacks).into_iter().partition(|a| a.attacker == o);
        self.attacks = stay;
        self.removed.extend::<Vec<_>>(gone);
        // an attacker stays blocked without its blocker
        self.attacks.iter_mut().chain(&mut self.removed).for_each(|a| a.blockers.retain(|b| *b != o));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaidFor {
    pub card: CardId,
    pub spell: bool,
    /// Creatures are being tapped for teamwork.
    pub teamwork: bool,
    pub cycles: bool,
}

/// How a game ended. `None` is a draw.
pub type Winner = Option<PlayerId>;

#[derive(Clone, Debug)]
pub struct Game {
    /// All cards that there are, for effects that make any of them.
    pub library: crate::library::Library,
    /// Whether a turn that looks as if it would never end is ended: [`crate::Outcome::EndlessTurn`]. For games that
    /// nobody watches. The rules know no such limit, and a person may want to go on.
    pub guarded: bool,
    /// The first time that the rules were followed where Forge's code breaks them, and which mistake of Java's that was
    /// (see "Java bugs we fixed" in `docs/PORTING.md`). Only set when the result is not what Java would have done. A
    /// replay of a recorded game stops comparing there ([`Game::java_mistake`]).
    pub java_bug: std::cell::Cell<Option<&'static str>>,
    /// True while the engine asks a question that the rules have and Java's code does not ask. A replay of a recorded
    /// game answers it as Java acts, which is the first answer, and does not look for it in the recording.
    pub java_skips: std::cell::Cell<bool>,
    /// After how many resolutions in one turn that is, if it is [`Game::guarded`]. Less for a copy that an AI plays on.
    pub longest_turn: u32,
    /// Which commander game this is. Set it right after [`Game::new`], before [`Game::add_commanders`].
    pub variant: crate::commander::Variant,
    /// How the opening hands are redrawn. Java: `StaticData.getMulliganRule`.
    pub mulligan: crate::mulligan::Mulligan,
    /// Whether this is a game of Planechase, which is when Java's `Game.getActivePlanes` is not null. Set it before the
    /// game begins, see [`Game::start_planechase`].
    pub planechase: bool,
    /// Whether the table plays with one planar deck, kept in the first player's list (CR 901.15). Its cards belong to
    /// whoever is the planar controller (CR 901.15b), see `Game::communal_owner_is`.
    pub communal_planar: bool,
    /// Whose planes `Game.activePlanes` is: the list of the player who walked there last.
    pub planes_of: PlayerId,
    /// A player who has lost and is still counted as a player while the planes are looked after. Java: `Game.onPlayerLost`
    /// takes them out of `getPlayers` only after the planeswalk.
    pub leaving: Option<PlayerId>,
    /// How often the planar die was rolled as a special action this turn. Java: `PhaseHandler`.
    pub planar_rolls: i32,
    /// Nobody is asked in the first upkeep of the game, because Java began the game in it: something took away the
    /// untap step of the first turn (`PhaseHandler.setupFirstTurn`).
    pub(crate) first_upkeep_unasked: bool,
    /// The game began in the middle, as a puzzle does: nobody goes without a draw for having gone first.
    pub(crate) begun_midway: bool,
    /// Whose first draw step is skipped if they have no library by then: a puzzle that does not say what is in it
    /// is not lost by drawing.
    pub(crate) no_library_told: Option<PlayerId>,
    /// How many upkeep steps have begun in the game. Java: `PhaseHandler.nUpkeepsThisGame`.
    pub(crate) upkeeps_begun: u32,
    /// The last roll of the planar die, who rolled it and how many have been rolled in the game, for a window to say.
    pub last_planar: Option<(PlayerId, crate::planechase::PlanarDie, u32)>,
    /// Every roll of the planar die: who, what, and in which turn.
    pub planar_log: Vec<(PlayerId, crate::planechase::PlanarDie, u32)>,
    /// How many replacement effects are being applied to what the one before has made of an event.
    pub(crate) nested: usize,
    /// Ends the game with [`crate::Stop::Left`] once this is set, which can be done from another thread while the game
    /// goes on. Copies of the game, such as those that a player thinks with, look at the same one.
    pub leave: Arc<AtomicBool>,
    pub(crate) still: crate::still::Still,
    pub(crate) shortlist: crate::crowd::Shortlist,
    /// What the copies that were made last say. See [`Game::share_rules`].
    pub(crate) copied: Vec<Arc<CardRules>>,
    pub players: Vec<Player>,
    pub cards: Vec<Card>,
    /// In the order the permanents entered.
    pub battlefield: Vec<CardId>,
    pub phased: Vec<PhasedOut>,
    pub stack: Vec<StackItem>,
    /// What the spell that is leaving the stack can do instead of that.
    pub(crate) exits: Vec<(CardId, Arc<crate::replace::Replacement>)>,
    /// What was attached to what since somebody could be asked about it.
    pub just_attached: Vec<(Obj, Obj)>,
    /// Whether turns go around to the right.
    pub reversed: bool,
    /// Whether static abilities turn that around. Set by [`Game::refresh`].
    pub twisted: bool,
    /// What is resolving right now.
    pub resolving_item: Option<Arc<StackItem>>,
    /// A triggered ability that has left the stack, while its controller is asked whether to use it or pays for it. Only
    /// to be shown: to the rules it is not [`Game::resolving_item`] yet.
    pub asking_item: Option<Arc<StackItem>>,
    /// Spells that what is resolving has taken off the stack, as they were there.
    pub taken_off_stack: Vec<Arc<StackItem>>,
    /// Piles that were chosen, and guesses, in this turn. Java: `Game.getNumPiledGuessedSA`.
    pub piles_this_turn: i32,
    /// How often each ability that nobody can stop has triggered since the stack was empty. Java:
    /// `MagicStack.triggerRepeats`.
    pub repeats: std::collections::BTreeMap<(CardId, String), u32>,
    /// How often somebody had priority with nothing on the stack: while it stays the same, the stack is still the same
    /// one, with whatever was added to it.
    pub stack_was_empty: u32,
    /// What has been countered since something began to resolve.
    pub countered: Vec<Arc<StackItem>>,
    /// What is being paid for.
    pub paying_item: Option<Arc<StackItem>>,
    pub turn: u32,
    pub active: PlayerId,
    pub phase: Phase,
    pub combat: Option<Combat>,
    /// Abilities as a certain card gives them, next to what it says it gives. They have to stay the same for
    /// limits on how often they are used.
    pub given: Vec<(Arc<crate::rules::AbilityChange>, Obj, Obj, Arc<crate::rules::AbilityChange>)>,
    pub lasting: Vec<Lasting>,
    pub pending: Vec<PendingTrigger>,
    /// Whose triggers are being put in order, and which, while that is asked.
    pub ordering: Option<(PlayerId, Vec<PendingTrigger>)>,
    /// The first question of the attack or the blocks of a player while it is asked, for a copy of the game that is
    /// played on from it, see [`Midway`]. Nothing in the rules reads it.
    pub asking: Option<Asking>,
    /// While the opening hands are chosen: what the others may see of each player, by seat. Nobody is told what somebody
    /// else decided before everybody has kept a hand.
    pub opening: Option<Vec<Unrevealed>>,
    /// The vote that is going on, for the AI. Nothing in the rules reads it.
    pub voting: Option<Voting>,
    /// What the number is about that is being named, for the AI. Nothing in the rules reads it.
    pub naming: std::cell::RefCell<Naming>,
    /// What a copy that is played on from a combat question answers it with (taken when it is used).
    pub midway: Option<Midway>,
    pub at_end_of_combat: Vec<PendingTrigger>,
    pub leave_watches: Vec<LeaveWatch>,
    pub monarch: Option<PlayerId>,
    pub initiative: Option<PlayerId>,
    /// `None` while it is neither day nor night.
    pub night: Option<bool>,
    /// Who cast each spell this turn, and whose turn the last one was.
    pub casts: Vec<PlayerId>,
    /// What is entering the battlefield at the moment.
    pub entering: Vec<CardId>,
    /// What has transformed, and something still has to happen as it does.
    pub transformed: Vec<Obj>,
    /// Who cast each spell in the turn before.
    pub last_casts: Vec<PlayerId>,
    pub last_active: Option<PlayerId>,
    /// What happened and has not been looked at for triggers yet, or whose triggers were found but
    /// are not waiting for the stack yet.
    pub waiting: Vec<Waiting>,
    /// Abilities that cards have lost since then, perhaps because of what happened. They still trigger on it.
    pub(crate) lost_triggers: Vec<(Obj, Arc<crate::rules::Trigger>)>,
    pub delayed: Vec<Delayed>,
    /// Numbers of abilities in line for the stack that something else has triggered on. They keep them there.
    pub lined_up: Vec<u64>,
    /// While something resolves or is paid for, triggers have to wait.
    pub frozen: bool,
    /// What was drawn to pay for something, and the how many-th card of the turn that was.
    pub drawn_to_pay: Vec<(Obj, i32)>,
    /// Uses this turn of triggers whose source is gone.
    pub gone_uses: Vec<(Obj, AbilityRef, u32)>,
    /// The cards that are moving at the same time right now.
    pub open_batch: Option<Batch>,
    /// Whose turns come next, the last one first. The first one is the normal turn after those.
    pub extra_turns: Vec<ExtraTurn>,
    /// Who starts because of a card in the opening hand.
    pub starts_instead: Option<PlayerId>,
    /// The monarch as this turn began.
    pub monarch_before: Option<PlayerId>,
    /// Changes of control that end once something about the card is so.
    pub watches: Vec<crate::layers::Watch>,
    /// The turn that begins has no untap step.
    pub no_untap_step: bool,
    /// What happens as soon as it is this player's turn.
    pub at_turns: Vec<(PlayerId, Ctx, Arc<Effect>)>,
    /// Which phase comes next after a phase, if not the usual one, and what triggers only in that one. The last
    /// ones count first.
    pub extra_phases: Vec<(Phase, Phase, Vec<Delayed>)>,
    /// Only the cleanup step is left of this turn.
    pub turn_over: bool,
    /// The same for the combat phase.
    pub combat_over: bool,
    /// The end of combat that an effect skips to has no step in Java, so no mana is lost there.
    pub skipped_to_end_of_combat: bool,
    /// The damage that is about to be dealt can't be prevented.
    pub no_prevention: bool,
    /// Nor can it be dealt to something else instead.
    pub no_redirection: bool,
    /// How much damage was dealt the last time, after everything that changed it.
    pub last_damage: i32,
    /// A number for the spell or ability that is resolving, if any.
    pub resolving: Option<u64>,
    /// The graveyards as the spell or ability that is resolving began. Java: `Game.copyLastState` in
    /// `MagicStack.resolveStack`, which replacement effects count from (`getLastStateGraveyard`).
    pub graves_then: Option<Arc<Vec<Obj>>>,
    /// Replacement effects that are being applied. Each gets one chance at an event.
    pub applying: Vec<(CardId, Arc<Replacement>)>,
    /// What left the battlefield during the current effect. Some of its abilities still trigger.
    pub departed: Vec<Arc<Snap>>,
    /// Those of them that are looked at even if they went to the command zone, as something else moved too.
    pub seen_leaving: Vec<Obj>,
    pub creature_died: bool,
    /// What dealt combat damage to a player this turn, as it was then.
    pub hit_players: Vec<Arc<Snap>>,
    /// Abilities that resolved this turn: the source, which of its effects, and whose it was.
    pub abilities_resolved: Vec<(Obj, usize, PlayerId)>,
    /// Spells as they were when they were cast this turn.
    pub cast_this_turn: Vec<Arc<Snap>>,
    /// Whether the cards that are being discarded were chosen at random.
    pub discards_at_random: bool,
    /// What is being paid for right now. Java: `Game.costPaymentStack`.
    pub paying: Vec<PaidFor>,
    /// What these spells targeted.
    pub aimed_this_turn: Vec<(Obj, Vec<Target>)>,
    /// Creatures as they were when they attacked this turn, and what they attacked.
    pub attacked_this_turn: Vec<(Arc<Snap>, Target)>,
    /// Damage dealt this turn: by what, to what, and how much.
    pub damage_this_turn: Vec<(Obj, Target, i32)>,
    /// The combat damage among that, by sources as they were.
    pub combat_damage_this_turn: Vec<(Arc<Snap>, Target, i32)>,
    /// How much of that was there when the combat began.
    pub(crate) combat_mark: usize,
    /// Counters put on cards this turn: by whom, on what, which, and how many.
    pub counters_this_turn: Vec<(PlayerId, Arc<Snap>, CounterKind, i32)>,
    /// What has been drawn since an effect began to draw that also wants to know what is drawn because a
    /// replacement effect took the place of a draw. Java: `AllReplaced` in `Player.doDraw`.
    pub drawn_anyway: Option<Vec<Obj>>,
    /// How much more the last damage did to each permanent than it took to destroy it.
    pub last_excess: Vec<(Obj, i32)>,
    /// The same for all damage in this turn.
    pub excess_this_turn: Vec<(Obj, i32)>,
    pub blocked_this_turn: Vec<Obj>,
    /// Every block of this turn, the blocker first.
    pub blocks_this_turn: Vec<[Arc<Snap>; 2]>,
    /// The abilities that players activated this turn, except for mana.
    pub activated_this_turn: Vec<Arc<crate::watched::Spell>>,
    /// Combat phases begun this turn.
    pub combats: u32,
    /// Who took the first turn.
    pub first: Option<PlayerId>,
    /// Cards that moved during the current effect.
    pub table: Table,
    /// Above zero while several effects move cards as one.
    pub holding_moves: u32,
    /// Life that was paid during an effect that tells of it once, with who lost it. Java: `SpellAbility.loseLifeMap`.
    pub loss_map: Option<Vec<(PlayerId, i32)>>,
    /// Life is being paid for a cost or for what a player may pay instead.
    pub paying_life: bool,
    /// What moved more than once this turn, as it was before the last move but one, if its abilities
    /// can still ask what it remembers.
    pub ghosts: Vec<Arc<Snap>>,
    /// What happens at the beginning of the next end step.
    pub later: Vec<crate::effects::play::Later>,
    /// Main phases of this turn that have begun.
    pub mains: u32,
    /// Combat phases that are over.
    pub combats_over: i32,
    /// Cards that changed zones this turn.
    pub moves: Vec<MoveNote>,
    /// Cards that come back when something leaves the battlefield.
    pub until_left: Vec<UntilLeft>,
    /// Auras whose rules are ignored this turn, with the creature that is enchanted.
    pub ignoring: Vec<(Obj, Obj)>,
    /// Permanents whose rules a player ignores this turn. Java: `StaticAbility.getIgnoreEffectPlayers`.
    pub ignoring_players: Vec<(Obj, PlayerId)>,
    /// State-based actions are being applied, and nothing looks at how things are until all have been.
    pub settling: bool,
    /// Those of them that are about to.
    pub returning: Vec<(Obj, Zone, Option<Afterwards>)>,
    /// Spells and abilities that resolved this turn.
    pub resolved: u32,
    pub annals: crate::annals::Annals,
    pub rng: JavaRandom,
    /// What a recording says about chance.
    pub drawn: Given,
    pub timestamp: u64,
    pub winner: Option<Winner>,
    /// Who lost the game, in the order they did, each with the number of the check of state-based actions that they
    /// lost in (players with the same number lost together). Not part of the rules: the app ranks a game of four by it.
    pub losses: Vec<(PlayerId, u32)>,
    pub loss_checks: u32,
    /// An effect has begun the game again, and it goes on with opening hands.
    pub restarted: bool,
    /// What happened, for people. Off in automatic games.
    pub log: Option<Vec<crate::log::Entry>>,
    /// What moves to this zone, or at all, is not logged by itself: whoever moves it has said so (`Game::hushed`).
    pub(crate) hush: Option<Option<Zone>>,
}

impl Game {
    /// Says that the rules were followed here and Java's code does something else, with the result that differs. Call it
    /// only if it does: a game where the mistake changes nothing is still a game that matches.
    pub(crate) fn java_mistake(&self, what: &'static str) {
        if self.java_bug.get().is_none() {
            self.java_bug.set(Some(what));
        }
    }

    /// A game about to start. Each deck is a name and its cards.
    pub fn new(
        library: crate::library::Library,
        decks: Vec<(String, Vec<Arc<CardRules>>)>,
        seed: i64,
        keep_log: bool,
    ) -> Self {
        let mut game = Self {
            library,
            guarded: false,
            java_bug: std::cell::Cell::new(None),
            java_skips: std::cell::Cell::new(false),
            longest_turn: crate::turn::LONGEST_TURN,
            variant: crate::commander::Variant::default(),
            mulligan: crate::mulligan::Mulligan::default(),
            planechase: false,
            communal_planar: false,
            planes_of: PlayerId(0),
            leaving: None,
            planar_rolls: 0,
            first_upkeep_unasked: false,
            begun_midway: false,
            no_library_told: None,
            upkeeps_begun: 0,
            last_planar: None,
            planar_log: Vec::new(),
            nested: 0,
            leave: Arc::default(),
            still: crate::still::Still::default(),
            shortlist: crate::crowd::Shortlist::default(),
            copied: Vec::new(),
            players: Vec::new(),
            cards: Vec::new(),
            battlefield: Vec::new(),
            phased: Vec::new(),
            stack: Vec::new(),
            exits: Vec::new(),
            just_attached: Vec::new(),
            reversed: false,
            twisted: false,
            resolving_item: None,
            asking_item: None,
            taken_off_stack: Vec::new(),
            countered: Vec::new(),
            piles_this_turn: 0,
            repeats: std::collections::BTreeMap::new(),
            stack_was_empty: 0,
            paying_item: None,
            turn: 0,
            active: PlayerId(0),
            phase: Phase::Untap,
            combat: None,
            given: Vec::new(),
            lasting: Vec::new(),
            pending: Vec::new(),
            ordering: None,
            asking: None,
            opening: None,
            voting: None,
            naming: std::cell::RefCell::default(),
            midway: None,
            at_end_of_combat: Vec::new(),
            leave_watches: Vec::new(),
            monarch: None,
            initiative: None,
            night: None,
            casts: Vec::new(),
            last_casts: Vec::new(),
            transformed: Vec::new(),
            entering: Vec::new(),
            last_active: None,
            waiting: Vec::new(),
            lost_triggers: Vec::new(),
            delayed: Vec::new(),
            lined_up: Vec::new(),
            frozen: false,
            drawn_to_pay: Vec::new(),
            gone_uses: Vec::new(),
            open_batch: None,
            extra_turns: Vec::new(),
            turn_over: false,
            combat_over: false,
            skipped_to_end_of_combat: false,
            no_prevention: false,
            no_redirection: false,
            last_damage: 0,
            starts_instead: None,
            monarch_before: None,
            watches: Vec::new(),
            no_untap_step: false,
            at_turns: Vec::new(),
            extra_phases: Vec::new(),
            resolving: None,
            graves_then: None,
            applying: Vec::new(),
            departed: Vec::new(),
            seen_leaving: Vec::new(),
            creature_died: false,
            hit_players: Vec::new(),
            abilities_resolved: Vec::new(),
            combats_over: 0,
            cast_this_turn: Vec::new(),
            discards_at_random: false,
            paying: Vec::new(),
            aimed_this_turn: Vec::new(),
            attacked_this_turn: Vec::new(),
            damage_this_turn: Vec::new(),
            combat_damage_this_turn: Vec::new(),
            combat_mark: 0,
            counters_this_turn: Vec::new(),
            drawn_anyway: None,
            last_excess: Vec::new(),
            excess_this_turn: Vec::new(),
            blocked_this_turn: Vec::new(),
            blocks_this_turn: Vec::new(),
            activated_this_turn: Vec::new(),
            combats: 0,
            first: None,
            table: Table::default(),
            holding_moves: 0,
            loss_map: None,
            paying_life: false,
            ghosts: Vec::new(),
            mains: 0,
            later: Vec::new(),
            moves: Vec::new(),
            until_left: Vec::new(),
            ignoring: Vec::new(),
            ignoring_players: Vec::new(),
            settling: false,
            returning: Vec::new(),
            resolved: 0,
            annals: Default::default(),
            rng: JavaRandom::new(seed),
            drawn: Given::default(),
            timestamp: 0,
            winner: None,
            losses: Vec::new(),
            loss_checks: 0,
            restarted: false,
            log: keep_log.then(Vec::new),
            hush: None,
        };
        for (i, (name, deck)) in decks.into_iter().enumerate() {
            let owner = PlayerId(u8::try_from(i).expect("at most 256 players"));
            let (own, deck): (Vec<_>, Vec<_>) = deck.into_iter().partition(|rules| rules.own_deck().is_some());
            let library = deck.into_iter().map(|rules| game.create(rules, owner, Zone::Library, false)).collect();
            let (mut attractions, mut contraptions, mut sheets) = (Vec::new(), Vec::new(), Vec::new());
            let mut planes = Vec::new();
            for mut rules in own {
                // which of its printings this is
                if !rules.other_lights.is_empty() {
                    let printing = game.rng.below(rules.other_lights.len());
                    let lights = rules.other_lights[printing].clone();
                    Arc::make_mut(&mut rules).lights = lights;
                }
                let deck = rules.own_deck().unwrap_or(Zone::AttractionDeck);
                let list = match deck {
                    Zone::ContraptionDeck => &mut contraptions,
                    Zone::StickerSheets => &mut sheets,
                    Zone::PlanarDeck => &mut planes,
                    _ => &mut attractions,
                };
                list.push(game.create(rules, owner, deck, false));
            }
            game.rng.shuffle(&mut attractions);
            game.rng.shuffle(&mut contraptions);
            // Java: `Player.initVariantsZones`
            game.rng.shuffle(&mut planes);
            // CR 123.2c: three of them, at random
            if sheets.len() > 3 {
                game.rng.shuffle(&mut sheets);
                sheets.drain(3..).for_each(|id| game.card_mut(id).zone = Zone::Nowhere);
            }
            let hand_size = crate::layers::HAND_SIZE;
            let max_hand = Some(hand_size);
            let player =
                Player { name, life: 20, starting_life: 20, library, hand_size, max_hand, ..Player::default() };
            game.players.push(Player {
                land_plays: Some(1),
                attraction_deck: attractions,
                contraption_deck: contraptions,
                planar_deck: planes,
                sheets,
                ..player
            });
            game.annals.players.push(crate::annals::PlayerPast::default());
        }
        // Java: a deck with planes is only used with the Planechase variant
        game.planechase = game.players.iter().any(|p| !p.planar_deck.is_empty());
        game
    }

    /// Gives a player cards outside the game before it begins.
    pub fn add_sideboard(&mut self, p: PlayerId, cards: Vec<Arc<CardRules>>) {
        for rules in cards {
            let id = self.create(rules, p, Zone::Sideboard, false);
            self.player_mut(p).sideboard.push(id);
        }
    }

    /// Adds a card without putting it on any zone's list.
    pub fn create(&mut self, rules: Arc<CardRules>, owner: PlayerId, zone: Zone, token: bool) -> CardId {
        let id = CardId(u32::try_from(self.cards.len()).expect("fewer than 2^32 cards"));
        let now = Chars::of(&rules);
        self.cards.push(Card {
            whole: Arc::clone(&rules),
            face: Face::Original,
            printed: Arc::clone(&rules),
            rules,
            changes: Vec::new(),
            reworded: None,
            marked: Colors::NONE,
            altered: false,
            stickers: Vec::new(),
            owner,
            controller: owner,
            own_controller: owner,
            controlled_since: 0,
            side: owner,
            zone,
            stay: 0,
            token,
            now,
            tapped: false,
            settled: false,
            damage: 0,
            deathtouched: false,
            damaged_by: Vec::new(),
            counters: Vec::new(),
            counter_times: Vec::new(),
            attached_to: None,
            entered_turn: 0,
            entered_under: owner,
            timestamp: 0,
            commander: false,
            commander_casts: 0,
            companion: false,
            just_moved: false,
            intensity: 0,
            world_since: None,
            x_paid: 0,
            extras: Extras::default(),
            new_since_upkeep: true,
            enters_with: Vec::new(),
            gains: Vec::new(),
            cant_be_countered: false,
            spent: Arc::default(),
            exerted_by: Vec::new(),
            cast: None,
            adventurer: None,
            exile_after: false,
            foretold: false,
            plotted: false,
            warped: false,
            unearthed: false,
            changed_sides: false,
            must_attack: None,
            encoded_on: None,
            haunting: None,
            seen_by: Vec::new(),
            known: 0,
            manifested: false,
            merged: Vec::new(),
            parts: Vec::new(),
            mutated: None,
            times_mutated: 0,
            own_token: false,
            prepared: None,
            prepared_by: None,
            specialized: None,
            transformed: 0,
            remembered: Vec::new(),
            token_card: false,
            remembered_as: Vec::new(),
            chosen: Chosen::default(),
            targeted_by: Vec::new(),
            attacks_this_turn: 0,
            convoked: Vec::new(),
            delved: Vec::new(),
            damage_from: Vec::new(),
            fought_since: Default::default(),
            enlisted: false,
            compleated: 0,
            attacked_last_turn_of: Vec::new(),
            taps_this_turn: 0,
            monstrous: false,
            renowned: false,
            detained: Vec::new(),
            got_counters: Vec::new(),
            imprinted: Vec::new(),
            exiled_with: None,
            exiled_by: None,
            came_from: None,
            how: None,
            uses: Vec::new(),
            modes_chosen: Vec::new(),
            combat_modes: Default::default(),
            uses_ever: Vec::new(),
            last: None,
            effect_of: None,
            battlefield_when_cast: Arc::default(),
            graveyards_when_cast: Arc::default(),
            paid_when_cast: Vec::new(),
            made_by: None,
            kept_spells: Vec::new(),
            decided_while_resolving: None,
            loyal_twice: false,
            until: Vec::new(),
            made_during: None,
            batch: None,
            copy_of: None,
            shield: None,
            needs_counter: None,
            about_entered: false,
            prevented: 0,
            marks: Marks::default(),
        });
        id
    }

    /// Puts a card straight into a zone while setting up a position. Nothing triggers, and
    /// permanents count as having been there since before this turn.
    pub fn place(&mut self, rules: Arc<CardRules>, owner: PlayerId, zone: Zone) -> CardId {
        let id = self.create(rules, owner, zone, false);
        if let Some(list) = self.zone_list(owner, zone) {
            list.push(id);
        }
        let time = self.tick();
        let card = self.card_mut(id);
        (card.settled, card.timestamp) = (true, time);
        self.refresh();
        id
    }

    pub fn card(&self, id: CardId) -> &Card {
        &self.cards[id.0 as usize]
    }

    pub fn card_mut(&mut self, id: CardId) -> &mut Card {
        &mut self.cards[id.0 as usize]
    }

    pub fn player(&self, id: PlayerId) -> &Player {
        &self.players[usize::from(id.0)]
    }

    pub fn player_mut(&mut self, id: PlayerId) -> &mut Player {
        &mut self.players[usize::from(id.0)]
    }

    pub fn player_ids(&self) -> impl Iterator<Item = PlayerId> + use<> {
        (0..self.players.len()).map(|i| PlayerId(i as u8))
    }

    /// The direction of the turns. Java: `Game.getTurnOrder`.
    pub(crate) fn goes_right(&self) -> bool {
        self.reversed != self.twisted
    }

    /// Players still in the game, the active player first.
    pub fn alive(&self) -> Vec<PlayerId> {
        let n = self.players.len();
        let step = if self.goes_right() { n - 1 } else { 1 };
        let order = (0..n).map(|i| PlayerId(((usize::from(self.active.0) + i * step) % n) as u8));
        order.filter(|p| !self.player(*p).lost).collect()
    }

    /// The place of a player in the order in which Java goes through them (`Game.getPlayersInTurnOrder`). It does
    /// not begin with whose turn it is.
    pub(crate) fn place_of(&self, p: PlayerId) -> usize {
        let seat = usize::from(p.0);
        if self.goes_right() { self.players.len() - 1 - seat } else { seat }
    }

    /// Who decides for a player.
    pub fn who_decides(&self, p: PlayerId) -> usize {
        let now = self.player(p).reigns.iter().rev().find(|r| r.begun && !self.player(r.by).lost);
        usize::from(now.map_or(p, |r| r.by).0)
    }

    /// From now on whoever decides for `by` decides for `p` as well, until [`Game::end_reign`] with what this returns.
    /// Java: `Player.addController`, whose `createMindSlaveController` asks the lobby player of `by`, which is that of
    /// whoever controls `by` at the time.
    pub(crate) fn give_reign(&mut self, p: PlayerId, by: PlayerId) -> PlayerId {
        let by = PlayerId(u8::try_from(self.who_decides(by)).unwrap_or(by.0));
        self.player_mut(p).reigns.push(Reign { by, combat: false, begun: true, for_good: false });
        by
    }

    /// The same for the rest of the game. Java: `Player.dangerouslySetController` in `Puzzle`.
    pub(crate) fn give_reign_for_good(&mut self, p: PlayerId, by: PlayerId) {
        self.player_mut(p).reigns.push(Reign { by, combat: false, begun: true, for_good: true });
    }

    /// Ends the last time that `by` decided for `p` for a while.
    pub(crate) fn end_reign(&mut self, p: PlayerId, by: PlayerId) {
        let reigns = &mut self.player_mut(p).reigns;
        if let Some(at) = reigns.iter().rposition(|r| r.by == by && !r.combat) {
            reigns.remove(at);
        }
    }

    /// Whether somebody else decides for this player, who then cannot take anything from outside the game.
    pub fn is_controlled(&self, p: PlayerId) -> bool {
        self.who_decides(p) != usize::from(p.0)
    }

    pub fn opponents(&self, of: PlayerId) -> Vec<PlayerId> {
        self.alive().into_iter().filter(|p| *p != of).collect()
    }

    pub fn next_player(&self, after: PlayerId) -> PlayerId {
        self.next_to(after, !self.goes_right())
    }

    /// The player next to one, to the left or to the right. Java: `Game.getNextPlayerAfter`.
    pub(crate) fn next_to(&self, after: PlayerId, left: bool) -> PlayerId {
        let n = self.players.len();
        let step = if left { 1 } else { n - 1 };
        (1..=n)
            .map(|i| PlayerId(((usize::from(after.0) + i * step) % n) as u8))
            .find(|p| !self.player(*p).lost)
            .unwrap_or(after)
    }

    pub fn obj(&self, id: CardId) -> Obj {
        Obj { id, stay: self.card(id).stay }
    }

    /// Whether this object has not moved since it was referred to.
    pub fn is_current(&self, o: Obj) -> bool {
        self.card(o.id).stay == o.stay
    }

    /// Where a card is, or where it went first if it has moved since. Java: `Card.getLastKnownZone` of the card itself,
    /// which `GameAction.changeZone` tells where its new object is, and nothing after that.
    pub(crate) fn really_in(&self, o: Obj) -> Zone {
        let left = self.moves.iter().find(|m| m.before.obj == o).filter(|_| !self.is_current(o));
        left.map_or(self.card(o.id).zone, |m| m.to)
    }

    pub fn on_battlefield(&self, o: Obj) -> bool {
        self.is_current(o) && self.card(o.id).zone == Zone::Battlefield
    }

    /// What is attached to this permanent.
    pub(crate) fn attached_to(&self, id: CardId) -> Vec<CardId> {
        self.battlefield.iter().copied().filter(|a| self.card(*a).attached_to == Some(id)).collect()
    }

    /// Whether an attachment of this kind is on it.
    pub(crate) fn has_attached(&self, id: CardId, subtype: &str) -> bool {
        let attached = self.battlefield.iter().map(|b| self.card(*b)).filter(|b| b.attached_to == Some(id));
        self.card(id).zone == Zone::Battlefield && attached.into_iter().any(|b| b.rules.types.has_subtype(subtype))
    }

    pub fn snap(&self, id: CardId) -> Arc<Snap> {
        self.kept_snap(id, || {
            let mut snap = self.fresh_look(id);
            // nothing can be attached to what has never been anywhere yet, such as a token being made
            let fresh = self.card(id).zone == Zone::Nowhere && self.card(id).last.is_none();
            let attached =
                self.kept_attached(id).unwrap_or_else(|| if fresh { Vec::new() } else { self.attached_to(id) });
            let there = self.card(id).zone == Zone::Battlefield;
            let has = |kind: &str| there && attached.iter().any(|a| self.card(*a).rules.types.has_subtype(kind));
            let attachments = Some((has("Aura"), has("Equipment")));
            if let Some(snap) = Arc::get_mut(&mut snap) {
                (snap.attachments, snap.attached) = (attachments, attached);
            }
            snap
        })
    }

    /// Like [`Game::snap`], for a look at the card that does not outlive the current state. Faster
    /// because it does not search for attachments.
    pub(crate) fn look(&self, id: CardId) -> Arc<Snap> {
        self.kept_look(id).unwrap_or_else(|| self.fresh_look(id))
    }

    fn fresh_look(&self, id: CardId) -> Arc<Snap> {
        let c = self.card(id);
        let obj = self.obj(id);
        let (attack, blocks, blocked_once) = self.places_in_combat(obj);
        // one creature attacks once
        let attack = attack.iter().filter_map(|i| self.combat.as_ref()?.attacks.get(*i));
        let attack: Vec<&Attack> = attack.collect();
        let blocks = blocks.iter().filter_map(|i| self.combat.as_ref()?.attacks.get(*i));
        let blocks: Vec<Obj> = blocks.map(|a| a.attacker).collect();
        Arc::new(Snap {
            obj,
            rules: Arc::clone(&c.rules),
            base: Arc::clone(c.base()),
            original: Arc::clone(c.original()),
            owner: c.owner,
            controller: c.controller,
            zone: c.zone,
            // a copy of a spell only becomes a token on the battlefield, but a copy of a card that was cast is one on
            // the stack too. Java: `GamePieceType.COPIED_SPELL`, and `TOKEN` in `PlayEffect` with `CopyCard$`
            token: c.token && (c.zone != Zone::Stack || c.cast.is_some_and(|c| !c.copied)),
            effect: c.effect_of.is_some(),
            now: c.now,
            tapped: c.tapped,
            counters: c.counters.clone(),
            attached_to: c.attached_to,
            attachments: None,
            attached: Vec::new(),
            attacking: !attack.is_empty(),
            unblocked: attack.iter().any(|a| !a.blocked)
                && (matches!(self.phase, Phase::DeclareBlockers | Phase::CombatDamage | Phase::EndCombat)
                    // what enters attacking counts as unblocked at once. Java: `AttackingBand.setBlocked`, where the
                    // rules only know that after blockers have been declared
                    || self.combat.as_ref().is_some_and(|c| !c.declared.contains(&obj))),
            // also what had its attacker taken out of combat
            blocking: !blocks.is_empty() || blocked_once,
            commander: c.commander,
            intensity: c.intensity,
            new: !c.settled,
            monstrous: c.monstrous,
            renowned: c.renowned,
            fight: Fight {
                defender: attack.first().map(|a| a.defender),
                blocked: attack
                    .first()
                    .filter(|_| self.combat.as_ref().is_some_and(|c| c.blocks_declared))
                    .map(|a| a.blocked),
                blocks,
                blocked_by: attack.iter().flat_map(|a| &a.blockers).copied().collect(),
            },
            damaged_by: c.damaged_by.clone(),
            attacks_this_turn: c.attacks_this_turn,
            entered_under: c.entered_under,
            entered_this_turn: self.turn > 0 && c.entered_turn == self.turn,
            x_paid: c.x_paid,
            extras: c.extras,
            new_since_upkeep: c.new_since_upkeep,
            spent: Arc::clone(&c.spent),
            cast: c.cast,
            transformed: c.transformed,
            prepared: c.prepared.is_some(),
            foretold: c.foretold || c.cast.is_some_and(|cast| cast.alt == Some(Alt::Foretold)),
            remembered: c.remembered.clone(),
            chosen: c.chosen.clone(),
            imprinted: c.imprinted.clone(),
            exiled_with: c.exiled_with,
            came_from: c.came_from,
            how: c.how,
            uses: c.uses.clone(),
            marks: c.marks.clone(),
            stickers: c.stickers.clone(),
        })
    }

    /// The numbers of the attacks that this makes and of those that it blocks, and whether it blocked one that is
    /// not there any more.
    fn places_in_combat(&self, o: Obj) -> (Vec<usize>, Vec<usize>, bool) {
        let Some(combat) = &self.combat else { return Default::default() };
        if let Some(kept) = self.kept_places(combat, o) {
            return kept;
        }
        let of = |fits: &dyn Fn(&Attack) -> bool| {
            combat.attacks.iter().enumerate().filter(|(_, a)| fits(a)).map(|(i, _)| i).collect()
        };
        let blocks = |a: &Attack| a.blockers.contains(&o);
        (of(&|a| a.attacker == o), of(&blocks), combat.removed.iter().any(blocks))
    }

    /// The object now, or as it last was if it has moved since.
    pub fn known(&self, o: Obj) -> Option<Arc<Snap>> {
        if self.is_current(o) {
            return Some(self.snap(o.id));
        }
        let last = self.card(o.id).last.clone().filter(|s| s.obj == o);
        // it can have moved more than once since
        last.or_else(|| self.moves.iter().rev().find(|m| m.before.obj == o).map(|m| Arc::clone(&m.before)))
    }

    /// The zone list a card is kept in. The battlefield and stack are shared.
    pub fn zone_list(&mut self, owner: PlayerId, zone: Zone) -> Option<&mut Vec<CardId>> {
        Some(match zone {
            Zone::Library => &mut self.player_mut(owner).library,
            Zone::Hand => &mut self.player_mut(owner).hand,
            Zone::Graveyard => &mut self.player_mut(owner).graveyard,
            Zone::Exile => &mut self.player_mut(owner).exile,
            Zone::Command => &mut self.player_mut(owner).command,
            Zone::AttractionDeck => &mut self.player_mut(owner).attraction_deck,
            Zone::ContraptionDeck => &mut self.player_mut(owner).contraption_deck,
            Zone::PlanarDeck => {
                let holder = self.planar_holder(owner);
                &mut self.player_mut(holder).planar_deck
            }
            Zone::StickerSheets => &mut self.player_mut(owner).sheets,
            Zone::Junkyard => &mut self.player_mut(owner).junkyard,
            Zone::Sideboard => &mut self.player_mut(owner).sideboard,
            Zone::Battlefield => &mut self.battlefield,
            Zone::PhasedOut | Zone::Stack | Zone::Nowhere => return None,
        })
    }

    /// Java: `Game.getCardsIn`.
    pub fn cards_in(&self, zone: Zone) -> Vec<CardId> {
        let from = |list: fn(&Player) -> &Vec<CardId>| self.players.iter().flat_map(list).copied().collect();
        match zone {
            Zone::Library => from(|p| &p.library),
            Zone::Hand => from(|p| &p.hand),
            Zone::Graveyard => from(|p| &p.graveyard),
            Zone::Exile => from(|p| &p.exile),
            Zone::Command => from(|p| &p.command),
            Zone::AttractionDeck => from(|p| &p.attraction_deck),
            Zone::ContraptionDeck => from(|p| &p.contraption_deck),
            Zone::PlanarDeck => from(|p| &p.planar_deck),
            Zone::StickerSheets => from(|p| &p.sheets),
            Zone::Junkyard => from(|p| &p.junkyard),
            Zone::Sideboard => from(|p| &p.sideboard),
            // one player's after the other's, as if each had an own battlefield
            Zone::Battlefield => {
                let mut all = self.battlefield.clone();
                all.sort_by_key(|id| self.card(*id).side.0);
                all
            }
            Zone::PhasedOut => self.phased.iter().map(|p| p.card).collect(),
            // a spell stays there while it resolves
            Zone::Stack => {
                let listed: Vec<_> = self.stack.iter().filter_map(|s| s.spell).collect();
                let ids = (0..self.cards.len()).map(|i| CardId(i as u32));
                let rest = ids.filter(|id| self.card(*id).zone == Zone::Stack && !listed.contains(id));
                listed.iter().copied().chain(rest).collect()
            }
            Zone::Nowhere => Vec::new(),
        }
    }

    pub fn tick(&mut self) -> u64 {
        self.timestamp += 1;
        self.timestamp
    }

    pub fn name(&self, id: CardId) -> &str {
        let name = &self.card(id).rules.name;
        if name.is_empty() { "a face-down card" } else { name }
    }

    pub fn target_name(&self, t: Target) -> String {
        match t {
            Target::Card(o) => self.name(o.id).to_owned(),
            Target::Player(p) => self.player(p).name.clone(),
            Target::Ability(a) => format!("an ability of {}", self.name(a.source.id)),
        }
    }

    /// Checks that the state makes sense. Tests run this constantly.
    pub fn check(&self) -> Result<(), String> {
        let mut seen = vec![0u32; self.cards.len()];
        let zones = [
            Zone::Library,
            Zone::Hand,
            Zone::Graveyard,
            Zone::Exile,
            Zone::Command,
            Zone::AttractionDeck,
            Zone::ContraptionDeck,
            Zone::PlanarDeck,
            Zone::StickerSheets,
            Zone::Junkyard,
            Zone::Sideboard,
            Zone::Battlefield,
            Zone::PhasedOut,
            Zone::Stack,
        ];
        for zone in zones {
            for id in self.cards_in(zone) {
                seen[id.0 as usize] += 1;
                if self.card(id).zone != zone {
                    return Err(format!("{} is listed in {zone:?} but says {:?}", self.name(id), self.card(id).zone));
                }
            }
        }
        for (i, c) in self.cards.iter().enumerate() {
            // a token ceases to exist elsewhere, but the copy of a prepared spell waits in exile
            let waits = c.zone == Zone::Exile && c.prepared_by.is_some();
            let there = matches!(c.zone, Zone::Battlefield | Zone::PhasedOut | Zone::Stack);
            let gone = c.zone == Zone::Nowhere || c.token && !waits && !there;
            let expected = u32::from(!gone);
            if seen[i] != expected {
                return Err(format!("{} is in {} zones, not {expected}", c.rules.name, seen[i]));
            }
            if c.counters.iter().any(|(_, n)| *n <= 0) || c.damage < 0 {
                return Err(format!("{} has impossible counters or damage", c.rules.name));
            }
            let left = |to: &CardId| {
                let there = matches!(self.card(*to).zone, Zone::Battlefield | Zone::Graveyard);
                c.zone == Zone::Battlefield && !there
            };
            if let Some(to) = c.attached_to.filter(left) {
                let (host, zone) = (&self.card(to).whole.name, self.card(to).zone);
                return Err(format!("{} is attached to {host}, which is in {zone:?}", c.rules.name));
            }
        }
        Ok(())
    }
}
