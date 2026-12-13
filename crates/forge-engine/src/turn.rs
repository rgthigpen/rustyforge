//! The flow of a game: turns, priority and state-based actions.

use forge_cards::{CoreType, Supertype};

use crate::decide::{Agent, Choice, Decision, Question};
use crate::lasting::When;
use crate::rules::{CounterKind, Kw, Phase, Zone};
use crate::state::{CardId, Game, PlayerId, Winner};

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// `None` is a draw.
    Finished(Winner),
    TurnLimit,
    /// One turn went on for [`LONGEST_TURN`] resolutions.
    EndlessTurn,
}

const HAND_SIZE: usize = 7;

/// More spells and abilities than any real turn has. CR 104.4b calls a loop nobody can stop a
/// draw; telling such loops from ones a player chooses to continue is left to the caller.
pub const LONGEST_TURN: u32 = 2000;

impl Game {
    /// Plays until someone wins or `max_turns` have passed.
    pub fn play(&mut self, io: Io<'_, '_>, max_turns: u32) -> Result<Outcome, Stop> {
        self.begin(io)?;
        self.resume(io, max_turns)
    }

    /// Plays on from a prepared position, beginning with the active player's next turn.
    pub fn resume(&mut self, io: Io<'_, '_>, max_turns: u32) -> Result<Outcome, Stop> {
        assert_eq!(io.len(), self.players.len(), "one agent per player");
        while self.turn < max_turns {
            match self.take_turn(io) {
                Err(Stop::Endless) => return Ok(Outcome::EndlessTurn),
                other => other?,
            }
            if let Some(winner) = self.winner {
                return Ok(Outcome::Finished(winner));
            }
            self.active = self.next_player(self.active);
            self.next_turn_triggers();
            self.moment(When::TurnOf(self.active));
        }
        Ok(Outcome::TurnLimit)
    }

    /// Chooses who starts, shuffles, and deals opening hands (CR 103).
    fn begin(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        self.active = PlayerId(self.rng.below(self.players.len()) as u8);
        self.say(|g| format!("{} goes first", g.player(g.active).name));
        for p in self.alive() {
            let mut mulligans = 0;
            loop {
                let hand = self.player(p).hand.clone();
                self.move_cards(io, &hand, Zone::Library)?;
                self.shuffle(io, p);
                let top: Vec<_> = self.player(p).library.iter().take(HAND_SIZE).copied().collect();
                self.move_cards(io, &top, Zone::Hand)?;
                if mulligans == HAND_SIZE || !self.ask_yes(io, p, Question::Mulligan, None)? {
                    break;
                }
                mulligans += 1;
            }
            let choices: Vec<_> = self.player(p).hand.iter().copied().map(Choice::Card).collect();
            let n = mulligans.min(choices.len());
            let bottom = self.ask_cards(io, p, Question::Bottom, None, choices, n, n)?;
            for id in bottom {
                let how = crate::events::Arrival { bottom: true, ..Default::default() };
                self.move_cards_with(io, &[id], Zone::Library, &how)?;
            }
        }
        Ok(())
    }

    fn take_turn(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        self.turn += 1;
        let p = self.active;
        self.say(|g| format!("--- Turn {}: {} ---", g.turn, g.player(p).name));
        self.players.iter_mut().for_each(|p| p.lands_played = 0);
        self.creature_died = false;
        self.resolved = 0;
        self.gone_uses.clear();
        for card in &mut self.cards {
            card.uses.clear();
        }

        self.phase = Phase::Untap;
        self.untap_step(io, p)?;
        self.moment(When::UntapOver(p));

        self.step(io, Phase::Upkeep)?;
        // the whole first draw step of a two-player game is skipped
        if (self.turn > 1 || self.players.len() != 2) && self.winner.is_none() {
            self.phase = Phase::Draw;
            self.reset_triggers();
            self.players.iter_mut().for_each(|p| p.drawn_this_step = 0);
            self.draw(io, p, 1)?;
            self.step(io, Phase::Draw)?;
        }
        self.step(io, Phase::Main1)?;
        self.fight(io)?;
        self.step(io, Phase::Main2)?;
        self.step(io, Phase::End)?;
        self.cleanup(io)
    }

    /// Java: `Untap.doUntap`.
    fn untap_step(&mut self, io: Io<'_, '_>, p: PlayerId) -> Result<(), Stop> {
        let own: Vec<_> = self.battlefield.iter().copied().filter(|id| self.card(*id).controller == p).collect();
        for id in &own {
            self.card_mut(*id).settled = true;
        }
        // decided for all of them before any untaps
        let able: Vec<_> = own.iter().copied().filter(|id| self.can_untap(*id, Some(p))).collect();
        for id in able {
            if !self.has(id, Kw::MayStayTapped) || self.ask_yes(io, p, Question::Untap, Some(id))? {
                self.untap(id, Some(p));
            }
        }
        for id in own {
            self.card_mut(id).stays_tapped = false;
        }
        Ok(())
    }

    /// A step in which players get priority.
    fn step(&mut self, io: Io<'_, '_>, phase: Phase) -> Result<(), Stop> {
        if self.winner.is_some() {
            return Ok(());
        }
        self.phase = phase;
        self.reset_triggers();
        match phase {
            Phase::Upkeep => self.moment(When::UpkeepOf(self.active)),
            Phase::End => self.moment(When::EndStepOf(self.active)),
            _ => {}
        }
        self.phase_event(phase);
        self.priority(io)
    }

    fn fight(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        self.step(io, Phase::BeginCombat)?;
        if self.winner.is_some() {
            return Ok(());
        }
        self.phase = Phase::DeclareAttackers;
        self.frozen = true;
        self.declare_attackers(io)?;
        self.unfreeze(io)?;
        self.priority(io)?;
        // with nothing attacking, the block and damage steps are skipped
        let attacked = self.combat.as_ref().is_some_and(|c| c.attacks.iter().any(|a| self.on_battlefield(a.attacker)));
        if attacked {
            if self.winner.is_none() {
                self.phase = Phase::DeclareBlockers;
                self.frozen = true;
                self.declare_blockers(io)?;
                self.unfreeze(io)?;
                self.priority(io)?;
            }
            for first_strike in [true, false] {
                if self.winner.is_none() {
                    self.phase = Phase::CombatDamage;
                    if self.combat_damage(io, first_strike)? {
                        self.priority(io)?;
                    }
                }
            }
        }
        self.step(io, Phase::EndCombat)?;
        self.moment(When::CombatEnds);
        self.combat = None;
        Ok(())
    }

    /// CR 514: discard down to seven, then damage and "until end of turn" end together.
    fn cleanup(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        while self.winner.is_none() {
            self.phase = Phase::Cleanup;
            let p = self.active;
            let hand = self.player(p).hand.clone();
            let extra = hand.len().saturating_sub(HAND_SIZE);
            let choices = hand.into_iter().map(Choice::Card).collect();
            let cards = self.ask_cards(io, p, Question::Discard, None, choices, extra, extra)?;
            self.discard(io, &cards)?;
            for id in self.battlefield.clone() {
                let card = self.card_mut(id);
                (card.damage, card.deathtouched) = (0, false);
            }
            self.lasting.retain(|l| !l.until_end_of_turn);
            self.cleanup_effects(p);
            let quiet = !self.settle(io)?;
            self.empty_pools();
            if quiet {
                break;
            }
            // something happened, so players get priority and there is another cleanup step
            self.priority(io)?;
        }
        Ok(())
    }

    fn empty_pools(&mut self) {
        self.players.iter_mut().for_each(|p| p.pool = [0; 6]);
    }

    /// CR 117: players act until all of them pass with an empty stack.
    fn priority(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let (mut player, mut passes) = (self.active, 0);
        let mut failed: Vec<Choice> = Vec::new();
        loop {
            self.settle(io)?;
            if self.winner.is_some() {
                return Ok(());
            }
            if self.player(player).lost {
                player = self.next_player(player);
                continue;
            }
            let seat = usize::from(player.0);
            let mut choices = self.actions(player, io[seat].offer_mana());
            if io[seat].has_priority(self, player, &choices) {
                passes = 0;
            }
            choices.retain(|c| !failed.contains(c));
            let choice = if choices.len() == 1 {
                Choice::Pass
            } else {
                let picked = self.ask(io, player, Question::Priority, None, choices.clone(), 1, 1)?;
                choices.swap_remove(picked[0])
            };
            if choice == Choice::Pass {
                passes += 1;
                failed.clear();
                player = self.next_player(player);
                if passes >= self.alive().len() {
                    if self.stack.is_empty() {
                        self.empty_pools();
                        return Ok(());
                    }
                    self.resolved += 1;
                    if self.resolved > LONGEST_TURN {
                        return Err(Stop::Endless);
                    }
                    self.resolve_top(io)?;
                    (player, passes) = (self.active, 0);
                }
                continue;
            }
            passes = 0;
            if let Choice::PlayLand(id) = choice {
                self.play_land(io, player, id)?;
                failed.clear();
                continue;
            }
            // CR 728: an action that cannot be completed is taken back
            let before = self.clone();
            let done = match choice {
                Choice::Cast(id) => self.cast(io, player, id)?,
                Choice::Activate(id, i) => self.activate(io, player, id, i)?,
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

    /// Applies state-based actions and stacks triggers until nothing changes. True if anything did.
    fn settle(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        let mut changed = false;
        loop {
            // an action that achieves nothing is not repeated forever
            for _ in 0..9 {
                self.reset_triggers();
                self.check_control();
                self.refresh();
                if cfg!(debug_assertions) {
                    self.check().map_err(Stop::Broken)?;
                }
                if self.winner.is_some() {
                    return Ok(changed);
                }
                let mut again = self.state_based(io)?;
                self.collect_triggers(false);
                again |= self.run_waiting(io)?;
                if !again {
                    break;
                }
                changed = true;
            }
            if self.winner.is_some() || !self.stack_triggers(io)? {
                return Ok(changed);
            }
            changed = true;
        }
    }

    /// One round of state-based actions (CR 704).
    fn state_based(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        let mut changed = false;
        for p in self.alive() {
            let player = self.player(p);
            if player.life <= 0 || player.drew_from_empty {
                self.say(|g| format!("{} loses the game", g.player(p).name));
                self.player_mut(p).lost = true;
                changed = true;
            }
        }
        let alive = self.alive();
        if alive.len() <= 1 {
            self.winner = Some(alive.first().copied());
            return Ok(true);
        }
        if changed {
            self.remove_losers();
        }

        let (mut dying, mut destroyed, mut fallen) = (Vec::new(), Vec::new(), Vec::new());
        for id in self.battlefield.clone() {
            let c = self.card(id);
            if c.rules.is(CoreType::Creature) {
                if c.now.toughness <= 0 {
                    dying.push(id);
                } else if (c.damage >= c.now.toughness || c.deathtouched && c.damage > 0)
                    && !self.has(id, Kw::Indestructible)
                {
                    destroyed.push(id);
                }
            }
            if let Some(enchant) = &c.rules.enchant {
                let legal = c.attached_to.is_some_and(|to| {
                    self.card(to).zone == Zone::Battlefield && self.matches(enchant, &self.snap(to), &self.ctx(id))
                });
                if !legal {
                    fallen.push(id);
                }
            } else if c.attached_to.is_some_and(|to| !self.card(to).rules.is(CoreType::Creature)) {
                self.card_mut(id).attached_to = None;
                changed = true;
            }
        }
        let gone = self.in_graveyard_order(io, &dying.into_iter().chain(fallen).collect::<Vec<_>>());
        let destroyed = self.in_graveyard_order(io, &destroyed);
        if !gone.is_empty() || !destroyed.is_empty() {
            let opened = self.open_batch(&[&gone[..], &destroyed].concat());
            self.move_cards(io, &gone, Zone::Graveyard)?;
            for id in &destroyed {
                self.card_mut(*id).deathtouched = false;
            }
            self.destroy(io, &destroyed, true)?;
            self.close_batch(opened);
            changed = true;
        }
        changed |= self.legend_rule(io)?;

        // CR 704.5d: tokens outside the battlefield stop existing
        for i in 0..self.cards.len() {
            let id = CardId(i as u32);
            let c = self.card(id);
            if c.token && !matches!(c.zone, Zone::Battlefield | Zone::Nowhere) {
                let (owner, zone) = (c.owner, c.zone);
                self.zone_list(owner, zone).into_iter().for_each(|l| l.retain(|c| *c != id));
                self.card_mut(id).zone = Zone::Nowhere;
                changed = true;
            }
        }
        // CR 704.5q
        for id in self.battlefield.clone() {
            let snap = self.snap(id);
            let n = snap.counters(&CounterKind::P1P1).min(snap.counters(&CounterKind::M1M1));
            if n > 0 {
                self.put_counters(id, &CounterKind::P1P1, -n);
                self.put_counters(id, &CounterKind::M1M1, -n);
                changed = true;
            }
        }
        Ok(changed)
    }

    fn legend_rule(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        let legends: Vec<_> = self
            .battlefield
            .iter()
            .copied()
            .filter(|id| self.card(*id).rules.types.supertypes.contains(&Supertype::Legendary))
            .collect();
        for &id in &legends {
            let (p, name) = (self.card(id).controller, self.name(id).to_owned());
            let same: Vec<_> =
                legends.iter().copied().filter(|o| self.card(*o).controller == p && self.name(*o) == name).collect();
            if same.len() > 1 {
                let choices = same.iter().copied().map(Choice::Card).collect();
                let kept = self.ask_cards(io, p, Question::KeepLegend, None, choices, 1, 1)?;
                let gone: Vec<_> = same.into_iter().filter(|o| !kept.contains(o)).collect();
                self.move_cards(io, &gone, Zone::Graveyard)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// CR 800.4a: everything a player owns leaves with them.
    fn remove_losers(&mut self) {
        let lost: Vec<_> = self.player_ids().filter(|p| self.player(*p).lost).collect();
        let gone = |id: &CardId, cards: &[crate::state::Card]| lost.contains(&cards[id.0 as usize].owner);
        let cards = std::mem::take(&mut self.cards);
        self.battlefield.retain(|id| !gone(id, &cards));
        self.stack.retain(|s| !lost.contains(&s.ctx.you) && s.spell.is_none_or(|id| !gone(&id, &cards)));
        self.pending.retain(|t| !lost.contains(&t.ctx.you));
        self.cards = cards;
        for p in &lost {
            let player = self.player_mut(*p);
            let lists =
                [&mut player.library, &mut player.hand, &mut player.graveyard, &mut player.exile, &mut player.command];
            for list in lists {
                list.clear();
            }
        }
        for i in 0..self.cards.len() {
            if lost.contains(&self.cards[i].owner) {
                self.cards[i].zone = Zone::Nowhere;
                self.cards[i].stay += 1;
            } else if self.cards[i].attached_to.is_some_and(|to| lost.contains(&self.card(to).owner)) {
                self.cards[i].attached_to = None;
            }
        }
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
        let decision = Decision { player, question, source, choices, min, max };
        if let Some(answer) = decision.forced() {
            return Ok(answer);
        }
        let answer = io[usize::from(player.0)].decide(self, &decision);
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

    pub(crate) fn ask_yes(
        &self,
        io: Io<'_, '_>,
        player: PlayerId,
        question: Question,
        source: Option<CardId>,
    ) -> Result<bool, Stop> {
        Ok(self.ask(io, player, question, source, vec![Choice::Yes, Choice::No], 1, 1)? == [0])
    }
}
