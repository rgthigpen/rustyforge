//! What a player can be or have, such as the monarch, and the objects in the command zone that stand
//! for it. Their abilities are the ones Java gives them in `Player.createMonarchEffect` and the like.

use std::sync::{Arc, OnceLock};

use rf_cards::compile::compile;
use rf_cards::script::RawCard;
use rf_cards::types::TypeLists;

use crate::commander::Variant;
use crate::effects::{Act, named};
use crate::lower::{Lower, Lowered, Tokens, simple};
use crate::poison::rad;
use crate::quirks::Quirk;
use crate::rules::{CardRules, Deed, Kw, Op, Zone};
use crate::state::{CardId, Game, PendingTrigger, PlayerId, Target};

const MONARCH: &str = "Name:The Monarch
T:Mode$ Phase | Phase$ End of Turn | TriggerZones$ Command | ValidPlayer$ You | Execute$ Draw \
| TriggerDescription$ At the beginning of your end step, draw a card.
SVar:Draw:DB$ Draw | Defined$ You
T:Mode$ DamageDone | ValidSource$ Creature | ValidTarget$ You | CombatDamage$ True | TriggerZones$ Command \
| Execute$ Usurp | TriggerDescription$ Whenever a creature deals combat damage to you, its controller becomes the monarch.
SVar:Usurp:DB$ BecomeMonarch | Defined$ TriggeredSourceController";

/// The abilities the Ring gains with each level. The first level is a rule about its bearer.
const RING: [&str; 4] = [
    "Name:The Ring",
    "T:Mode$ Attacks | ValidCard$ Card.YouCtrl+IsRingbearer | TriggerZones$ Command | Execute$ Draw \
| TriggerDescription$ Whenever your ring-bearer attacks, draw a card, then discard a card.
SVar:Draw:DB$ Draw | Defined$ You | NumCards$ 1 | SubAbility$ Discard
SVar:Discard:DB$ Discard | Defined$ You | NumCards$ 1 | Mode$ TgtChoose",
    "",
    "T:Mode$ DamageDone | ValidSource$ Card.YouCtrl+IsRingbearer | ValidTarget$ Player | CombatDamage$ True \
| TriggerZones$ Command | Execute$ Lose | TriggerDescription$ Whenever your Ring-bearer deals combat damage to a \
player, each opponent loses 3 life.
SVar:Lose:DB$ LoseLife | Defined$ Opponent | LifeAmount$ 3",
];

/// What the Ring gains third. Its effect is in `effects/named.rs`.
const BLOCKED: &str = "Mode$ Blocks | ValidCard$ Creature | ValidBlocked$ Card.YouCtrl+IsRingbearer \
| TriggerZones$ Command | TriggerDescription$ Whenever your Ring-bearer becomes blocked a creature, that creature's \
controller sacrifices it at the end of combat.";

/// Its trigger is gone at the highest speed.
const SPEED: &str = "Name:Start Your Engines!";
const MAX_SPEED: &str = "Name:Max Speed!";
const FASTER: &str = "Mode$ LifeLostAll | ValidPlayer$ Opponent | TriggerZones$ Command | ActivationLimit$ 1 \
| PlayerTurn$ True | CheckSVar$ Count$YourSpeed | SVarCompare$ LT4 | TriggerDescription$ Whenever one or more \
opponents lose life during your turn, if your speed is less than 4, your speed increases by 1. This ability triggers \
only once each turn.";

const RADIATION: &str = "Name:Radiation";
const IRRADIATED: &str = "Mode$ Phase | Phase$ Main1 | ValidPlayer$ You | TriggerZones$ Command \
| TriggerDescription$ At the beginning of your precombat main phase, if you have any rad counters, mill that many \
cards. For each nonland card milled this way, you lose 1 life and a rad counter.";

const BLESSING: &str = "Name:City's Blessing";
const BLESSED: &str = "You have the city's blessing for the rest of the game.";
const STORY: &str = "Name:An Enduring Story";
const STORIED: &str = "You have an enduring story for the rest of the game.";
const BEARER: &str = "Your Ring-bearer is legendary and can't be blocked by creatures with greater power.";
/// Only shows where the counter is.
const SPROCKETS: &str = "Name:Contraption Sprockets";

/// What lasts for a player as long as they are in the game.
#[derive(Clone, Debug, Default)]
pub struct Standing {
    /// How often the Ring has tempted them.
    pub tempted: i32,
    pub blessed: bool,
    /// Whether they have an enduring story.
    pub storied: bool,
    pub speed: i32,
    /// Objects that stand for something in the command zone, also while they are not there.
    tokens: Vec<(Kind, CardId)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Monarch,
    Ring,
    Blessing,
    Story,
    Speed,
    Radiation,
    Sprockets,
    Initiative,
    Commander,
}

impl Standing {
    /// What is left of it in a new game. Java: `RestartGameEffect` leaves out the speed.
    pub(crate) fn begin_again(&self) -> Self {
        Self { speed: self.speed, ..Self::default() }
    }
}

/// CR 702.179e
pub(crate) const MAX: i32 = 4;

/// Rules for an object in the command zone that needs tokens.
pub(crate) fn scripted(script: &str, types: &TypeLists, tokens: Tokens<'_>) -> Lowered<Arc<CardRules>> {
    let (raw, _) = RawCard::parse(script);
    let (card, _) = compile(&raw, types, |_| None);
    let face = card.face(0).ok_or("object without a face")?;
    let l = Lower { in_effect: true, ..Lower::new(face, types, tokens) };
    l.face().map(Arc::new).map_err(|missing| missing.join(", "))
}

/// Rules for an object in the command zone, maybe with a trigger whose effect is not in the script.
fn rules(script: &str, extra: Option<(&str, Arc<dyn Act>)>) -> Arc<CardRules> {
    let types = TypeLists::default();
    let (raw, _) = RawCard::parse(script);
    let (card, _) = compile(&raw, &types, |_| None);
    let face = card.face(0).expect("a face");
    let none = |name: &str| Err(format!("token {name}"));
    let l = Lower { in_effect: true, ..Lower::new(face, &types, &none) };
    let mut rules = l.face().unwrap_or_else(|m| panic!("{}: {m:?}", face.name));
    rules.triggers.extend(extra.map(|(line, act)| {
        let trigger = l.overridden(line, simple(Op::Act(act)));
        Arc::new(trigger.unwrap_or_else(|m| panic!("{}: {m}", face.name)))
    }));
    Arc::new(rules)
}

/// The same with words for what the rules of the game say about it.
fn saying(words: &str, rules: Arc<CardRules>) -> Arc<CardRules> {
    let mut rules = Arc::unwrap_or_clone(rules);
    rules.says.push(words.to_owned());
    Arc::new(rules)
}

fn ring(level: usize) -> Arc<CardRules> {
    static LEVELS: OnceLock<Vec<Arc<CardRules>>> = OnceLock::new();
    let levels = LEVELS.get_or_init(|| {
        let blocked = |n| (n >= 3).then(|| (BLOCKED, named::doom()));
        (1..=RING.len()).map(|n| saying(BEARER, rules(&RING[..n].join("\n"), blocked(n)))).collect()
    });
    Arc::clone(&levels[level.clamp(1, levels.len()) - 1])
}

/// Made once each: an ability that triggers once each turn has to stay the same one.
fn fixed(kind: Fixed) -> Arc<CardRules> {
    static RULES: OnceLock<[Arc<CardRules>; 7]> = OnceLock::new();
    let all = RULES.get_or_init(|| {
        [
            rules(MONARCH, None),
            saying(BLESSED, rules(BLESSING, None)),
            rules(SPEED, Some((FASTER, named::faster()))),
            rules(MAX_SPEED, None),
            rules(RADIATION, Some((IRRADIATED, named::irradiate()))),
            rules(SPROCKETS, None),
            saying(STORIED, rules(STORY, None)),
        ]
    });
    Arc::clone(&all[kind as usize])
}

const VARIANTS: [Variant; 5] =
    [Variant::Commander, Variant::Brawl, Variant::Oathbreaker, Variant::TinyLeaders, Variant::DuelCommander];

/// What the commanders of a game say. Java: `Player.createCommanderEffect`.
fn commander_rules(variant: Variant) -> Arc<CardRules> {
    static RULES: OnceLock<Vec<Arc<CardRules>>> = OnceLock::new();
    let all = RULES.get_or_init(|| VARIANTS.iter().map(|v| rules(&commander_script(*v), None)).collect());
    let at = VARIANTS.iter().position(|v| *v == variant).unwrap_or(0);
    Arc::clone(&all[at])
}

fn commander_script(variant: Variant) -> String {
    let mut script = String::from("Name:Commander Effect\n");
    let mut valid = "Card.IsCommander+YouOwn";
    if variant == Variant::Oathbreaker {
        // signature spells can only reside on the stack or in the command zone. Java's `Spell` is a matter of the
        // type, so it is an instant or a sorcery here (the oathbreaker is a spell on the stack too)
        let spell = "Instant.IsCommander+YouOwn,Sorcery.IsCommander+YouOwn";
        script += &format!(
            "R:Event$ Moved | ValidCard$ {spell} | Secondary$ True | Destination$ Graveyard,Exile,Hand,Library \
| ReplaceWith$ Signature | Description$ If a signature spell would be put into another zone from the stack, put it \
into the command zone instead.
SVar:Signature:DB$ ChangeZone | Origin$ Stack | Destination$ Command | Defined$ ReplacedCard
S:Mode$ CantBeCast | ValidCard$ {spell} | EffectZone$ Command \
| IsPresent$ Permanent.IsCommander+YouOwn+YouCtrl | PresentZone$ Battlefield | PresentCompare$ EQ0 \
| Description$ Signature spell can only be cast if your oathbreaker is on the battlefield under your control.
"
        );
        valid = "Permanent.IsCommander+YouOwn";
    }
    let (to, text) = match variant {
        Variant::TinyLeaders => (
            "Graveyard,Exile",
            "If a commander would be put into its owner's graveyard or exile from anywhere, that player may put it \
into the command zone instead.",
        ),
        Variant::Oathbreaker => (
            "Graveyard,Exile,Hand,Library",
            "If a commander would be exiled or put into hand, graveyard, or library from anywhere, that player may \
put it into the command zone instead.",
        ),
        _ => (
            "Hand,Library",
            "If a commander would be put into its owner's hand or library from anywhere, its owner may put it into \
the command zone instead.",
        ),
    };
    script += &format!(
        "R:Event$ Moved | ValidCard$ {valid} | Destination$ {to} | Optional$ True | OptionalDecider$ You \
| ReplaceWith$ Back | Description$ {text}
SVar:Back:DB$ ChangeZone | Origin$ Battlefield,Graveyard,Exile,Library,Hand | Destination$ Command \
| Defined$ ReplacedCard
"
    );
    script
}

/// In the order of the list above.
#[derive(Clone, Copy)]
enum Fixed {
    Monarch,
    Blessing,
    Speed,
    MaxSpeed,
    Radiation,
    Sprockets,
    Story,
}

impl Game {
    /// CR 903.9b: the owner of a commander can put it into the command zone instead of a hand or library.
    ///
    /// Java: `Player.createCommanderEffect`.
    pub(crate) fn allow_commanders(&mut self, p: PlayerId) {
        self.designate(p, Kind::Commander, commander_rules(self.variant));
    }

    /// Puts an object with these rules into a player's command zone, always the same one for the
    /// same kind.
    fn designate(&mut self, p: PlayerId, kind: Kind, rules: Arc<CardRules>) {
        let known = self.player(p).standing.tokens.iter().find(|(k, _)| *k == kind).map(|(_, id)| *id);
        let id = known.unwrap_or_else(|| {
            let id = self.create(Arc::clone(&rules), p, Zone::Nowhere, false);
            self.player_mut(p).standing.tokens.push((kind, id));
            id
        });
        let card = self.card_mut(id);
        (card.printed, card.rules) = (Arc::clone(&rules), rules);
        if card.zone != Zone::Command {
            card.zone = Zone::Command;
            self.player_mut(p).command.push(id);
        }
    }

    /// Whether this is something in the command zone that is no card: an effect, an emblem, or what stands for
    /// something that a player is or has.
    pub fn is_effect(&self, id: CardId) -> bool {
        self.card(id).effect_of.is_some() || self.is_designation(id)
    }

    /// Whether this is the object that stands for something a player is or has.
    pub(crate) fn is_designation(&self, id: CardId) -> bool {
        self.players.iter().any(|p| p.standing.tokens.iter().any(|(_, token)| *token == id))
    }

    fn lose_designation(&mut self, p: PlayerId, kind: Kind) {
        if let Some((_, id)) = self.player(p).standing.tokens.iter().copied().find(|(k, _)| *k == kind) {
            self.card_mut(id).zone = Zone::Nowhere;
            self.player_mut(p).command.retain(|c| *c != id);
        }
    }

    pub(crate) fn pass_initiative(&mut self, p: PlayerId, rules: Arc<CardRules>) {
        if let Some(previous) = self.initiative {
            self.lose_designation(previous, Kind::Initiative);
        }
        self.designate(p, Kind::Initiative, rules);
    }

    /// Java: `GameAction.becomeMonarch`.
    pub(crate) fn become_monarch(&mut self, p: PlayerId) {
        if self.monarch == Some(p) || self.player(p).lost || self.is_odd(Quirk::NeverMonarch, None, Some(p)) {
            return;
        }
        if let Some(previous) = self.monarch {
            self.lose_designation(previous, Kind::Monarch);
        }
        self.designate(p, Kind::Monarch, fixed(Fixed::Monarch));
        self.monarch = Some(p);
        self.note(crate::log::Kind::Game, |s| s.player(p).verb("becomes").t(" the monarch"));
        self.deed_event(Deed::BecomeMonarch, p, Vec::new(), 0);
    }

    /// CR 724.4: if the monarch leaves, the active player becomes the monarch, or else the next one.
    pub(crate) fn replace_lost_monarch(&mut self) {
        if let Some(p) = self.monarch.filter(|p| self.player(*p).lost) {
            let next = if self.active == p { self.next_player(p) } else { self.active };
            self.become_monarch(next);
        }
    }

    /// The Ring gains its next ability. Java: `Player.setRingLevel`.
    pub(crate) fn raise_ring(&mut self, p: PlayerId) {
        let standing = &mut self.player_mut(p).standing;
        standing.tempted += 1;
        let level = usize::try_from(standing.tempted).unwrap_or(1);
        self.designate(p, Kind::Ring, ring(level));
    }

    /// Players with ten permanents, one of them with ascend, get the city's blessing.
    pub(crate) fn bless(&mut self) {
        for p in self.alive() {
            let own = |g: &Self, id: &CardId| g.card(*id).controller == p;
            // a plane that is face up counts too. Java: `CardFactoryUtil`, `Ascend` for `card.isPlane()`
            let planes = self.active_planes().iter();
            let ascends = self.battlefield.iter().chain(planes).any(|id| own(self, id) && self.has(*id, Kw::Ascend));
            if ascends && !self.player(p).standing.blessed {
                self.try_bless(p);
            }
            if !self.player(p).standing.storied {
                self.begin_story(p);
            }
        }
    }

    /// Three artifacts, legendary permanents or Sagas, and one permanent with storied. Java: `Storied` in
    /// `CardFactoryUtil`.
    fn begin_story(&mut self, p: PlayerId) {
        let own = || self.battlefield.iter().copied().filter(|id| self.card(*id).controller == p);
        let historic = || own().filter(|id| crate::chars::is_historic(&self.card(*id).rules.types));
        if own().any(|id| self.has(id, Kw::Storied)) && historic().count() >= 3 {
            self.designate(p, Kind::Story, fixed(Fixed::Story));
            self.player_mut(p).standing.storied = true;
            self.note(crate::log::Kind::Game, |s| s.player(p).verb("has").t(" an enduring story"));
            self.refresh();
        }
    }

    pub(crate) fn try_bless(&mut self, p: PlayerId) {
        let permanents = self.battlefield.iter().filter(|id| self.card(**id).controller == p).count();
        if permanents >= 10 && !self.player(p).standing.blessed {
            self.designate(p, Kind::Blessing, fixed(Fixed::Blessing));
            self.player_mut(p).standing.blessed = true;
            self.note(crate::log::Kind::Game, |s| s.player(p).verb("gets").t(" the city's blessing"));
            self.refresh();
        }
    }

    /// Java: `Player.createContraptionSprockets`.
    pub(crate) fn show_sprockets(&mut self, p: PlayerId) {
        self.designate(p, Kind::Sprockets, fixed(Fixed::Sprockets));
    }

    /// Rad counters come with an ability that takes them away again. Java: `Player.createRadiationEffect`.
    pub(crate) fn update_radiation(&mut self, p: PlayerId) {
        let has = self.count_on(Target::Player(p), &rad()) > 0;
        let there = self.player(p).standing.tokens.iter().any(|(k, _)| *k == Kind::Radiation);
        if has && !there {
            self.designate(p, Kind::Radiation, fixed(Fixed::Radiation));
        } else if there && !has {
            self.lose_designation(p, Kind::Radiation);
            self.player_mut(p).standing.tokens.retain(|(k, _)| *k != Kind::Radiation);
        }
    }

    /// Java: `Game.setDayTime`.
    pub(crate) fn set_night(&mut self, night: bool) {
        if self.is_odd(if night { Quirk::StaysDay } else { Quirk::StaysNight }, None, None) {
            return;
        }
        let before = self.night.replace(night);
        if before == Some(night) {
            return;
        }
        self.note(crate::log::Kind::Game, |s| s.t(if night { "It becomes night" } else { "It becomes day" }));
        if before.is_some() {
            self.deed_event(Deed::ChangeTime, self.active, Vec::new(), 0);
        }
    }

    /// CR 502.2: it depends on how many spells the last turn's player cast.
    pub(crate) fn pass_time(&mut self, spells: usize) {
        match self.night {
            Some(false) if spells == 0 => self.set_night(true),
            Some(true) if spells > 1 => self.set_night(false),
            _ => {}
        }
    }

    /// Java: `Player.increaseSpeed` and `decreaseSpeed`.
    pub(crate) fn change_speed(&mut self, p: PlayerId, by: i32) {
        let old = self.player(p).standing.speed;
        let new = (old + by).min(MAX);
        // it cannot fall below one
        if new == old || by < 0 && new < 1 {
            return;
        }
        self.player_mut(p).standing.speed = new;
        self.note(crate::log::Kind::Game, |s| s.player(p).verb("has").text(format!(" speed {new}")));
        let kind = if new == MAX { Fixed::MaxSpeed } else { Fixed::Speed };
        self.designate(p, Kind::Speed, fixed(kind));
    }

    /// CR 704.5z. True if somebody's engines started.
    pub(crate) fn start_engines(&mut self) -> bool {
        let starts = |g: &Self, p: PlayerId| {
            let own = |id: &&CardId| g.card(**id).controller == p && g.has(**id, Kw::StartYourEngines);
            g.player(p).standing.speed == 0 && g.battlefield.iter().any(|id| own(&id))
        };
        let players: Vec<_> = self.alive().into_iter().filter(|p| starts(self, *p)).collect();
        for p in &players {
            self.change_speed(*p, 1);
        }
        !players.is_empty()
    }

    /// Abilities that trigger at the end of this combat.
    pub(crate) fn combat_ends(&mut self) {
        let due: Vec<PendingTrigger> = std::mem::take(&mut self.at_end_of_combat);
        self.pending.extend(due);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_playable() {
        let triggers = |k| fixed(k).triggers.len();
        use Fixed::{Blessing, MaxSpeed, Monarch, Radiation, Speed};
        assert_eq!([Monarch, Blessing, Speed, MaxSpeed, Radiation].map(triggers), [2, 0, 1, 0, 1]);
        assert_eq!([1, 2, 3, 4, 9].map(|n| ring(n).triggers.len()), [0, 1, 2, 3, 3]);
    }
}
