//! Replacement effects. Java: `replacement/ReplacementHandler` and the classes next to it.
//!
//! Before something happens it is an [`Attempt`]. Every replacement effect that applies to it gets
//! one chance to change it, or to do something else instead ([`Game::replace`]).

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use rf_cards::ability::Replacement as Script;
use rf_cards::{ApiType, CoreType, ReplacementType};

use crate::cost::{Bill, Of};
use crate::damage::{Damage, can_take};
use crate::decide::{Choice, Question};
use crate::effects::Io;
use crate::events::{Arrival, By};
use crate::log::Kind;
use crate::lower::{Lower, Lowered, Reader, any_counter_kind, any_zones, phases};
use crate::rules::{Amount, CardRules, Cmp, Condition, CounterKind, Defined, Effect, Filter, Phase, Prop, Zone};
use crate::state::{Card, CardId, Chars, Ctx, Game, Moved, Obj, PlayerId, Snap, Target};
use crate::turn::Stop;

/// In the order they are applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// Nothing happens at all, and nobody is asked.
    CantHappen,
    Control,
    Copy,
    Transform,
    Other,
}

impl Layer {
    pub const ALL: [Self; 5] = [Self::CantHappen, Self::Control, Self::Copy, Self::Transform, Self::Other];
}

/// What a replacement effect applies to. Everything left out does not matter to it.
#[derive(Clone, Debug, PartialEq)]
pub enum Occasion {
    Moved {
        card: Option<Filter>,
        /// The card as it last was, instead of as what it becomes.
        was: Option<Filter>,
        from: Option<Vec<Zone>>,
        to: Option<Vec<Zone>>,
        not_to: Option<Vec<Zone>>,
        fizzled: Option<bool>,
        discarded: Option<bool>,
        /// Whether it was discarded to pay for cycling.
        cycled: Option<bool>,
        /// Only what somebody found by searching a library.
        found: bool,
        /// Who can be behind it in which way. Nobody means that the source allowed it.
        by: Option<Vec<(By, Option<Filter>)>>,
    },
    /// `shield` is for regeneration.
    Destroyed {
        card: Option<Filter>,
        shield: bool,
    },
    /// `own_step` also asks whose untap step it is, from the point of view of who controls the card.
    Untapped {
        card: Option<Filter>,
        own_step: Option<Filter>,
    },
    /// `cause` is the spell or ability that does it.
    Countered {
        card: Option<Filter>,
        /// Abilities as well, and not only spells.
        abilities: bool,
        cause: Option<crate::watched::SpellFilter>,
    },
    Damaged {
        source: Option<Filter>,
        target: Option<Filter>,
        combat: Option<bool>,
        amount: Option<(Cmp, Amount)>,
        /// Where the damage would go instead. That has to be possible.
        to: Option<Defined>,
        /// The spell or ability that is resolving. With `true` it has to be the source as well.
        cause: Option<(crate::watched::SpellFilter, bool)>,
        /// What the target has to be from the point of view of the source.
        like_source: Option<Filter>,
    },
    Draws {
        player: Option<Filter>,
        /// Not the first card in the draw step of whoever draws.
        not_first: bool,
        /// Because of such a spell or ability.
        cause: Option<crate::watched::SpellFilter>,
        /// Only the first in the turn that is not the first in the player's draw step.
        first_extra: bool,
    },
    GainsLife {
        player: Option<Filter>,
        /// Because of a spell or ability that the player controls.
        by_itself: bool,
    },
    /// Copies of a spell are made by this player.
    CopiesSpell {
        player: Option<Filter>,
        spell: Option<crate::watched::SpellFilter>,
    },
    LosesLife {
        player: Option<Filter>,
        damage: Option<bool>,
        /// What the life total would become.
        result: Option<(Cmp, i32)>,
    },
    CountersPut {
        on_card: Option<Filter>,
        on_player: Option<Filter>,
        /// Either of them.
        on: Option<Filter>,
        /// The ability that does it.
        cause: Option<crate::watched::SpellFilter>,
        kind: Option<CounterKind>,
        by: Option<Filter>,
        /// Only if an effect does it, and not a cost or a special action.
        effect: bool,
    },
    TokensMade {
        player: Option<Filter>,
        token: Option<Filter>,
    },
    PhaseBegins {
        player: Option<Filter>,
        phases: Vec<Phase>,
    },
    TurnBegins {
        player: Option<Filter>,
        extra: Option<bool>,
    },
    LosesGame {
        player: Option<Filter>,
        why: Option<Loss>,
    },
    WinsGame {
        player: Option<Filter>,
    },
    /// Mana from something that was tapped for it.
    ManaMade {
        card: Option<Filter>,
        player: Option<Filter>,
        /// Who used the ability.
        by: Option<Filter>,
        amount: Option<(Cmp, Amount)>,
        /// Also mana that a spell or another ability makes, and not only a mana ability with {T} in its cost.
        any_ability: bool,
    },
    /// Mana that nobody spent is about to be lost.
    ManaLost {
        player: Option<Filter>,
    },
    /// A player rolls dice.
    Rolls {
        player: Option<Filter>,
        sides: Option<i32>,
    },
    /// A player rolls the planar die.
    PlanarRolls {
        player: Option<Filter>,
    },
    /// What the planar die shows.
    PlanarResult {
        roll: Option<crate::planechase::PlanarDie>,
    },
    /// A player would planeswalk, and it is the die that makes them if `die`.
    Planeswalks {
        player: Option<Filter>,
        die: bool,
    },
    /// A player assembles a Contraption, or a creature does it for them.
    Assembles {
        player: Option<Filter>,
        by: Option<Filter>,
    },
    Does {
        what: Doing,
        /// The player or the permanent.
        who: Option<Filter>,
        /// How much of it.
        number: Option<(Cmp, Amount)>,
        /// What it is attached to.
        to: Option<Filter>,
    },
    /// Counters are about to be removed.
    LosesCounters {
        card: Option<Filter>,
        kind: Option<CounterKind>,
        damage: Option<bool>,
        /// How many would be left.
        left: Option<(Cmp, Amount)>,
    },
    /// As it is turned face up. It already has been, unless this says that it can't be.
    Transforms {
        card: Option<Filter>,
    },
    TurnsUp {
        card: Option<Filter>,
    },
    /// A defending player is about to declare blockers. Java: `ReplaceDeclareBlocker`.
    DeclaresBlockers {
        player: Option<Filter>,
    },
    /// A creature is about to assign or deal damage. Java: `ReplaceAssignDealDamage`.
    AssignsDamage {
        card: Option<Filter>,
    },
    /// A permanent is about to be dealt damage that was not prevented. Java: `ReplaceDealtDamage`.
    TakesDamage {
        card: Option<Filter>,
    },
    /// A permanent is about to become tapped, maybe only to attack or not. Java: `ReplaceTap`.
    Taps {
        card: Option<Filter>,
        attacker: Option<bool>,
    },
}

/// Something that a player or a permanent is about to do, with a number for how much of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    /// All the cards that one effect has a player draw.
    DrawCards,
    Mill,
    Scry,
    Proliferate,
    PayLife,
    Learn,
    Cascade,
    Explore,
    Connive,
    /// It has just been attached to something.
    Attach,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It still happens, but not necessarily in the same way.
    Updated,
    Replaced,
    Prevented,
    Skipped,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Replacement {
    pub on: Occasion,
    /// For damage only: what happens besides changing it, once all of it is settled.
    pub after: Option<Arc<Effect>>,
    /// That happens once for each source, or each target, instead of once for everything.
    pub per_source: bool,
    pub per_target: bool,
    /// Whether it counts as preventing damage, which some damage does not allow.
    pub prevents: bool,
    /// Whether it does its other effects even if the damage can't be prevented.
    pub always: bool,
    /// How much damage it can take care of altogether.
    pub shield: Option<Amount>,
    /// Whether somebody says how much of that each player and permanent gets if it is not enough for all.
    pub divides: bool,
    pub split: Split,
    pub layer: Layer,
    /// Where the card has to be. `None` is anywhere.
    pub zones: Option<Vec<Zone>>,
    pub conditions: Vec<Condition>,
    /// Who may decide not to apply it.
    pub optional: Option<Defined>,
    pub effect: Option<Arc<Effect>>,
    /// What has to be paid for the effect as it happens.
    pub cost: Option<crate::rules::Cost>,
    /// What becomes of the event, unless the effect says so itself.
    pub outcome: Outcome,
    pub text: String,
}

/// Which special way to change damage an effect uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    Neither,
    /// Some of it does not happen.
    Prevention,
    /// Some of it goes elsewhere.
    Damage,
}

/// A replacement effect of one card.
pub type Applied = (CardId, Arc<Replacement>);

impl Replacement {
    /// Something that can't happen.
    pub fn never(on: Occasion, text: String) -> Self {
        Self { layer: Layer::CantHappen, outcome: Outcome::Replaced, ..Self::new(on, text) }
    }

    pub fn new(on: Occasion, text: String) -> Self {
        Self {
            on,
            after: None,
            per_source: false,
            per_target: false,
            prevents: false,
            always: false,
            shield: None,
            divides: false,
            split: Split::Neither,
            layer: Layer::Other,
            zones: None,
            conditions: Vec::new(),
            optional: None,
            effect: None,
            cost: None,
            outcome: Outcome::Replaced,
            text,
        }
    }

    /// How a card itself enters the battlefield.
    pub fn entering(card: Filter, effect: Arc<Effect>, conditions: Vec<Condition>, text: String) -> Self {
        let on = Occasion::Moved {
            card: Some(card),
            was: None,
            from: None,
            to: Some(vec![Zone::Battlefield]),
            not_to: None,
            fizzled: None,
            discarded: None,
            cycled: None,
            found: false,
            by: None,
        };
        Self { conditions, effect: Some(effect), outcome: Outcome::Updated, ..Self::new(on, text) }
    }

    /// Whether it can have something to do with a card that enters the battlefield.
    pub(crate) fn is_about_entering(&self) -> bool {
        matches!(&self.on, Occasion::Moved { to, .. } if to.as_ref().is_none_or(|z| z.contains(&Zone::Battlefield)))
    }

    fn only_for_itself(&self) -> bool {
        let Occasion::Moved { card: Some(f), .. } = &self.on else { return false };
        f.0.first().is_some_and(|a| a.props.first().is_some_and(|p| p.1 == Prop::SelfCard))
    }
}

/// Why a player loses the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loss {
    NoLife,
    NoCards,
    Poison,
    Commander,
    Effect,
    /// Gave up. Nothing can replace or prevent it.
    Conceded,
}

/// Dice that are about to be rolled.
#[derive(Clone, Debug)]
pub struct Rolling {
    pub sides: i32,
    pub dice: i32,
    /// How many of the lowest results do not count.
    pub ignored: i32,
    /// Who chooses results that do not count either, and how many.
    pub chosen: Vec<(PlayerId, i32)>,
    /// Cards whose base power or toughness their controller may exchange with a result (Java: `DicePTExchanges`).
    pub swaps: Vec<CardId>,
}

/// What is about to happen.
#[derive(Clone, Debug)]
pub enum What {
    Move {
        /// The card as it is or last was.
        was: Arc<Snap>,
        from: Zone,
        to: Zone,
        how: Box<Arrival>,
    },
    Destroy {
        regenerate: bool,
    },
    /// In whose untap step, if it is one.
    Untap(Option<PlayerId>),
    Counter,
    Damage(Damage),
    Draw,
    GainLife(i32),
    LoseLife {
        amount: i32,
        damage: bool,
    },
    Counters {
        /// An effect does it, and not a cost or a special action.
        effect: bool,
        by: PlayerId,
        list: Vec<(CounterKind, i32)>,
    },
    /// Each token with who gets it and how many.
    Tokens(Vec<(Arc<CardRules>, PlayerId, i32)>),
    Phase(Phase),
    Turn {
        extra: bool,
    },
    LoseGame(Loss),
    WinGame,
    Roll(Rolling),
    /// The planar die, how many of it, and who leaves out results.
    PlanarRoll {
        rolls: i32,
        /// Who leaves out how many of the results, as with [`Rolling::chosen`].
        chosen: Vec<(PlayerId, i32)>,
    },
    PlanarResult(crate::planechase::PlanarDie),
    /// Whether the die said so.
    Planeswalk {
        die: bool,
    },
    /// By this creature, if not by the player.
    Assemble(Option<Arc<Snap>>),
    TurnUp,
    /// It has transformed already, and only now something happens because of that.
    Transform,
    /// The kinds of mana made for a player by the ability of another. `planned` is the color to pick
    /// if there is a choice.
    Mana {
        made: Vec<usize>,
        player: PlayerId,
        by: PlayerId,
        planned: Option<usize>,
        /// It is a mana ability with {T} in its cost that makes it.
        tapped: bool,
    },
    LoseMana,
    Do {
        what: Doing,
        n: i32,
        to: Option<Target>,
        /// What else it is about.
        cards: Vec<Target>,
    },
    /// Counters of one kind are removed, and this is how many would be left.
    LoseCounters {
        kind: CounterKind,
        damage: bool,
        left: i32,
    },
    /// So many copies of it.
    CopySpell(i32, Arc<crate::watched::Spell>),
    /// The player who declares the blocks of the affected one, who may be somebody else.
    DeclareBlockers {
        declarer: PlayerId,
    },
    AssignDamage,
    TakeDamage,
    /// Whether it is to attack.
    Tap(bool),
}

/// An event that has not happened yet.
#[derive(Clone, Debug)]
pub struct Attempt {
    pub what: What,
    pub affected: Target,
    /// The affected card, as what it would be.
    pub card: Option<Arc<Snap>>,
    /// Set by effects that decide it themselves.
    pub outcome: Option<Outcome>,
    /// While it is being changed: how many counters of one kind this is about.
    pub counting: Option<i32>,
}

impl Attempt {
    pub fn about_player(p: PlayerId, what: What) -> Self {
        Self { what, affected: Target::Player(p), card: None, outcome: None, counting: None }
    }

    /// How much of whatever it is.
    pub fn amount(&self) -> i32 {
        match &self.what {
            What::Damage(d) => d.amount,
            What::GainLife(n) | What::LoseLife { amount: n, .. } | What::CopySpell(n, _) => *n,
            What::Counters { list, .. } => list.iter().map(|(_, n)| n).sum(),
            What::Tokens(list) => list.iter().map(|(.., n)| n).sum(),
            What::Roll(r) => r.dice,
            What::PlanarRoll { rolls, .. } => *rolls,
            What::Do { n, .. } | What::LoseCounters { left: n, .. } => *n,
            _ => 0,
        }
    }

    pub(crate) fn set_amount(&mut self, n: i32) {
        match &mut self.what {
            What::Damage(d) => d.amount = n,
            What::GainLife(old) | What::LoseLife { amount: old, .. } | What::CopySpell(old, _) => *old = n,
            What::Roll(r) => r.dice = n,
            What::PlanarRoll { rolls, .. } => *rolls = n,
            What::Do { n: old, .. } | What::LoseCounters { left: old, .. } => *old = n,
            _ => {}
        }
    }
}

/// What protection and "prevent all damage" do: one for damage that a card would deal, one for damage
/// that would be dealt to it. They are always the same, so that each has its one chance at some damage.
static PREVENTION: LazyLock<[Arc<Replacement>; 2]> = LazyLock::new(|| {
    ["deals no damage", "is protected from damage"].map(|text| {
        let on = Occasion::Damaged {
            source: None,
            target: None,
            combat: None,
            amount: None,
            to: None,
            cause: None,
            like_source: None,
        };
        let text = format!("CARDNAME: {text}");
        Arc::new(Replacement { prevents: true, outcome: Outcome::Prevented, ..Replacement::new(on, text) })
    })
});

/// A player with protection from everything is dealt no damage. Java has one card for each player that says so,
/// so this counts once for a player, however many cards deal the damage.
static UNTOUCHABLE: LazyLock<Arc<Replacement>> = LazyLock::new(|| {
    let on = Occasion::Damaged {
        source: None,
        target: None,
        combat: None,
        amount: None,
        to: None,
        cause: None,
        like_source: None,
    };
    let text = "Protection from everything".to_owned();
    Arc::new(Replacement { prevents: true, outcome: Outcome::Prevented, ..Replacement::new(on, text) })
});

/// What a replacement effect is known by once it had its chance.
pub(crate) fn applied_as(host: &Snap, r: &Arc<Replacement>) -> Applied {
    let host = if Arc::ptr_eq(r, &UNTOUCHABLE) { CardId(0) } else { host.obj.id };
    (host, Arc::clone(r))
}

/// Whoever copies a Spark Double with a Spark Double may choose again, as often as they like. Only if
/// [`Game::guarded`] that ends at some point.
const MOST_NESTED: usize = 100;

/// A replacement effect and the card it is on.
type Replacer = (Arc<Snap>, Arc<Replacement>);

impl Game {
    /// Lets replacement effects change something that is about to happen to a permanent, such as being tapped. `None`
    /// if none did.
    pub(crate) fn about_to(&mut self, io: Io<'_, '_>, id: CardId, what: What) -> Result<Option<Outcome>, Stop> {
        if !self.could_be_replaced(&what) {
            return Ok(None);
        }
        let (affected, card) = (Target::Card(self.obj(id)), Some(self.snap(id)));
        self.replace(io, &mut Attempt { what, affected, card, outcome: None, counting: None })
    }

    /// Lets replacement effects change what is about to happen. `None` if none did.
    pub(crate) fn replace(&mut self, io: Io<'_, '_>, event: &mut Attempt) -> Result<Option<Outcome>, Stop> {
        // most events have nothing to do with any
        let own = |c: &Arc<Snap>| c.rules.replacements.iter().any(|r| r.on.is_about(&event.what));
        if !event.card.as_ref().is_some_and(own) && !self.could_be_replaced(&event.what) {
            return Ok(None);
        }
        for layer in Layer::ALL {
            let outcome = self.replace_in(io, event, layer)?;
            if outcome.is_some() {
                return Ok(outcome);
            }
        }
        Ok(None)
    }

    /// Whether any card has something to do with this kind of event.
    pub(crate) fn could_be_replaced(&self, what: &What) -> bool {
        let shielded = |c: &Card| {
            matches!(what, What::Damage(_)) && matches!(c.zone, Zone::Battlefield | Zone::Stack) && c.rules.shields()
        };
        let counters = |c: &Card| {
            matches!(what, What::Damage(_) | What::Destroy { .. })
                && c.zone == Zone::Battlefield
                && c.counters(&crate::counters::shield()) > 0
        };
        let about = |c: &Card| c.rules.replacements.iter().any(|r| r.on.is_about(what));
        let leaves = matches!(what, What::Move { from: Zone::Stack, .. }) && !self.exits.is_empty();
        let safe = matches!(what, What::Damage(_)) && self.players.iter().any(|p| !p.guards.is_empty());
        let moving = matches!(what, What::Move { .. });
        let moves = |c: &Card| moving && self.minds_moving(c);
        let matters = |c: &Card| !crate::crowd::plain(c) && (moves(c) || about(c) || shielded(c) || counters(c));
        leaves
            || safe
            || match self.could_matter(&[]) {
                Some(ids) => ids.iter().any(|id| matters(self.card(*id))),
                None => self.cards.iter().any(matters),
            }
    }

    /// Whether something says that this can't happen.
    pub(crate) fn cant_happen(&self, event: &Attempt) -> bool {
        let never = self.replacers(event, Layer::CantHappen);
        never.iter().for_each(|(_, r)| crate::seen::worked(&**r));
        !never.is_empty()
    }

    fn replace_in(&mut self, io: Io<'_, '_>, event: &mut Attempt, layer: Layer) -> Result<Option<Outcome>, Stop> {
        let mut possible = self.replacers(event, layer);
        if possible.is_empty() {
            return Ok(None);
        }
        // what replaces this can change other cards
        self.shaken();
        let decider = self.decider(event);
        let chosen = if layer == Layer::CantHappen {
            0
        } else {
            let choices = possible.iter().map(|(host, r)| Choice::Replacement {
                source: host.obj.id,
                text: r.text.replace("CARDNAME", &host.rules.name),
            });
            let about = Some(self.about_event(event, decider));
            let picked = self.ask_about(io, decider, Question::Replacement, None, choices.collect(), 1, 1, about)?;
            picked.first().copied().unwrap_or(0)
        };
        let (host, r) = possible.remove(chosen);
        let at = self.applying.len();
        self.applying.push((host.obj.id, Arc::clone(&r)));
        let chosen = |event: &Attempt| match &event.what {
            What::Move { to: Zone::Battlefield, how, .. } => (how.chosen.types.clone(), how.chosen.colors),
            _ => (None, None),
        };
        let before = chosen(event);
        let mut outcome = self.apply(io, event, &host, &r, decider)?;
        if chosen(event) != before {
            self.enters_as_chosen(event);
        }
        if outcome.is_none() && !possible.is_empty() {
            outcome = self.replace(io, event)?;
        } else if outcome == Some(Outcome::Updated) {
            // others can still change what it has become
            let mut updated = Attempt { outcome: None, ..event.clone() };
            self.nested += 1;
            if self.guarded && self.nested > MOST_NESTED {
                return Err(Stop::Endless);
            }
            let next = self.replace(io, &mut updated)?;
            self.nested -= 1;
            match next {
                None | Some(Outcome::Updated) => *event = updated,
                other => outcome = other,
            }
        }
        // by where it was put, as what it is known by can have changed
        if self.applying.get(at).is_some_and(|(id, _)| *id == host.obj.id) {
            self.applying.remove(at);
        } else if let Some(i) = self.applying.iter().rposition(|(id, a)| *id == host.obj.id && Arc::ptr_eq(a, &r)) {
            self.applying.remove(i);
        }
        Ok(outcome)
    }

    /// What was chosen for a card can make it something that other effects are about. Java looks at a copy
    /// of it on the battlefield every time: `ReplacementHandler.getReplacementList`.
    fn enters_as_chosen(&mut self, event: &mut Attempt) {
        let (What::Move { how, .. }, Some(card)) = (&event.what, &mut event.card) else { return };
        let rules = self.rules_as_it_arrives(card.obj.id, card.controller, &card.rules, Some(&how.chosen));
        // Words that the choice changes (Swirl the Mists) make its replacements anew, and Java still knows them as
        // the ones that have run: `ReplacementEffect.equals` goes by their id
        let (old, new) = (&card.rules.replacements, &rules.replacements);
        if old.len() == new.len() {
            for (_, a) in self.applying.iter_mut().filter(|(id, _)| *id == card.obj.id) {
                if let Some(i) = old.iter().position(|r| Arc::ptr_eq(r, a)) {
                    *a = Arc::clone(&new[i]);
                }
            }
        }
        let card = Arc::make_mut(card);
        (card.now, card.rules) = (Chars::of(&rules), rules);
    }

    /// The affected player, or who controls the affected card.
    /// Words for what is about to happen, for the one who chooses. A card that player can't see is just "a card".
    pub(crate) fn about_event(&self, event: &Attempt, viewer: PlayerId) -> String {
        let who = |p: PlayerId| if p == viewer { "you".to_owned() } else { self.player(p).name.clone() };
        let whose = |p: PlayerId| if p == viewer { "your".to_owned() } else { format!("{}'s", self.player(p).name) };
        let hidden = |snap: &Snap, zone: Zone| {
            snap.rules.name.is_empty() || matches!(zone, Zone::Library) || (zone == Zone::Hand && snap.owner != viewer)
        };
        let card = |snap: &Snap, zone: Zone| {
            if hidden(snap, zone) { "a card".to_owned() } else { snap.rules.name.clone() }
        };
        let subject = match (event.affected, &event.card) {
            (Target::Player(p), _) => who(p),
            (Target::Card(_), Some(c)) => card(c, c.zone),
            (Target::Card(o), None) => {
                let c = self.card(o.id);
                if c.rules.name.is_empty()
                    || matches!(c.zone, Zone::Library)
                    || (c.zone == Zone::Hand && c.owner != viewer)
                {
                    "a card".to_owned()
                } else {
                    c.rules.name.clone()
                }
            }
            (Target::Ability(_), _) => "an ability".to_owned(),
        };
        // "you would", "Bears would"
        let you = subject == "you";
        let n = event.amount();
        let plural = |n: i32, one: &str, many: &str| if n == 1 { format!("{n} {one}") } else { format!("{n} {many}") };
        match &event.what {
            What::Move { was, from, to, .. } => {
                let name = card(was, *from);
                let owner = whose(was.owner);
                match to {
                    Zone::Battlefield => format!("{name} would enter the battlefield"),
                    Zone::Graveyard if *from == Zone::Battlefield && was.rules.is(rf_cards::CoreType::Creature) => {
                        format!("{name} would die")
                    }
                    Zone::Graveyard => format!("{name} would be put into {owner} graveyard"),
                    Zone::Hand => format!("{name} would be put into {owner} hand"),
                    Zone::Library => format!("{name} would be put into {owner} library"),
                    Zone::Exile => format!("{name} would be exiled"),
                    Zone::Stack => format!("{name} would be put onto the stack"),
                    other => format!("{name} would be moved to the {} zone", format!("{other:?}").to_lowercase()),
                }
            }
            What::Destroy { .. } => format!("{subject} would be destroyed"),
            What::Untap(_) => format!("{subject} would untap"),
            What::Tap(true) => format!("{subject} would attack"),
            What::Tap(false) => format!("{subject} would become tapped"),
            What::Counter => format!("{subject} would be countered"),
            What::Damage(_) => format!("{subject} would be dealt {n} damage"),
            What::Draw if you => "you would draw a card".to_owned(),
            What::Draw => format!("{subject} would draw a card"),
            What::GainLife(_) if you => format!("you would gain {n} life"),
            What::GainLife(_) => format!("{subject} would gain {n} life"),
            What::LoseLife { .. } if you => format!("you would lose {n} life"),
            What::LoseLife { .. } => format!("{subject} would lose {n} life"),
            What::Counters { list, .. } => {
                let counters = list.iter().map(|(k, c)| format!("{c} {k:?}")).collect::<Vec<_>>().join(", ");
                format!("{counters} counters would be put on {subject}")
            }
            What::Tokens(list) => {
                let names = list.iter().map(|(r, _, c)| format!("{c} {}", r.name)).collect::<Vec<_>>().join(", ");
                format!("{names} would be created")
            }
            What::Turn { extra: true } => "an extra turn would begin".to_owned(),
            What::LoseGame(_) if you => "you would lose the game".to_owned(),
            What::LoseGame(_) => format!("{subject} would lose the game"),
            What::WinGame if you => "you would win the game".to_owned(),
            What::WinGame => format!("{subject} would win the game"),
            What::Roll(r) => format!("{subject} would roll {}", plural(r.dice, "die", "dice")),
            What::PlanarRoll { .. } => format!("{subject} would roll the planar die"),
            What::PlanarResult(d) => format!("{subject} would roll {} on the planar die", d.name()),
            What::Planeswalk { .. } => format!("{subject} would planeswalk"),
            What::TurnUp => format!("{subject} would be turned face up"),
            What::Transform => format!("{subject} would transform"),
            What::LoseMana => format!("{subject} would lose mana"),
            What::DeclareBlockers { .. } => format!("blockers would be declared for {subject}"),
            What::CopySpell(..) => format!("{subject} would be copied"),
            _ => format!("this would happen: {}", subject),
        }
    }

    fn decider(&self, event: &Attempt) -> PlayerId {
        match (event.affected, &event.card) {
            (Target::Player(p), _) => p,
            (Target::Card(_), Some(card)) => card.controller,
            (Target::Card(o), None) => self.card(o.id).controller,
            (Target::Ability(a), _) => a.you,
        }
    }

    pub(crate) fn replacers(&self, event: &Attempt, layer: Layer) -> Vec<Replacer> {
        let mut out = Vec::new();
        let wanted = |r: &Replacement| r.layer == layer && r.on.is_about(&event.what);
        let mut look = |host: &dyn Fn() -> Arc<Snap>, list: &[Arc<Replacement>], zone: Zone| {
            for (i, r) in list.iter().enumerate().filter(|(_, r)| wanted(r)) {
                // a card can have the same one several times, from several things that give it
                let nth = list[..i].iter().filter(|a| Arc::ptr_eq(a, r)).count();
                let applying = |host: &Snap| {
                    self.applying.iter().filter(|(id, a)| *id == host.obj.id && Arc::ptr_eq(a, r)).count() > nth
                };
                if r.zones.as_ref().is_some_and(|z| !z.contains(&zone)) {
                    continue;
                }
                let host = host();
                if applying(&host) {
                    continue;
                }
                let ctx = self.replacing(&host, event);
                if self.applies(r, event, &ctx) && self.all_hold(&r.conditions, &ctx) {
                    out.push((host, Arc::clone(r)));
                }
            }
        };
        // a move is judged by the battlefield before everything that moves together with it did
        let batch = self.open_batch.as_ref().filter(|_| matches!(event.what, What::Move { .. }));
        // what enters can be given some by what is there already
        let new = event.card.as_ref().filter(|c| !c.rules.replacements.is_empty()).map(|c| c.obj.id);
        // Hundreds of cards can move together, and few of them have anything to do with it. Only for those that do is
        // it looked up what was there, and as what
        let field = || batch.iter().flat_map(|b| b.field.iter());
        let able: HashSet<CardId> = field().filter(|s| !s.rules.replacements.is_empty()).map(|s| s.obj.id).collect();
        let before: OnceCell<HashMap<CardId, &Arc<Snap>>> = OnceCell::new();
        let before = || before.get_or_init(|| field().map(|s| (s.obj.id, s)).collect());
        // Java: `LastStateBattlefield`, which is what one effect started with
        let started = batch.map(|b| if self.table.moves.is_empty() { &b.there } else { &self.table.there });
        let there: OnceCell<HashSet<Obj>> = OnceCell::new();
        let there = || there.get_or_init(|| started.into_iter().flatten().copied().collect());
        // Java: `Game.forEachCardInGame`, which leaves cards out that are no part of the game
        let outside = matches!(event.affected, Target::Card(o) if self.card(o.id).zone == Zone::Sideboard);
        // while a crowd moves, only the cards that could matter (see `crowd`)
        let mut also: Vec<CardId> = able.iter().copied().chain(new).collect();
        if let Target::Card(o) = event.affected {
            also.push(o.id);
        }
        let ids = self.could_matter(&also).unwrap_or_else(|| (0..self.cards.len()).map(|i| CardId(i as u32)).collect());
        for (id, c) in
            ids.into_iter().map(|id| (id, self.card(id))).filter(|(_, c)| outside || c.zone != Zone::Sideboard)
        {
            let now = !c.rules.replacements.is_empty() || !c.counters.is_empty() || new == Some(id);
            if !now && !able.contains(&id) {
                continue;
            }
            if batch.is_some() {
                if let Some(then) = before().get(&id) {
                    look(&|| Arc::clone(then), &then.rules.replacements, Zone::Battlefield);
                    continue;
                }
                if c.zone == Zone::Battlefield && !there().contains(&self.obj(id)) {
                    continue;
                }
            }
            // destroying only counts if a spell or ability does it
            let by_effect = !matches!(event.what, What::Destroy { .. }) || self.resolving.is_some();
            if c.zone == Zone::Battlefield && by_effect && c.counters(&crate::counters::shield()) > 0 {
                look(&|| self.snap(id), &*crate::counters::SHIELD, Zone::Battlefield);
            }
            let entering = matches!(event.what, What::Move { to: Zone::Battlefield, .. });
            if entering && event.affected == Target::Card(self.obj(id)) {
                // CR 614.12: what counts is what it will be there
                let rules = event.card.as_ref().map_or(&c.rules, |c| &c.rules);
                look(&|| self.snap(id), &rules.replacements, Zone::Battlefield);
            } else if c.zone != Zone::Nowhere {
                look(&|| self.snap(id), &c.rules.replacements, c.zone);
            }
        }
        if let What::Move { was, .. } = &event.what {
            // what the same effect has taken away before still counts
            let gone = self.table.moves.iter().filter(|(from, _, old, _)| {
                *from == Zone::Battlefield
                    && !old.rules.replacements.is_empty()
                    && batch.is_none_or(|_| before().get(&old.obj.id).is_none_or(|s| s.obj != old.obj))
            });
            for (.., then, _) in gone {
                look(&|| Arc::clone(then), &then.rules.replacements, Zone::Battlefield);
            }
            if Target::Card(was.obj) == event.affected {
                look(&|| Arc::clone(was), &self.own_replacements(was), was.zone);
            }
        }
        if matches!(&event.what, What::Move { how, .. } if how.with_spell) {
            for (id, r) in self.exits.iter().filter(|(id, _)| event.affected == Target::Card(self.obj(*id))) {
                look(&|| self.snap(*id), std::slice::from_ref(r), Zone::Stack);
            }
        }
        if let (What::Damage(d), Layer::Other) = (&event.what, layer) {
            self.shields(d, event, &mut out);
        }
        out
    }

    /// Keywords that prevent damage to or by the permanent that has them.
    fn shields(&self, d: &Damage, event: &Attempt, out: &mut Vec<Replacer>) {
        let source = &d.sources[0];
        // a player has no card for that, so the source stands for it
        if let Target::Player(p) = event.affected
            && self.player_guarded_from(p, source, source.controller)
            && !self.applying.iter().any(|(_, a)| Arc::ptr_eq(a, &UNTOUCHABLE))
        {
            out.push((Arc::clone(source), Arc::clone(&UNTOUCHABLE)));
        }
        let hosts = [(self.known(source.obj), true), (event.card.clone(), false)];
        for ((host, by), shield) in hosts.into_iter().zip(&*PREVENTION) {
            let Some(host) = host.filter(|h| self.prevents(h, by, source, d.combat)) else { continue };
            if !self.applying.iter().any(|(id, a)| *id == host.obj.id && Arc::ptr_eq(a, shield)) {
                out.push((host, Arc::clone(shield)));
            }
        }
    }

    /// The context of a replacement effect, which is also that of the filters and amounts in it.
    pub(crate) fn replacing(&self, host: &Arc<Snap>, event: &Attempt) -> Ctx {
        // something that enters already belongs to whoever will control it
        let entering = matches!(event.what, What::Move { to: Zone::Battlefield, .. });
        let itself = event.card.as_ref().filter(|c| entering && c.obj == host.obj);
        let mut ctx = self.ctx_of(Arc::clone(host));
        ctx.you = itself.map_or(host.controller, |c| c.controller);
        ctx.attempt = Some(Box::new(event.clone()));
        ctx
    }

    /// Whether the card in an event that moves it fits a filter. A permanent that leaves the battlefield is what it was
    /// there (CR 700.4: a creature that is put into a graveyard from the battlefield dies), so "if a creature would
    /// die" applies to a Dragon-Kami's Egg, which is the back of a Saga and a creature. Java's
    /// `GameAction.changeZone` turns it to its front before it asks, which makes it a Saga.
    fn leaving_card_matches(
        &self,
        f: &Option<Filter>,
        event: &Attempt,
        was: &Arc<Snap>,
        from: Zone,
        ctx: &Ctx,
        java: &dyn Fn(&Option<Filter>) -> bool,
    ) -> bool {
        let (Some(filter), Some(card)) = (f, &event.card) else { return java(f) };
        let Target::Card(o) = event.affected else { return java(f) };
        let turned = !matches!(self.card(o.id).face, crate::rules::Face::Original | crate::rules::Face::PreparedSpell);
        if from != Zone::Battlefield || !turned {
            return java(f);
        }
        let there = Snap { rules: Arc::clone(&was.rules), now: was.now, ..Snap::clone(card) };
        let right = self.matches(filter, &there, ctx);
        if right != java(f) {
            self.java_mistake(
                "a permanent that leaves the battlefield is turned to its front before replacement effects look at it",
            );
        }
        right
    }

    fn applies(&self, r: &Replacement, event: &Attempt, ctx: &Ctx) -> bool {
        let card = |f: &Option<Filter>| match (f, &event.card) {
            (None, _) => true,
            (Some(f), Some(card)) => self.matches(f, card, ctx),
            (Some(_), None) => false,
        };
        let player = |f: &Option<Filter>| match (f, event.affected) {
            (None, _) => true,
            (Some(f), Target::Player(p)) => self.player_matches(f, p, ctx),
            (Some(_), Target::Card(_) | Target::Ability(_)) => false,
        };
        let has = |zones: &Option<Vec<Zone>>, z: &Zone| zones.as_ref().is_none_or(|l| l.contains(z));
        match (&r.on, &event.what) {
            (
                Occasion::Moved { card: f, was: w, from, to, not_to, fizzled, discarded, cycled, found, by },
                What::Move { was, from: here, to: there, how },
            ) => {
                // nothing that affects others applies while its own card enters
                let itself = event.affected == Target::Card(ctx.source.obj);
                has(from, here)
                    && has(to, there)
                    && not_to.as_ref().is_none_or(|l| !l.contains(there))
                    && self.leaving_card_matches(f, event, was, *here, ctx, &card)
                    && w.as_ref().is_none_or(|f| self.matches(f, was, ctx))
                    && fizzled.is_none_or(|f| how.fizzled == Some(f))
                    && cycled.is_none_or(|c| self.paying.last().is_some_and(|p| p.cycles) == c)
                    && discarded.is_none_or(|d| (how.how == Some(Moved::Discarded)) == d)
                    && (!found || matches!(event.affected, Target::Card(o) if how.found.contains(&o.id)))
                    && by.as_ref().is_none_or(|l| {
                        how.by.is_some_and(|(by, p)| {
                            let allowed = how.thanks_to == Some(ctx.source.obj.id);
                            let fits =
                                |f: &Option<Filter>| f.as_ref().map_or(allowed, |f| self.player_matches(f, p, ctx));
                            l.iter().any(|(b, f)| *b == by && fits(f))
                        })
                    })
                    && (*there != Zone::Battlefield || r.only_for_itself() || !itself)
            }
            (Occasion::Destroyed { card: f, shield }, What::Destroy { regenerate }) => {
                let can_shield = |c: &Arc<Snap>| {
                    *regenerate && !self.cant_regenerate(c) && !(c.rules.is(CoreType::Creature) && c.now.toughness <= 0)
                };
                card(f) && (!shield || event.card.as_ref().is_some_and(can_shield))
            }
            (Occasion::Untapped { card: f, own_step }, What::Untap(step)) => {
                let theirs = |f: &Filter| {
                    let Some(card) = &event.card else { return false };
                    step.is_some_and(|p| self.player_matches(f, p, &Ctx { you: card.controller, ..ctx.clone() }))
                };
                card(f) && own_step.as_ref().is_none_or(theirs)
            }
            (Occasion::Countered { card: f, cause, abilities }, What::Counter) => {
                (*abilities || !matches!(event.affected, Target::Ability(_)))
                    && card(f)
                    && cause.as_ref().is_none_or(|f| self.cause_now().is_some_and(|by| self.spell_matches(f, &by, ctx)))
            }
            (Occasion::Does { what, who, number, to }, What::Do { what: doing, n, to: at, .. }) => {
                let fits = |f: &Filter| match event.affected {
                    Target::Player(p) => self.player_matches(f, p, ctx),
                    _ => event.card.as_ref().is_some_and(|c| self.matches(f, c, ctx)),
                };
                what == doing
                    && who.as_ref().is_none_or(fits)
                    && number.as_ref().is_none_or(|(cmp, to)| cmp.test(*n, self.amount(to, ctx, &[])))
                    && to.as_ref().is_none_or(|f| at.is_some_and(|t| self.target_matches(f, t, ctx)))
            }
            (
                Occasion::LosesCounters { card: f, kind, damage, left },
                What::LoseCounters { kind: k, damage: d, left: n },
            ) => {
                card(f)
                    && kind.as_ref().is_none_or(|kind| kind == k)
                    && damage.is_none_or(|is| is == *d)
                    && left.as_ref().is_none_or(|(cmp, to)| cmp.test(*n, self.amount(to, ctx, &[])))
            }
            (Occasion::Damaged { source, target, combat, amount, to, cause, like_source }, What::Damage(d)) => {
                let is = |f: &Filter, ctx: &Ctx| match (event.affected, &event.card) {
                    (Target::Player(p), _) => self.player_matches(f, p, ctx),
                    (_, Some(card)) => self.matches(f, card, ctx),
                    _ => false,
                };
                d.amount > 0
                    && (to.is_none()
                        || !self.no_redirection
                            && event.card.as_ref().is_none_or(|c| !c.now.kws.has(crate::rules::Kw::NotRedirected)))
                    && cause.as_ref().is_none_or(|(f, is_source)| {
                        let by = if d.combat { None } else { self.cause_now() };
                        by.is_some_and(|by| {
                            self.spell_matches(f, &by, ctx) && (!is_source || by.source.obj.id == d.sources[0].obj.id)
                        })
                    })
                    && like_source.as_ref().is_none_or(|f| is(f, &self.ctx_of(Arc::clone(&d.sources[0]))))
                    && combat.is_none_or(|c| c == d.combat)
                    && source.as_ref().is_none_or(|f| self.matches(f, &d.sources[0], ctx))
                    && target.as_ref().is_none_or(|f| is(f, ctx))
                    && amount.as_ref().is_none_or(|(cmp, n)| cmp.test(d.amount, self.amount(n, ctx, &[])))
                    && to.as_ref().is_none_or(|to| self.defined(to, ctx, &[]).iter().all(|t| can_take(self, *t)))
            }
            (Occasion::Draws { cause: Some(f), .. }, What::Draw)
                if !self.cause_now().is_some_and(|by| self.spell_matches(f, &by, ctx)) =>
            {
                false
            }
            (Occasion::Draws { player: f, not_first, first_extra, .. }, What::Draw) => {
                let Target::Player(p) = event.affected else { return false };
                let own = self.phase == Phase::Draw && self.active == p;
                let first = own && self.player(p).drawn_in_step == 0;
                // Java: `ReplaceDraw.canReplace`, which wants one in the player's own draw step
                let extra = || self.player(p).drawn_extra == i32::from(own);
                player(f) && !(*not_first && first) && (!first_extra || extra())
            }
            (Occasion::GainsLife { player: f, by_itself }, What::GainLife(n)) => {
                let own = || self.cause_now().is_some_and(|by| event.affected == Target::Player(by.item.ctx.you));
                *n > 0 && player(f) && (!by_itself || own())
            }
            (Occasion::CopiesSpell { player: f, spell }, What::CopySpell(n, what)) => {
                *n > 0 && player(f) && spell.as_ref().is_none_or(|f| self.spell_matches(f, what, ctx))
            }
            (Occasion::LosesLife { player: f, damage, result }, What::LoseLife { amount, damage: is }) => {
                let Target::Player(p) = event.affected else { return false };
                *amount > 0
                    && player(f)
                    && damage.is_none_or(|d| d == *is)
                    && result.is_none_or(|(cmp, n)| cmp.test(self.player(p).life - amount, n))
            }
            (Occasion::CountersPut { on_card, on_player, on, cause, kind, by, effect }, what) => {
                let (who, list) = match what {
                    What::Counters { effect: false, .. } if *effect => return false,
                    What::Counters { by, list, .. } => (*by, list),
                    // counters a permanent enters with count too, but not for what enters with it
                    What::Move { to: Zone::Battlefield, how, .. } if event.affected != Target::Card(ctx.source.obj) => {
                        (event.card.as_ref().map_or(ctx.you, |c| c.controller), &how.counters)
                    }
                    _ => return false,
                };
                let either = |f: &Filter| match (event.affected, &event.card) {
                    (Target::Player(p), _) => self.player_matches(f, p, ctx),
                    (_, Some(card)) => self.matches(f, card, ctx),
                    _ => false,
                };
                let by_cause = |f: &crate::watched::SpellFilter| {
                    let item =
                        self.resolving_item.as_ref().filter(|_| !matches!(what, What::Counters { effect: false, .. }));
                    item.is_some_and(|i| {
                        self.spell_matches(f, &crate::watched::Spell::of(i, Arc::clone(&i.ctx.source)), ctx)
                    })
                };
                card(on_card)
                    && player(on_player)
                    && on.as_ref().is_none_or(either)
                    && cause.as_ref().is_none_or(by_cause)
                    && by.as_ref().is_none_or(|f| self.player_matches(f, who, ctx))
                    && list.iter().any(|(k, n)| *n > 0 && kind.as_ref().is_none_or(|kind| kind == k))
            }
            (Occasion::TokensMade { player: f, token }, What::Tokens(list)) => {
                player(f) && list.iter().any(|(rules, p, n)| *n > 0 && self.token_fits(token, rules, *p, ctx))
            }
            (Occasion::PhaseBegins { player: f, phases }, What::Phase(phase)) => player(f) && phases.contains(phase),
            (Occasion::TurnBegins { player: f, extra }, What::Turn { extra: is }) => {
                player(f) && extra.is_none_or(|e| e == *is)
            }
            (Occasion::LosesGame { player: f, why }, What::LoseGame(loss)) => {
                player(f) && why.is_none_or(|w| w == *loss)
            }
            (Occasion::WinsGame { player: f }, What::WinGame) => player(f),
            (Occasion::Rolls { player: f, sides }, What::Roll(r)) => player(f) && sides.is_none_or(|n| n == r.sides),
            (Occasion::PlanarRolls { player: f }, What::PlanarRoll { .. }) => player(f),
            (Occasion::PlanarResult { roll }, What::PlanarResult(d)) => roll.is_none_or(|r| r == *d),
            (Occasion::Planeswalks { player: f, die }, What::Planeswalk { die: by_die }) => {
                player(f) && (!die || *by_die)
            }
            (Occasion::Assembles { player: f, by }, What::Assemble(who)) => {
                let fits = |f: &Filter| who.as_ref().is_some_and(|s| self.matches(f, s, ctx));
                player(f) && by.as_ref().is_none_or(fits)
            }
            (Occasion::TurnsUp { card: f }, What::TurnUp) => card(f),
            (Occasion::AssignsDamage { card: f }, What::AssignDamage)
            | (Occasion::TakesDamage { card: f }, What::TakeDamage) => card(f),
            (Occasion::Taps { card: f, attacker }, What::Tap(attacks)) => {
                card(f) && attacker.is_none_or(|a| a == *attacks)
            }
            (Occasion::Transforms { card: f }, What::Transform) => card(f),
            (
                Occasion::ManaMade { card: f, player: to, by: who, amount, any_ability },
                What::Mana { made, player: p, by, tapped, .. },
            ) => {
                let fits = |f: &Option<Filter>, p| f.as_ref().is_none_or(|f| self.player_matches(f, p, ctx));
                let n = made.len() as i32;
                (*tapped || *any_ability)
                    && card(f)
                    && fits(to, *p)
                    && fits(who, *by)
                    && amount.as_ref().is_none_or(|(cmp, to)| cmp.test(n, self.amount(to, ctx, &[])))
            }
            (Occasion::ManaLost { player: f }, What::LoseMana) => player(f),
            (Occasion::DeclaresBlockers { player: f }, What::DeclareBlockers { .. }) => player(f),
            _ => false,
        }
    }

    /// Whether a token that does not exist yet matches.
    pub(crate) fn token_fits(&self, f: &Option<Filter>, rules: &Arc<CardRules>, p: PlayerId, ctx: &Ctx) -> bool {
        f.as_ref().is_none_or(|f| self.matches(f, &Snap::imagined(rules, p), ctx))
    }

    /// Java: `executeReplacement`.
    pub(crate) fn apply(
        &mut self,
        io: Io<'_, '_>,
        event: &mut Attempt,
        host: &Arc<Snap>,
        r: &Arc<Replacement>,
        decider: PlayerId,
    ) -> Result<Option<Outcome>, Stop> {
        let ctx = self.replacing(host, event);
        if let Some(who) = &r.optional {
            let who = match who {
                Defined::You => ctx.you,
                _ => decider,
            };
            let question = Question::May(r.text.replace("CARDNAME", &host.rules.name));
            if !self.ask_yes(io, who, question, Some(host.obj.id))? {
                return Ok(None);
            }
        }
        if r.prevents
            && let What::Damage(d) = &mut event.what
            && !d.preventable
        {
            d.prevented = if r.always { d.amount } else { 0 };
            return Ok(None);
        }
        crate::seen::worked(&**r);
        // that a land enters tapped is there to see
        if !r.text.contains("enters tapped") {
            self.note(Kind::Other, |s| s.card(host.obj.id).verb("applies").ability(host.obj.id, &r.text));
        }
        let Some(effect) = &r.effect else { return Ok(Some(r.outcome)) };
        let mut ctx = Ctx { before_event: true, ..ctx };
        if let Some(cost) = &r.cost {
            if cost.asks_x() {
                (ctx.x, ctx.x_is_own) = (self.choose_x(io, ctx.you, cost, Of::Effect, &ctx)?, true);
            }
            let own = ctx.clone();
            let bill = Bill { ctx: &own, payer: ctx.you, of: Of::Effect, steps: Some(&[]) };
            let Some(receipt) = self.pay(io, cost, &bill, None)? else { return Ok(Some(r.outcome)) };
            ctx.paid = receipt.cards;
        }
        let ctx = self.run_now(io, effect, ctx)?;
        if let Some(after) = ctx.attempt {
            *event = *after;
        }
        Ok(Some(event.outcome.unwrap_or(r.outcome)))
    }
}

impl Occasion {
    /// Whether this kind of event could be replaced. Only there to rule out most of them quickly.
    fn is_about(&self, what: &What) -> bool {
        matches!(
            (self, what),
            (Self::Moved { .. }, What::Move { .. })
                | (Self::Destroyed { .. }, What::Destroy { .. })
                | (Self::Untapped { .. }, What::Untap(_))
                | (Self::Countered { .. }, What::Counter)
                | (Self::Damaged { .. }, What::Damage(_))
                | (Self::Draws { .. }, What::Draw)
                | (Self::GainsLife { .. }, What::GainLife(_))
                | (Self::LosesLife { .. }, What::LoseLife { .. })
                | (Self::CopiesSpell { .. }, What::CopySpell(..))
                | (Self::CountersPut { .. }, What::Counters { .. } | What::Move { to: Zone::Battlefield, .. })
                | (Self::TokensMade { .. }, What::Tokens(_))
                | (Self::PhaseBegins { .. }, What::Phase(_))
                | (Self::TurnBegins { .. }, What::Turn { .. })
                | (Self::LosesGame { .. }, What::LoseGame(_))
                | (Self::WinsGame { .. }, What::WinGame)
                | (Self::Assembles { .. }, What::Assemble(_))
                | (Self::Rolls { .. }, What::Roll(_))
                | (Self::PlanarRolls { .. }, What::PlanarRoll { .. })
                | (Self::PlanarResult { .. }, What::PlanarResult(_))
                | (Self::Planeswalks { .. }, What::Planeswalk { .. })
                | (Self::TurnsUp { .. }, What::TurnUp)
                | (Self::Transforms { .. }, What::Transform)
                | (Self::ManaMade { .. }, What::Mana { .. })
                | (Self::ManaLost { .. }, What::LoseMana)
                | (Self::LosesCounters { .. }, What::LoseCounters { .. })
                | (Self::DeclaresBlockers { .. }, What::DeclareBlockers { .. })
                | (Self::AssignsDamage { .. }, What::AssignDamage)
                | (Self::TakesDamage { .. }, What::TakeDamage)
                | (Self::Taps { .. }, What::Tap(_))
        ) || matches!((self, what), (Self::Does { what: a, .. }, What::Do { what: b, .. }) if a == b)
    }
}

impl Lower<'_> {
    /// `K:ETBReplacement:LAYER:EFFECT:HOW:ZONE:VALID`. Java: `CardFactoryUtil.createETBReplacement`.
    pub(crate) fn enters_as(
        self,
        layer: &str,
        name: &str,
        how: Option<&str>,
        zone: Option<&str>,
        valid: Option<&str>,
    ) -> Lowered<Replacement> {
        let valid = valid.unwrap_or("Card.Self");
        let cx = Self {
            replacing: Some(ReplacementType::Moved),
            replaces_self: valid.starts_with("Card.Self"),
            trigger: None,
            ..self
        };
        let layer = match layer {
            "Copy" => Layer::Copy,
            "Other" => Layer::Other,
            _ => return Err(format!("keyword line ETBReplacement:{layer}")),
        };
        let effect = cx.sub(name)?;
        if effect.chain().any(|e| e.target.is_some()) {
            return Err("replacement Moved with targets".to_owned());
        }
        let text = match self.description(name) {
            said if said == name => format!("{}: as it enters", self.face.name),
            said => said,
        };
        Ok(Replacement {
            optional: how.is_some_and(|h| h.contains("Optional")).then_some(Defined::Players),
            zones: zone.filter(|z| !z.is_empty()).map(any_zones).transpose()?,
            layer,
            ..Replacement::entering(cx.filter(valid)?, effect, Vec::new(), text)
        })
    }

    /// `ValidCause` of a move, as far as [`Arrival::by`] knows it.
    fn moved_by(self, text: &str, r: &Reader<'_>) -> Lowered<Vec<(By, Option<Filter>)>> {
        let discarded = r.get("Discard").is_some() && r.get("EffectOnly").is_some();
        let cause = |text: &str| {
            let (how, who) = match text {
                "SpellAbility.OppCtrl" if discarded => (By::Effect, "Opponent"),
                "LandAbility.YouCtrl" => (By::Land, "You"),
                "LandAbility.OppCtrl" => (By::Land, "Opponent"),
                "Spell.wasCast+Permanent+CastSa Spell.OppCtrl" => (By::Cast, "Opponent"),
                "LandAbility.MayPlaySource" => return Ok(vec![(By::Land, None)]),
                "SpellAbility.MayPlaySource" => return Ok(vec![(By::Land, None), (By::Cast, None)]),
                _ => return Err(format!("value Moved ValidCause$ {text}")),
            };
            Ok(vec![(how, Some(self.filter(who)?))])
        };
        Ok(text.split(',').map(cause).collect::<Lowered<Vec<_>>>()?.concat())
    }

    /// An `R:` line, or an SVar like it.
    pub(crate) fn replacement(self, script: &Script) -> Lowered<Replacement> {
        use ReplacementType as T;
        let replaces_self =
            script.params.get("ValidCard").is_some_and(|f| !f.contains(',') && f.starts_with("Card.Self"));
        let cx = Self { replacing: Some(script.event), replaces_self, trigger: None, ..self };
        let r = Reader::new(script.event.name(), &script.params);
        r.get("Event");
        let filter = |key: &str| r.get(key).map(|f| cx.filter(f)).transpose();
        let zones = |key: &str| r.get(key).map(any_zones).transpose();
        let only = |key: &str| r.get(key).map(|v| v.eq_ignore_ascii_case("True"));
        let compare = |key: &str| r.get(key).map(|t| cx.compare(t)).transpose();
        let mut layer = Layer::Other;
        let on = match script.event {
            T::Moved => Occasion::Moved {
                card: filter("ValidCard")?,
                was: filter("ValidLKI")?,
                from: zones("Origin")?,
                to: zones("Destination")?,
                not_to: zones("ExcludeDestination")?,
                fizzled: only("Fizzle"),
                discarded: only("Discard"),
                cycled: only("Cycling"),
                found: r.flag("FoundSearchingLibrary")?,
                by: match r.get("ValidCause") {
                    Some(f) => Some(cx.moved_by(f, &r)?),
                    // a spell or ability says so, and it is no cost
                    None if r.peek("Discard").is_some() && r.flag("EffectOnly")? => {
                        let anyone = Filter(vec![crate::lower::alternative(crate::rules::Base::Player)]);
                        Some(vec![(By::Effect, Some(anyone))])
                    }
                    None => None,
                },
            },
            T::Destroy => Occasion::Destroyed { card: filter("ValidCard")?, shield: r.flag("Regeneration")? },
            T::Untap => {
                Occasion::Untapped { card: filter("ValidCard")?, own_step: filter("ValidStepTurnToController")? }
            }
            T::Counter => {
                let cause = r.get("ValidCause").map(|f| cx.spell_filter(f)).transpose()?;
                Occasion::Countered {
                    card: both(filter("ValidCard")?, spell_filter(cx, r.get("ValidSA"))?)?,
                    abilities: r.get("ValidSA") == Some("Spell,Activated,Triggered"),
                    cause,
                }
            }
            T::DamageDone => Occasion::Damaged {
                source: filter("ValidSource")?,
                target: filter("ValidTarget")?,
                combat: only("IsCombat"),
                amount: compare("DamageAmount")?,
                to: r.get("DamageTarget").map(|d| cx.defined(d)).transpose()?,
                cause: match r.get("ValidCause") {
                    None => None,
                    Some(f) => Some((cx.spell_filter(f)?, r.get("CauseIsSource").is_some())),
                },
                like_source: filter("RelativeToSource")?,
            },
            T::Draw => Occasion::Draws {
                player: filter("ValidPlayer")?,
                not_first: r.flag("NotFirstCardInDrawStep")?,
                first_extra: r.flag("FirstExtraCardDrawnThisTurn")?,
                cause: r.get("ValidCause").map(|f| cx.spell_filter(f)).transpose()?,
            },
            T::GainLife => Occasion::GainsLife {
                player: filter("ValidPlayer")?,
                by_itself: match (r.get("ValidSource"), r.flag("SourceController")?) {
                    (None, false) => false,
                    (Some("SpellAbility"), true) => true,
                    (f, _) => return Err(r.bad("ValidSource", f.unwrap_or_default())),
                },
            },
            T::CopySpell => Occasion::CopiesSpell {
                player: filter("ValidPlayer")?,
                spell: r.get("ValidSpell").map(|f| cx.spell_filter(f)).transpose()?,
            },
            T::LifeReduced => Occasion::LosesLife {
                player: filter("ValidPlayer")?,
                damage: only("IsDamage"),
                result: match compare("Result")? {
                    None => None,
                    Some((cmp, Amount::Fixed(n))) => Some((cmp, n)),
                    Some(_) => return Err("value LifeReduced Result".to_owned()),
                },
            },
            T::AddCounter => Occasion::CountersPut {
                on_card: filter("ValidCard")?,
                on_player: filter("ValidPlayer")?,
                on: filter("ValidObject")?,
                cause: r.get("ValidCause").map(|f| cx.spell_filter(f)).transpose()?,
                kind: r.get("ValidCounterType").map(any_counter_kind).transpose()?,
                by: filter("ValidSource")?,
                effect: r.flag("EffectOnly")?,
            },
            T::CreateToken => {
                // only effects can
                r.flag("EffectOnly")?;
                Occasion::TokensMade { player: filter("ValidPlayer")?, token: filter("ValidToken")? }
            }
            T::BeginPhase => {
                layer = Layer::Control;
                let phases = phases(r.need("Phase")?)?;
                Occasion::PhaseBegins { player: filter("ValidPlayer")?, phases }
            }
            T::BeginTurn => Occasion::TurnBegins { player: filter("ValidPlayer")?, extra: only("ExtraTurn") },
            // `ValidSA` is mana abilities with {T} in their cost by default
            T::ProduceMana => {
                let any_ability = match r.get("ValidSA") {
                    None => false,
                    // a spell or an ability that its controller controls
                    Some("SpellAbility.YouCtrl") if r.peek("ValidActivator").is_none() => true,
                    Some(sa) => return Err(r.bad("ValidSA", sa)),
                };
                Occasion::ManaMade {
                    card: filter("ValidCard")?,
                    player: filter("ValidPlayer")?,
                    by: if any_ability { Some(cx.filter("You")?) } else { filter("ValidActivator")? },
                    amount: compare("ManaAmount")?,
                    any_ability,
                }
            }
            T::LoseMana => Occasion::ManaLost { player: filter("ValidPlayer")? },
            T::DeclareBlocker => Occasion::DeclaresBlockers { player: filter("ValidPlayer")? },
            T::TurnFaceUp => Occasion::TurnsUp { card: filter("ValidCard")? },
            T::AssignDealDamage => Occasion::AssignsDamage { card: filter("ValidCard")? },
            T::DealtDamage => Occasion::TakesDamage { card: filter("ValidCard")? },
            T::Tap => Occasion::Taps { card: filter("ValidCard")?, attacker: only("Attacker") },
            T::Transform => Occasion::Transforms { card: filter("ValidCard")? },
            T::RollDice => Occasion::Rolls {
                player: filter("ValidPlayer")?,
                sides: r.get("ValidSides").map(|n| n.parse().map_err(|_| r.bad("ValidSides", n))).transpose()?,
            },
            T::RollPlanarDice => Occasion::PlanarRolls { player: filter("ValidPlayer")? },
            T::PlanarDiceResult => Occasion::PlanarResult {
                roll: match r.get("ValidRoll") {
                    None => None,
                    Some(name) => {
                        Some(crate::planechase::PlanarDie::named(name).ok_or_else(|| r.bad("ValidRoll", name))?)
                    }
                },
            },
            T::Planeswalk => Occasion::Planeswalks {
                player: filter("ValidPlayer")?,
                die: match r.get("ValidCause") {
                    None => false,
                    Some("PlanarDie") => true,
                    Some(cause) => return Err(r.bad("ValidCause", cause)),
                },
            },
            T::AssembleContraption => Occasion::Assembles { player: filter("ValidPlayer")?, by: filter("ValidCause")? },
            T::GameWin => Occasion::WinsGame { player: filter("ValidPlayer")? },
            T::GameLoss => Occasion::LosesGame {
                player: filter("ValidPlayer")?,
                why: match r.get("ValidLoseReason") {
                    None => None,
                    Some("LifeReachedZero") => Some(Loss::NoLife),
                    Some("Milled") => Some(Loss::NoCards),
                    Some(v) => return Err(r.bad("ValidLoseReason", v)),
                },
            },
            T::RemoveCounter => Occasion::LosesCounters {
                card: filter("ValidCard")?,
                kind: r.get("ValidCounterType").map(any_counter_kind).transpose()?,
                damage: only("IsDamage"),
                left: compare("Result")?,
            },
            e => {
                let what = match e {
                    T::DrawCards => Doing::DrawCards,
                    T::Mill => Doing::Mill,
                    T::Scry => Doing::Scry,
                    T::Proliferate => Doing::Proliferate,
                    T::PayLife => Doing::PayLife,
                    T::Learn => Doing::Learn,
                    T::Cascade => Doing::Cascade,
                    T::Explore => Doing::Explore,
                    T::Connive => Doing::Connive,
                    T::Attached => Doing::Attach,
                    e => return Err(format!("replacement {e}")),
                };
                let who = match what {
                    Doing::Explore => "ValidExplorer",
                    Doing::Connive | Doing::Attach => "ValidCard",
                    _ => "ValidPlayer",
                };
                let number = if what == Doing::PayLife { "Amount" } else { "Number" };
                Occasion::Does { what, who: filter(who)?, number: compare(number)?, to: filter("ValidTarget")? }
            }
        };
        if let Some(name) = r.get("Layer") {
            layer = match name {
                "CantHappen" => Layer::CantHappen,
                "Control" => Layer::Control,
                "Copy" => Layer::Copy,
                "Transform" => Layer::Transform,
                "Other" => Layer::Other,
                _ => return Err(r.bad("Layer", name)),
            };
        }
        let (effect, cost) = match r.get("ReplaceWith") {
            None => (None, None),
            Some(name) => {
                let (effect, cost) = cx.executed(name)?;
                (Some(effect), cost)
            }
        };
        if cost.as_ref().is_some_and(|c| !c.mandatory) {
            return Err(format!("replacement {} with a cost", script.event));
        }
        let mana = effect.as_ref().is_some_and(|e| {
            e.next.is_none() && matches!(&e.op, crate::rules::Op::Act(a) if a.mana_change().is_some())
        });
        if matches!(script.event, T::ProduceMana | T::LoseMana) && (!mana || layer != Layer::Other) {
            return Err(format!("replacement {} with another effect", script.event));
        }
        if effect.as_ref().is_some_and(|e| e.chain().any(|e| e.target.is_some())) {
            return Err(format!("replacement {} with targets", script.event));
        }
        let optional = match (r.flag("Optional")?, r.get("OptionalDecider")) {
            (false, None) => None,
            (true, None) => Some(Defined::Players),
            (true, Some("You")) => Some(Defined::You),
            (_, d) => return Err(format!("value {} OptionalDecider$ {}", script.event, d.unwrap_or_default())),
        };
        let first = r.get("ReplaceWith").and_then(|name| self.api_of(name));
        let damage = script.event == T::DamageDone;
        let split = match first {
            Some(ApiType::ReplaceDamage) if damage => Split::Prevention,
            Some(ApiType::ReplaceSplitDamage) if damage => Split::Damage,
            _ => Split::Neither,
        };
        let prevent = r.flag("Prevent")?;
        let changes = matches!(first, Some(ApiType::ReplaceEffect | ApiType::ReplaceToken));
        let outcome = match r.get("ReplacementResult") {
            Some("Updated") => Outcome::Updated,
            Some("Replaced") => Outcome::Replaced,
            Some(v) => return Err(r.bad("ReplacementResult", v)),
            None if prevent => Outcome::Prevented,
            None if r.flag("Skip")? => Outcome::Skipped,
            None if changes => Outcome::Updated,
            None => Outcome::Replaced,
        };
        // what changes the damage does so at once, the rest waits
        let (now, after) = match effect {
            Some(e) if damage && (changes || split != Split::Neither) => {
                (Some(Arc::new(Effect { next: None, ..Effect::clone(&e) })), e.next.clone())
            }
            Some(e) if damage => (None, Some(e)),
            e => (e, None),
        };
        let shield = match (r.get("PreventionEffect"), split) {
            (Some("NextN"), _) | (_, Split::Damage) => now.as_ref().and_then(|e| crate::effects::shield_of(&e.op)),
            _ => None,
        };
        let divides = now.as_ref().is_some_and(|e| matches!(&e.op, crate::rules::Op::Act(a) if a.divides_shield()));
        let replacement = Replacement {
            on,
            divides,
            after,
            per_source: r.get("ExecuteMode") == Some("PerSource"),
            per_target: r.get("ExecuteMode") == Some("PerTarget"),
            prevents: prevent || r.get("PreventionEffect").is_some(),
            always: r.get("AlwaysReplace").is_some(),
            shield,
            split,
            layer,
            zones: zones("ActiveZones")?,
            conditions: {
                let mut conditions = cx.conditions(&r, "")?;
                if let Some(yours) = only("PlayerTurn") {
                    conditions.push(crate::lower::your_turn(yours));
                }
                if let Some(phases) = r.get("ActivePhases") {
                    conditions.push(crate::lower::during(phases)?);
                }
                conditions
            },
            optional,
            effect: now,
            cost,
            outcome,
            text: r.get("Description").unwrap_or_default().to_owned(),
        };
        r.finish()?;
        Ok(replacement)
    }
}

/// Cards that match both, for parameters that only differ in how they name things.
fn both(a: Option<Filter>, b: Option<Filter>) -> Lowered<Option<Filter>> {
    match (a, b) {
        (Some(_), Some(_)) => Err("param Counter ValidCard and ValidSA".to_owned()),
        (a, b) => Ok(a.or(b)),
    }
}

/// Filters of spells, as filters of the cards they are.
fn spell_filter(l: Lower<'_>, text: Option<&str>) -> Lowered<Option<Filter>> {
    match text {
        // everything that can be countered is a spell so far
        None | Some("Spell" | "Spell,Activated,Triggered") => Ok(None),
        Some(text) if text.split(',').all(|f| f.starts_with("Spell.")) => Ok(Some(l.filter(text)?)),
        Some(text) => Err(format!("value Counter ValidSA$ {text}")),
    }
}
