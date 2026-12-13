//! The flow of a game: turns, priority and state-based actions.

use forge_cards::{CoreType, Supertype};

use crate::decide::{Agent, Choice, Decision, Question};
use crate::layers::Until;
use crate::poison::{DEADLY, poison};
use crate::rules::{CounterKind, Kw, Phase, UntapLimit, Zone};
use crate::state::{CardId, Ctx, Game, PlayerId, Target, Winner};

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
    /// One turn went on for [`LONGEST_TURN`] resolutions, or made [`MOST_PERMANENTS`].
    EndlessTurn,
}

const HAND_SIZE: usize = 7;

/// More spells and abilities than any real turn has. CR 104.4b calls a loop nobody can stop a
/// draw; telling such loops from ones a player chooses to continue is left to the caller.
pub const LONGEST_TURN: u32 = 2000;

/// Something that doubles every turn soon has more permanents than anyone can deal with.
pub const MOST_PERMANENTS: usize = 1000;

impl Game {
    /// Plays until someone wins or `max_turns` have passed.
    pub fn play(&mut self, io: Io<'_, '_>, max_turns: u32) -> Result<Outcome, Stop> {
        self.begin(io)?;
        self.resume(io, max_turns)
    }

    /// Plays on from a prepared position, beginning with the active player's next turn.
    pub fn resume(&mut self, io: Io<'_, '_>, max_turns: u32) -> Result<Outcome, Stop> {
        assert_eq!(io.len(), self.players.len(), "one agent per player");
        if self.turn == 0 {
            self.use_opening_hands(io)?;
        }
        while self.turn < max_turns {
            match self.take_turn(io) {
                Err(Stop::Endless) => return Ok(Outcome::EndlessTurn),
                other => other?,
            }
            if let Some(winner) = self.winner {
                return Ok(Outcome::Finished(winner));
            }
            self.active = self.next_player(self.active);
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
                self.move_cards(&hand, Zone::Library);
                self.shuffle(io, p);
                let top: Vec<_> = self.player(p).library.iter().take(HAND_SIZE).copied().collect();
                self.move_cards(&top, Zone::Hand);
                if mulligans == HAND_SIZE || !self.ask_yes(io, p, Question::Mulligan, None)? {
                    break;
                }
                mulligans += 1;
            }
            let choices: Vec<_> = self.player(p).hand.iter().copied().map(Choice::Card).collect();
            let n = mulligans.min(choices.len());
            let bottom = self.ask_cards(io, p, Question::Bottom, None, choices, n, n)?;
            for id in bottom {
                let how = crate::events::Arrival { position: -1, ..Default::default() };
                self.move_cards_with(&[id], Zone::Library, how);
            }
        }
        Ok(())
    }

    /// CR 103.6: what can be done with cards in an opening hand. Java: `GameAction.runOpeningHandActions`.
    fn use_opening_hands(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let first = self.active;
        self.first = first;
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
                        self.say(|g| format!("{} uses {} in the opening hand", g.player(p).name, g.name(id)));
                        self.run_now(io, &effect, ctx)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn take_turn(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        self.turn += 1;
        let p = self.active;
        self.say(|g| format!("--- Turn {}: {} ---", g.turn, g.player(p).name));
        self.players
            .iter_mut()
            .for_each(|p| (p.lands_played, p.drawn, p.drawn_in_step, p.discarded, p.surveilled) = (0, 0, 0, 0, 0));
        self.creature_died = false;
        self.moves.clear();
        self.resolved = 0;
        for card in &mut self.cards {
            card.uses.clear();
        }

        self.end(|u| *u == Until::Turn(p));
        self.phase = Phase::Untap;
        self.do_phasing(p);
        let casts = std::mem::take(&mut self.casts);
        if let Some(last) = self.last_active.replace(p) {
            self.pass_time(casts.iter().filter(|c| **c == last).count());
        }
        self.refresh();
        let own = |g: &Self| g.battlefield.iter().copied().filter(|id| g.card(*id).controller == p).collect::<Vec<_>>();
        let mut untaps = own(self);
        untaps.retain(|id| self.card(*id).tapped && !self.has(*id, Kw::StaysTapped));
        for id in self.within_untap_limits(io, p, untaps)? {
            self.untap(id);
        }
        for id in own(self) {
            self.card_mut(id).settled = true;
        }

        self.untapped(p);

        self.step(io, Phase::Upkeep)?;
        // the whole first draw step of a two-player game is skipped
        if (self.turn > 1 || self.players.len() != 2) && self.winner.is_none() {
            self.phase = Phase::Draw;
            self.draw(p, 1);
            self.step(io, Phase::Draw)?;
        }
        self.step(io, Phase::Main1)?;
        self.fight(io)?;
        self.step(io, Phase::Main2)?;
        self.step(io, Phase::End)?;
        self.cleanup(io)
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

    /// A step in which players get priority.
    fn step(&mut self, io: Io<'_, '_>, phase: Phase) -> Result<(), Stop> {
        if self.winner.is_some() {
            return Ok(());
        }
        self.phase = phase;
        let active = self.active;
        match phase {
            Phase::Upkeep => self.end(|u| *u == Until::Upkeep(active)),
            Phase::End => self.end(|u| *u == Until::EndStepOf(active) || *u == Until::EndStep),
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
        self.declare_attackers(io)?;
        self.priority(io)?;
        // with nothing attacking, the block and damage steps are skipped
        let attacked = self.combat.as_ref().is_some_and(|c| c.attacks.iter().any(|a| self.on_battlefield(a.attacker)));
        if attacked {
            if self.winner.is_none() {
                self.phase = Phase::DeclareBlockers;
                self.declare_blockers(io)?;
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
        for id in self.battlefield.clone() {
            self.card_mut(id).marks.must_block.retain(|(_, this_combat)| !this_combat);
        }
        self.combat = None;
        self.end(|u| *u == Until::EndOfCombat);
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
            self.discard(&cards);
            // also what is phased out
            for id in [self.cards_in(Zone::Battlefield), self.cards_in(Zone::PhasedOut)].concat() {
                let card = self.card_mut(id);
                (card.damage, card.deathtouched) = (0, false);
                card.marks.must_block.clear();
            }
            self.end_of_turn();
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
                self.play_land(player, id);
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
            self.return_cards(io)?;
            self.departed.clear();
            self.refresh();
            if cfg!(debug_assertions) {
                self.check().map_err(Stop::Broken)?;
            }
            if self.battlefield.len() > MOST_PERMANENTS {
                return Err(Stop::Endless);
            }
            self.leave_combat();
            if self.winner.is_some() || !(self.state_based(io)? || self.stack_triggers(io)?) {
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
            let poison = self.count_on(Target::Player(p), &poison());
            if player.life <= 0 || player.drew_from_empty || poison >= DEADLY || self.has_lost_to_commander(p) {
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

        let (mut dying, mut destroyed) = (Vec::new(), Vec::new());
        for id in self.cards_in(Zone::Battlefield) {
            let c = self.card(id);
            if c.rules.is(CoreType::Creature) {
                if c.now.toughness <= 0 {
                    dying.push(id);
                } else if (c.damage > 0 && c.damage >= c.now.toughness || c.deathtouched)
                    && !self.has(id, Kw::Indestructible)
                {
                    destroyed.push(id);
                }
            }
        }
        dying.extend(self.old_worlds());
        let (fallen, loose) = self.loose_attachments();
        changed |= loose;
        self.bless();
        changed |= self.start_engines();
        for id in &destroyed {
            self.say(|g| format!("{} dies", g.name(*id)));
        }
        let mut gone = self.in_graveyard_order(io, &dying.into_iter().chain(fallen).collect::<Vec<_>>());
        gone.extend(self.in_graveyard_order(io, &destroyed));
        if !gone.is_empty() {
            self.move_cards(&gone, Zone::Graveyard);
            changed = true;
        }
        changed |= self.legend_rule(io)?;

        // CR 704.5d: tokens outside the battlefield stop existing
        for i in 0..self.cards.len() {
            let id = CardId(i as u32);
            let c = self.card(id);
            if c.token && !matches!(c.zone, Zone::Battlefield | Zone::PhasedOut | Zone::Nowhere) {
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
                self.add_counters(id, &CounterKind::P1P1, -n);
                self.add_counters(id, &CounterKind::M1M1, -n);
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
                self.move_cards(&gone, Zone::Graveyard);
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
        self.phased.retain(|p| !gone(&p.card, &cards));
        self.stack.retain(|s| !lost.contains(&s.ctx.you) && s.spell.is_none_or(|id| !gone(&id, &cards)));
        self.pending.retain(|t| !lost.contains(&t.ctx.you));
        self.cards = cards;
        for p in &lost {
            let player = self.player_mut(*p);
            for list in
                [&mut player.library, &mut player.hand, &mut player.graveyard, &mut player.exile, &mut player.command]
            {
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
        self.replace_lost_monarch();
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
            io[usize::from(player.0)].obvious(self, &decision);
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
