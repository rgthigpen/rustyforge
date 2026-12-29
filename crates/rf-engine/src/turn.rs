//! The flow of a game: turns, priority and state-based actions.

use crate::log::Kind;
use crate::mulligan::{HOUSTON_TUCK, Mulligan};
use crate::watched::{Key, Thing};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use rf_cards::mana::Colors;
use rf_cards::{CoreType, Supertype, TriggerType};

use crate::decide::{Agent, Choice, Decision, Question, Wanted};
use crate::effects::Sprocket;
use crate::lasting::Until;
use crate::poison::{DEADLY, poison};
use crate::quirks::Quirk;
use crate::replace::{Attempt, Loss, What};
use crate::rules::{CounterKind, Kw, Phase, UntapLimit, Way, Zone};
use crate::state::Midway;
use crate::state::{Card, CardId, Cause, Ctx, Game, PlayerId, Target, Winner};

type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

/// Why a game could not go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// A player answered with something that was not offered.
    IllegalAnswer(String),
    /// The state stopped making sense. Always a bug in the engine.
    Broken(String),
    /// See [`Outcome::EndlessTurn`].
    Endless,
    /// The game has begun again, which ends this turn. Nobody outside of the engine gets to see that.
    Restarted,
    /// Somebody has set [`Game::leave`].
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `None` is a draw.
    Finished(Winner),
    TurnLimit,
    /// One turn went on for [`Game::longest_turn`] resolutions, or made [`MOST_PERMANENTS`]. Only if [`Game::guarded`].
    EndlessTurn,
}

/// More spells and abilities than any real turn has. CR 104.4b calls a loop nobody can stop a
/// draw; telling such loops from ones a player chooses to continue is left to the caller.
pub const LONGEST_TURN: u32 = 2000;

pub(crate) const COMBAT: [Phase; 5] =
    [Phase::BeginCombat, Phase::DeclareAttackers, Phase::DeclareBlockers, Phase::CombatDamage, Phase::EndCombat];

/// The phase that usually comes next.
pub(crate) fn after(phase: Phase) -> Phase {
    match phase {
        Phase::Untap => Phase::Upkeep,
        Phase::Upkeep => Phase::Draw,
        Phase::Draw => Phase::Main1,
        Phase::Main1 => Phase::BeginCombat,
        Phase::BeginCombat => Phase::DeclareAttackers,
        Phase::DeclareAttackers => Phase::DeclareBlockers,
        Phase::DeclareBlockers => Phase::CombatDamage,
        Phase::CombatDamage => Phase::EndCombat,
        Phase::EndCombat => Phase::Main2,
        Phase::Main2 => Phase::End,
        Phase::End => Phase::Cleanup,
        Phase::Cleanup => Phase::Untap,
    }
}

/// Something that doubles every turn soon has more permanents than anyone can deal with.
pub const MOST_PERMANENTS: usize = 1000;

impl Game {
    /// Plays until someone wins or `max_turns` have passed.
    pub fn play(&mut self, io: Io<'_, '_>, max_turns: u32) -> Result<Outcome, Stop> {
        self.choose_companions(io)?;
        self.begin(io)?;
        self.resume(io, max_turns)
    }

    /// Whether nobody has left. Asked before anything resolves, and each time that something repeats itself.
    pub(crate) fn may_go_on(&self) -> Result<(), Stop> {
        if self.leave.load(Ordering::Relaxed) { Err(Stop::Left) } else { Ok(()) }
    }

    /// Plays on from a prepared position, beginning with the active player's next turn.
    pub fn resume(&mut self, io: Io<'_, '_>, max_turns: u32) -> Result<Outcome, Stop> {
        assert_eq!(io.len(), self.players.len(), "one agent per player");
        if self.turn == 0 {
            for p in self.alive() {
                for id in self.player(p).library.clone().into_iter().chain(self.player(p).hand.clone()) {
                    for effect in self.card(id).rules.from_deck.clone() {
                        let ctx = Ctx { you: p, ..self.ctx(id) };
                        self.run_now(io, &effect, ctx)?;
                    }
                }
            }
            self.start_planechase();
            self.use_opening_hands(io)?;
            if let Some(p) = self.starts_instead.take() {
                (self.active, self.first) = (p, Some(p));
            }
        }
        let mut before = 0;
        while before + self.turn < max_turns {
            let turn = self.turn + 1;
            match self.take_turn(io) {
                Err(Stop::Endless) => return Ok(Outcome::EndlessTurn),
                Err(Stop::Restarted) => {
                    before += turn;
                    self.restart(io)?;
                    continue;
                }
                other => other?,
            }
            if let Some(winner) = self.winner {
                return Ok(Outcome::Finished(winner));
            }
            self.hand_over(io)?;
        }
        Ok(Outcome::TurnLimit)
    }

    /// The turn is over: whose turn is next, and what happens between turns.
    fn hand_over(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let previous = self.active;
        self.active = self.next_active(io)?;
        self.next_turn_triggers();
        let next = self.active;
        self.planes_to(next);
        self.end(|u| *u == Until::Turn(next));
        self.start_of_turn(io, next)?;
        self.pass_losers(previous);
        Ok(())
    }

    /// Begins a game that was set up in the middle of a turn, with `who` getting priority first: the rest of that
    /// turn. With `Ok(Outcome::TurnLimit)` [`Game::resume`] goes on from there.
    pub fn finish_turn(&mut self, io: Io<'_, '_>, who: PlayerId) -> Result<Outcome, Stop> {
        match self.continue_turn(io, who) {
            Err(Stop::Endless) => return Ok(Outcome::EndlessTurn),
            other => other?,
        }
        // `resume` takes turn 0 for a game that has not begun
        while self.winner.is_none() {
            self.hand_over(io)?;
            if self.turn > 0 {
                return Ok(Outcome::TurnLimit);
            }
            match self.take_turn(io) {
                Err(Stop::Endless) => return Ok(Outcome::EndlessTurn),
                other => other?,
            }
        }
        Ok(Outcome::Finished(self.winner.flatten()))
    }

    /// Chooses who starts, shuffles, and deals opening hands (CR 103).
    fn begin(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        self.active = PlayerId(self.rng.below(self.players.len()) as u8);
        let first = self.active;
        self.note(Kind::Game, |s| s.player(first).verb("goes").t(" first"));
        self.mark_colors(io)?;
        if self.mulligan != Mulligan::London {
            let name = self.mulligan.name();
            self.note(Kind::Game, |s| s.text(format!("Mulligan rule: {name}")));
        }
        self.opening_hands(io, true)
    }

    /// Goes on after an effect has begun the game again. Java: the loop in `GameAction.startGame`.
    fn restart(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        (self.restarted, self.resolving, self.resolving_item) = (false, None, None);
        self.asking_item = None;
        // what triggered since waits for the first upkeep
        let waiting = std::mem::take(&mut self.waiting);
        self.refresh();
        self.opening_hands(io, false)?;
        self.waiting = waiting;
        self.use_opening_hands(io)?;
        self.frozen = false;
        Ok(())
    }

    /// Hands out opening hands. The libraries may have been shuffled already.
    fn opening_hands(&mut self, io: Io<'_, '_>, shuffle: bool) -> Result<(), Stop> {
        self.hushed(None, |g| g.deal_opening_hands(io, shuffle))
    }

    /// Java: `MulliganService.perform`, with the rule that `Game::mulligan` names.
    fn deal_opening_hands(&mut self, io: Io<'_, '_>, shuffle: bool) -> Result<(), Stop> {
        // Java: `MulliganService.initializeMulligans`: the first mulligan costs no card
        let free = self.players.len() > 2 || self.variant == crate::commander::Variant::Brawl;
        let rule = self.mulligan;
        for p in self.alive() {
            let mut mulligans = 0;
            let hand_size = usize::try_from(self.player(p).hand_size).unwrap_or(0);
            // Java: `HoustonMulligan.beforeFirstMulligan` draws the cards that it puts back
            let mut draw = if rule == Mulligan::Houston { hand_size + HOUSTON_TUCK } else { hand_size };
            loop {
                if shuffle || mulligans > 0 {
                    let hand = self.player(p).hand.clone();
                    self.move_cards(io, &hand, Zone::Library)?;
                    self.shuffle(io, p);
                }
                let top: Vec<_> = self.player(p).library.iter().take(draw).copied().collect();
                self.move_cards(io, &top, Zone::Hand)?;
                // Java: `canMulligan` of each rule
                let can = match rule {
                    Mulligan::London => mulligans < hand_size,
                    Mulligan::Vancouver | Mulligan::Paris => !self.player(p).hand.is_empty(),
                    Mulligan::Original => {
                        let hand = &self.player(p).hand;
                        let lands = hand.iter().filter(|id| self.card(**id).rules.is(CoreType::Land)).count();
                        mulligans == 0 && (lands == 0 || lands == hand.len())
                    }
                    Mulligan::Houston => false,
                };
                if can {
                    self.use_serum_powder(io, p)?;
                }
                if !can || !self.ask_yes(io, p, Question::Mulligan, None)? {
                    break;
                }
                mulligans += 1;
                // Java: `handSizeAfterNextMulligan`
                draw = match rule {
                    Mulligan::Vancouver | Mulligan::Paris => (hand_size + usize::from(free)).saturating_sub(mulligans),
                    _ => hand_size,
                };
                self.note(Kind::Game, |s| s.player(p).verb("takes").t(" a mulligan"));
            }
            // Java: `LondonMulligan.tuckCardsDuringMulligan`, `HoustonMulligan.keep`
            let n = match rule {
                Mulligan::London | Mulligan::Houston => rule.bottom_if_kept(mulligans, free),
                _ => 0,
            };
            if rule == Mulligan::London || n > 0 {
                let choices: Vec<_> = self.player(p).hand.iter().copied().map(Choice::Card).collect();
                let n = n.min(choices.len());
                let bottom = self.ask_cards(io, p, Question::Bottom, None, choices, n, n)?;
                for id in bottom {
                    let how = crate::events::Arrival { position: -1, ..Default::default() };
                    self.move_cards_with(io, &[id], Zone::Library, &how)?;
                }
            }
            let kept = self.player(p).hand.len();
            self.note(Kind::Game, |s| {
                s.player(p).verb("keeps").text(format!(" {kept} card{}", if kept == 1 { "" } else { "s" }))
            });
        }
        if rule == Mulligan::Vancouver {
            // Java: `VancouverMulligan.afterMulligan`, for every player once all have kept, the first player first
            let mut order = self.alive();
            let at = order.iter().position(|p| *p == self.active).unwrap_or(0);
            order.rotate_left(at);
            for p in order {
                if usize::try_from(self.player(p).hand_size).unwrap_or(0) > self.player(p).hand.len() {
                    self.scry_now(io, p, 1)?;
                }
            }
        }
        Ok(())
    }

    /// "Any time you could mulligan and Serum Powder is in your hand, you may exile all the cards from your hand, then
    /// draw that many cards." Java: `InputConfirmMulligan`, which knows the card by its name as well.
    fn use_serum_powder(&mut self, io: Io<'_, '_>, p: PlayerId) -> Result<(), Stop> {
        loop {
            let hand = self.player(p).hand.clone();
            let Some(powder) = hand.iter().find(|id| *self.card(**id).whole.name == *"Serum Powder") else { break };
            let question = Question::May(crate::decide::SERUM_POWDER.to_owned());
            if !self.ask_yes(io, p, question, Some(*powder))? {
                break;
            }
            self.note(Kind::Game, |s| s.player(p).verb("exiles").t(" ").their(p).t(" hand with ").real(*powder));
            self.move_cards(io, &hand, Zone::Exile)?;
            let top: Vec<_> = self.player(p).library.iter().take(hand.len()).copied().collect();
            self.move_cards(io, &top, Zone::Hand)?;
        }
        Ok(())
    }

    /// Each player circles two colors on every Cryptic Spires, if that was not done as the deck was built. Java:
    /// `GameAction.runPreOpeningHandActions`, which asks only computer players.
    fn mark_colors(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        for p in self.alive() {
            let open = |c: &Card| c.owner == p && c.marked == Colors::NONE && *c.whole.name == *"Cryptic Spires";
            for id in (0..self.cards.len() as u32).map(CardId) {
                if open(self.card(id)) {
                    self.card_mut(id).marked = self.ask_colors(io, p, id, 2)?;
                }
            }
        }
        Ok(())
    }

    /// CR 103.6: what can be done with cards in an opening hand. Java: `GameAction.runOpeningHandActions`.
    fn use_opening_hands(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let first = self.active;
        self.first = Some(first);
        for p in self.alive() {
            let usable = |id: &CardId| self.card(*id).rules.opening.iter().any(|(_, later)| !later || p != first);
            let open: Vec<_> = self.player(p).hand.iter().copied().filter(usable).collect();
            if open.is_empty() {
                continue;
            }
            let choices = open.iter().copied().map(Choice::Card).collect();
            for id in self.ask_cards(io, p, Question::OpeningHand, None, choices, 0, open.len())? {
                for (effect, later) in self.card(id).rules.opening.clone() {
                    if self.card(id).zone == Zone::Hand && (!later || p != first) {
                        let ctx = Ctx { you: p, ..self.ctx(id) };
                        self.note(Kind::Other, |s| {
                            s.player(p).verb("uses").t(" ").real(id).t(" from the opening hand")
                        });
                        self.run_now(io, &effect, ctx)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Does what this card does from an opening hand, for a game that is followed from after that.
    pub fn open_with(&mut self, io: Io<'_, '_>, id: CardId) -> Result<(), Stop> {
        let rules = Arc::clone(&self.card(id).rules);
        for (effect, _) in &rules.opening {
            self.run_now(io, effect, self.ctx(id))?;
        }
        Ok(())
    }

    fn take_turn(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        self.turn += 1;
        let p = self.active;
        self.close_annals(p);
        self.first = self.first.or(Some(p));
        let ended = self.last_active;
        // Java: `ControlPlayerEffect`, around the cleanup steps
        self.players.iter_mut().for_each(|q| q.reigns.retain(|r| r.combat || r.for_good || !r.begun));
        self.player_mut(p).reigns.iter_mut().filter(|r| !r.combat).for_each(|r| r.begun = true);
        self.player_mut(p).turns += 1;
        self.note(Kind::Turn, |s| {
            let turn = s.g.turn;
            s.text(format!("Turn {turn}, ")).of(p).t(" turn")
        });
        for p in &mut self.players {
            (p.lands_played, p.damage_taken, p.life_lost, p.expended) = (0, 0, 0, 0);
            (p.drawn, p.drawn_in_step, p.crimes, p.ventured) = (0, 0, 0, 0);
            (p.drawn_extra, p.foretold) = (0, 0);
            (p.attractions_visited, p.rolls) = (0, 0);
            p.planeswalked_to.clear();
            (p.discarded, p.surveilled, p.life_gained_this_turn) = (0, 0, 0);
            p.scried = 0;
            p.discarded_this_turn.clear();
            p.sacrificed_this_turn.clear();
        }
        self.planar_rolls = 0;
        self.hit_players.clear();
        self.cast_this_turn.clear();
        self.aimed_this_turn.clear();
        self.attacked_this_turn.clear();
        self.combats = 0;
        self.blocked_this_turn.clear();
        self.blocks_this_turn.clear();
        self.activated_this_turn.clear();
        self.damage_this_turn.clear();
        self.excess_this_turn.clear();
        self.combat_damage_this_turn.clear();
        self.counters_this_turn.clear();
        self.creature_died = false;
        self.abilities_resolved.clear();
        self.moves.clear();
        self.ghosts.clear();
        self.mains = 0;
        self.combats_over = 0;
        self.resolved = 0;
        // also what is phased out
        for id in [self.cards_in(Zone::Battlefield), self.cards_in(Zone::PhasedOut)].concat() {
            let card = self.card_mut(id);
            card.settled |= card.controller == p;
        }
        self.gone_uses.clear();
        self.piles_this_turn = 0;
        for card in &mut self.cards {
            card.detained.retain(|by| *by != p);
            card.must_attack = None;
            card.uses.clear();
            card.loyal_twice = false;
            card.targeted_by.clear();
            card.got_counters.clear();
            card.damaged_by.clear();
            card.attacked_last_turn_of.retain(|q| Some(*q) != ended);
            card.attacked_last_turn_of.extend(ended.filter(|_| card.attacks_this_turn > 0));
            card.attacks_this_turn = 0;
            card.marks.visited = false;
            card.marks.turned_up = false;
            card.marks.began_untapped = !card.tapped;
            card.taps_this_turn = 0;
        }

        self.extra_phases.clear();
        let casts = std::mem::take(&mut self.casts);
        let spells = self.last_active.replace(p).map(|last| casts.iter().filter(|c| **c == last).count());
        self.last_casts = casts;
        self.player_event(rf_cards::TriggerType::TurnBegin, p, 0, None);
        // it goes on after the last cleanup step. Java: `PhaseHandler.advanceToNextPhase`
        let phase = self.after(Phase::Cleanup);
        self.run_phases(io, p, phase, false, false, spells)
    }

    /// Runs the phases of the turn from `phase` on. `attacked`: whether anything attacked in the current combat;
    /// `quiet`: Java: `PhaseHandler.endCombatPhaseByEffect`, what comes after it does not begin, but is just there.
    fn run_phases(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        mut phase: Phase,
        mut attacked: bool,
        mut quiet: bool,
        spells: Option<usize>,
    ) -> Result<(), Stop> {
        let mut triggers = Vec::new();
        loop {
            self.phase = phase;
            let begins = &mut Attempt::about_player(p, What::Phase(phase));
            // Java makes an effect that skips it (`SkipPhaseEffect.createSkipPhaseEffect`)
            let skipped = phase == Phase::Untap && std::mem::take(&mut self.no_untap_step);
            if std::mem::take(&mut quiet) {
                // Java: `PhaseHandler.endCombatPhaseByEffect` goes on without `onPhaseEnd`, which would empty the pools
                self.skipped_to_end_of_combat = true;
                let done = self.priority(io);
                self.skipped_to_end_of_combat = false;
                done?;
            } else if skipped || self.replace(io, begins)?.is_some() {
                self.first_upkeep_unasked |= self.turn == 1 && phase == Phase::Untap;
                if phase == Phase::BeginCombat {
                    phase = Phase::EndCombat;
                }
            } else {
                // if the phase is skipped they are gone as well
                self.delayed.append(&mut triggers);
                if phase == Phase::Untap {
                    self.do_phasing(p);
                    spells.into_iter().for_each(|n| self.pass_time(n));
                    self.refresh();
                }
                self.run_phase(io, phase, &mut attacked)?;
            }
            if self.winner.is_some() || phase == Phase::Cleanup {
                return Ok(());
            }
            if std::mem::take(&mut self.combat_over) {
                (phase, quiet) = (Phase::EndCombat, true);
            }
            if std::mem::take(&mut self.turn_over) {
                self.extra_phases.clear();
                (phase, quiet) = (Phase::Cleanup, false);
                continue;
            }
            let extra = self.extra_phases.iter().rposition(|(after, ..)| *after == phase);
            (phase, triggers) = match extra.map(|i| self.extra_phases.remove(i)) {
                Some((_, next, triggers)) => (next, triggers),
                None => (self.after(phase), Vec::new()),
            };
        }
    }

    /// For playing ahead on a copy of the game (the AI's play-outs): from a position where `who` has priority, plays on
    /// to the end of the turn, as [`Game::resume`] would have, with `who` getting priority first and nobody having
    /// passed. Not for a position in the middle of a combat damage step, or in the middle of a resolution. Extra phases
    /// added for the current phase are not taken.
    pub fn continue_turn(&mut self, io: Io<'_, '_>, who: PlayerId) -> Result<(), Stop> {
        self.continue_from(io, Midway::Priority(who))
    }

    /// [`Game::continue_turn`] from the middle of a question about combat, which is answered with `from`: the attack
    /// that is declared, or what the player that is asked about blocks (for a copy that was made while the question
    /// was asked, see [`Game::asking`]). What began before the question does not happen again, and the blocks that
    /// others declared before stay.
    pub fn continue_from(&mut self, io: Io<'_, '_>, from: Midway) -> Result<(), Stop> {
        let (phase, p) = (self.phase, self.active);
        let mut attacked = false;
        match from {
            Midway::Priority(who) => self.priority_from(io, who)?,
            Midway::Attack(_) => {
                self.midway = Some(from);
                self.attack_step(io, &mut attacked)?;
            }
            Midway::Blocks(_) => {
                self.midway = Some(from);
                self.block_step(io)?;
            }
        }
        self.midway = None;
        self.asking = None;
        if self.winner.is_some() || phase == Phase::Cleanup {
            return Ok(());
        }
        let (mut next, mut quiet) = (self.after(phase), false);
        if std::mem::take(&mut self.combat_over) {
            (next, quiet) = (Phase::EndCombat, true);
        }
        if std::mem::take(&mut self.turn_over) {
            self.extra_phases.clear();
            (next, quiet) = (Phase::Cleanup, false);
        }
        let there = |c: &crate::state::Combat| c.attacks.iter().any(|a| self.on_battlefield(a.attacker));
        let attacked = phase >= Phase::DeclareAttackers && self.combat.as_ref().is_some_and(there);
        self.run_phases(io, p, next, attacked, quiet, None)
    }

    /// For the AI's play-outs: [`Game::continue_turn`], and then `more` whole turns, or to the end of the game.
    pub fn play_out(&mut self, io: Io<'_, '_>, who: PlayerId, more: u32) -> Result<Outcome, Stop> {
        self.play_out_from(io, Midway::Priority(who), more)
    }

    /// [`Game::play_out`] from the middle of a question about combat, see [`Game::continue_from`].
    pub fn play_out_from(&mut self, io: Io<'_, '_>, from: Midway, more: u32) -> Result<Outcome, Stop> {
        let stop = self.turn + more;
        match self.continue_from(io, from) {
            Err(Stop::Endless) => return Ok(Outcome::EndlessTurn),
            other => other?,
        }
        loop {
            if let Some(winner) = self.winner {
                return Ok(Outcome::Finished(winner));
            }
            let previous = self.active;
            self.active = self.next_active(io)?;
            self.next_turn_triggers();
            let next = self.active;
            self.end(|u| *u == Until::Turn(next));
            self.start_of_turn(io, next)?;
            self.pass_losers(previous);
            if self.turn >= stop {
                return Ok(Outcome::TurnLimit);
            }
            match self.take_turn(io) {
                Err(Stop::Endless) => return Ok(Outcome::EndlessTurn),
                other => other?,
            }
        }
    }

    /// The phase that comes next in this turn. If they are reversed, the steps of each phase stay in their order, and
    /// the cleanup step is still the last. Java: `PhaseType.getNext`.
    pub(crate) fn after(&self, phase: Phase) -> Phase {
        // Java: `StaticAbilityTurnPhaseReversed`, where two of them are as good as none
        if self.odd_sum(Quirk::PhasesReversed, self.active).1 % 2 == 0 {
            return after(phase);
        }
        match phase {
            Phase::Cleanup => Phase::End,
            Phase::End => Phase::Main2,
            Phase::Main2 => Phase::BeginCombat,
            Phase::EndCombat => Phase::Main1,
            Phase::Main1 => Phase::Untap,
            Phase::Draw => Phase::Cleanup,
            _ => after(phase),
        }
    }

    /// Whose turn is next. Java: `PhaseHandler.getNextActivePlayer`.
    fn next_active(&mut self, io: Io<'_, '_>) -> Result<PlayerId, Stop> {
        loop {
            let extra = self.extra_turns.pop();
            let next = extra
                .as_ref()
                .map(|e| e.player)
                .filter(|p| !self.player(*p).lost)
                .unwrap_or_else(|| self.next_player(self.active));
            let is_extra = !self.extra_turns.is_empty();
            if self.replace(io, &mut Attempt::about_player(next, What::Turn { extra: is_extra }))?.is_none() {
                self.annals.extra_turn = is_extra;
                self.no_untap_step = extra.as_ref().is_some_and(|e| e.skips_untap);
                // what is only about this turn
                self.delayed.extend(extra.into_iter().flat_map(|e| e.triggers));
                return Ok(next);
            }
            if extra.is_none() {
                self.active = next;
            }
        }
    }

    fn run_phase(&mut self, io: Io<'_, '_>, phase: Phase, attacked: &mut bool) -> Result<(), Stop> {
        let p = self.active;
        // day and night can have turned something over, and what that does matters for what triggers now
        self.as_they_transform(io)?;
        match phase {
            Phase::Untap => {
                self.untap_step(io, p)?;
                // what the new time of day turned over, before anything triggers in the upkeep
                self.refresh();
                self.as_they_transform(io)?;
                self.phase_event(Phase::Untap);
                self.run_waiting(io)?;
                self.end(|u| *u == Until::UntapOver(p));
            }
            Phase::Draw => {
                // the whole first draw step of a two-player game is skipped
                if self.turn == 1 && self.players.len() == 2 && !self.begun_midway {
                    return Ok(());
                }
                if self.no_library_told.take_if(|q| *q == p).is_some() && self.player(p).library.is_empty() {
                    return Ok(());
                }
                self.reset_triggers();
                self.players.iter_mut().for_each(|p| p.drawn_in_step = 0);
                self.draw(io, p, 1)?;
                self.step(io, phase)?;
            }
            // nobody attacks for a player who has lost. Java: `isSkippingPhase`
            Phase::BeginCombat | Phase::DeclareAttackers if self.player(p).lost => {}
            Phase::DeclareAttackers => self.attack_step(io, attacked)?,
            Phase::DeclareBlockers if *attacked => self.block_step(io)?,
            Phase::CombatDamage if *attacked => {
                for first_strike in [true, false] {
                    if self.winner.is_none()
                        && !self.turn_over
                        && !self.combat_over
                        && self.combat_damage(io, first_strike)?
                    {
                        self.priority(io)?;
                    }
                }
            }
            Phase::DeclareBlockers | Phase::CombatDamage => {}
            Phase::EndCombat => {
                self.step(io, phase)?;
                for id in self.battlefield.clone() {
                    let card = self.card_mut(id);
                    card.marks.must_block.retain(|(_, this_combat)| !this_combat);
                    // Java: `Card.onEndOfCombat`
                    card.enlisted = false;
                    if card.controller == p {
                        card.combat_modes = [std::mem::take(&mut card.combat_modes[1]), Vec::new()];
                    }
                }
                let (active, now) = (self.active, self.turn);
                self.end(|u| match u {
                    Until::EndOfCombat => true,
                    Until::EndOfCombatOf { player, after } => *player == active && now > *after,
                    _ => false,
                });
                self.combat = None;
                self.combats_over += 1;
            }
            Phase::Cleanup => self.cleanup(io)?,
            Phase::Upkeep => {
                self.step(io, phase)?;
                for card in &mut self.cards {
                    card.fought_since.iter_mut().for_each(|since| since.retain(|q| *q != p));
                }
                // what is phased out gets older too. Java: `getCardsIncludePhasingIn`
                let away = self.phased.iter().map(|c| c.card);
                for id in self.battlefield.iter().copied().chain(away).collect::<Vec<_>>() {
                    let turn = self.turn;
                    let card = self.card_mut(id);
                    if card.controller == p && card.entered_turn < turn {
                        card.new_since_upkeep = false;
                    }
                }
            }
            Phase::Main1 | Phase::BeginCombat | Phase::Main2 | Phase::End => self.step(io, phase)?,
        }
        Ok(())
    }

    /// The declare attackers step, from the question about the attack on.
    fn attack_step(&mut self, io: Io<'_, '_>, attacked: &mut bool) -> Result<(), Stop> {
        self.frozen = true;
        self.declare_attackers(io)?;
        self.unfreeze(io)?;
        self.phase_event(Phase::DeclareAttackers);
        self.priority(io)?;
        // with nothing attacking, the block and damage steps are skipped
        let there = |c: &crate::state::Combat| c.attacks.iter().any(|a| self.on_battlefield(a.attacker));
        *attacked = self.combat.as_ref().is_some_and(there);
        Ok(())
    }

    /// The declare blockers step, from the question about the blocks on.
    fn block_step(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        self.frozen = true;
        self.declare_blockers(io)?;
        self.unfreeze(io)?;
        self.phase_event(Phase::DeclareBlockers);
        self.priority(io)
    }

    /// Java: `Untap.doUntap`.
    fn untap_step(&mut self, io: Io<'_, '_>, p: PlayerId) -> Result<(), Stop> {
        let own: Vec<_> = self.battlefield.iter().copied().filter(|id| self.card(*id).controller == p).collect();
        let (back, mut own): (Vec<_>, _) = own.into_iter().partition(|id| self.has(*id, Kw::ReturnsAsItUntaps));
        if !back.is_empty() {
            self.move_cards(io, &back, Zone::Hand)?;
        }
        for kinds in self.player(p).untap_kinds.clone() {
            let choices = kinds.iter().map(|k| Choice::Text(k.clone())).collect();
            let picked = self.ask(io, p, Question::Choose(Wanted::Type), None, choices, 1, 1)?;
            if let Some(kind) = picked.first().map(|i| &kinds[*i]) {
                own.retain(|id| self.snap(*id).types().has(kind));
            }
        }
        // decided for all of them before any untaps
        let able = |id: &CardId| !self.card(*id).exerted_by.contains(&p) && self.can_untap(*id, Some(p));
        let able: Vec<_> = own.iter().copied().filter(able).collect();
        let mut untapped = Vec::new();
        for id in self.within_untap_limits(io, p, able)? {
            if !self.has(id, Kw::MayStayTapped) || self.ask_yes(io, p, Question::Untap, Some(id))? {
                // only in this step does anything happen instead
                let what = crate::replace::What::Untap(Some(p));
                if self.card(id).tapped && self.could_be_replaced(&what) {
                    let mut event = self.about_card(id, what);
                    if self.replace(io, &mut event)?.is_some_and(|o| o != crate::replace::Outcome::Updated) {
                        continue;
                    }
                }
                if self.untap(id, Some(p)) {
                    untapped.push(id);
                }
            }
        }
        for id in self.battlefield.clone() {
            let card = self.card(id);
            if card.controller != p && card.tapped && !card.exerted_by.contains(&p) && self.untaps_with(id, p) {
                let untaps = self.untap(id, Some(p));
                untapped.extend(untaps.then_some(id));
            }
        }
        self.untapped(p);
        for id in self.battlefield.clone() {
            self.card_mut(id).exerted_by.retain(|by| *by != p);
        }
        // Java keeps the cards apart by who controls them, and who does that is the one who untaps them
        for q in self.alive() {
            let own: Vec<_> = untapped.iter().map(|id| self.snap(*id)).filter(|s| s.controller == q).collect();
            if !own.is_empty() {
                let cause = Cause { player: Some(q), amount: own.len() as i32, ..Cause::default() }
                    .with(Key::Player, [Thing::Player(q)])
                    .with(Key::Cards, own.into_iter().map(Thing::Card));
                self.happen_watched(TriggerType::UntapAll, cause);
            }
        }
        Ok(())
    }

    /// What a player untaps out of this, if there are limits. Java: `Untap.doUntap`.
    fn within_untap_limits(&self, io: Io<'_, '_>, p: PlayerId, untaps: Vec<CardId>) -> Result<Vec<CardId>, Stop> {
        let mut limits = self.player(p).untap_limits.clone();
        // the filters are about the player, so it does not matter whose context this is
        let Some(any) = untaps.first() else { return Ok(untaps) };
        let ctx = Ctx { you: p, ..self.ctx(*any) };
        let is = |l: &UntapLimit, id: CardId| self.matches(&l.kind, &self.snap(id), &ctx);
        let (mut limited, mut free): (Vec<_>, Vec<_>) =
            untaps.into_iter().partition(|id| limits.iter().any(|l| is(l, *id)));
        loop {
            for l in limits.iter().filter(|l| l.number <= 0) {
                limited.retain(|id| !is(l, *id));
            }
            limits.retain(|l| l.number > 0);
            if limited.is_empty() {
                return Ok(free);
            }
            let chosen = self.ask_cards(
                io,
                p,
                Question::Find("a permanent to untap".to_owned()),
                None,
                limited.iter().copied().map(Choice::Card).collect(),
                1,
                1,
            )?;
            let Some(&id) = chosen.first() else { return Ok(free) };
            for l in limits.iter_mut().filter(|l| is(l, id)) {
                l.number -= 1;
            }
            limited.retain(|o| *o != id);
            free.push(id);
        }
    }

    /// CR 714.3b: Sagas get a lore counter before anything else happens in the first main phase.
    fn add_lore(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let p = self.active;
        let sagas = self.battlefield.iter().copied().filter(|id| self.card(*id).controller == p && self.is_saga(*id));
        let puts = sagas.map(|id| (Target::Card(self.obj(id)), CounterKind::Lore, 1)).collect();
        self.put_counters_by(io, puts, (p, false))
    }

    fn is_saga(&self, id: CardId) -> bool {
        let rules = &self.card(id).rules;
        rules.types.has_subtype("Saga") && rules.chapters > 0
    }

    /// Whether a Saga is past its last chapter and nothing of it is left to happen.
    fn saga_is_over(&self, id: CardId) -> bool {
        let of = |ctx: &Ctx, chapter: Option<i32>| ctx.source.obj.id == id && chapter.is_some();
        self.is_saga(id)
            && self.snap(id).counters(&CounterKind::Lore) >= self.card(id).rules.chapters
            // otherwise it would be tried for ever
            && !self.cant_sacrifice(id, None)
            && !self.stack.iter().any(|s| of(&s.ctx, s.trigger.as_ref().and_then(|t| t.chapter)))
            && !self.pending.iter().any(|t| of(&t.ctx, t.trigger.chapter))
            && !self.is_waiting(|t| of(&t.ctx, t.trigger.chapter))
    }

    /// Goes on to a later phase of the turn: what begins each phase on the way happens, but nobody gets priority.
    /// Nothing happens if that phase is not later. Java: `PhaseHandler.devAdvanceToPhase`.
    pub(crate) fn advance_to(&mut self, io: Io<'_, '_>, target: Phase) -> Result<(), Stop> {
        while (self.phase as u8) < (target as u8) {
            self.settle(io)?;
            if self.winner.is_some() {
                break;
            }
            self.empty_pools(io)?;
            let phase = self.after(self.phase);
            self.phase = phase;
            let there = |c: &crate::state::Combat| c.attacks.iter().any(|a| self.on_battlefield(a.attacker));
            let attacked = self.combat.as_ref().is_some_and(there);
            match phase {
                Phase::Draw if self.turn == 1 && self.players.len() == 2 => {}
                Phase::Draw => {
                    self.reset_triggers();
                    self.draw(io, self.active, 1)?;
                    self.begin_step(io, phase)?;
                }
                Phase::DeclareAttackers => {
                    self.frozen = true;
                    self.declare_attackers(io)?;
                    self.unfreeze(io)?;
                    self.phase_event(phase);
                }
                Phase::DeclareBlockers if attacked => {
                    self.frozen = true;
                    self.declare_blockers(io)?;
                    self.unfreeze(io)?;
                    self.phase_event(phase);
                }
                Phase::DeclareBlockers | Phase::CombatDamage => {}
                _ => self.begin_step(io, phase)?,
            }
        }
        Ok(())
    }

    /// What happens as a step begins, before anybody gets priority.
    fn begin_step(&mut self, io: Io<'_, '_>, phase: Phase) -> Result<(), Stop> {
        self.phase = phase;
        self.reset_triggers();
        let active = self.active;
        match phase {
            Phase::Upkeep => {
                self.end(|u| *u == Until::Upkeep(active));
                self.crank_in_upkeep(io, active)?;
            }
            Phase::End => self.end(|u| *u == Until::EndStepOf(active) || *u == Until::EndStep),
            Phase::Main1 | Phase::Main2 => {
                self.mains += 1;
                // Java goes by the name of the phase, also if phases are reversed or there is another one
                if phase == Phase::Main1 {
                    self.add_lore(io)?;
                    self.roll_to_visit(io, self.active)?;
                }
            }
            Phase::BeginCombat => {
                self.combats += 1;
                self.combat_mark = self.combat_damage_this_turn.len();
            }
            _ => {}
        }
        self.phase_event(phase);
        Ok(())
    }

    /// A step in which players get priority.
    fn step(&mut self, io: Io<'_, '_>, phase: Phase) -> Result<(), Stop> {
        if self.winner.is_some() {
            return Ok(());
        }
        let active = self.active;
        self.begin_step(io, phase)?;
        if phase == Phase::Upkeep && std::mem::take(&mut self.first_upkeep_unasked) {
            return Ok(());
        }
        self.priority(io)?;
        if phase == Phase::Upkeep {
            self.end_of_upkeep(active);
        }
        Ok(())
    }

    /// CR 514: discard down to seven, then damage and "until end of turn" end together.
    fn cleanup(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        while self.winner.is_none() {
            self.phase = Phase::Cleanup;
            let p = self.active;
            let hand = self.player(p).hand.clone();
            let most = self.player(p).max_hand.map_or(usize::MAX, |n| usize::try_from(n).unwrap_or(0));
            let extra = hand.len().saturating_sub(most);
            let choices = hand.into_iter().map(Choice::Card).collect();
            let cards = self.ask_cards(io, p, Question::Discard, None, choices, extra, extra)?;
            self.discard(io, &cards)?;
            self.moves_event();
            // also what is phased out
            for id in [self.cards_in(Zone::Battlefield), self.cards_in(Zone::PhasedOut)].concat() {
                let kept = self.keeps_damage(id);
                let card = self.card_mut(id);
                (card.damage, card.deathtouched) = (if kept { card.damage } else { 0 }, false);
                card.marks.must_block.clear();
                (card.marks.crewed, card.marks.saddled) = Default::default();
            }
            self.end_of_turn();
            let mut quiet = !self.state_actions(io)?;
            self.phase_event(Phase::Cleanup);
            self.run_waiting(io)?;
            quiet &= self.pending.is_empty();
            if !quiet {
                self.settle(io)?;
            }
            self.empty_pools(io)?;
            if quiet {
                break;
            }
            // something happened, so players get priority and there is another cleanup step
            self.priority(io)?;
            self.turn_over = false;
        }
        Ok(())
    }

    /// CR 117: players act until all of them pass with an empty stack.
    fn priority(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        self.priority_from(io, self.active)
    }

    /// [`Game::priority`], with `who` getting priority first.
    fn priority_from(&mut self, io: Io<'_, '_>, who: PlayerId) -> Result<(), Stop> {
        let mut player = who;
        // who passed since the last thing that was done or resolved. Java goes round until it is back at the first
        // player who passed, so that somebody who left after passing does not count for somebody who did not
        let mut passed: Vec<PlayerId> = Vec::new();
        let mut failed: Vec<Choice> = Vec::new();
        loop {
            self.may_go_on()?;
            self.settle(io)?;
            if self.winner.is_some() {
                return Ok(());
            }
            if self.stack.is_empty() {
                self.repeats.clear();
            }
            if self.player(player).lost {
                // CR 800.4a: priority goes on to the next player, and the others who passed may be all that are left
                player = self.next_player(player);
                if self.all_passed(&passed) {
                    if self.round_over(io)? {
                        return Ok(());
                    }
                    (player, passed) = (self.active, Vec::new());
                }
                continue;
            }
            let seat = self.who_decides(player);
            let mut choices = self.actions(player, io[seat].offer_mana());
            if io[seat].has_priority(self, player, &choices) {
                passed.clear();
            }
            choices.retain(|c| !failed.contains(c));
            let choice = if choices.len() == 1 {
                Choice::Pass
            } else {
                let picked = self.ask(io, player, Question::Priority, None, choices.clone(), 1, 1)?;
                choices.swap_remove(picked[0])
            };
            if choice == Choice::Pass {
                if !passed.contains(&player) {
                    passed.push(player);
                }
                failed.clear();
                player = self.next_player(player);
                if self.all_passed(&passed) {
                    if self.round_over(io)? {
                        return Ok(());
                    }
                    (player, passed) = (self.active, Vec::new());
                }
                continue;
            }
            passed.clear();
            let land = match choice {
                Choice::PlayLand(id) => Some((id, Way::default())),
                Choice::PlayLandAs(id, way) => Some((id, way)),
                _ => None,
            };
            if let Some((id, way)) = land {
                self.play_land(io, player, id, way)?;
                failed.clear();
                continue;
            }
            // CR 728: an action that cannot be completed is taken back
            let before = self.clone();
            let done = match choice {
                Choice::Cast(id) => self.cast(io, player, id, Way::default(), None)?,
                Choice::CastAs(id, way) => self.cast(io, player, id, way, None)?,
                Choice::Activate(id, i) => self.activate(io, player, id, i)?,
                Choice::Special(id, kind) => self.special(io, player, id, kind)?,
                Choice::MakeMana(id, i) => self.make_mana(io, player, id, i)?,
                _ => false,
            };
            if done {
                failed.clear();
            } else {
                *self = before;
                failed.push(choice);
            }
        }
    }

    /// Whether every player who is still in the game passed in a row.
    fn all_passed(&self, passed: &[PlayerId]) -> bool {
        !passed.is_empty() && self.alive().iter().all(|p| passed.contains(p))
    }

    /// All passed: the top of the stack resolves, or with an empty stack the step is over. True if priority is over
    /// for this step (or the turn); false if the active player gets it again.
    fn round_over(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        if self.stack.is_empty() {
            if !self.skipped_to_end_of_combat {
                self.empty_pools(io)?;
            }
            return Ok(true);
        }
        self.resolved += 1;
        if self.guarded && self.resolved > self.longest_turn {
            return Err(Stop::Endless);
        }
        self.resolve_top(io)?;
        if self.turn_over || self.combat_over {
            if self.turn_over {
                self.empty_pools(io)?;
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// Everything `p` could pick with priority now, passing first, as [`Game::priority`] offers it. Mana abilities only
    /// if `offer_mana`.
    pub fn priority_choices(&self, p: PlayerId, offer_mana: bool) -> Vec<Choice> {
        self.actions(p, offer_mana)
    }

    /// Does what `p` picked with priority, as [`Game::priority`] does it, and then puts on the stack what that
    /// triggered, as happens before anybody gets priority again. Nothing resolves. False if it could not be done.
    ///
    /// For a window that shows a person what an action will do before it is taken, and lets them take it back while
    /// they choose its targets and costs, as Java's `PlaySpellAbility.playAbility` does with `rollbackAbility`. That
    /// is done on a copy of the game, which is thrown away: the action itself is taken by answering the question about
    /// priority as usual.
    pub fn try_action(&mut self, io: Io<'_, '_>, p: PlayerId, choice: &Choice) -> Result<bool, Stop> {
        let done = match *choice {
            Choice::PlayLand(id) => self.play_land(io, p, id, Way::default()).map(|()| true)?,
            Choice::PlayLandAs(id, way) => self.play_land(io, p, id, way).map(|()| true)?,
            Choice::Cast(id) => self.cast(io, p, id, Way::default(), None)?,
            Choice::CastAs(id, way) => self.cast(io, p, id, way, None)?,
            Choice::Activate(id, i) => self.activate(io, p, id, i)?,
            Choice::Special(id, kind) => self.special(io, p, id, kind)?,
            Choice::MakeMana(id, i) => self.make_mana(io, p, id, i)?,
            _ => false,
        };
        if done {
            self.settle(io)?;
        }
        Ok(done)
    }

    /// Lets everybody pass until the stack is empty, as happens when nobody responds: what is on it resolves, top
    /// first, and what that triggers goes on it. Stops after `most` resolutions. For looking ahead on a copy of the
    /// game; nobody is asked anything but what the spells and abilities ask.
    pub fn resolve_stack(&mut self, io: Io<'_, '_>, most: usize) -> Result<(), Stop> {
        for _ in 0..most {
            self.settle(io)?;
            if self.stack.is_empty() || self.winner.is_some() {
                return Ok(());
            }
            self.resolve_top(io)?;
            if self.turn_over || self.combat_over {
                break;
            }
        }
        self.settle(io)
    }

    /// Applies state-based actions and stacks triggers until nothing changes.
    fn settle(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        loop {
            self.state_actions(io)?;
            if self.winner.is_some() || !self.stack_triggers(io)? {
                return Ok(());
            }
        }
    }

    /// Applies state-based actions until nothing changes. True if anything did. Java:
    /// `GameAction.checkStateEffects`.
    pub(crate) fn state_actions(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        let mut changed = false;
        // an action that achieves nothing is not repeated forever
        for round in 0..9 {
            self.return_cards(io)?;
            self.reset_triggers();
            self.refresh();
            self.as_they_transform(io)?;
            if cfg!(debug_assertions) {
                self.check().map_err(Stop::Broken)?;
            }
            self.state_triggers();
            self.effect_state_triggers(io)?;
            if self.guarded && self.battlefield.len() > MOST_PERMANENTS {
                return Err(Stop::Endless);
            }
            self.leave_combat();
            if self.winner.is_some() {
                break;
            }
            // before everything else and once more after it, but not in between
            if round == 0 {
                changed |= self.check_losers(io)?;
                if self.winner.is_some() {
                    break;
                }
            }
            // Java: `GameAction.setHoldCheckingStaticAbilities`
            self.settling = true;
            let done = self.state_based(io);
            self.settling = false;
            let mut again = done?;
            self.collect_triggers(false);
            again |= self.run_waiting(io)?;
            if !again {
                break;
            }
            changed = true;
        }
        if self.winner.is_none() {
            changed |= self.check_losers(io)?;
        }
        // Java: `Game.runSBACheckedCommands`
        self.end(|u| *u == Until::StateActions);
        Ok(changed)
    }

    /// Who loses now. Java: `GameAction.checkGameOverCondition`.
    fn check_losers(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        let mut changed = false;
        // all who give up now do so together, so that nobody's concession depends on the order of seats
        let quitters: Vec<_> = self
            .player_ids()
            .filter(|p| !self.player(*p).lost && io.get_mut(usize::from(p.0)).is_some_and(|a| a.concedes(self, *p)))
            .collect();
        for p in quitters {
            changed |= self.lose_game(io, p, Loss::Conceded)?;
        }
        for p in self.alive() {
            let decked = std::mem::take(&mut self.player_mut(p).drew_from_empty);
            let poisoned = self.count_on(Target::Player(p), &poison()) >= DEADLY;
            let loses =
                decked && self.lose_game(io, p, Loss::NoCards)? || poisoned && self.lose_game(io, p, Loss::Poison)?;
            let commanded = self.has_lost_to_commander(p) && self.lose_game(io, p, Loss::Commander)?;
            if loses || commanded || self.player(p).life <= 0 && self.lose_game(io, p, Loss::NoLife)? {
                changed = true;
            }
        }
        self.check_over(io)?;
        self.loss_checks += 1;
        Ok(changed)
    }

    /// The damage that counts for whether it is lethal. Java: `Card.getMaxDamageFromSource`.
    fn marked_damage(&self, id: CardId) -> i32 {
        let card = self.card(id);
        if !self.has(id, Kw::DiesToOneSource) || card.damage == 0 {
            return card.damage;
        }
        card.damage_from.iter().map(|(_, n)| *n).max().unwrap_or(0)
    }

    /// One round of state-based actions (CR 704).
    fn state_based(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        let mut changed = self.complete_dungeons();
        let (mut dying, mut destroyed) = (Vec::new(), Vec::new());
        let (mut walkers, mut sagas) = (Vec::new(), Vec::new());
        for id in self.cards_in(Zone::Battlefield) {
            let c = self.card(id);
            if c.rules.is(CoreType::Creature) {
                if c.now.toughness <= 0 {
                    dying.push(id);
                } else if (self.marked_damage(id) > 0 && self.marked_damage(id) >= self.lethal(id) || c.deathtouched)
                    && !self.has(id, Kw::Indestructible)
                {
                    destroyed.push(id);
                }
            }
            if let Some(f) = self.card(id).rules.loyalty_is.clone() {
                let there = self.find(Zone::Battlefield, &f, &self.ctx(id)).len() as i32;
                let has = self.card(id).counters(&CounterKind::Loyalty);
                let (card, by) = (Target::Card(self.obj(id)), self.card(id).controller);
                if has < there {
                    self.put_counters(io, vec![(card, CounterKind::Loyalty, there - has)], by)?;
                } else if has > there {
                    self.remove_counters(id, &CounterKind::Loyalty, has - there, None);
                }
                changed |= self.card(id).counters(&CounterKind::Loyalty) != has;
            }
            if self.card(id).rules.is(CoreType::Planeswalker)
                && self.snap(id).counters(&CounterKind::Loyalty) <= 0
                && !self.is_odd(Quirk::NeedsNoLoyalty, Some(&self.snap(id)), None)
            {
                walkers.push(id);
            }
            if self.card(id).rules.is(CoreType::Battle) {
                changed |= self.protect_battle(io, id)?;
                if self.battle_is_over(id) {
                    walkers.push(id);
                }
            }
            if self.saga_is_over(id) {
                sagas.push(id);
            }
            match self.check_sprocket(io, id)? {
                Some(Sprocket::None) => walkers.push(id),
                Some(Sprocket::New) => changed = true,
                None => {}
            }
        }
        let (mut fallen, loose) = self.loose_attachments();
        changed |= loose;
        // of several Roles one player controls on a permanent, only the newest stays
        let role = |id: &CardId| self.card(*id).rules.types.has_subtype("Role");
        let roles: Vec<_> = self.battlefield.iter().copied().filter(role).collect();
        let newer = |a: &CardId, b: &CardId| {
            let (a, b) = (self.card(*a), self.card(*b));
            a.attached_to == b.attached_to && a.controller == b.controller && a.timestamp > b.timestamp
        };
        fallen.extend(
            roles.iter().filter(|r| !fallen.contains(r) && roles.iter().any(|o| newer(o, r))).collect::<Vec<_>>(),
        );
        changed |= self.assign_sectors(io)?;
        self.bless();
        changed |= self.start_engines();
        // all of these are there until the last of them has been found. Java: `noRegCreats`
        let legends = self.spare_legends(io)?;
        let mut gone = Vec::new();
        for id in dying.into_iter().chain(fallen).chain(legends).chain(walkers).chain(self.old_worlds()) {
            if !gone.contains(&id) {
                gone.push(id);
            }
        }
        let gone = self.in_graveyard_order(io, &gone);
        destroyed.retain(|id| !gone.contains(id));
        let destroyed = self.in_graveyard_order(io, &destroyed);
        if !gone.is_empty() || !destroyed.is_empty() {
            let opened = self.open_batch(&[&gone[..], &destroyed].concat());
            self.move_cards(io, &gone, Zone::Graveyard)?;
            for id in &destroyed {
                self.card_mut(*id).deathtouched = false;
            }
            self.destroy(io, &destroyed, true, None)?;
            self.close_batch(opened);
            changed = true;
        }
        sagas.retain(|id| self.card(*id).zone == Zone::Battlefield);
        if !sagas.is_empty() {
            let sagas = self.in_graveyard_order(io, &sagas);
            self.sacrifice(io, &sagas)?;
            changed = true;
        }
        self.moves_event();

        // CR 704.5d: tokens outside the battlefield stop existing
        for i in 0..self.cards.len() {
            let id = CardId(i as u32);
            let c = self.card(id);
            // copies of cards may be on the stack, and wait in exile to be cast
            let waiting = c.zone == Zone::Stack || c.zone == Zone::Exile && c.prepared_by.is_some();
            if c.token && !waiting && !matches!(c.zone, Zone::Battlefield | Zone::PhasedOut | Zone::Nowhere) {
                let (owner, zone) = (c.owner, c.zone);
                self.zone_list(owner, zone).into_iter().for_each(|l| l.retain(|c| *c != id));
                self.card_mut(id).zone = Zone::Nowhere;
                changed = true;
            }
        }
        // CR 704.5q
        for id in self.battlefield.clone() {
            let card = self.card(id);
            let n = card.counters(&CounterKind::P1P1).min(card.counters(&CounterKind::M1M1));
            if n > 0 {
                self.remove_counters(id, &CounterKind::P1P1, n, None);
                self.remove_counters(id, &CounterKind::M1M1, n, None);
                changed = true;
            }
        }
        if !changed {
            changed = self.return_commanders(io)?;
        }
        Ok(changed)
    }

    /// Remembers since when these are world permanents. What becomes one together counts as
    /// equally old.
    pub(crate) fn note_worlds(&mut self, ids: &[CardId]) {
        let now = self.timestamp;
        for &id in ids {
            let c = self.card_mut(id);
            let world = c.rules.types.supertypes.contains(&Supertype::World);
            c.world_since = if world { c.world_since.or(Some(now)) } else { None };
        }
    }

    /// CR 704.5k: all world permanents but the newest go, and that goes too if there are several.
    ///
    /// Java: `GameAction.handleWorldRule`.
    fn old_worlds(&self) -> Vec<CardId> {
        let world = |id: &CardId| self.card(*id).rules.types.supertypes.contains(&Supertype::World);
        let worlds: Vec<_> = self.cards_in(Zone::Battlefield).into_iter().filter(world).collect();
        if worlds.len() < 2 {
            return Vec::new();
        }
        let since = |id: &CardId| self.card(*id).world_since;
        let newest = worlds.iter().filter_map(since).max();
        let tied = worlds.iter().filter(|id| since(id) == newest).count() > 1;
        worlds.into_iter().filter(|id| tied || since(id) != newest).collect()
    }

    /// CR 704.5j: legends of the same name that their controller does not keep, for all names at once.
    ///
    /// Java: `GameAction.handleLegendRule`.
    fn spare_legends(&self, io: Io<'_, '_>) -> Result<Vec<CardId>, Stop> {
        let mut spare = Vec::new();
        for p in self.alive() {
            let mut own = self.battlefield.clone();
            own.retain(|id| {
                let card = self.card(*id);
                let legendary = card.rules.types.supertypes.contains(&Supertype::Legendary);
                // a face-down card has no name, and shares that with nothing
                card.controller == p && legendary && !card.rules.is_nameless() && !self.no_legend_rule(*id)
            });
            let many: Vec<_> = own.iter().copied().filter(|id| self.card(*id).rules.also_called.is_some()).collect();
            let mut groups = Vec::new();
            while let Some(&first) = own.first() {
                let name = self.name(first).to_owned();
                let (mut same, others): (Vec<_>, Vec<_>) = own.into_iter().partition(|id| self.name(*id) == name);
                own = others;
                let also = many.iter().filter(|id| self.card(**id).rules.is_called(&name) && !same.contains(id));
                let also: Vec<_> = also.copied().collect();
                same.extend(also);
                groups.extend((!name.is_empty()).then_some(same));
            }
            // then those that have many names, of which some are gone by now
            for same in groups.into_iter().map(Some).chain([None]) {
                let left = || many.iter().copied().filter(|id| !spare.contains(id)).collect();
                let same: Vec<CardId> = same.unwrap_or_else(left);
                if same.len() > 1 {
                    let choices = same.iter().copied().map(Choice::Card).collect();
                    let kept = self.ask_cards(io, p, Question::KeepLegend, None, choices, 1, 1)?;
                    spare.extend(same.into_iter().filter(|o| !kept.contains(o)));
                }
            }
        }
        Ok(spare)
    }

    /// Java: `Player.loseConditionMet`. False if the player can't lose now. Java: `Player.concede` sets the outcome
    /// with no check of that, and `GameAction.checkGameOverCondition` then goes on as for any loss.
    pub(crate) fn lose_game(&mut self, io: Io<'_, '_>, p: PlayerId, why: Loss) -> Result<bool, Stop> {
        let conceded = why == Loss::Conceded;
        if self.player(p).lost
            || !conceded && self.replace(io, &mut Attempt::about_player(p, What::LoseGame(why)))?.is_some()
        {
            return Ok(false);
        }
        self.note(Kind::Game, |s| {
            let said = s.player(p).verb(if conceded { "concedes" } else { "loses" });
            if conceded { said } else { said.t(" the game") }
        });
        self.player_mut(p).lost = true;
        self.losses.push((p, self.loss_checks));
        // what was there is known to what triggers, although the cards of that player leave at once
        let field: Vec<_> = self.battlefield.iter().map(|id| Thing::Card(self.snap(*id))).collect();
        let cause = Cause { player: Some(p), ..Cause::default() }.with(Key::Player, [Thing::Player(p)]);
        self.happen_watched(rf_cards::TriggerType::LosesGame, cause.with(Key::LastField, field));
        Ok(true)
    }

    /// Whether at most one player is left.
    pub(crate) fn check_over(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let alive = self.alive();
        if alive.len() <= 1 && self.winner.is_none() {
            // Java: `Game.onPlayerLost` still finds the next monarch
            if let (Some(&last), true) = (alive.first(), self.monarch.is_some_and(|p| self.player(p).lost)) {
                self.become_monarch(last);
            }
            self.winner = Some(alive.first().copied());
            self.remove_losers(io)?;
        } else if alive.len() < self.players.len() && self.winner.is_none() {
            self.remove_losers(io)?;
        }
        Ok(())
    }

    // --- asking players ---

    #[expect(clippy::too_many_arguments, reason = "these are the fields of a decision")]
    pub(crate) fn ask(
        &self,
        io: Io<'_, '_>,
        player: PlayerId,
        question: Question,
        source: Option<CardId>,
        choices: Vec<Choice>,
        min: usize,
        max: usize,
    ) -> Result<Vec<usize>, Stop> {
        self.ask_about(io, player, question, source, choices, min, max, None)
    }

    /// Like [`Game::ask`], with words about what it is about.
    #[expect(clippy::too_many_arguments, reason = "these are the fields of a decision")]
    pub(crate) fn ask_about(
        &self,
        io: Io<'_, '_>,
        player: PlayerId,
        question: Question,
        source: Option<CardId>,
        choices: Vec<Choice>,
        min: usize,
        max: usize,
        about: Option<String>,
    ) -> Result<Vec<usize>, Stop> {
        let decision = Decision { player, question, source, choices, min, max, about };
        if let Some(answer) = decision.forced() {
            io[self.who_decides(player)].settled(self, &decision, &answer);
            return Ok(answer);
        }
        let answer = io[self.who_decides(player)].decide(self, &decision);
        if decision.allows(&answer) {
            Ok(answer)
        } else {
            Err(Stop::IllegalAnswer(format!("{:?}: {answer:?}", decision.question)))
        }
    }

    /// Asks for cards out of `choices`, which must all be [`Choice::Card`].
    #[expect(clippy::too_many_arguments, reason = "these are the fields of a decision")]
    pub(crate) fn ask_cards(
        &self,
        io: Io<'_, '_>,
        player: PlayerId,
        question: Question,
        source: Option<CardId>,
        choices: Vec<Choice>,
        min: usize,
        max: usize,
    ) -> Result<Vec<CardId>, Stop> {
        let cards: Vec<_> = choices
            .iter()
            .filter_map(|c| match c {
                Choice::Card(id) => Some(*id),
                _ => None,
            })
            .collect();
        Ok(self.ask(io, player, question, source, choices, min, max)?.into_iter().map(|i| cards[i]).collect())
    }

    /// Asks a question that the rules have and Java does not, as if Java answered yes. If the answer is no, the game
    /// is not the same as in Java from there on, which `what` says (see [`Game::java_bug`]).
    pub(crate) fn ask_yes_java_skips(
        &self,
        io: Io<'_, '_>,
        player: PlayerId,
        question: Question,
        source: Option<CardId>,
        what: &'static str,
    ) -> Result<bool, Stop> {
        self.java_skips.set(true);
        let yes = self.ask_yes(io, player, question, source);
        self.java_skips.set(false);
        if !yes.as_ref().is_ok_and(|yes| *yes) {
            self.java_mistake(what);
        }
        yes
    }

    pub(crate) fn ask_yes(
        &self,
        io: Io<'_, '_>,
        player: PlayerId,
        question: Question,
        source: Option<CardId>,
    ) -> Result<bool, Stop> {
        self.ask_yes_about(io, player, question, source, None)
    }

    /// Like [`Game::ask_yes`], with words about what it is about.
    pub(crate) fn ask_yes_about(
        &self,
        io: Io<'_, '_>,
        player: PlayerId,
        question: Question,
        source: Option<CardId>,
        about: Option<String>,
    ) -> Result<bool, Stop> {
        Ok(self.ask_about(io, player, question, source, vec![Choice::Yes, Choice::No], 1, 1, about)? == [0])
    }
}
