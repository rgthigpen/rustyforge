//! Planechase (CR 901): the planar deck, the plane that is face up, the planar die.
//!
//! Java: `Player.initPlane`, `planeswalk`, `planeswalkTo` and `leaveCurrentPlane`, `Player.createPlanechaseEffects`,
//! `PlanarDice`, `Game.onPlayerLost` and `PhaseHandler.nextTurn` for who controls the plane.

use std::sync::Arc;

use forge_cards::{CoreType, TriggerType};

use crate::decide::{Choice, Question, Wanted};
use crate::effects::Io;
use crate::events::Arrival;
use crate::log::Kind;
use crate::replace::{Attempt, Outcome, What};
use crate::rules::Zone;
use crate::state::{CardId, Cause, Game, PlayerId, Snap};
use crate::turn::Stop;
use crate::watched::{Die, Key, Thing};

/// The sides of the planar die. Java: `PlanarDice`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanarDie {
    Planeswalk,
    Chaos,
    Blank,
}

impl PlanarDie {
    /// What `Cause::amount` says about a result.
    pub const fn number(self) -> i32 {
        match self {
            Self::Blank => 0,
            Self::Chaos => 1,
            Self::Planeswalk => 2,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Planeswalk => "Planeswalk",
            Self::Chaos => "Chaos",
            Self::Blank => "Blank",
        }
    }

    /// Java: `PlanarDice.smartValueOf`.
    pub fn named(name: &str) -> Option<Self> {
        [Self::Planeswalk, Self::Chaos, Self::Blank].into_iter().find(|d| d.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// What the script of the effect that every player has says. Java: `Player.createPlanechaseEffects`.
pub const PLANAR_DICE: &str = "Name:Planar Dice
ManaCost:no cost
T:Mode$ PlanarDice | Result$ Planeswalk | TriggerZones$ Command | ValidPlayer$ You | Secondary$ True | Execute$ RolledWalk | TriggerDescription$ Whenever you roll the Planeswalker symbol on the planar die, planeswalk.
SVar:RolledWalk:DB$ Planeswalk | Cause$ PlanarDie
A:ST$ RollPlanarDice | Cost$ X | SorcerySpeed$ True | Activator$ Player | SpecialAction$ True | ActivationZone$ Command | SpellDescription$ Roll the planar dice. X is equal to the number of times you have previously taken this action this turn. | CostDesc$ {X}:
SVar:X:Count$PlanarDiceSpecialActionThisTurn
";

impl Game {
    /// Whether this is a plane or a phenomenon.
    pub(crate) fn is_phenomenon(&self, id: CardId) -> bool {
        self.card(id).rules.is(CoreType::Phenomenon)
    }

    /// Makes the game one of Planechase and gives everybody a planar deck made at random, as Forge does for a seat that
    /// brings none. Java: `DeckgenUtil.generatePlanarPool`: between 10 and all the cards that there are, never more than
    /// two phenomena, and each card once. Call it before the game begins.
    pub fn add_random_planar_decks(&mut self) {
        let wanted = |f: &forge_cards::compile::Face| {
            f.types.core.contains(&CoreType::Plane) || f.types.core.contains(&CoreType::Phenomenon)
        };
        let mut names: Vec<String> = self.library.fronts(wanted).into_iter().map(str::to_owned).collect();
        names.sort_unstable();
        self.planechase = true;
        if names.len() <= 10 {
            return;
        }
        for p in self.player_ids().collect::<Vec<_>>() {
            let (mut all, mut deck, mut phenomena) = (names.clone(), Vec::new(), 0);
            let size = self.rng.below(all.len() - 10) + 10;
            while !all.is_empty() && deck.len() < size {
                let name = all.remove(self.rng.below(all.len()));
                let Ok(rules) = self.library.find(&name) else { continue };
                if rules.is(CoreType::Phenomenon) && phenomena < 2 {
                    phenomena += 1;
                    deck.push(rules);
                } else if rules.is(CoreType::Plane) {
                    deck.push(rules);
                }
            }
            let mut ids: Vec<_> =
                deck.into_iter().map(|rules| self.create(rules, p, Zone::PlanarDeck, false)).collect();
            self.rng.shuffle(&mut ids);
            self.player_mut(p).planar_deck = ids;
        }
    }

    /// Whether this ability of a card rolls the planar die, as a special action. Java: `ApiType.RollPlanarDice` with
    /// `SpecialAction`.
    pub fn rolls_planar_die(&self, id: CardId, ability: usize) -> bool {
        let a = &self.card(id).rules.activated[ability];
        a.immediate && matches!(&a.effect.op, crate::rules::Op::Act(act) if act.rolls_planar_die())
    }

    /// The cards of a player's library or planar deck, top first.
    pub(crate) fn deck_of(&self, p: PlayerId, zone: Zone) -> Vec<CardId> {
        if zone == Zone::PlanarDeck { self.player(p).planar_deck.clone() } else { self.player(p).library.clone() }
    }

    /// The planes and phenomena that are face up, as `Game.getActivePlanes` has them.
    pub fn active_planes(&self) -> &[CardId] {
        if self.planechase { &self.player(self.planes_of).planes } else { &[] }
    }

    /// Every player has this effect once the game has begun. Java: `Player.createPlanechaseEffects`.
    fn make_planar_dice(&mut self, p: PlayerId) {
        let Ok(rules) = self.library.token("planar_dice") else { return };
        let id = self.create(rules, p, Zone::Command, false);
        let time = self.tick();
        self.card_mut(id).timestamp = time;
        self.player_mut(p).command.push(id);
    }

    /// Turns the first plane of the deck face up and gives everybody the planar die, as the game begins. Java:
    /// `GameAction.startGame`, `Player.initPlane`.
    pub fn start_planechase(&mut self) {
        if !self.planechase {
            return;
        }
        let first = self.active;
        // a game that is followed from a recording has the first plane face up already
        let placed = self.players.iter().any(|p| !p.planes.is_empty());
        if !placed {
            self.planes_of = first;
        }
        // phenomena that come first go to the bottom, one by one
        let mut tries = if placed { 0 } else { self.player(first).planar_deck.len() };
        while tries > 0 && !self.player(first).planar_deck.is_empty() {
            tries -= 1;
            let top = self.player(first).planar_deck[0];
            if self.is_phenomenon(top) {
                let deck = &mut self.player_mut(first).planar_deck;
                deck.remove(0);
                deck.push(top);
            } else {
                let old = self.snap(top);
                self.put_silently(top, &old, Zone::Command);
                self.player_mut(first).planes.push(top);
                break;
            }
        }
        for p in self.player_ids().collect::<Vec<_>>() {
            self.make_planar_dice(p);
        }
        self.refresh();
    }

    /// Takes a plane to the command zone, with nothing happening because of it.
    fn put_silently(&mut self, id: CardId, old: &Arc<Snap>, to: Zone) {
        self.put(id, old, to, Arrival::default());
    }

    /// Java: `Player.planeswalk`. The top plane of the deck, or nothing if there is none.
    pub(crate) fn planeswalk(&mut self, io: Io<'_, '_>, p: PlayerId) -> Result<(), Stop> {
        let Some(top) = self.player(p).planar_deck.first().copied() else { return Ok(()) };
        self.planeswalk_to(io, p, &[top])
    }

    /// Java: `Player.planeswalkTo`. Turns these face up.
    pub(crate) fn planeswalk_to(&mut self, io: Io<'_, '_>, p: PlayerId, destinations: &[CardId]) -> Result<(), Stop> {
        for id in destinations {
            self.note(Kind::Other, |s| s.player(p).verb("planeswalks").t(" to ").real(*id));
            // each is face up where its owner keeps its cards
            let (was, there) = (self.obj(*id), self.card(*id).zone == Zone::Command);
            // it is in the command zone of whoever controls it, and the walker's is another one
            let kept = self.card(*id).controller != p;
            self.arrive(io, &[*id], Zone::Command, Arrival::default())?;
            // a move to another command zone is one that its own static abilities see: what Gardens of Tranquil Repose
            // remembers is forgotten (`GameAction.changeZone` only suppresses it for the same zone; seed rec-p6200, game 95)
            if there && kept {
                let rules = Arc::clone(&self.card(*id).rules);
                let leaves = |t: &&Arc<crate::rules::Trigger>| {
                    t.immediate
                        && matches!(&t.event, crate::rules::Event::ZoneChange { from: Some(f), .. } if f[..] == [Zone::Command])
                };
                for t in rules.triggers.iter().filter(leaves) {
                    let ctx = self.ctx(*id);
                    self.trigger_now(io, t, ctx)?;
                }
            }
            // a plane that is face up already is a new card in Java, which keeps what was exiled with it
            // (`CardCopyService.copyCard`, `GameAction.changeZone`: The Matrix of Time, seed 97400, game 261)
            if there && self.obj(*id) != was {
                let now = self.obj(*id);
                for card in &mut self.cards {
                    if card.exiled_with == Some(was) {
                        card.exiled_with = Some(now);
                    }
                }
            }
            // a plane that was there already is a new card in Java, whose owner controls it until the turn changes
            // (The Bean, seed 97400, game 234)
            let card = self.card_mut(*id);
            (card.controller, card.own_controller) = (card.owner, card.owner);
            // both are collections that hold a card once (`CardCollection`): Norn's Seedcore never forgets what it found,
            // so the next planeswalk goes to that plane again, and it is there once
            let player = self.player_mut(p);
            for list in [&mut player.planes, &mut player.planeswalked_to] {
                if !list.contains(id) {
                    list.push(*id);
                }
            }
        }
        self.planes_of = p;
        let cards: Vec<_> = destinations.iter().map(|id| Thing::Card(self.snap(*id))).collect();
        let cause = Cause { player: Some(p), ..Cause::default() }.with(Key::Cards, cards);
        self.happen_watched(TriggerType::PlaneswalkedTo, cause);
        Ok(())
    }

    /// Java: `Player.leaveCurrentPlane`. What is face up goes to the bottom of the deck of its owner.
    pub(crate) fn leave_current_plane(&mut self, io: Io<'_, '_>, p: PlayerId) -> Result<(), Stop> {
        let planes = self.player(p).planes.clone();
        let cards: Vec<_> = planes.iter().map(|id| Thing::Card(self.snap(*id))).collect();
        let cause = Cause { player: Some(p), ..Cause::default() }.with(Key::Cards, cards);
        // Java clears who controls them as they leave, and abilities that wait for the stack to be free are looked for
        // only after that: they are their owner's
        let own = |g: &mut Self| {
            for id in &planes {
                let card = g.card_mut(*id);
                (card.controller, card.own_controller) = (card.owner, card.owner);
            }
        };
        if self.frozen {
            own(self);
        }
        self.happen_watched(TriggerType::PlaneswalkedFrom, cause);
        // what triggers on it is looked for while the planes are still where their abilities work
        self.collect_triggers(false);
        own(self);
        for id in planes {
            let how = Arrival { position: -1, ..Arrival::default() };
            self.arrive(io, &[id], Zone::PlanarDeck, how)?;
        }
        self.player_mut(p).planes.clear();
        Ok(())
    }

    /// Whoever's turn it is controls the plane. Java: `PhaseHandler.nextTurn`.
    pub(crate) fn planes_to(&mut self, next: PlayerId) {
        if !self.planechase {
            return;
        }
        for id in self.active_planes().to_vec() {
            let card = self.card_mut(id);
            let was = card.controller;
            (card.controller, card.own_controller) = (next, next);
            // `GameAction.controllerChangeZoneCorrection` moves it to the command zone of the new controller and runs
            // `ChangesController`, so Zidane, Tantalus Thief makes a Treasure for a plane of its controller (seed 97200,
            // game 59)
            if was != next {
                self.changed_sides_event(id, was);
            }
        }
    }

    /// What happens to the planes when a player has left. Java: `Game.onPlayerLost`, CR 901.6 and 901.10.
    pub(crate) fn planes_after_loss(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        controlled: bool,
        leaving: &[Arc<Snap>],
    ) -> Result<(), Stop> {
        if !self.planechase {
            return Ok(());
        }
        // the next one in turn order who stays becomes the planar controller
        if controlled {
            let next = self.next_player(p);
            for id in self.active_planes().to_vec() {
                if self.card(id).owner != p {
                    let card = self.card_mut(id);
                    (card.controller, card.own_controller) = (next, next);
                }
            }
        }
        // what they owned leaves with them, and whoever has the turn goes on to the next plane
        if !leaving.is_empty() {
            let controller = if self.active == p { self.next_player(p) } else { self.active };
            let ids: Vec<_> = leaving.iter().map(|s| s.obj.id).collect();
            self.player_mut(controller).planes.retain(|id| !ids.contains(id));
            let cards = leaving.iter().cloned().map(Thing::Card);
            let cause = Cause { player: Some(p), ..Cause::default() }.with(Key::Cards, cards);
            self.happen_watched(TriggerType::PlaneswalkedFrom, cause);
            self.planeswalk(io, controller)?;
        }
        Ok(())
    }

    /// Java: `PlanarDice.roll`.
    pub(crate) fn roll_planar(&mut self, io: Io<'_, '_>, p: PlayerId) -> Result<PlanarDie, Stop> {
        let (mut rolls, mut ignore) = (1, 0);
        let mut event = Attempt::about_player(p, What::PlanarRoll { rolls, ignore });
        if self.replace(io, &mut event)? == Some(Outcome::Updated)
            && let What::PlanarRoll { rolls: r, ignore: i } = event.what
        {
            (rolls, ignore) = (r, i);
        }
        let mut results = Vec::new();
        for _ in 0..rolls {
            let i = self.planar_roll_number(io, p);
            self.player_mut(p).rolls += 1;
            results.push(match i {
                0 => PlanarDie::Planeswalk,
                1 => PlanarDie::Chaos,
                _ => PlanarDie::Blank,
            });
        }
        for _ in 0..ignore {
            if results.len() < 2 {
                break;
            }
            let choices = results.iter().map(|d| Choice::Text(d.name().to_owned())).collect();
            let picked = self.ask(io, p, Question::Choose(Wanted::Name), None, choices, 1, 1)?;
            results.remove(picked.first().copied().unwrap_or(0));
        }
        let Some(mut result) = results.first().copied() else { return Ok(PlanarDie::Blank) };
        let mut event = Attempt::about_player(p, What::PlanarResult(result));
        if self.replace(io, &mut event)? == Some(Outcome::Updated)
            && let What::PlanarResult(d) = event.what
        {
            result = d;
        }
        self.note(Kind::Other, |s| s.player(p).verb("rolls").text(format!(" the planar die: {}", result.name())));
        let n = self.last_planar.map_or(0, |(.., n)| n) + 1;
        self.last_planar = Some((p, result, n));
        self.planar_log.push((p, result, self.turn));
        let cause = Cause { player: Some(p), amount: result.number(), ..Cause::default() }
            .with(Key::Player, [Thing::Player(p)]);
        self.happen_watched(TriggerType::PlanarDice, cause);
        // the planar die is also a die with six sides, which nothing says anything about
        for _ in 0..rolls {
            let die = Die { sides: 6, ..Die::default() };
            let cause =
                Cause { player: Some(p), die: Some(die), ..Cause::default() }.with(Key::Player, [Thing::Player(p)]);
            self.happen_watched(TriggerType::RolledDie, cause);
        }
        let die = Die { sides: 6, ..Die::default() };
        let cause = Cause { player: Some(p), die: Some(die), ..Cause::default() }.with(Key::Player, [Thing::Player(p)]);
        self.happen_watched(TriggerType::RolledDieOnce, cause);
        if result == PlanarDie::Chaos {
            self.chaos_ensues(p, None);
        }
        Ok(result)
    }

    /// Which of the six sides came up, 0 to 5.
    fn planar_roll_number(&mut self, io: Io<'_, '_>, p: PlayerId) -> usize {
        let given = io[self.who_decides(p)].planar_die(self, p);
        given.unwrap_or_else(|| self.rng.below(6))
    }

    /// Java: `ChaosEnsuesEffect`. For the abilities of one plane, if `only` says which.
    pub(crate) fn chaos_ensues(&mut self, p: PlayerId, only: Option<Vec<Arc<Snap>>>) {
        self.chaos_ensues_asking(p, only, false);
    }

    /// As [`Game::chaos_ensues`]. With `asked`, the player is asked whether each ability is to do anything as it
    /// resolves, like the wrapper that `RunChaosEffect` makes (`WrappedAbility` with the activator as the decider).
    pub(crate) fn chaos_ensues_asking(&mut self, p: PlayerId, only: Option<Vec<Arc<Snap>>>, asked: bool) {
        let mut cause = Cause { player: Some(p), ..Cause::default() }
            .with(Key::Player, [Thing::Player(p)])
            .flag(crate::watched::Flag::Asked, asked);
        if let Some(only) = only {
            let cards = only.into_iter().map(Thing::Card);
            cause = cause.with(Key::Affected, cards);
        }
        self.happen_watched(TriggerType::ChaosEnsues, cause);
    }
}
