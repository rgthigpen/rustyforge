//! Everything there is to know about a game in progress.
//!
//! The whole state is plain data: cloning a [`Game`] gives an independent copy to search from.

use std::sync::Arc;

use forge_cards::mana::Colors;
use forge_cards::types::TypeLine;

use crate::damage::Hit;
use crate::events::Batch;
use crate::lasting::Until;
use crate::replace::{Attempt, Replacement};
use crate::rng::JavaRandom;
use crate::rules::{CardRules, CounterKind, Effect, KwSet, Phase, Trigger, Zone};
use crate::triggers::{Delayed, Waiting};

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
}

/// What was chosen for a card to refer to later.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chosen {
    pub colors: Colors,
    pub kind: Option<String>,
    pub player: Option<PlayerId>,
    pub cards: Vec<Obj>,
}

/// What a permanent currently is, after continuous effects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chars {
    pub power: i32,
    pub toughness: i32,
    pub kws: KwSet,
}

#[derive(Clone, Debug)]
pub struct Card {
    /// What the card itself says, before anything changes it.
    pub printed: Arc<CardRules>,
    /// What it is now: types, colours and abilities after continuous effects. [`Game::refresh`]
    /// starts over from `printed`, so a change has to be applied there.
    pub rules: Arc<CardRules>,
    pub owner: PlayerId,
    pub controller: PlayerId,
    pub zone: Zone,
    pub stay: u32,
    pub token: bool,
    pub now: Chars,
    pub tapped: bool,
    /// It does not untap in its controller's next untap step.
    pub stays_tapped: bool,
    /// Under its controller's control since their turn began.
    pub settled: bool,
    pub damage: i32,
    pub deathtouched: bool,
    pub counters: Vec<(CounterKind, i32)>,
    pub attached_to: Option<CardId>,
    pub entered_turn: u32,
    pub timestamp: u64,
    pub x_paid: i32,
    pub kicked: bool,
    /// Cards and players its abilities refer to later. Lasts while it stays in this zone.
    pub remembered: Vec<Target>,
    pub chosen: Chosen,
    /// Cards its abilities have set aside to refer to later, apart from what it remembers.
    pub imprinted: Vec<Target>,
    /// What exiled it, for abilities about the cards exiled with something.
    pub exiled_with: Option<Obj>,
    /// The zone it came from when it last moved, and how.
    pub came_from: Option<Zone>,
    pub how: Option<Moved>,
    /// Uses this turn of abilities that have a limit.
    pub uses: Vec<(AbilityRef, u32)>,
    /// What it was just before it last moved.
    pub last: Option<Arc<Snap>>,
    /// Set for an effect in the command zone: the card it came from.
    pub effect_of: Option<Arc<Snap>>,
    /// What was resolving when such an effect was made.
    pub made_during: Option<u64>,
    pub chosen_number: Option<i32>,
    /// How much damage it can still take care of.
    pub shield: Option<i32>,
}

impl Card {
    pub fn counters(&self, kind: &CounterKind) -> i32 {
        self.counters.iter().find(|(k, _)| k == kind).map_or(0, |(_, n)| *n)
    }
}

/// A special way of reaching a graveyard, which some cards ask about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
    Discarded,
    Milled,
    Surveilled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbilityRef {
    Activated(usize),
    Trigger(usize),
}

/// A card as it was at one moment, for "last known information".
#[derive(Clone, Debug)]
pub struct Snap {
    pub obj: Obj,
    pub rules: Arc<CardRules>,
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
    /// Enchanted by an Aura, equipped by an Equipment.
    pub enchanted: bool,
    pub equipped: bool,
    pub attacking: bool,
    pub blocking: bool,
    pub entered_this_turn: bool,
    pub x_paid: i32,
    pub kicked: bool,
    pub remembered: Vec<Target>,
    pub chosen: Chosen,
    pub imprinted: Vec<Target>,
    pub exiled_with: Option<Obj>,
    pub came_from: Option<Zone>,
    pub how: Option<Moved>,
    pub uses: Vec<(AbilityRef, u32)>,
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
            now: Chars { power: rules.power, toughness: rules.toughness, kws: rules.kws },
            tapped: false,
            counters: Vec::new(),
            attached_to: None,
            enchanted: false,
            equipped: false,
            attacking: false,
            blocking: false,
            entered_this_turn: false,
            x_paid: 0,
            kicked: false,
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

#[derive(Clone, Debug, Default)]
pub struct Player {
    pub name: String,
    pub life: i32,
    /// Top card first, as in Forge.
    pub library: Vec<CardId>,
    pub hand: Vec<CardId>,
    pub graveyard: Vec<CardId>,
    pub exile: Vec<CardId>,
    /// Effects left behind by what this player cast or used.
    pub command: Vec<CardId>,
    /// White, blue, black, red, green, colorless.
    pub pool: [i32; 6],
    pub lands_played: u32,
    /// Cards drawn this turn, those in the draw step, and those discarded.
    pub drawn: i32,
    pub drawn_in_step: i32,
    pub surveilled: i32,
    pub discarded: i32,
    pub drew_from_empty: bool,
    /// Damage dealt to this player this turn.
    pub damage_taken: i32,
    pub lost: bool,
}

/// What an ability remembers about the event that triggered it.
#[derive(Clone, Debug, Default)]
pub struct Cause {
    pub card: Option<Arc<Snap>>,
    /// The card after it moved, if the event was a move.
    pub moved: Option<Obj>,
    pub target: Option<Target>,
    pub target_snap: Option<Arc<Snap>>,
    pub player: Option<PlayerId>,
    pub defender: Option<PlayerId>,
    pub amount: i32,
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
    pub kicked: bool,
    pub cause: Option<Arc<Cause>>,
    /// Life lost because of the last such effect of this spell or ability.
    pub life_lost: i32,
    /// Everything the spell or ability targets, once that is settled.
    pub targets: Vec<Target>,
    /// Damage that will be dealt at the same time by a later effect.
    pub gathered: Option<Vec<Hit>>,
    /// What a delayed trigger was told to remember.
    pub recalled: Vec<Target>,
    pub recalled_amount: i32,
    /// While a replacement effect is applied: the event it changes.
    pub attempt: Option<Box<Attempt>>,
    /// Whether it counts cards as they were before the event that it changes.
    pub before_event: bool,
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
}

#[derive(Clone, Debug)]
pub struct StackItem {
    /// The card, if this is a spell.
    pub spell: Option<CardId>,
    pub ctx: Ctx,
    pub steps: Vec<Step>,
    /// Set for triggered abilities.
    pub trigger: Option<Arc<Trigger>>,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct PendingTrigger {
    pub trigger: Arc<Trigger>,
    pub ctx: Ctx,
    /// Its place among the abilities of its source.
    pub index: Option<usize>,
}

impl PendingTrigger {
    pub(crate) fn as_choice(&self) -> crate::Choice {
        let cause = self.ctx.cause.as_deref();
        let card = cause.and_then(|c| c.card.as_ref()).map(|s| Target::Card(s.obj));
        let mut about: Vec<_> = card.into_iter().chain(cause.and_then(|c| c.target)).collect();
        if about.is_empty() {
            about.extend(cause.and_then(|c| c.player).map(Target::Player));
        }
        crate::Choice::Trigger { source: self.ctx.source.obj.id, about, text: self.trigger.text.clone() }
    }
}

/// A change to particular permanents from a spell or ability that has resolved.
#[derive(Clone, Debug)]
pub struct Lasting {
    pub affected: Vec<Obj>,
    pub power: i32,
    pub toughness: i32,
    pub kws: KwSet,
    pub until_end_of_turn: bool,
}

/// A card that changed zones this turn.
#[derive(Clone, Debug)]
pub struct MoveNote {
    pub before: Arc<Snap>,
    pub after: Arc<Snap>,
    pub from: Zone,
    pub to: Zone,
}

/// Cards moved "until this leaves the battlefield", each with the zone it goes back to.
#[derive(Clone, Debug)]
pub struct UntilLeft {
    pub host: Obj,
    pub cards: Vec<(Obj, Zone)>,
}

#[derive(Clone, Debug)]
pub struct Attack {
    pub attacker: Obj,
    pub defender: PlayerId,
    pub blocked: bool,
    /// In the order damage is assigned.
    pub blockers: Vec<Obj>,
}

#[derive(Clone, Debug, Default)]
pub struct Combat {
    pub attacks: Vec<Attack>,
    pub dealt_first_strike: Vec<Obj>,
}

/// How a game ended. `None` is a draw.
pub type Winner = Option<PlayerId>;

#[derive(Clone, Debug)]
pub struct Game {
    pub players: Vec<Player>,
    pub cards: Vec<Card>,
    /// In the order the permanents entered.
    pub battlefield: Vec<CardId>,
    pub stack: Vec<StackItem>,
    pub turn: u32,
    pub active: PlayerId,
    pub phase: Phase,
    pub combat: Option<Combat>,
    pub lasting: Vec<Lasting>,
    pub pending: Vec<PendingTrigger>,
    /// What happened and has not been looked at for triggers yet, or whose triggers were found but
    /// are not waiting for the stack yet.
    pub waiting: Vec<Waiting>,
    pub delayed: Vec<Delayed>,
    /// While something resolves or is paid for, triggers have to wait.
    pub frozen: bool,
    /// Uses this turn of triggers whose source is gone.
    pub gone_uses: Vec<(Obj, AbilityRef, u32)>,
    /// What cards that have left remember and have imprinted since. All their abilities share it.
    pub gone_memory: Vec<(Obj, Vec<Target>, Vec<Target>)>,
    /// The cards that are moving at the same time right now.
    pub open_batch: Option<Batch>,
    /// Whose turns come next, the last one first. The first one is the normal turn after those.
    pub extra_turns: Vec<PlayerId>,
    /// Which phase comes next after a phase, if not the usual one. The last ones count first.
    pub extra_phases: Vec<(Phase, Phase)>,
    /// Effects in the command zone that end at some point.
    pub until: Vec<Until>,
    /// A number for the spell or ability that is resolving, if any.
    pub resolving: Option<u64>,
    /// Replacement effects that are being applied. Each gets one chance at an event.
    pub applying: Vec<(CardId, Arc<Replacement>)>,
    /// What left the battlefield during the current effect. Some of its abilities still trigger.
    pub departed: Vec<Arc<Snap>>,
    pub creature_died: bool,
    /// Main phases of this turn that have begun.
    pub mains: u32,
    /// Spells cast this turn, as they were on the stack.
    pub cast_this_turn: Vec<Arc<Snap>>,
    /// Cards that changed zones this turn.
    pub moves: Vec<MoveNote>,
    /// Cards that come back when something leaves the battlefield.
    pub until_left: Vec<UntilLeft>,
    /// Those of them that are about to.
    pub returning: Vec<(Obj, Zone)>,
    /// Spells and abilities that resolved this turn.
    pub resolved: u32,
    pub rng: JavaRandom,
    pub timestamp: u64,
    pub winner: Option<Winner>,
    /// What happened, for people. Off in automatic games.
    pub log: Option<Vec<String>>,
}

impl Game {
    /// A game about to start. Each deck is a name and its cards.
    pub fn new(decks: Vec<(String, Vec<Arc<CardRules>>)>, seed: i64, keep_log: bool) -> Self {
        let mut game = Self {
            players: Vec::new(),
            cards: Vec::new(),
            battlefield: Vec::new(),
            stack: Vec::new(),
            turn: 0,
            active: PlayerId(0),
            phase: Phase::Untap,
            combat: None,
            lasting: Vec::new(),
            pending: Vec::new(),
            waiting: Vec::new(),
            delayed: Vec::new(),
            frozen: false,
            gone_uses: Vec::new(),
            gone_memory: Vec::new(),
            open_batch: None,
            extra_turns: Vec::new(),
            extra_phases: Vec::new(),
            until: Vec::new(),
            resolving: None,
            applying: Vec::new(),
            departed: Vec::new(),
            creature_died: false,
            mains: 0,
            cast_this_turn: Vec::new(),
            moves: Vec::new(),
            until_left: Vec::new(),
            returning: Vec::new(),
            resolved: 0,
            rng: JavaRandom::new(seed),
            timestamp: 0,
            winner: None,
            log: keep_log.then(Vec::new),
        };
        for (i, (name, deck)) in decks.into_iter().enumerate() {
            let owner = PlayerId(u8::try_from(i).expect("at most 256 players"));
            let library = deck.into_iter().map(|rules| game.create(rules, owner, Zone::Library, false)).collect();
            game.players.push(Player { name, life: 20, library, ..Player::default() });
        }
        game
    }

    /// Adds a card without putting it on any zone's list.
    pub fn create(&mut self, rules: Arc<CardRules>, owner: PlayerId, zone: Zone, token: bool) -> CardId {
        let id = CardId(u32::try_from(self.cards.len()).expect("fewer than 2^32 cards"));
        let now = Chars { power: rules.power, toughness: rules.toughness, kws: rules.kws };
        self.cards.push(Card {
            printed: Arc::clone(&rules),
            rules,
            owner,
            controller: owner,
            zone,
            stay: 0,
            token,
            now,
            tapped: false,
            stays_tapped: false,
            settled: false,
            damage: 0,
            deathtouched: false,
            counters: Vec::new(),
            attached_to: None,
            entered_turn: 0,
            timestamp: 0,
            x_paid: 0,
            kicked: false,
            remembered: Vec::new(),
            chosen: Chosen::default(),
            imprinted: Vec::new(),
            exiled_with: None,
            came_from: None,
            how: None,
            uses: Vec::new(),
            last: None,
            effect_of: None,
            made_during: None,
            chosen_number: None,
            shield: None,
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

    /// Players still in the game, the active player first.
    pub fn alive(&self) -> Vec<PlayerId> {
        let n = self.players.len();
        let order = (0..n).map(|i| PlayerId(((usize::from(self.active.0) + i) % n) as u8));
        order.filter(|p| !self.player(*p).lost).collect()
    }

    pub fn opponents(&self, of: PlayerId) -> Vec<PlayerId> {
        self.alive().into_iter().filter(|p| *p != of).collect()
    }

    pub fn next_player(&self, after: PlayerId) -> PlayerId {
        let n = self.players.len();
        (1..=n)
            .map(|i| PlayerId(((usize::from(after.0) + i) % n) as u8))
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

    pub fn on_battlefield(&self, o: Obj) -> bool {
        self.is_current(o) && self.card(o.id).zone == Zone::Battlefield
    }

    pub fn snap(&self, id: CardId) -> Arc<Snap> {
        let c = self.card(id);
        let obj = self.obj(id);
        let attached = |subtype: &str| {
            c.zone == Zone::Battlefield
                && self
                    .battlefield
                    .iter()
                    .map(|b| self.card(*b))
                    .any(|b| b.attached_to == Some(id) && b.rules.types.has_subtype(subtype))
        };
        let attacks = || self.combat.iter().flat_map(|c| &c.attacks);
        Arc::new(Snap {
            obj,
            rules: Arc::clone(&c.rules),
            owner: c.owner,
            controller: c.controller,
            zone: c.zone,
            token: c.token,
            effect: c.effect_of.is_some(),
            now: c.now,
            tapped: c.tapped,
            counters: c.counters.clone(),
            attached_to: c.attached_to,
            enchanted: attached("Aura"),
            equipped: attached("Equipment"),
            attacking: attacks().any(|a| a.attacker == obj),
            blocking: attacks().any(|a| a.blockers.contains(&obj)),
            entered_this_turn: self.turn > 0 && c.entered_turn == self.turn,
            x_paid: c.x_paid,
            kicked: c.kicked,
            remembered: c.remembered.clone(),
            chosen: c.chosen.clone(),
            imprinted: c.imprinted.clone(),
            exiled_with: c.exiled_with,
            came_from: c.came_from,
            how: c.how,
            uses: c.uses.clone(),
        })
    }

    /// Like [`Game::snap`], also working out the size of a card that sets its own, which counts in
    /// every zone. Counting cards uses plain snapshots, or such cards would count each other forever.
    pub(crate) fn sized_snap(&self, id: CardId) -> Arc<Snap> {
        self.sized(self.snap(id))
    }

    pub(crate) fn sized(&self, snap: Arc<Snap>) -> Arc<Snap> {
        let size = if snap.zone == Zone::Battlefield { None } else { self.own_size(&snap) };
        let Some((power, toughness)) = size else { return snap };
        let mut sized = Snap::clone(&snap);
        (sized.now.power, sized.now.toughness) = (power, toughness);
        Arc::new(sized)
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
            Zone::Battlefield => &mut self.battlefield,
            Zone::Stack | Zone::Nowhere => return None,
        })
    }

    pub fn cards_in(&self, zone: Zone) -> Vec<CardId> {
        let from = |list: fn(&Player) -> &Vec<CardId>| self.players.iter().flat_map(list).copied().collect();
        match zone {
            Zone::Library => from(|p| &p.library),
            Zone::Hand => from(|p| &p.hand),
            Zone::Graveyard => from(|p| &p.graveyard),
            Zone::Exile => from(|p| &p.exile),
            Zone::Command => from(|p| &p.command),
            Zone::Battlefield => self.battlefield.clone(),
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

    pub fn say(&mut self, text: impl FnOnce(&Self) -> String) {
        if self.log.is_some() {
            let line = text(self);
            self.log.iter_mut().for_each(|l| l.push(line.clone()));
        }
    }

    pub fn name(&self, id: CardId) -> &str {
        &self.card(id).rules.name
    }

    pub fn target_name(&self, t: Target) -> String {
        match t {
            Target::Card(o) => self.name(o.id).to_owned(),
            Target::Player(p) => self.player(p).name.clone(),
        }
    }

    /// Checks that the state makes sense. Tests run this constantly.
    pub fn check(&self) -> Result<(), String> {
        let mut seen = vec![0u32; self.cards.len()];
        let zones =
            [Zone::Library, Zone::Hand, Zone::Graveyard, Zone::Exile, Zone::Command, Zone::Battlefield, Zone::Stack];
        for zone in zones {
            for id in self.cards_in(zone) {
                seen[id.0 as usize] += 1;
                if self.card(id).zone != zone {
                    return Err(format!("{} is listed in {zone:?} but says {:?}", self.name(id), self.card(id).zone));
                }
            }
        }
        for (i, c) in self.cards.iter().enumerate() {
            let expected = u32::from(c.zone != Zone::Nowhere);
            if seen[i] != expected {
                return Err(format!("{} is in {} zones, not {expected}", c.rules.name, seen[i]));
            }
            if c.counters.iter().any(|(_, n)| *n <= 0) || c.damage < 0 {
                return Err(format!("{} has impossible counters or damage", c.rules.name));
            }
            if c.attached_to.is_some_and(|to| c.zone == Zone::Battlefield && self.card(to).zone != Zone::Battlefield) {
                return Err(format!("{} is attached to something that left", c.rules.name));
            }
        }
        if self.players.iter().any(|p| p.pool.iter().any(|n| *n < 0)) {
            return Err("negative mana".to_owned());
        }
        Ok(())
    }
}
