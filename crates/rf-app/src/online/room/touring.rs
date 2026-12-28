//! The room's side of a tournament (`online::tour`), which only a server's table has: who joins it, the start, the
//! rounds and their time, who is taken out, and what each person is told of it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{Note, Phase, Room, Slot};
use crate::online::matches::Match;
use crate::online::net::Key;
use crate::online::proto::ToClient;
use crate::online::tour::{Tour, rounds_for};
use crate::online::tour_msg::{MOST_PLAYERS, OpenTour, Player, TourRoom, TourStage, TourState, TourTable};

/// How often the time that is left of a round is written down.
const KEEP_TIME_EVERY: Duration = Duration::from_secs(2);

impl Room {
    /// Makes this room a tournament of up to `MOST_PLAYERS`: people join it with decks, and `start` begins it.
    /// `round_time` is for tests: it stands for a round's minutes. The connection must have been opened for as many.
    pub fn host_tour(&mut self, opts: OpenTour, round_time: Option<Duration>) -> Result<(), String> {
        self.in_lobby()?;
        self.seats.resize(MOST_PLAYERS, Slot::Open);
        self.computer_decks.resize(MOST_PLAYERS, None);
        self.gathering = true;
        let cfg = &self.cfg;
        self.matches = vec![Match::new((0..MOST_PLAYERS).collect(), cfg.kind, cfg.games, cfg.planechase)];
        self.tour = Some(Box::new(Tour::new(opts, round_time)));
        self.broadcast();
        Ok(())
    }

    /// Whether the tournament has begun: nobody new comes in, and the decks stay as they are.
    pub(in crate::online) fn tour_begun(&self) -> bool {
        self.tour.as_ref().is_some_and(|t| t.begun())
    }

    /// Where the tournament is, if it has begun.
    pub fn tour_stage(&self) -> Option<TourStage> {
        self.tour.as_ref().and_then(|t| t.stage)
    }

    pub(super) fn tour_time_over(&self) -> bool {
        self.tour.as_ref().is_some_and(|t| t.time_over)
    }

    /// Whether the person who says they own the table is only to organise: they get no seat.
    pub(super) fn organises(&self) -> bool {
        self.tour.as_ref().is_some_and(|t| !t.opts.plays)
    }

    /// Those who sit, with their seats, in the order of the seats.
    fn players_sitting(&self) -> Vec<(usize, Key)> {
        let person = |(i, s): (usize, &Slot)| match s {
            Slot::Person(k) if self.people.get(k).is_some_and(|p| !p.leaving) => Some((i, *k)),
            _ => None,
        };
        self.seats.iter().enumerate().filter_map(person).collect()
    }

    pub(super) fn tour_view(&self) -> Option<TourRoom> {
        let t = self.tour.as_ref()?;
        let now = if t.begun() {
            t.total
        } else {
            rounds_for(self.cfg.kind.commander(), self.players_sitting().len().max(2), t.opts.rounds)
        };
        Some(TourRoom { rounds: t.opts.rounds, rounds_now: now, minutes: t.opts.minutes, started: t.begun() })
    }

    pub(super) fn tour_start(&mut self) -> Result<(), String> {
        if self.tour_begun() {
            return Err("The tournament has begun.".into());
        }
        let sitting = self.players_sitting();
        if sitting.len() < 2 {
            return Err("Two have to play.".into());
        }
        for (_, k) in &sitting {
            let Some(p) = self.people.get(k) else { continue };
            if p.deck.is_none() {
                return Err("Not everybody has a deck.".into());
            }
            if !p.ready && self.host != Some(*k) {
                return Err("Not everybody is ready.".into());
            }
        }
        let rng = crate::online::chance::rng();
        let mut lots: Vec<u32> = (0..sitting.len() as u32).collect();
        for i in (1..lots.len()).rev() {
            lots.swap(i, rng.below(i + 1));
        }
        let players = sitting
            .iter()
            .zip(lots)
            .filter_map(|((seat, k), lot)| {
                let p = self.people.get(k)?;
                let deck = p.deck.clone()?;
                Some(crate::online::tour::new_player(p.name.clone(), *seat, lot, deck))
            })
            .collect::<Vec<_>>();
        let commander = self.cfg.kind.commander();
        let Some(t) = self.tour.as_mut() else { return Err("This is not a tournament.".into()) };
        t.total = rounds_for(commander, players.len(), t.opts.rounds);
        t.players = players;
        t.stage = Some(TourStage::Rounds);
        // seats that nobody took stay empty to the end
        for s in &mut self.seats {
            if *s == Slot::Open {
                *s = Slot::Nobody;
            }
        }
        self.begin_round();
        Ok(())
    }

    /// The host starts the next round.
    pub(super) fn tour_next_round(&mut self) -> Result<(), String> {
        match &self.tour {
            Some(t) if t.can_go_on() => {
                self.begin_round();
                Ok(())
            }
            Some(t) if !t.begun() => Err("The tournament has not begun.".into()),
            Some(t) if t.stage == Some(TourStage::Over) || t.finished() => Err("There is no other round.".into()),
            Some(_) => Err("A match of this round is not over.".into()),
            None => Err("This is not a tournament.".into()),
        }
    }

    /// Pairs the next round and starts its matches, with its time.
    fn begin_round(&mut self) {
        // the records of the round before, which the new matches would be in the way of
        self.prove_step();
        let (kind, games) = (self.cfg.kind, self.cfg.games);
        let Some(t) = self.tour.as_mut() else { return };
        let plans = t.next_round(kind, games);
        t.deadline = t.round_length().map(|d| Instant::now() + d);
        (t.time_over, t.over_since, t.go_since, t.saved_at) = (false, None, None, Instant::now());
        // Nothing is written down while the round is only half begun: a program that is killed now comes back to
        // before it. Its matches have their numbers only when all have begun.
        self.starting_round = true;
        // they hear of the round before its first question comes
        self.tour_tell();
        let (tables, plans): (Vec<usize>, Vec<_>) = plans.into_iter().unzip();
        if !plans.is_empty() {
            match self.start_matches(plans) {
                Ok(ids) => {
                    let round = self.tour.as_mut().and_then(|t| t.rounds.last_mut());
                    if let Some(round) = round {
                        for (i, id) in tables.into_iter().zip(ids) {
                            if let Some(table) = round.get_mut(i) {
                                table.id = Some(id);
                            }
                        }
                    }
                }
                Err(e) => {
                    self.note(Note::Trouble(e));
                    if let Some(t) = self.tour.as_mut() {
                        t.not_started();
                    }
                }
            }
        }
        self.starting_round = false;
        self.broadcast();
        self.tour_tell();
    }

    /// The person in this seat of the room is gone for good: out of the tournament.
    pub(super) fn tour_gone(&mut self, room_seat: usize) {
        if let Some(t) = self.tour.as_mut().filter(|t| t.begun())
            && let Some(p) = t.players.iter_mut().find(|p| p.seat == room_seat)
        {
            p.left = true;
        }
    }

    fn count_results(&mut self) {
        let results = self.take_results();
        let (commander, games) = (self.cfg.kind.commander(), self.cfg.games);
        if let Some(t) = self.tour.as_mut()
            && !results.is_empty()
        {
            for r in &results {
                t.result(r, commander, games);
            }
            self.touch();
        }
    }

    /// The time is over for a match that has no game on: it is at its end, as the games stand.
    fn end_on_time(&mut self, i: usize) {
        let m = &mut self.matches[i];
        if !m.running() {
            return;
        }
        (m.dealing, m.dealt, m.phase) = (None, None, Phase::Over);
        let m = &self.matches[i];
        for p in self.people.values_mut() {
            if p.seat.is_some_and(|s| m.has(s)) {
                (p.ready, p.answers) = (false, None);
            }
        }
        self.conclude(i, None);
        self.broadcast();
    }

    /// Does what the tournament does by itself, and tells everybody what changed for them.
    pub(super) fn tour_step(&mut self) {
        if !self.tour_begun() {
            return;
        }
        self.count_results();
        let now = Instant::now();
        let Some(t) = self.tour.as_mut() else { return };
        if t.stage == Some(TourStage::Rounds) && !t.round_done() && t.deadline.is_some_and(|d| now >= d) {
            (t.time_over, t.over_since, t.deadline) = (true, Some(now), None);
            self.touch();
            // told before any game hears of it: the check after the match goes by that
            self.tour_tell();
        }
        if self.tour_time_over() {
            for i in 0..self.matches.len() {
                let m = &self.matches[i];
                match (m.phase, &m.undo) {
                    (Phase::Playing, Some(undo)) if m.dealing.is_none() => undo.time_over(),
                    (Phase::Playing | Phase::Between, _) => self.end_on_time(i),
                    _ => {}
                }
            }
            self.count_results();
        }
        let away_after = self.away_after();
        let host = self.host.and_then(|k| self.people.get(&k)).filter(|p| !p.leaving);
        let host = host.map(|p| p.away_since);
        let Some(t) = self.tour.as_mut() else { return };
        if t.stage == Some(TourStage::Rounds) && t.finished() {
            (t.stage, t.deadline) = (Some(TourStage::Over), None);
            self.broadcast();
        } else if t.can_go_on() {
            let since = *t.go_since.get_or_insert(now);
            // a host who stays away does not hold everybody up
            let gone = match host {
                Some(away) => away.map(|a| a.max(since)),
                None => Some(since),
            };
            if gone.zip(away_after).is_some_and(|(g, after)| g.elapsed() >= after) {
                self.begin_round();
            }
        } else {
            t.go_since = None;
        }
        if let Some(t) = self.tour.as_mut()
            && t.deadline.is_some()
            && t.saved_at.elapsed() >= KEEP_TIME_EVERY
        {
            t.saved_at = now;
            self.touch();
        }
        self.tour_tell();
    }

    /// Takes out somebody who has been away long enough, by their number in the tournament.
    pub(super) fn tour_remove(&mut self, host: Key, number: usize) -> Result<(), String> {
        let t = self.tour.as_ref().filter(|t| t.begun()).ok_or("The tournament has not begun.")?;
        let seat =
            t.players.get(number).filter(|p| !p.left).map(|p| p.seat).ok_or("Nobody plays under that number.")?;
        if self.people.get(&host).and_then(|p| p.seat) == Some(seat) || !self.long_away(seat) {
            return Err("Only who has been away for a while can be removed.".into());
        }
        self.remove_person(seat)
    }

    /// For how long a person has kept one question open since the round's time was over.
    pub(super) fn stalled(&self, key: Key) -> Option<Duration> {
        let t = self.tour.as_ref().filter(|t| t.time_over)?;
        let since = t.over_since?;
        let p = self.people.get(&key).filter(|p| !p.leaving)?;
        self.match_of(key).filter(|i| self.matches[*i].phase == Phase::Playing)?;
        Some(p.line.question_since()?.max(since).elapsed())
    }

    /// The tournament as this person may see it, once it has begun.
    pub(super) fn tour_state(&self, key: Key) -> Option<TourState> {
        let t = self.tour.as_ref().filter(|t| t.begun())?;
        let me = self.people.get(&key)?;
        let commander = self.cfg.kind.commander();
        let host = self.host == Some(key);
        let you = me.seat.and_then(|s| t.players.iter().position(|p| p.seat == s)).map(|n| n as u32);
        let people = t
            .players
            .iter()
            .map(|x| {
                let k = match self.seats.get(x.seat) {
                    Some(Slot::Person(k)) if !x.left => Some(*k),
                    _ => None,
                };
                let removable = k.is_some()
                    && t.stage == Some(TourStage::Rounds)
                    && match me.seat {
                        _ if host => me.seat != Some(x.seat) && self.long_away(x.seat),
                        Some(you) => self.may_remove_away(you, x.seat),
                        None => false,
                    };
                let commanders =
                    if commander { x.deck.commander.iter().map(|l| l.name.clone()).collect() } else { Vec::new() };
                Player {
                    name: x.name.clone(),
                    away: k.and_then(|k| self.people.get(&k)).is_some_and(|p| p.away),
                    away_for: k.and_then(|k| self.away_for(k)),
                    removable,
                    left: x.left,
                    commanders,
                }
            })
            .collect();
        let table = |a: &crate::online::tour::Table| {
            let played = a.id.and_then(|id| self.matches.iter().find(|m| m.id == id));
            TourTable {
                id: a.id,
                seats: a.seats.clone(),
                wins: played.map_or_else(|| a.wins.clone(), |m| m.wins.clone()),
                points: if commander && a.done { a.points.clone() } else { Vec::new() },
                done: a.done,
            }
        };
        let running = !t.round_done();
        let time_left = t
            .deadline
            .filter(|_| running)
            .map(|d| (d.saturating_duration_since(Instant::now()).as_millis() as u64).div_ceil(1000));
        let mine = self.match_of(key).map(|i| &self.matches[i]);
        let more_turns = mine
            .filter(|m| t.time_over && m.phase == Phase::Playing && m.dealing.is_none())
            .and_then(|m| m.undo.as_ref())
            .map(|u| u.turns_left());
        Some(TourState {
            serial: 1,
            stage: t.stage.unwrap_or_default(),
            kind: self.cfg.kind.key().to_owned(),
            format: self.cfg.format.clone(),
            games: self.cfg.games,
            total: t.total,
            you,
            host,
            people,
            rounds: t.rounds.iter().map(|r| r.iter().map(table).collect()).collect(),
            standings: t.standings(commander),
            time_left,
            // until the next round begins: somebody who was not there when it ran out hears it after all
            time_over: t.time_over,
            more_turns,
            can_go_on: host && t.can_go_on(),
        })
    }

    /// Each person is told how the tournament is, if something of it changed for them. Somebody who is away is told
    /// too: the connection keeps it for them, ahead of anything of a game that comes after.
    pub(super) fn tour_tell(&mut self) {
        if !self.tour_begun() {
            return;
        }
        let mut news = Vec::new();
        for (key, p) in &self.people {
            if p.leaving {
                continue;
            }
            let Some(state) = self.tour_state(*key) else { continue };
            // what changes by itself does not make it news
            let mut same = state.clone();
            same.time_left = None;
            for x in &mut same.people {
                x.away_for = None;
            }
            if self.tour.as_ref().is_some_and(|t| t.told.get(key) == Some(&same)) {
                continue;
            }
            news.push((*key, Arc::clone(&p.line), same, state));
        }
        if news.is_empty() {
            return;
        }
        // on disk before anybody hears it: a program that is killed comes back no further behind than they have seen
        self.touch();
        self.keep(false);
        for (key, line, same, state) in news {
            if let Some(t) = self.tour.as_mut() {
                t.told.insert(key, same);
            }
            line.tell(&ToClient::Tour { tour: Box::new(state) });
        }
    }

    /// Somebody who is back is told all of it again.
    pub(super) fn tour_again(&mut self, key: Key) {
        if let Some(t) = self.tour.as_mut() {
            t.told.remove(&key);
        }
    }
}
