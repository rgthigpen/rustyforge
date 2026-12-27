//! Events that are described by the objects they are about, and what triggers ask of them.
//!
//! Java gives every event a map of objects, its `runParams`, and every trigger a set of `Valid...`
//! parameters to check them with. The same happens here: [`Cause::objects`] is that map, and a
//! [`Test`] is one such parameter. What a test leaves out is also left out of what the ability later
//! refers to as `Triggered...`.

use std::sync::Arc;

use rf_cards::TriggerType;
use rf_cards::mana::ManaSymbol;

use crate::effects::stickers::{StickerKind, sticker_kind};
use crate::events::Happened;
use crate::lower::{Lower, Lowered, Reader, counter_kind, zone};
use crate::rules::{Amount, Cmp, CounterKind, Defined, Effect, Event, Filter, Op, Tag, Zone};
use crate::state::{Cause, Ctx, Game, Paid, PendingTrigger, PlayerId, Root, Snap, StackItem, Step, Target};

/// What an object is to an event. Java: `AbilityKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// The battlefield before a player lost. Java: `AbilityKey.LastStateBattlefield`.
    LastField,
    Activator,
    /// What let a land be played. No script can refer to it.
    Allowing,
    /// What somebody gained life from.
    LifeFrom,
    Card,
    Cards,
    /// The cards that chaos ensues for, if it is not for all.
    Affected,
    /// What did it, where that is a spell or ability.
    Cause,
    /// Who controls what destroyed something.
    Causer,
    Championed,
    Fighter,
    Fighters,
    /// Players who do it for the first time this turn.
    FirstTimers,
    Player,
    Source,
    Sources,
    SourceSA,
    Target,
    Targets,
    Attacked,
    AttackedTarget,
    /// The spells cast this turn until then, with the one that triggers.
    CurrentCastSpells,
    Attacker,
    Attackers,
    AttackingPlayer,
    OtherAttackers,
    Blocker,
    Blockers,
    Defender,
    Defenders,
    DefendingPlayer,
    Object,
    Objects,
    SpellAbility,
}

impl Key {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "Activator" => Self::Activator,
            "Card" => Self::Card,
            "Cards" => Self::Cards,
            "Cause" => Self::Cause,
            "Causer" => Self::Causer,
            "Championed" => Self::Championed,
            "Fighter" => Self::Fighter,
            "Fighters" => Self::Fighters,
            "Player" => Self::Player,
            "Source" => Self::Source,
            "Sources" => Self::Sources,
            "SourceSA" => Self::SourceSA,
            "SpellAbility" => Self::SpellAbility,
            "Target" => Self::Target,
            "Targets" => Self::Targets,
            "AttackedTarget" => Self::AttackedTarget,
            "CurrentCastSpells" => Self::CurrentCastSpells,
            "Attacker" => Self::Attacker,
            "Attackers" => Self::Attackers,
            "AttackingPlayer" => Self::AttackingPlayer,
            "Blocker" => Self::Blocker,
            "Blockers" => Self::Blockers,
            "Defender" => Self::Defender,
            "Defenders" => Self::Defenders,
            "DefendingPlayer" => Self::DefendingPlayer,
            "Object" => Self::Object,
            "Objects" => Self::Objects,
            _ => return None,
        })
    }

    /// Whether Java keeps a list under this key.
    fn is_list(self) -> bool {
        matches!(
            self,
            Self::Cards
                | Self::Affected
                | Self::LastField
                | Self::Fighters
                | Self::Sources
                | Self::Targets
                | Self::Attackers
                | Self::OtherAttackers
                | Self::Blockers
                | Self::Defenders
                | Self::Objects
                | Self::AttackedTarget
        )
    }
}

#[derive(Clone, Debug)]
pub enum Thing {
    Card(Arc<Snap>),
    Player(PlayerId),
    Spell(Arc<Spell>),
}

/// A spell or ability as triggers see it.
#[derive(Clone, Debug)]
pub struct Spell {
    pub source: Arc<Snap>,
    pub you: PlayerId,
    pub kind: SpellKind,
    pub targets: Vec<Target>,
    pub item: Arc<StackItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpellKind {
    Spell,
    Activated,
    Triggered,
}

/// `Spell.OppCtrl`, `Ability`, `Activated.YouCtrl`. Any alternative may match.
#[derive(Clone, Debug, PartialEq)]
pub struct SpellFilter(Vec<(SpellBase, Vec<(bool, SpellProp)>)>);

impl SpellFilter {
    pub(crate) fn aimed_at(f: Filter) -> Self {
        Self(vec![(SpellBase::Any, vec![(false, SpellProp::AimedAt(f))])])
    }

    pub(crate) fn with_one_target() -> Self {
        Self(vec![(SpellBase::Any, vec![(false, SpellProp::NumTargets(Cmp::Eq, 1))])])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpellBase {
    Any,
    Kind(SpellKind),
    Ability,
    Instant,
    Sorcery,
}

impl SpellFilter {
    /// Whether the card of a spell that matches would do so as well, as a card. Java: `Card.isValid`, where only
    /// instants, sorceries and Auras are a "Spell", and nothing is known about targets.
    pub(crate) fn takes_card(&self, card: &Snap) -> bool {
        let is = |t| card.rules.is(t);
        let (instant, sorcery) = (is(rf_cards::CoreType::Instant), is(rf_cards::CoreType::Sorcery));
        self.0.iter().any(|(base, props)| {
            let kind = match base {
                SpellBase::Kind(SpellKind::Spell) => instant || sorcery || card.rules.types.has_subtype("Aura"),
                SpellBase::Instant => instant,
                SpellBase::Sorcery => sorcery,
                _ => false,
            };
            let known =
                |p: &SpellProp| matches!(p, SpellProp::YouControl | SpellProp::TheyControl | SpellProp::Source(_));
            kind && props.iter().all(|(_, p)| known(p))
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
enum SpellProp {
    YouControl,
    TheyControl,
    SingleTarget,
    /// One of its targets is one of these.
    Targeting(Defined),
    /// One of its targets is like this.
    AimedAt(Filter),
    Loyalty,
    ManaAbility,
    /// How much mana was spent on it.
    ManaSpent(Cmp, Amount),
    /// One of these players has paid for some of it.
    ManaSpentBy(Filter),
    /// That much of it was made by such cards.
    ManaFrom(Filter, Amount),
    TapCost,
    /// The last chapter ability of a Saga.
    LastChapter,
    Kicked,
    /// Can only be activated once.
    Exhaust,
    PowerUp,
    Modular,
    Craft,
    /// At least so many counters were removed to pay for it, or however many the script says.
    CountersPaid(Cmp, i32),
    /// Not the one that is resolving.
    Other,
    /// Activated by a keyword such as equip.
    Tag(Tag),
    Boast,
    /// The first thing it does is one of several.
    Modal,
    SacrificedToPay,
    NumTargets(Cmp, i32),
    /// Asked of the card it comes from.
    Source(Filter),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    /// A spell did it, and no ability.
    BySpell,
    FirstTime,
    Valiant,
    /// Every attacker attacks on its own.
    Won,
    /// The die was rolled to visit Attractions.
    Visiting,
    /// Cumulative upkeep.
    Paid,
    /// Nobody chose the cards, the targets or the modes.
    Random,
    /// Sacrificed for a spell with emerge, or tapped for teamwork.
    Helping,
    /// It was the library of whoever searched it.
    /// Or: the ability belongs to what made it trigger.
    Own,
    /// Some of the cards went to the bottom of the library.
    ToBottom,
    /// A land was played, which is no effect.
    LandPlay,
    /// A spell reached the graveyard after it did what it does, or without a legal target.
    Resolved,
    Fizzled,
    /// It is tapped because it attacks.
    Attacks,
    /// Chaos ensued because an effect ran the chaos abilities of cards, which asks who ran it about each when it
    /// resolves. Java: `RunChaosEffect`.
    Asked,
}

/// What a trigger can ask about a die.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Die {
    pub sides: i32,
    /// What it showed, before anything was added.
    pub natural: i32,
    /// How many its roller has rolled this turn, with this one.
    pub number: i32,
    /// The highest result, if this is about several dice.
    pub highest: i32,
}

/// A result of a die that a trigger waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Number(Cmp, i32),
    Highest,
}

/// What a trigger asks of an event.
#[derive(Clone, Debug, PartialEq)]
pub enum Test {
    /// The turn of the game has this number. Java: `TurnCount$`.
    Turn(u32),
    /// One of the things that were dealt damage was dealt this much.
    SomeHit(Cmp, i32),
    /// Who was the monarch as the turn began.
    MonarchBefore(Filter),
    /// It attacks a player, and something else attacks another one.
    AttackElsewhere,
    /// The defending player has poison counters.
    Poisoned,
    /// How many spells you had cast this turn, with the one that became this card.
    NthCast(Cmp, i32),
    /// The spell could target something else that matches.
    OtherTarget(Filter),
    /// How many spells of one of these kinds, which this one is too, its controller has cast this turn.
    FirstOfKind(Vec<Filter>, Cmp, i32),
    /// The object matches for the player who did it.
    AsTheySee(Filter),
    /// Something under the key matches, or nothing does if `inverted`.
    Any {
        key: Key,
        filter: Filter,
        inverted: bool,
    },
    /// Like `Any`, and only what matches counts from here on.
    Only(Key, Filter),
    AtLeast {
        key: Key,
        filter: Filter,
        cmp: Cmp,
        n: Amount,
    },
    Moved(Option<Vec<Zone>>, Option<Vec<Zone>>),
    /// Something went to one of these zones.
    SomeMovedTo(Vec<Zone>),
    /// The kind of event that made another ability trigger, as scripts call it.
    TriggeredBy(Vec<String>),
    Spell(Key, SpellFilter),
    /// Nothing at all is known under this name.
    Without(Key),
    /// The same, but the filter is asked as if it were the spell's own.
    SpellOnItself(SpellFilter),
    /// It is a spell or an ability of a card that the trigger remembers.
    AboutRecalled,
    /// An ability of the same card with this test did not do it. Java: `NotThisAbility`.
    NotByItself,
    /// Nothing else like this has gone to that zone this turn.
    FirstMove(Option<Vec<Zone>>, Filter),
    /// Nothing like this was discarded before by that player this turn.
    FirstDiscard(Filter),
    /// To pay for something like this.
    WhilePaying(SpellFilter),
    /// The player says so who did it.
    ByThatPlayer,
    Amount(Cmp, i32),
    /// The first one has less power than the second.
    Weaker(Key, Key),
    /// Compared with the toughness of what was dealt the damage.
    AmountToToughness(Cmp),
    /// The mana cost of the spell, or the cost of the ability, has an X.
    AsksX,
    /// No colored mana was spent on it.
    NoColoredMana,
    /// Snow mana of one of its colors was spent on it.
    SnowOfItsColor,
    /// It was not the first land that its player played this turn.
    NotFirstLand,
    Flag(Flag, bool),
    Sticker(Vec<StickerKind>),
    /// One of these results, or anything if there are none.
    Rolled {
        natural: bool,
        wishes: Vec<Wish>,
        sides: Option<i32>,
        number: Option<i32>,
    },
    Counter(CounterKind),
    /// So many counters of that kind are left.
    Left(CounterKind, i32),
    Combat(bool),
    /// Where the card was before.
    CameFrom(Vec<Zone>),
    /// What an amount is for the card, as if it were the source.
    OnCard(Amount, Cmp, Amount),
    /// The spell has a target that matches.
    Targets(Filter),
    /// How many matching spells its controller has cast this turn.
    CastThisTurn(Filter, Cmp, i32),
    /// Some of the damage is from such a source to such a target, and only that counts from here on.
    Damage(Option<Filter>, Option<Filter>),
    /// The spell or ability costs {X}.
    CostsX,
    SingleTarget,
    /// What was damaged, from the point of view of what caused that.
    LikeCause(Filter),
    /// The same for its source.
    LikeSource(Filter),
    /// Only during the turn of the trigger's controller, or only not then.
    YourTurn(bool),
    /// If the event is about some cards only, all of them are the source of the trigger.
    Hosted(Key),
}

/// Events that only exist in this form, and what Java lets their abilities refer to.
pub(crate) fn keys(mode: TriggerType) -> Option<&'static [Key]> {
    use TriggerType as T;
    Some(match mode {
        T::AttackersDeclared | T::AttackersDeclaredOneTarget => {
            &[Key::Attackers, Key::AttackedTarget, Key::AttackingPlayer]
        }
        T::DamageDoneOnce => &[Key::Target, Key::Sources, Key::AttackingPlayer],
        T::DamageDealtOnce => &[Key::Source, Key::Targets],
        T::DamageAll => &[Key::Sources, Key::Targets],
        T::BecomesTarget => &[Key::Source, Key::SourceSA, Key::Target],
        T::BecomesTargetOnce => &[Key::Source, Key::SourceSA, Key::Targets],
        T::ChangesZoneAll | T::TapAll => &[Key::Cards],
        T::Cycled => &[Key::Card, Key::Player],
        T::Untaps | T::LandPlayed | T::CounterRemoved | T::CounterRemovedOnce => &[Key::Card],
        T::AttackerBlockedByCreature => &[Key::Attacker, Key::Blocker],
        T::AttackerUnblocked => &[Key::Attacker, Key::Defender, Key::DefendingPlayer],
        T::AttackerUnblockedOnce => &[Key::AttackingPlayer, Key::Defenders],
        T::BlockersDeclared => &[Key::Blockers, Key::Attackers],
        T::CounterAdded | T::CounterAddedOnce => &[Key::Card, Key::Player],
        T::CounterAddedAll => &[Key::Objects],
        T::CounterTypeAddedAll => &[Key::Object],
        T::CounterPlayerAddedAll => &[Key::Source, Key::Object],
        T::Adapt | T::BecomeMonstrous | T::BecomeRenowned | T::Connives | T::Specializes => &[Key::Card],
        T::LosesGame | T::TurnBegin | T::Foretell => &[Key::Player],
        T::ChaosEnsues | T::PlanarDice => &[Key::Player],
        T::PlaneswalkedTo | T::PlaneswalkedFrom => &[Key::Cards],
        T::ExcessDamage => &[Key::Target],
        T::ExcessDamageAll => &[Key::Targets],
        T::TokenCreated => &[Key::Player, Key::Card],
        T::PayCumulativeUpkeep => &[Key::Card],
        T::SearchedLibrary => &[Key::Player, Key::Target],
        T::AbilityTriggered => &[Key::Source, Key::SpellAbility, Key::Cause],
        T::SpellCastOrCopy | T::SpellCopy | T::AbilityCast | T::SpellAbilityCast | T::SpellAbilityCopy => {
            &[Key::Card, Key::SpellAbility, Key::Activator]
        }
        T::DiscardedAll | T::MilledOnce => &[Key::Player, Key::Cards],
        T::PayLife => &[Key::Player],
        T::RolledDie => &[Key::Player, Key::SourceSA],
        T::LifeLost | T::RolledDieOnce | T::FlippedCoin | T::FlippedCoinOnce => &[Key::Player],
        T::Clashed | T::Vote => &[],
        T::VisitAttraction | T::ClaimPrize | T::CrankContraption | T::StickerPlaced => &[Key::Player, Key::Card],
        T::DamageDoneOnceByController => &[Key::Source, Key::Target],
        T::RoomEntered => &[],
        T::DungeonCompleted | T::TakesInitiative => &[Key::Player],
        T::Countered => &[Key::Card, Key::Cause, Key::SpellAbility],
        T::Proliferate | T::Investigated | T::CommitCrime | T::FacesDilemma => &[Key::Player],
        T::Discover | T::CollectEvidence | T::Forage | T::GiveGift | T::ElementalBend => &[Key::Player],
        T::Destroyed => &[Key::Card, Key::Causer],
        T::AbilityResolves => &[Key::Source, Key::SpellAbility],
        T::TokenCreatedOnce | T::PhaseOutAll | T::ManifestDread => &[Key::Cards],
        T::SacrificedOnce | T::UntapAll => &[Key::Player, Key::Cards],
        T::PhaseOut | T::Evolved | T::Trains | T::PayEcho => &[Key::Card],
        T::Milled => &[Key::Player, Key::Card],
        T::AttackerBlockedOnce => &[Key::Attackers],
        T::Fight => &[Key::Fighter],
        T::FightOnce => &[Key::Fighters],
        T::Mentored => &[Key::Card, Key::Source],
        T::Championed => &[Key::Championed, Key::Card],
        T::DamagePreventedOnce => &[Key::Target],
        _ => return None,
    })
}

/// The name of the number such an event comes with.
fn amount_name(mode: TriggerType) -> Option<&'static str> {
    use TriggerType as T;
    Some(match mode {
        T::DamageDoneOnce | T::DamageDealtOnce | T::DamageAll => "DamageAmount",
        T::ChangesZoneAll
        | T::CounterAddedOnce
        | T::CounterAddedAll
        | T::CounterRemovedOnce
        | T::DiscardedAll
        | T::MilledOnce => "Amount",
        T::CounterPlayerAddedAll | T::BecomeMonstrous | T::Discover | T::SacrificedOnce | T::UntapAll => "Amount",
        T::LifeLost | T::PayLife | T::AbilityCast => "LifeAmount",
        T::ExcessDamage | T::DamagePreventedOnce => "DamageAmount",
        T::RolledDie | T::RolledDieOnce => "Result",
        _ => return None,
    })
}

impl Lower<'_> {
    /// The tests of a trigger for one of these events, or `None` if the event is another kind.
    pub(crate) fn watched(self, mode: TriggerType, r: &Reader<'_>) -> Lowered<Option<Vec<Test>>> {
        use TriggerType as T;
        if keys(mode).is_none() {
            return Ok(None);
        }
        let mut tests = Vec::new();
        let any = |tests: &mut Vec<Test>, param: &str, key: Key| -> Lowered<()> {
            let inverted = r.flag(&format!("Invert{param}"))?;
            if let Some(f) = r.get(param) {
                tests.push(Test::Any { key, filter: self.filter(f)?, inverted });
            }
            Ok(())
        };
        let only = |tests: &mut Vec<Test>, param: &str, key: Key| -> Lowered<()> {
            if let Some(f) = r.get(param) {
                tests.push(Test::Only(key, self.filter(f)?));
            }
            Ok(())
        };
        let fixed = |param: &str| -> Lowered<Option<(Cmp, i32)>> {
            let Some(text) = r.get(param) else { return Ok(None) };
            match self.compare(text)? {
                (cmp, Amount::Fixed(n)) => Ok(Some((cmp, n))),
                _ => Err(r.bad(param, text)),
            }
        };
        match mode {
            T::AttackersDeclared | T::AttackersDeclaredOneTarget => {
                any(&mut tests, "AttackingPlayer", Key::AttackingPlayer)?;
                if let Some(f) = r.get("ValidAttackers") {
                    let (cmp, n) = self.compare(r.get("ValidAttackersAmount").unwrap_or("GE1"))?;
                    tests.push(Test::AtLeast { key: Key::Attackers, filter: self.filter(f)?, cmp, n });
                }
                only(&mut tests, "AttackedTarget", Key::AttackedTarget)?;
            }
            T::DamageDoneOnce => {
                any(&mut tests, "ValidTarget", Key::Target)?;
                only(&mut tests, "ValidSource", Key::Sources)?;
            }
            T::DamageDealtOnce => {
                any(&mut tests, "ValidSource", Key::Source)?;
                only(&mut tests, "ValidTarget", Key::Targets)?;
            }
            T::DamageAll => {
                let filter = |key| r.get(key).map(|f| self.filter(f)).transpose();
                tests.push(Test::Damage(filter("ValidSource")?, filter("ValidTarget")?));
            }
            T::BecomesTarget | T::BecomesTargetOnce => {
                if let Some(f) = r.get("ValidSource") {
                    tests.push(Test::Spell(Key::SourceSA, self.spell_filter(f)?));
                }
                let key = if mode == T::BecomesTarget { Key::Target } else { Key::Targets };
                any(&mut tests, "ValidTarget", key)?;
                // the card that the spell or ability comes from, or that gave it other targets
                if mode == T::BecomesTargetOnce {
                    any(&mut tests, "ValidCause", Key::Cause)?;
                }
                if r.flag("Valiant")? {
                    tests.push(Test::Flag(Flag::Valiant, true));
                }
            }
            T::ChangesZoneAll => {
                tests.push(Test::Moved(zones_of(r, "Origin")?, zones_of(r, "Destination")?));
                if r.flag("FirstTime")? {
                    let cards = self.filter(r.get("ValidCards").unwrap_or("Card"))?;
                    tests.push(Test::FirstMove(zones_of(r, "Destination")?, cards));
                }
                self.done_by(r, &mut tests)?;
                tests.push(Test::Only(Key::Cards, self.filter(r.get("ValidCards").unwrap_or("Card"))?));
            }
            T::TapAll => tests.push(Test::Only(Key::Cards, self.filter(r.need("ValidCards")?)?)),
            T::Cycled
            | T::Untaps
            | T::LandPlayed
            | T::BecomeMonstrous
            | T::Adapt
            | T::BecomeRenowned
            | T::Connives
            | T::Specializes => {
                any(&mut tests, "ValidCard", Key::Card)?;
                if let Some(from) = r.get("Origin").filter(|from| mode == T::LandPlayed && *from != "Any") {
                    // nothing comes from the ante in the games this plays
                    tests.push(Test::CameFrom(
                        from.split(',').filter(|z| *z != "Ante").map(zone).collect::<Lowered<_>>()?,
                    ));
                }
                if mode == T::Cycled {
                    any(&mut tests, "ValidPlayer", Key::Player)?;
                }
                if mode == T::LandPlayed && r.get("NotFirstLand").is_some() {
                    tests.push(Test::NotFirstLand);
                }
                if mode == T::LandPlayed
                    && let Some(how) = r.get("ValidSA")
                {
                    if how != "SpellAbility.MayPlaySource" {
                        return Err(r.bad("ValidSA", how));
                    }
                    tests.push(Test::Any { key: Key::Allowing, filter: self.filter("Card.Self")?, inverted: false });
                }
            }
            T::CounterAdded | T::CounterAddedOnce | T::CounterRemoved | T::CounterRemovedOnce => {
                any(&mut tests, "ValidCard", Key::Card)?;
                any(&mut tests, "ValidPlayer", Key::Player)?;
                if mode == T::CounterAdded || mode == T::CounterAddedOnce {
                    any(&mut tests, "ValidSource", Key::Source)?;
                }
                if let Some(kind) = r.get("CounterType") {
                    let kind = crate::effects::counters::player_or_card(kind)?;
                    if let Some(n) = r.get("Remaining") {
                        let n = n.parse().map_err(|_| r.bad("Remaining", n))?;
                        tests.push(Test::Left(kind.clone(), n));
                    }
                    tests.push(Test::Counter(kind));
                }
                let param = if mode == T::CounterAdded { "CounterAmount" } else { "NewCounterAmount" };
                let text = r.get(param).map(|n| if mode == T::CounterAdded { n.to_owned() } else { format!("EQ{n}") });
                if let Some(text) = text {
                    let (cmp, Amount::Fixed(n)) = self.compare(&text)? else { return Err(r.bad(param, &text)) };
                    tests.push(Test::Amount(cmp, n));
                }
            }
            T::CounterAddedAll => {
                any(&mut tests, "ValidSource", Key::Source)?;
                only(&mut tests, "Valid", Key::Objects)?;
                if let Some(kind) = r.get("CounterType") {
                    tests.push(Test::Counter(counter_kind(kind)?));
                }
            }
            T::SpellCastOrCopy | T::SpellCopy | T::AbilityCast | T::SpellAbilityCast | T::SpellAbilityCopy => {
                any(&mut tests, "ValidCard", Key::Card)?;
                any(&mut tests, "ValidActivatingPlayer", Key::Activator)?;
            }
            T::Countered => {
                any(&mut tests, "ValidCard", Key::Card)?;
                for (param, key) in [("ValidCause", Key::Cause), ("ValidSA", Key::SpellAbility)] {
                    if let Some(f) = r.get(param) {
                        tests.push(Test::Spell(key, self.spell_filter(f)?));
                    }
                }
            }
            T::DamageDoneOnceByController => {
                any(&mut tests, "ValidTarget", Key::Target)?;
                any(&mut tests, "ValidSource", Key::Source)?;
                if let Some(c) = r.get("CombatDamage") {
                    tests.push(Test::Combat(c == "True"));
                }
            }
            T::RoomEntered => {
                any(&mut tests, "ValidCard", Key::Card)?;
                // `Lower::rooms` has the number of the room there
                let room = r.need("ValidRoom")?;
                tests.push(Test::Amount(Cmp::Eq, room.parse().map_err(|_| r.bad("ValidRoom", room))?));
            }
            T::TokenCreated => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
                any(&mut tests, "ValidToken", Key::Card)?;
            }
            T::ExcessDamage | T::ExcessDamageAll => {
                any(&mut tests, "ValidTarget", if mode == T::ExcessDamage { Key::Target } else { Key::Targets })?;
                if let Some(c) = r.get("CombatDamage") {
                    tests.push(Test::Combat(c.eq_ignore_ascii_case("True")));
                }
            }
            T::PayCumulativeUpkeep => {
                any(&mut tests, "ValidCard", Key::Card)?;
                if let Some(paid) = r.get("Paid") {
                    tests.push(Test::Flag(Flag::Paid, paid == "True"));
                }
            }
            T::AbilityTriggered => {
                if let Some(modes) = r.get("ValidMode") {
                    tests.push(Test::TriggeredBy(modes.split(',').map(str::to_owned).collect()));
                }
                if let Some(f) = r.get("ValidSpellAbility") {
                    tests.push(Test::Spell(Key::SpellAbility, self.spell_filter(f)?));
                }
                any(&mut tests, "ValidSource", Key::Source)?;
                any(&mut tests, "ValidCause", Key::Cause)?;
                // Java only looks whether it is there
                if r.get("TriggeredOwnAbility").is_some() {
                    tests.push(Test::Flag(Flag::Own, true));
                }
                if let Some(to) = zones_of(r, "ValidDestination")? {
                    tests.push(Test::SomeMovedTo(to));
                }
            }
            T::SearchedLibrary => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
                // Java only looks whether it is there
                if r.get("SearchOwnLibrary").is_some() {
                    tests.push(Test::Flag(Flag::Own, true));
                }
            }
            T::PlanarDice => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
                if let Some(name) = r.get("Result") {
                    let die = crate::planechase::PlanarDie::named(name).ok_or_else(|| r.bad("Result", name))?;
                    tests.push(Test::Amount(Cmp::Eq, die.number()));
                }
            }
            T::ChaosEnsues => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
                tests.push(Test::Hosted(Key::Affected));
            }
            T::PlaneswalkedTo | T::PlaneswalkedFrom => any(&mut tests, "ValidCard", Key::Cards)?,
            T::DungeonCompleted | T::TakesInitiative | T::LosesGame | T::TurnBegin | T::Foretell => {
                any(&mut tests, "ValidPlayer", Key::Player)?
            }
            T::CounterTypeAddedAll => any(&mut tests, "ValidObject", Key::Object)?,
            T::CounterPlayerAddedAll => {
                if let Some(f) = r.get("ValidObjectToSource") {
                    tests.push(Test::AsTheySee(self.filter(f)?));
                }
                any(&mut tests, "ValidSource", Key::Source)?;
                any(&mut tests, "ValidObject", Key::Object)?;
            }
            T::AttackerBlockedByCreature => {
                // Java looks for these two words before it takes it for a filter
                match r.peek("ValidCard") {
                    Some("LessPowerThanBlocker") => {
                        r.get("ValidCard");
                        tests.push(Test::Weaker(Key::Attacker, Key::Blocker));
                    }
                    _ => any(&mut tests, "ValidCard", Key::Attacker)?,
                }
                match r.peek("ValidBlocker") {
                    Some("LessPowerThanAttacker") => {
                        r.get("ValidBlocker");
                        tests.push(Test::Weaker(Key::Blocker, Key::Attacker));
                    }
                    _ => any(&mut tests, "ValidBlocker", Key::Blocker)?,
                }
            }
            T::AttackerUnblockedOnce => {
                any(&mut tests, "ValidDefenders", Key::Defenders)?;
                any(&mut tests, "ValidAttackingPlayer", Key::AttackingPlayer)?;
            }
            T::BlockersDeclared => {}
            T::AttackerUnblocked => {
                any(&mut tests, "ValidCard", Key::Attacker)?;
                any(&mut tests, "ValidDefender", Key::Defender)?;
            }
            T::MilledOnce => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
                only(&mut tests, "ValidCard", Key::Cards)?;
            }
            T::DiscardedAll => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
                self.done_by(r, &mut tests)?;
                if r.flag("FirstTime")? {
                    tests.push(Test::FirstDiscard(self.filter(r.get("ValidCard").unwrap_or("Card"))?));
                }
                only(&mut tests, "ValidCard", Key::Cards)?;
            }
            T::RolledDie => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
                let wish = |text: &str| match (text.parse(), self.compare(text)) {
                    (Ok(n), _) => Ok(Wish::Number(Cmp::Eq, n)),
                    _ if text == "Highest" => Ok(Wish::Highest),
                    (_, Ok((cmp, Amount::Fixed(n)))) => Ok(Wish::Number(cmp, n)),
                    _ => Err(r.bad("ValidResult", text)),
                };
                let number = |key: &str| match r.get(key) {
                    Some(n) => n.parse().map(Some).map_err(|_| r.bad(key, n)),
                    None => Ok(None),
                };
                tests.push(Test::Rolled {
                    natural: r.get("Natural").is_some(),
                    wishes: r
                        .get("ValidResult")
                        .into_iter()
                        .flat_map(|t| t.split(','))
                        .map(wish)
                        .collect::<Result<_, _>>()?,
                    sides: number("ValidSides")?,
                    number: number("Number")?,
                });
                match (r.get("ValidSA"), r.get("InvertValidSA").is_some()) {
                    (None, _) => {}
                    (Some(f), false) => tests.push(Test::Spell(Key::SourceSA, self.spell_filter(f)?)),
                    (Some("SpellAbility"), true) => tests.push(Test::Without(Key::SourceSA)),
                    (Some(f), true) => return Err(r.bad("ValidSA", f)),
                }
                if r.get("RolledToVisitAttractions").is_some() {
                    tests.push(Test::Flag(Flag::Visiting, true));
                }
            }
            T::VisitAttraction | T::ClaimPrize | T::CrankContraption | T::StickerPlaced => {
                if let Some(kinds) = r.get("StickerKind") {
                    tests.push(Test::Sticker(kinds.split(',').map(sticker_kind).collect::<Result<_, _>>()?));
                }
                any(&mut tests, "ValidPlayer", Key::Player)?;
                any(&mut tests, "ValidCard", Key::Card)?;
            }
            T::FlippedCoin => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
                if let Some(result) = r.get("ValidResult") {
                    tests.push(Test::Flag(Flag::Won, result == "Win"));
                }
            }
            T::PayLife
            | T::FlippedCoinOnce
            | T::LifeLost
            | T::RolledDieOnce
            | T::Proliferate
            | T::Investigated
            | T::CommitCrime
            | T::FacesDilemma => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
            }
            T::Discover | T::CollectEvidence | T::Forage | T::GiveGift | T::ManifestDread | T::ElementalBend => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
            }
            T::Destroyed => {
                any(&mut tests, "ValidCauser", Key::Causer)?;
                any(&mut tests, "ValidCard", Key::Card)?;
            }
            T::AbilityResolves => {
                if let Some(f) = r.get("ValidSpellAbility") {
                    tests.push(Test::Spell(Key::SpellAbility, self.spell_filter(f)?));
                }
                any(&mut tests, "ValidSource", Key::Source)?;
            }
            T::TokenCreatedOnce => {
                only(&mut tests, "ValidToken", Key::Cards)?;
                any(&mut tests, "OnlyFirst", Key::FirstTimers)?;
            }
            T::SacrificedOnce => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
                only(&mut tests, "ValidCard", Key::Cards)?;
            }
            T::UntapAll => {
                // only what untaps in an untap step is noticed here
                if r.peek("Phase") != Some("Untap") {
                    return Err("trigger UntapAll by effects".to_owned());
                }
                any(&mut tests, "ValidPlayer", Key::Player)?;
                only(&mut tests, "ValidCards", Key::Cards)?;
            }
            T::PhaseOut | T::PhaseOutAll => {
                let (param, key) =
                    if mode == T::PhaseOut { ("ValidCard", Key::Card) } else { ("ValidCards", Key::Cards) };
                // without that, nothing that is phased out matches: `CardProperty.cardHasProperty`
                let text = r.need(param)?;
                if !text.split(',').all(|f| f.contains("phasedOut")) {
                    return Err(r.bad(param, text));
                }
                tests.push(Test::Only(key, self.filter(&text.replace("phasedOut", ""))?));
            }
            T::Evolved | T::Trains => any(&mut tests, "ValidCard", Key::Card)?,
            T::PayEcho => {
                any(&mut tests, "ValidCard", Key::Card)?;
                if let Some(paid) = r.get("Paid") {
                    tests.push(Test::Flag(Flag::Paid, paid == "True"));
                }
            }
            T::Milled => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
                any(&mut tests, "ValidCard", Key::Card)?;
            }
            T::AttackerBlockedOnce => any(&mut tests, "ValidCard", Key::Attackers)?,
            T::Fight => any(&mut tests, "ValidCard", Key::Fighter)?,
            T::FightOnce => any(&mut tests, "ValidCard", Key::Fighters)?,
            T::Mentored => {
                any(&mut tests, "ValidCard", Key::Card)?;
                any(&mut tests, "ValidSource", Key::Source)?;
            }
            T::Championed => {
                any(&mut tests, "ValidCard", Key::Championed)?;
                any(&mut tests, "ValidSource", Key::Card)?;
            }
            T::DamagePreventedOnce => {
                any(&mut tests, "ValidTarget", Key::Target)?;
                if let Some(c) = r.get("CombatDamage") {
                    tests.push(Test::Combat(c == "True"));
                }
                if let Some((cmp, n)) = fixed("DamageAmount")? {
                    tests.push(Test::Amount(cmp, n));
                }
            }
            // only says which opponents people get to see
            T::Vote => drop(r.get("List")),
            T::Clashed => {
                any(&mut tests, "ValidPlayer", Key::Player)?;
                if let Some(won) = r.get("Won") {
                    tests.push(Test::Flag(Flag::Won, won == "True"));
                }
            }
            _ => return Err(format!("trigger {mode}")),
        }
        if matches!(mode, T::DamageDoneOnce | T::DamageDealtOnce | T::DamageAll) {
            if let Some(c) = r.get("CombatDamage") {
                tests.push(Test::Combat(c == "True"));
            }
            if mode == T::DamageDoneOnce
                && let Some((cmp, n)) = fixed("DamageAmount")?
            {
                tests.push(Test::Amount(cmp, n));
            }
            if mode == T::DamageDoneOnce && r.flag("FirstTime")? {
                tests.push(Test::Flag(Flag::FirstTime, true));
            }
            if mode == T::DamageDealtOnce
                && let Some((cmp, n)) = fixed("AtLeastOneInstance")?
            {
                tests.push(Test::SomeHit(cmp, n));
            }
        }
        if mode == T::LifeLost
            && let Some(f) = r.get("ValidCause")
        {
            tests.push(Test::Spell(Key::Cause, self.spell_filter(f)?));
        }
        if mode == T::LifeLost
            && let Some((cmp, n)) = fixed("LifeAmount")?
        {
            tests.push(Test::Amount(cmp, n));
        }
        let first = matches!(
            mode,
            T::BecomesTarget | T::Cycled | T::CounterAddedOnce | T::LifeLost | T::Investigated | T::CounterTypeAddedAll
        );
        if first && r.flag("FirstTime")? {
            tests.push(Test::Flag(Flag::FirstTime, true));
        }
        // Java only looks whether it is there
        let by_chance = matches!(mode, T::BecomesTargetOnce | T::DiscardedAll | T::FacesDilemma);
        if by_chance && r.get("Random").is_some() {
            tests.push(Test::Flag(Flag::Random, true));
        }
        Ok(Some(tests))
    }

    /// Parameters that narrow down an event of the older kind.
    pub(crate) fn more_tests(self, mode: TriggerType, r: &Reader<'_>) -> Lowered<Vec<Test>> {
        use TriggerType as T;
        let mut tests = Vec::new();
        if mode == T::Phase
            && let Some(n) = r.get("TurnCount")
        {
            tests.push(Test::Turn(n.parse().map_err(|_| r.bad("TurnCount", n))?));
        }
        match mode {
            T::SpellCast
            | T::SpellCastOrCopy
            | T::SpellCopy
            | T::SpellAbilityCast
            | T::SpellAbilityCopy
            | T::AbilityCast => {
                if let Some(f) = r.get("ValidSA") {
                    tests.push(Test::Spell(Key::SpellAbility, self.spell_filter(f)?));
                }
                if let Some(f) = r.get("ValidSAonCard") {
                    tests.push(Test::SpellOnItself(self.spell_filter(f)?));
                }
                if let Some(f) = r.get("TargetsValid") {
                    tests.push(Test::Targets(self.filter(f)?));
                }
                if r.flag("IsSingleTarget")? {
                    tests.push(Test::SingleTarget);
                }
                // Java only looks whether these are there
                for (key, test) in [
                    ("HasXManaCost", Test::AsksX),
                    ("NoColoredMana", Test::NoColoredMana),
                    ("SnowSpentForCardsColor", Test::SnowOfItsColor),
                ] {
                    tests.extend(r.get(key).map(|_| test));
                }
                if let Some(f) = r.get("CanTargetOtherCondition") {
                    tests.push(Test::OtherTarget(self.filter(f)?));
                }
                if let Some(text) = r.get("ActivatorThisTurnCastEach") {
                    let (cmp, Amount::Fixed(n)) = self.compare(text)? else {
                        return Err(r.bad("ActivatorThisTurnCastEach", text));
                    };
                    let each = r.get("ValidCard").unwrap_or("Card").split(',').map(|f| self.filter(f));
                    tests.push(Test::FirstOfKind(each.collect::<Lowered<_>>()?, cmp, n));
                }
                if let Some(text) = r.get("ActivatorThisTurnCast") {
                    let (cmp, Amount::Fixed(n)) = self.compare(text)? else {
                        return Err(r.bad("ActivatorThisTurnCast", text));
                    };
                    // Java only looks at this together with the player
                    if r.get("ValidActivatingPlayer").is_some() {
                        let filter = self.filter(r.get("ValidCard").unwrap_or("Card"))?;
                        tests.push(Test::CastThisTurn(filter, cmp, n));
                    }
                }
            }
            T::ChangesZone => {
                self.done_by(r, &mut tests)?;
                if r.flag("NotThisAbility")? {
                    tests.push(Test::NotByItself);
                }
                if let Some(text) = r.get("CheckOnTriggeredCard") {
                    let (value, compare) = text.split_once(' ').unwrap_or((text, "GE1"));
                    let (cmp, to) = self.compare(compare)?;
                    tests.push(Test::OnCard(self.amount(value)?, cmp, to));
                }
                if let Some(text) = r.get("ConditionYouCastThisTurn") {
                    let (cmp, Amount::Fixed(n)) = self.compare(text)? else {
                        return Err(r.bad("ConditionYouCastThisTurn", text));
                    };
                    tests.push(Test::NthCast(cmp, n));
                }
            }
            T::Attacks => {
                if let Some(f) = r.get("Attacked") {
                    tests.push(Test::Any { key: Key::Attacked, filter: self.filter(f)?, inverted: false });
                }
                if r.flag("FirstAttack")? {
                    tests.push(Test::Flag(Flag::FirstTime, true));
                }
                if r.flag("AttackDifferentPlayers")? {
                    tests.push(Test::AttackElsewhere);
                }
                if r.flag("DefendingPlayerPoisoned")? {
                    tests.push(Test::Poisoned);
                }
            }
            T::AttackerBlocked => {
                if let Some(f) = r.get("ValidBlocker") {
                    let (cmp, n) = self.compare(r.get("ValidBlockerAmount").unwrap_or("GE1"))?;
                    tests.push(Test::AtLeast { key: Key::Blockers, filter: self.filter(f)?, cmp, n });
                }
            }
            T::Sacrificed => match r.get("WhileKeyword") {
                None => {}
                Some("Spell.withEmerge") => tests.push(Test::Flag(Flag::Helping, true)),
                Some(f) => return Err(r.bad("WhileKeyword", f)),
            },
            T::LifeGained | T::Taps => {
                // Java only looks whether it is there
                if mode == T::Taps && r.get("Teamwork").is_some() {
                    tests.push(Test::Flag(Flag::Helping, true));
                }
                if let Some(f) = r.get("ValidSource").filter(|_| mode == T::LifeGained) {
                    tests.push(Test::Any { key: Key::LifeFrom, filter: self.filter(f)?, inverted: false });
                }
                if mode == T::LifeGained && r.flag("Spell")? {
                    tests.push(Test::Flag(Flag::BySpell, true));
                }
                if let Some(f) = r.get("ValidPlayer").filter(|_| mode == T::Taps) {
                    tests.push(Test::Any { key: Key::Player, filter: self.filter(f)?, inverted: false });
                }
                if r.flag("FirstTime")? {
                    tests.push(Test::Flag(Flag::FirstTime, true));
                }
            }
            T::BecomeMonarch => {
                if let Some(f) = r.get("BeginTurn") {
                    tests.push(Test::MonarchBefore(self.filter(f)?));
                }
            }
            T::LifeLostAll => {
                if let Some(text) = r.get("ValidAmountEach") {
                    let (cmp, Amount::Fixed(n)) = self.compare(text)? else {
                        return Err(r.bad("ValidAmountEach", text));
                    };
                    tests.push(Test::Amount(cmp, n));
                }
            }
            T::Scry => {
                if r.get("ToBottom").is_some() {
                    tests.push(Test::Flag(Flag::ToBottom, true));
                }
            }
            T::DamageDone => {
                if let Some(cmp) = r.peek("DamageAmount").and_then(|t| t.strip_suffix("TargetToughness")) {
                    r.get("DamageAmount");
                    tests.push(Test::AmountToToughness(self.compare(&format!("{cmp}0"))?.0));
                } else if let Some(text) = r.get("DamageAmount") {
                    let (cmp, Amount::Fixed(n)) = self.compare(text)? else { return Err(r.bad("DamageAmount", text)) };
                    tests.push(Test::Amount(cmp, n));
                }
                if let Some(f) = r.get("ValidCause") {
                    tests.push(Test::Spell(Key::Cause, self.spell_filter(f)?));
                }
                if let Some(f) = r.get("TargetRelativeToCause") {
                    tests.push(Test::LikeCause(self.filter(f)?));
                }
                if let Some(f) = r.get("TargetRelativeToSource") {
                    tests.push(Test::LikeSource(self.filter(f)?));
                }
            }
            _ => {}
        }
        // Java looks for these names and ignores their values
        for (key, yours) in [("PlayerTurn", true), ("NotPlayerTurn", false), ("OpponentTurn", false)] {
            if r.get(key).is_some() {
                tests.push(Test::YourTurn(yours));
            }
        }
        Ok(tests)
    }

    /// `ValidCause`
    fn done_by(self, r: &Reader<'_>, tests: &mut Vec<Test>) -> Lowered<()> {
        match (r.get("ValidCause"), r.flag("InvertValidCause")?) {
            (None, false) => {}
            (Some("LandAbility"), other) => tests.push(Test::Flag(Flag::LandPlay, !other)),
            (Some(f), false) => tests.push(Test::Spell(Key::Cause, self.spell_filter(f)?)),
            (f, true) => return Err(r.bad("InvertValidCause", f.unwrap_or_default())),
        }
        Ok(())
    }

    pub(crate) fn spell_filter(self, text: &str) -> Lowered<SpellFilter> {
        let alternatives = text.split(',').map(|one| {
            let (base, props) = one.trim().split_once('.').unwrap_or((one.trim(), ""));
            let base = match base {
                "Spell" => SpellBase::Kind(SpellKind::Spell),
                "Ability" => SpellBase::Ability,
                "Instant" => SpellBase::Instant,
                "Sorcery" => SpellBase::Sorcery,
                "Triggered" => SpellBase::Kind(SpellKind::Triggered),
                "Activated" => SpellBase::Kind(SpellKind::Activated),
                "SpellAbility" => SpellBase::Any,
                _ => return Err(format!("spell filter {base}")),
            };
            let thanks_to_source = self.filter("Card.CastSa Spell.MayPlaySource")?;
            let props = props.split('+').filter(|p| !p.is_empty()).map(|p| {
                let (negated, name) = p.strip_prefix('!').map_or((false, p), |rest| (true, rest));
                let prop = match name {
                    "YouCtrl" => SpellProp::YouControl,
                    "OppCtrl" | "YouDontCtrl" => SpellProp::TheyControl,
                    "singleTarget" => SpellProp::SingleTarget,
                    "Loyalty" => SpellProp::Loyalty,
                    "ManaAbility" => SpellProp::ManaAbility,
                    "hasTapCost" => SpellProp::TapCost,
                    "LastChapter" => SpellProp::LastChapter,
                    "Equip" => SpellProp::Tag(Tag::Equip),
                    "Exhaust" => SpellProp::Exhaust,
                    "PowerUp" => SpellProp::PowerUp,
                    "Modular" => SpellProp::Modular,
                    "Craft" => SpellProp::Craft,
                    "otherAbility" => SpellProp::Other,
                    "YouDontOwn" => SpellProp::Source(self.filter("Card.YouDontOwn")?),
                    _ if name.starts_with("CountersRemovedToPay") => {
                        match self.compare(&name["CountersRemovedToPay".len()..])? {
                            (cmp, Amount::Fixed(n)) => SpellProp::CountersPaid(cmp, n),
                            _ => return Err(format!("spell filter {name}")),
                        }
                    }
                    "Cycling" => SpellProp::Tag(Tag::Cycling),
                    "Outlast" => SpellProp::Tag(Tag::Outlast),
                    "Ninjutsu" => SpellProp::Tag(Tag::Ninjutsu),
                    "Unearth" => SpellProp::Tag(Tag::Unearth),
                    "Backup" => SpellProp::Tag(Tag::Backup),
                    "Boast" => SpellProp::Boast,
                    "Modal" => SpellProp::Modal,
                    "SacrificedToPay" => SpellProp::SacrificedToPay,
                    "Warp" => SpellProp::Source(self.filter("Card.CastSa Spell.Warp")?),
                    _ if name.starts_with("IsTargeting ") => {
                        SpellProp::Targeting(self.defined(&name["IsTargeting ".len()..].replace('~', "+"))?)
                    }
                    "Teamwork" => SpellProp::Source(self.filter("Card.Teamwork")?),
                    "wasCastByYou" => SpellProp::Source(self.filter("Card.wasCastByYou")?),
                    "Kicked" => SpellProp::Kicked,
                    "Eternalize" => SpellProp::Tag(Tag::Eternalize),
                    "Embalm" => SpellProp::Tag(Tag::Embalm),
                    "MayPlaySource" => SpellProp::Source(thanks_to_source.clone()),
                    _ if name.starts_with("sharesNameWith ") => {
                        SpellProp::Source(self.filter(&format!("Card.{name}"))?)
                    }
                    _ if name.starts_with("numTargets ") => match self.compare(&name[11..])? {
                        (cmp, Amount::Fixed(n)) => SpellProp::NumTargets(cmp, n),
                        _ => return Err(format!("spell filter {name}")),
                    },
                    _ if name.starts_with("ManaSpentBy ") => {
                        SpellProp::ManaSpentBy(self.filter(&name["ManaSpentBy ".len()..])?)
                    }
                    _ if name.starts_with("ManaSpent ") => {
                        let (cmp, n) = self.compare(&name["ManaSpent ".len()..])?;
                        SpellProp::ManaSpent(cmp, n)
                    }
                    _ if name.starts_with("ManaFrom") => {
                        let (what, n) =
                            name["ManaFrom".len()..].split_once('_').unwrap_or((&name["ManaFrom".len()..], "1"));
                        SpellProp::ManaFrom(self.filter(what)?, self.amount(n)?)
                    }
                    // everything else that is about how it was cast or paid for
                    _ if self.type_or_color(name.strip_prefix("non").unwrap_or(name)).is_none()
                        && !["Other", "Self", "Colorless", "Permanent", "IsRemembered"].contains(&name)
                        && !name.starts_with("named")
                        && !name.starts_with("sharesNameWith") =>
                    {
                        return Err(format!("spell filter {}", name.split(' ').next().unwrap_or(name)));
                    }
                    _ => SpellProp::Source(self.filter(&format!("Card.{name}"))?),
                };
                Ok((negated, prop))
            });
            Ok((base, props.collect::<Lowered<_>>()?))
        });
        alternatives.collect::<Lowered<_>>().map(SpellFilter)
    }

    /// What `Triggered...` means after one of these events, or `None` if it is another kind.
    pub(crate) fn watched_object(self, mode: TriggerType, text: &str) -> Option<Lowered<Defined>> {
        if mode == TriggerType::SpellCast && text.starts_with("TriggeredSpellAbility") {
            let spell = Defined::Event(Key::SpellAbility);
            return match text {
                "TriggeredSpellAbilityTargets" => Some(Ok(Defined::SpellTargets)),
                "TriggeredSpellAbility>ManaSpender" => Some(Ok(Defined::SpellPayers)),
                // the players among them, and who controls the others
                "TriggeredSpellAbilityTargetsOrController" => {
                    let controllers = Defined::ControllerOf(Box::new(Defined::SpellTargets));
                    Some(Ok(Defined::All(vec![Defined::SpellTargets, controllers])))
                }
                "TriggeredSpellAbility" => Some(Ok(spell)),
                "TriggeredSpellAbilityController" => Some(Ok(Defined::ControllerOf(Box::new(spell)))),
                _ => None,
            };
        }
        if text == "TriggeredTargetHostCard" && mode == TriggerType::BecomesTarget {
            // a spell is known by its card here
            return Some(Ok(Defined::Event(Key::Target)));
        }
        if mode == TriggerType::SpellCast && text == "TriggeredCurrentCastSpells" {
            return Some(Ok(Defined::Event(Key::CurrentCastSpells)));
        }
        if text == "TriggeredSourceSAController"
            && matches!(mode, TriggerType::BecomesTarget | TriggerType::BecomesTargetOnce)
        {
            // whoever cast or activated it, which need not be who controls its source
            return Some(Ok(Defined::TriggerPlayer));
        }
        if mode == TriggerType::Vote {
            return match text {
                "TriggeredOpponentVotedSame" => Some(Ok(Defined::Voters { same: true })),
                "TriggeredOpponentVotedDiff" => Some(Ok(Defined::Voters { same: false })),
                _ => None,
            };
        }
        let known = keys(mode)?;
        let name = text.strip_prefix("Triggered")?;
        let of = |name: &str| match Key::named(name) {
            Some(key) if known.contains(&key) => Ok(Defined::Event(key)),
            _ => Err(format!("defined {text}")),
        };
        Some(if let Some(name) = name.strip_suffix("LKICopy") {
            of(name)
        } else if let Some(name) = name.strip_suffix("Controller") {
            of(name).map(|d| Defined::ControllerOf(Box::new(d)))
        } else if let Some(name) = name.strip_suffix("Owner") {
            of(name).map(|d| Defined::OwnerOf(Box::new(d)))
        } else {
            of(name).map(|d| Defined::Now(Box::new(d)))
        })
    }

    /// Whether `TriggerCount$name` is something this event has.
    pub(crate) fn watched_amount(self, mode: TriggerType, name: &str) -> Option<bool> {
        keys(mode).map(|_| amount_name(mode) == Some(name))
    }
}

impl Cause {
    pub(crate) fn with(mut self, key: Key, things: impl IntoIterator<Item = Thing>) -> Self {
        self.objects.push((key, things.into_iter().map(|t| (t, 0)).collect()));
        self
    }

    pub(crate) fn weighted(mut self, key: Key, things: Vec<(Thing, i32)>) -> Self {
        self.amount = things.iter().map(|(_, n)| n).sum();
        self.objects.push((key, things));
        self
    }

    pub(crate) fn flag(mut self, flag: Flag, on: bool) -> Self {
        if on {
            self.flags.push(flag);
        }
        self
    }

    pub(crate) fn under(&self, key: Key) -> impl Iterator<Item = &Thing> {
        self.objects.iter().filter(move |(k, _)| *k == key).flat_map(|(_, list)| list).map(|(t, _)| t)
    }

    /// Everything that is not in a list, and the only one who was attacked, to tell similar triggers apart.
    pub(crate) fn singles(&self) -> impl Iterator<Item = Target> {
        let alone = |k: &Key, list: &Vec<_>| !k.is_list() || list.len() == 1 && *k == Key::AttackedTarget;
        // these are only tested. Java: `setTriggeringObjects` of `TriggerLandPlayed` and `TriggerLifeGained`
        let told = |k: &Key| !matches!(k, Key::Allowing | Key::LifeFrom);
        let singles = self.objects.iter().filter(move |(k, list)| told(k) && alone(k, list));
        let singles = singles.flat_map(|(_, list)| list);
        singles.filter_map(|(t, _)| match t {
            Thing::Card(s) => Some(Target::Card(s.obj)),
            Thing::Player(p) => Some(Target::Player(*p)),
            Thing::Spell(_) => None,
        })
    }
}

impl Spell {
    /// What was spent on it.
    pub(crate) fn mana(&self) -> &[crate::state::Mana] {
        if self.kind == SpellKind::Spell { &self.source.spent } else { &self.item.ctx.spent }
    }

    /// A triggered ability that is in line for the stack. Nobody has chosen targets for it yet.
    pub(crate) fn waiting(t: &PendingTrigger, source: Arc<Snap>) -> Self {
        // nobody has chosen any targets or modes
        let open = |e: &Arc<Effect>| Step {
            effect: Arc::clone(e),
            targets: Vec::new(),
            controllers: Vec::new(),
            chooser: None,
            shares: Vec::new(),
        };
        let parts = std::iter::successors(Some(&t.trigger.effect), |e| e.next.as_ref());
        let item = StackItem {
            spell: None,
            lost_card: false,
            ctx: t.ctx.clone(),
            steps: parts.map(open).collect(),
            trigger: Some(Arc::clone(&t.trigger)),
            loyalty: false,
            tag: Tag::Plain,
            exhaust: false,
            power_up: false,
            bare: false,
            text: t.trigger.text.clone(),
        };
        Self::of(&item, source)
    }

    pub(crate) fn of(item: &StackItem, source: Arc<Snap>) -> Self {
        let kind = match (item.spell, &item.trigger) {
            (Some(_), _) => SpellKind::Spell,
            (None, Some(_)) => SpellKind::Triggered,
            (None, None) => SpellKind::Activated,
        };
        let targets = item.steps.iter().flat_map(|s| &s.targets).copied().collect();
        Self { source, you: item.ctx.you, kind, targets, item: Arc::new(item.clone()) }
    }
}

impl Game {
    /// Something happened that only exists in this form.
    pub(crate) fn happen_watched(&mut self, mode: TriggerType, cause: Cause) {
        // most of these have nobody to notice them
        if self.anything_triggers(|e| *e == Event::Watched(mode)) {
            self.happen(Happened::Watched(mode), cause);
        }
    }

    pub(crate) fn as_thing(&self, t: Target) -> Option<Thing> {
        match t {
            Target::Player(p) => Some(Thing::Player(p)),
            Target::Card(o) => self.known(o).map(Thing::Card),
            Target::Ability(a) => {
                let item = self.stack.iter().find(|i| i.ctx.item == a.item)?;
                Some(Thing::Spell(Arc::new(Spell::of(item, Arc::clone(&item.ctx.source)))))
            }
        }
    }

    pub(crate) fn thing_matches(&self, f: &Filter, t: &Thing, ctx: &Ctx) -> bool {
        match t {
            Thing::Card(s) => self.matches(f, s, ctx),
            Thing::Player(p) => self.player_matches(f, *p, ctx),
            Thing::Spell(_) => false,
        }
    }

    /// The spell or ability that is being paid for, or else the one that is resolving. Java: `AbilityKey.Cause`.
    pub(crate) fn doing(&self) -> Option<Thing> {
        let item = self.paying_item.as_ref().or(self.resolving_item.as_ref())?;
        Some(Thing::Spell(Arc::new(Spell::of(item, Arc::clone(&item.ctx.source)))))
    }

    /// What a permanent was while it was cast. It has no targets any more.
    pub(crate) fn spell_it_was(&self, card: &Snap) -> Spell {
        let source = Arc::new(card.clone());
        let ctx = self.ctx_of(Arc::clone(&source));
        let item = StackItem {
            spell: Some(card.obj.id),
            lost_card: false,
            ctx,
            steps: Vec::new(),
            trigger: None,
            loyalty: false,
            tag: Tag::Plain,
            exhaust: false,
            power_up: false,
            bare: false,
            text: String::new(),
        };
        let you = card.cast.map_or(card.controller, |c| c.by);
        Spell { source, you, kind: SpellKind::Spell, targets: Vec::new(), item: Arc::new(item) }
    }

    pub(crate) fn spell_matches(&self, f: &SpellFilter, s: &Spell, ctx: &Ctx) -> bool {
        f.0.iter().any(|(base, props)| {
            let types = s.source.types();
            let base = match base {
                SpellBase::Any => true,
                SpellBase::Kind(k) => s.kind == *k,
                SpellBase::Ability => s.kind != SpellKind::Spell,
                SpellBase::Instant => types.is(rf_cards::CoreType::Instant),
                SpellBase::Sorcery => types.is(rf_cards::CoreType::Sorcery),
            };
            base && props.iter().all(|(negated, p)| {
                let holds = match p {
                    SpellProp::YouControl => s.you == ctx.you,
                    SpellProp::TheyControl => s.you != ctx.you,
                    SpellProp::SingleTarget => s.targets.len() == 1,
                    SpellProp::Targeting(d) => {
                        let wanted = self.defined(d, ctx, &[]);
                        s.targets.iter().any(|t| wanted.iter().any(|w| crate::chars::same(*w, *t)))
                    }
                    SpellProp::AimedAt(f) => s.targets.iter().any(|t| self.target_matches(f, *t, ctx)),
                    SpellProp::Loyalty => s.item.loyalty,
                    SpellProp::ManaAbility => matches!(&s.item.ctx.root, Some(Root::Activated(a)) if a.is_mana),
                    SpellProp::ManaSpentBy(f) => s.mana().iter().any(|m| self.player_matches(f, m.by, ctx)),
                    SpellProp::ManaSpent(cmp, n) => cmp.test(s.mana().len() as i32, self.amount(n, ctx, &[])),
                    SpellProp::ManaFrom(f, n) => {
                        let found = s.mana().iter().filter(|m| self.matches(f, &m.source, ctx)).count() as i32;
                        found >= self.amount(n, ctx, &[])
                    }
                    SpellProp::TapCost => {
                        matches!(&s.item.ctx.root, Some(Root::Activated(a)) if a.cost.has(&crate::rules::Pay::Tap))
                    }
                    SpellProp::LastChapter => {
                        let chapter = s.item.trigger.as_ref().and_then(|t| t.chapter);
                        chapter.is_some_and(|n| n == s.source.rules.chapters)
                    }
                    SpellProp::Exhaust => s.item.exhaust,
                    SpellProp::Kicked => s.item.ctx.extras.times_kicked() > 0,
                    SpellProp::Modular => s.item.trigger.as_ref().is_some_and(|t| t.text.starts_with("Modular")),
                    SpellProp::PowerUp => s.item.power_up,
                    SpellProp::Craft => s.item.text == "Craft",
                    SpellProp::CountersPaid(cmp, n) => cmp.test(s.item.ctx.counters_paid, *n),
                    SpellProp::Other => {
                        let now = self.resolving_item.as_ref().map(|i| i.ctx.item);
                        s.item.spell.is_some() || s.item.ctx.item == 0 || now != Some(s.item.ctx.item)
                    }
                    SpellProp::Tag(tag) => s.item.tag == *tag,
                    SpellProp::Boast => matches!(&s.item.ctx.root, Some(Root::Activated(a)) if a.boast),
                    SpellProp::Modal => s.item.steps.first().is_some_and(|s| matches!(s.effect.op, Op::Charm { .. })),
                    SpellProp::SacrificedToPay => s.item.ctx.paid.iter().any(|(how, _)| *how == Paid::Sacrificed),
                    SpellProp::NumTargets(cmp, n) => cmp.test(distinct(&s.targets), *n),
                    SpellProp::Source(f) => self.matches(f, &s.source, ctx),
                };
                holds != *negated
            })
        })
    }

    /// The event as the ability will remember it, or `None` if it does not pass.
    pub(crate) fn passes(&self, tests: &[Test], cause: &Cause, ctx: &Ctx) -> Option<Cause> {
        let mut cause = cause.clone();
        let spell = |cause: &Cause| {
            cause
                .under(Key::SpellAbility)
                .find_map(|t| if let Thing::Spell(s) = t { Some(Arc::clone(s)) } else { None })
        };
        let doer = |cause: &Cause| {
            cause.under(Key::Cause).find_map(|t| if let Thing::Spell(s) = t { Some(Arc::clone(s)) } else { None })
        };
        let card_of = |t: &Thing| if let Thing::Card(s) = t { Some(s.obj) } else { None };
        for test in tests {
            let pass = match test {
                Test::Any { key, filter, inverted } => {
                    cause.under(*key).any(|t| self.thing_matches(filter, t, ctx)) != *inverted
                }
                Test::Only(key, filter) => self.narrow(&mut cause, *key, filter, ctx) > 0,
                Test::AtLeast { key, filter, cmp, n } => {
                    let found = self.narrow(&mut cause, *key, filter, ctx);
                    if *key == Key::Attackers {
                        self.attacked_by_these(&mut cause);
                    }
                    cmp.test(found, self.amount(n, ctx, &[]))
                }
                Test::Moved(from, to) => moved(&mut cause, from, to),
                Test::SomeMovedTo(zones) => cause.moves.iter().any(|(_, to, ..)| zones.contains(to)),
                Test::TriggeredBy(modes) => spell(&cause).is_some_and(|s| {
                    let mode = s.item.trigger.as_ref().map(|t| t.event.mode());
                    modes.iter().any(|m| mode == Some(m.as_str()))
                }),
                Test::Without(key) => cause.under(*key).next().is_none(),
                Test::Spell(key, f) => cause.under(*key).any(|t| match t {
                    Thing::Spell(s) => self.spell_matches(f, s, ctx),
                    _ => false,
                }),
                Test::SpellOnItself(f) => spell(&cause).is_some_and(|s| {
                    // Java: `matchesValidParam(String, Object, Card)`
                    self.spell_matches(f, &s, &self.ctx_of(Arc::clone(&s.source)))
                }),
                Test::AboutRecalled => {
                    spell(&cause).is_some_and(|s| ctx.recalled.contains(&Target::Card(s.source.obj)))
                }
                Test::NotByItself => !doer(&cause).is_some_and(|s| {
                    let same = |t: &Arc<crate::rules::Trigger>| t.tests.contains(&Test::NotByItself);
                    s.source.obj.id == ctx.source.obj.id && s.item.trigger.as_ref().is_some_and(same)
                }),
                Test::FirstMove(to, f) => {
                    // `Test::Moved` comes first and has found them
                    let now: Vec<_> = cause.under(Key::Cards).filter_map(card_of).map(|o| o.id).collect();
                    let there = |m: &crate::state::MoveNote| to.as_ref().is_none_or(|to| to.contains(&m.to));
                    let before = self.moves.iter().filter(|m| there(m) && !now.contains(&m.after.obj.id));
                    !before.into_iter().any(|m| self.matches(f, &m.after, ctx))
                }
                Test::FirstDiscard(f) => {
                    let now: Vec<_> = cause.under(Key::Cards).filter_map(card_of).collect();
                    let earlier = cause.player.map(|p| &self.player(p).discarded_this_turn[..]).unwrap_or_default();
                    !earlier.iter().any(|s| !now.contains(&s.obj) && self.matches(f, s, ctx))
                }
                Test::WhilePaying(f) => self
                    .paying_item
                    .as_ref()
                    .is_some_and(|i| self.spell_matches(f, &Spell::of(i, Arc::clone(&i.ctx.source)), ctx)),
                Test::ByThatPlayer => doer(&cause).is_some_and(|s| Some(s.you) == cause.player),
                Test::Amount(cmp, n) => cmp.test(cause.amount, *n),
                Test::AmountToToughness(cmp) => {
                    cause.target_snap.as_ref().is_some_and(|t| cmp.test(cause.amount, t.now.toughness))
                }
                Test::Flag(flag, on) => cause.flags.contains(flag) == *on,
                Test::Turn(n) => self.turn == *n,
                Test::Sticker(kinds) => cause.sticker.is_some_and(|k| kinds.contains(&k)),
                Test::Rolled { natural, wishes, sides, number } => {
                    let die = cause.die.unwrap_or_default();
                    let result = if *natural { die.natural } else { cause.amount };
                    let granted = |w: &Wish| match w {
                        Wish::Number(cmp, n) => cmp.test(result, *n),
                        Wish::Highest => result == die.sides,
                    };
                    (wishes.is_empty() || wishes.iter().any(granted))
                        && sides.is_none_or(|n| n == die.sides)
                        && number.is_none_or(|n| n == die.number)
                }
                Test::Counter(kind) => match &cause.counter {
                    Some(k) => k == kind,
                    None => self.narrow_counters(&mut cause, kind) > 0,
                },
                Test::Left(kind, n) => {
                    cause.under(Key::Card).any(|t| matches!(t, Thing::Card(s) if s.counters(kind) == *n))
                }
                Test::Combat(on) => cause.combat == *on,
                Test::CameFrom(zones) => cause.under(Key::Card).any(|t| match t {
                    Thing::Card(s) => self.card(s.obj.id).came_from.is_some_and(|z| zones.contains(&z)),
                    _ => false,
                }),
                Test::OnCard(value, cmp, to) => cause.card.as_ref().is_some_and(|card| {
                    let on_card = self.ctx_of(Arc::clone(card));
                    cmp.test(self.amount(value, &on_card, &[]), self.amount(to, ctx, &[]))
                }),
                Test::Targets(f) => spell(&cause).is_some_and(|s| {
                    s.targets.iter().filter_map(|t| self.as_thing(*t)).any(|t| self.thing_matches(f, &t, ctx))
                }),
                Test::CastThisTurn(f, cmp, n) => {
                    let by = cause.player;
                    let cast = self.cast_this_turn.iter().filter(|s| Some(s.controller) == by);
                    cmp.test(cast.filter(|s| self.matches(f, s, ctx)).count() as i32, *n)
                }
                Test::Damage(from, to) => {
                    let mut left = std::mem::take(&mut cause.damage);
                    left.retain(|(s, t, _)| {
                        from.as_ref().is_none_or(|f| self.matches(f, s, ctx))
                            && to.as_ref().is_none_or(|f| self.thing_matches(f, t, ctx))
                    });
                    let sources = left.iter().map(|(s, ..)| Thing::Card(Arc::clone(s)));
                    cause = cause.with(Key::Sources, sources.collect::<Vec<_>>());
                    let targets = left.iter().map(|(_, t, n)| (t.clone(), *n)).collect();
                    cause = cause.weighted(Key::Targets, targets);
                    !left.is_empty()
                }
                Test::CostsX => spell(&cause).is_some_and(|s| {
                    let x = |m: &rf_cards::mana::ManaCost| m.symbols.contains(&rf_cards::mana::ManaSymbol::X);
                    match &s.item.ctx.root {
                        Some(Root::Activated(a)) => x(&a.cost.mana),
                        _ => s.source.rules.mana_cost.as_ref().is_some_and(x),
                    }
                }),
                // what the first part that has targets could target as well, as its controller sees it
                Test::OtherTarget(f) => spell(&cause).is_some_and(|s| {
                    let part = s.item.steps.iter().position(|p| p.effect.target.is_some() && !p.targets.is_empty());
                    let Some((part, spec)) = part.and_then(|i| Some((i, s.item.steps[i].effect.target.as_ref()?)))
                    else {
                        return false;
                    };
                    let theirs = Ctx { targets: s.targets.clone(), ..s.item.ctx.clone() };
                    let open = self.legal_targets(spec, &s.item.ctx, &s.item.steps[..part]);
                    let others = open.iter().filter(|t| !s.item.steps[part].targets.contains(t));
                    others.filter(|t| matches!(t, Target::Card(_))).any(|t| self.target_matches(f, *t, &theirs))
                }),
                Test::SomeHit(cmp, n) => {
                    let hits = cause.objects.iter().filter(|(k, _)| *k == Key::Targets).flat_map(|(_, l)| l);
                    hits.into_iter().any(|(_, by)| cmp.test(*by, *n))
                }
                Test::MonarchBefore(f) => self.monarch_before.is_some_and(|p| self.player_matches(f, p, ctx)),
                Test::AttackElsewhere => {
                    let others = self.combat.iter().flat_map(|c| &c.attacks).map(|a| a.defender);
                    let player = |t: &Target| matches!(t, Target::Player(_));
                    cause.target.as_ref().is_some_and(player) && others.filter(player).any(|t| Some(t) != cause.target)
                }
                Test::Poisoned => {
                    let poison = |p| self.count_on(Target::Player(p), &crate::poison::poison());
                    cause.defender.is_some_and(|p| poison(p) > 0)
                }
                Test::NthCast(cmp, n) => {
                    let cast = self.cast_this_turn.iter().filter(|s| s.controller == ctx.you);
                    // Java counts from one, and says zero if the card was not cast
                    let at = cast.map(|s| s.obj.id).position(|id| Some(id) == cause.card.as_ref().map(|c| c.obj.id));
                    cmp.test(at.map_or(0, |i| i as i32 + 1), *n)
                }
                // one of the kinds that it is
                Test::FirstOfKind(each, cmp, n) => cause.card.as_ref().is_some_and(|card| {
                    each.iter().filter(|f| self.matches(f, card, ctx)).any(|f| {
                        let cast = self.cast_this_turn.iter().filter(|s| Some(s.controller) == cause.player);
                        cmp.test(cast.filter(|s| self.matches(f, s, ctx)).count() as i32, *n)
                    })
                }),
                // the filter means whoever did it by "you"
                Test::AsTheySee(f) => {
                    let by =
                        cause.under(Key::Source).find_map(|t| if let Thing::Player(p) = t { Some(*p) } else { None });
                    by.is_some_and(|you| {
                        let theirs = Ctx { you, ..ctx.clone() };
                        cause.under(Key::Object).any(|t| self.thing_matches(f, t, &theirs))
                    })
                }
                Test::SingleTarget => spell(&cause).is_some_and(|s| distinct(&s.targets) == 1),
                Test::Weaker(a, b) => {
                    let power = |key: Key| {
                        cause.under(key).find_map(|t| if let Thing::Card(c) = t { Some(c.now.power) } else { None })
                    };
                    power(*a).zip(power(*b)).is_some_and(|(a, b)| a < b)
                }
                Test::AsksX => spell(&cause).is_some_and(|s| {
                    let cost = match &s.item.ctx.root {
                        Some(Root::Activated(a)) => Some(&a.cost.mana),
                        _ => s.source.rules.mana_cost.as_ref(),
                    };
                    cost.is_some_and(|c| c.symbols.contains(&ManaSymbol::X))
                }),
                Test::NoColoredMana => spell(&cause).is_some_and(|s| s.mana().iter().all(|m| m.kind >= COLORS)),
                Test::SnowOfItsColor => spell(&cause).is_some_and(|s| {
                    let colors = s.source.rules.colors.0;
                    s.mana().iter().any(|m| m.snow && m.kind < COLORS && colors & 1 << m.kind != 0)
                }),
                // Java counts the land only after this
                Test::NotFirstLand => {
                    let mut lands = cause.under(Key::Card);
                    lands.any(|t| matches!(t, Thing::Card(c) if self.player(c.controller).lands_played > 1))
                }
                Test::LikeCause(f) => {
                    let by = cause.under(Key::Cause).find_map(|t| if let Thing::Spell(s) = t { Some(s) } else { None });
                    by.is_some_and(|s| {
                        let theirs = Ctx { targets: s.targets.clone(), ..s.item.ctx.clone() };
                        self.target_fits(&cause, f, &theirs)
                    })
                }
                Test::LikeSource(f) => {
                    cause.card.as_ref().is_some_and(|s| self.target_fits(&cause, f, &self.ctx_of(Arc::clone(s))))
                }
                Test::YourTurn(yours) => (self.active == ctx.you) == *yours,
                Test::Hosted(key) => cause.under(*key).all(|t| card_of(t) == Some(ctx.source.obj)),
            };
            if !pass {
                return None;
            }
        }
        Some(cause)
    }

    /// Whether the other object of an event matches.
    fn target_fits(&self, cause: &Cause, f: &Filter, ctx: &Ctx) -> bool {
        match (cause.target, &cause.target_snap) {
            (Some(Target::Player(p)), _) => self.player_matches(f, p, ctx),
            (_, Some(card)) => self.matches(f, card, ctx),
            _ => false,
        }
    }

    /// Whether what moved in this cause is what an ability about cards moving together looks for, however
    /// many it wants.
    pub(crate) fn caused_by(&self, tests: &[Test], mut cause: Cause, ctx: &Ctx) -> bool {
        tests.iter().all(|test| match test {
            Test::Moved(from, to) => moved(&mut cause, from, to),
            Test::Only(Key::Cards, f) => self.narrow(&mut cause, Key::Cards, f, ctx) > 0,
            _ => true,
        })
    }

    /// Keeps only what matches under a key and says how many that are.
    fn narrow(&self, cause: &mut Cause, key: Key, filter: &Filter, ctx: &Ctx) -> i32 {
        let Some((_, list)) = cause.objects.iter_mut().find(|(k, _)| *k == key) else { return 0 };
        list.retain(|(t, _)| self.thing_matches(filter, t, ctx));
        let (found, total) = (list.len() as i32, list.iter().map(|(_, n)| n).sum());
        match key {
            Key::Cards => cause.amount = found,
            Key::Sources | Key::Targets | Key::Objects => cause.amount = total,
            _ => {}
        }
        found
    }

    /// Only the objects that got this kind of counter.
    fn narrow_counters(&self, cause: &mut Cause, kind: &CounterKind) -> i32 {
        let got = std::mem::take(&mut cause.counters);
        let Some((_, list)) = cause.objects.iter_mut().find(|(k, _)| *k == Key::Objects) else { return 0 };
        for (t, n) in list.iter_mut() {
            let of = |target: &Target| {
                matches!((target, &*t), (Target::Card(o), Thing::Card(s)) if s.obj == *o)
                    || matches!((target, &*t), (Target::Player(p), Thing::Player(q)) if p == q)
            };
            *n = got.iter().filter(|(target, k, _)| k == kind && of(target)).map(|(.., n)| n).sum();
        }
        list.retain(|(_, n)| *n > 0);
        cause.amount = list.iter().map(|(_, n)| n).sum();
        list.len() as i32
    }

    /// Who or what the attackers that are left attack.
    fn attacked_by_these(&self, cause: &mut Cause) {
        let attackers: Vec<_> = cause
            .under(Key::Attackers)
            .filter_map(|t| if let Thing::Card(s) = t { Some(s.obj) } else { None })
            .collect();
        let attacks = self.combat.iter().flat_map(|c| &c.attacks);
        let mut attacked: Vec<Target> = Vec::new();
        for a in attacks.filter(|a| attackers.contains(&a.attacker)) {
            if !attacked.contains(&a.defender) {
                attacked.push(a.defender);
            }
        }
        let things = attacked.into_iter().filter_map(|t| self.as_thing(t)).map(|t| (t, 0)).collect();
        if let Some((_, list)) = cause.objects.iter_mut().find(|(k, _)| *k == Key::AttackedTarget) {
            *list = things;
        }
    }
}

/// Keeps the cards that moved like this. What left the battlefield, or went from a graveyard to just
/// anywhere, is judged by how it was.
fn moved(cause: &mut Cause, from: &Option<Vec<Zone>>, to: &Option<Vec<Zone>>) -> bool {
    let fits = |zones: &Option<Vec<Zone>>, z: &Zone| zones.as_ref().is_none_or(|l| l.contains(z));
    let cards = std::mem::take(&mut cause.moves).into_iter().filter(|(f, t, ..)| fits(from, f) && fits(to, t));
    let cards: Vec<_> = cards
        .map(|(was, _, old, new)| {
            let back = from.is_some() && (was == Zone::Battlefield || was == Zone::Graveyard && to.is_none());
            (Thing::Card(if back { old } else { new }), 0)
        })
        .collect();
    let any = !cards.is_empty();
    cause.objects.push((Key::Cards, cards));
    any
}

pub(crate) fn zones_of(r: &Reader<'_>, key: &str) -> Lowered<Option<Vec<Zone>>> {
    match r.get(key) {
        None | Some("Any") => Ok(None),
        // nothing goes to or comes from the ante in the games this plays, but planes come from and go to the command zone
        // (Gardens of Tranquil Repose forgets what it exiled when it leaves)
        Some(z) => z
            .split(',')
            .filter(|z| !matches!(*z, "Ante"))
            .map(|z| if z == "Stack" { Ok(Zone::Stack) } else { zone(z) })
            .collect::<Lowered<_>>()
            .map(Some),
    }
}

/// Mana of a smaller kind is colored.
const COLORS: usize = 5;

fn distinct(targets: &[Target]) -> i32 {
    let mut seen: Vec<Target> = Vec::new();
    targets.iter().for_each(|t| {
        if !seen.contains(t) {
            seen.push(*t);
        }
    });
    seen.len() as i32
}
