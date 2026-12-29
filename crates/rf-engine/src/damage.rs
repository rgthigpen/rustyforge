//! Damage and what is done about it before it is dealt. Java: `GameAction.dealDamage` and
//! `ReplacementHandler.runReplaceDamage`.

use std::sync::Arc;

use rf_cards::{CoreType, TriggerType};

use crate::decide::{Choice, Question};
use crate::effects::Io;
use crate::events::Happened;
use crate::log::Kind;
use crate::quirks::Quirk;
use crate::replace::{Applied, Attempt, Layer, Outcome, Replacement, Split, What, applied_as};
use crate::rules::{CounterKind, Event, Kw, Zone};
use crate::state::{CardId, Cause, Ctx, Game, Obj, PlayerId, Snap, Target};
use crate::turn::Stop;
use crate::watched::{Key, Thing};

/// Damage from one source to one target.
pub type Hit = (Arc<Snap>, Target, i32);

/// The same once it has been dealt, with the permanent as it was before.
type Dealt = (Arc<Snap>, Target, Option<Arc<Snap>>, i32);

/// One amount for each source and target.
struct Table(Vec<Hit>);

impl Table {
    fn add(&mut self, source: &Arc<Snap>, target: Target, n: i32) {
        match self.0.iter_mut().find(|h| h.0.obj == source.obj && h.1 == target) {
            Some(same) => same.2 += n,
            None => self.0.push((Arc::clone(source), target, n)),
        }
    }

    fn remove(&mut self, source: &Arc<Snap>, target: Target) {
        self.0.retain(|h| !(h.0.obj == source.obj && h.1 == target));
    }
}

/// A replacement effect that could still be applied, and the damage it is about.
struct Candidate {
    host: Arc<Snap>,
    effect: Arc<Replacement>,
    blows: Vec<usize>,
}

impl Candidate {
    fn is(&self, (id, r): &Applied) -> bool {
        applied_as(&self.host, &self.effect).0 == *id && Arc::ptr_eq(&self.effect, r)
    }
}

/// Damage that is about to be dealt.
struct Blow {
    event: Attempt,
    /// The replacement effects that had their chance, and what came of it.
    tried: Vec<(Applied, Option<Outcome>)>,
}

impl Blow {
    fn amount(&self) -> i32 {
        if let What::Damage(d) = &self.event.what { d.amount } else { 0 }
    }

    fn source(&self) -> Arc<Snap> {
        match &self.event.what {
            What::Damage(d) => Arc::clone(&d.sources[0]),
            _ => unreachable!("a blow is always damage"),
        }
    }

    fn preventable(&self) -> bool {
        matches!(&self.event.what, What::Damage(d) if d.preventable)
    }
}

/// Damage as replacement effects see it.
#[derive(Clone, Debug)]
pub struct Damage {
    pub amount: i32,
    /// More than one only for what happens once everything is settled.
    pub sources: Vec<Arc<Snap>>,
    pub more_targets: Vec<Target>,
    pub combat: bool,
    pub preventable: bool,
    pub prevented: i32,
    /// How much of a shield that is divided is for this.
    pub share: Option<i32>,
}

/// Damage to these takes away counters (CR 120.3c and 120.3h).
const SHIELDED: [(CoreType, CounterKind); 2] =
    [(CoreType::Planeswalker, CounterKind::Loyalty), (CoreType::Battle, CounterKind::Defense)];

impl Game {
    /// Deals damage now, or together with what else is being gathered. Says what was damaged and by
    /// which card, if that happened right away.
    pub(crate) fn deal(
        &mut self,
        io: Io<'_, '_>,
        ctx: &mut Ctx,
        hits: Vec<Hit>,
    ) -> Result<Vec<(CardId, Target)>, Stop> {
        match &mut ctx.gathered {
            Some(list) => {
                list.extend(hits);
                Ok(Vec::new())
            }
            None => self.deal_damage(io, &hits, false),
        }
    }

    /// Deals damage from several sources at once.
    pub(crate) fn deal_damage(
        &mut self,
        io: Io<'_, '_>,
        hits: &[Hit],
        combat: bool,
    ) -> Result<Vec<(CardId, Target)>, Stop> {
        let no_prevention = std::mem::take(&mut self.no_prevention);
        let mut table = Table(Vec::new());
        for (source, target, n) in hits.iter().filter(|h| h.2 > 0) {
            table.add(source, *target, *n);
        }
        let sample =
            table.0.first().map(|(source, target, n)| self.blow(source, *target, *n, combat, no_prevention).event.what);
        let mut prevented = Vec::new();
        if sample.is_some_and(|what| self.could_be_replaced(&what)) {
            prevented = self.replace_damage(io, &mut table, combat, no_prevention)?;
            // Java deals the damage with the card as it is by now, so somebody else can have the source
            for (source, ..) in &mut table.0 {
                if self.on_battlefield(source.obj) && self.card(source.obj.id).controller != source.controller {
                    *source = self.snap(source.obj.id);
                }
            }
        }

        let mut sources: Vec<Arc<Snap>> = Vec::new();
        for (source, ..) in &table.0 {
            if sources.iter().all(|s| s.obj != source.obj) {
                sources.push(Arc::clone(source));
            }
        }
        let mut dealt: Vec<Dealt> = Vec::new();
        // how much it took to destroy each permanent before
        let mut lethal: Vec<(Obj, i32)> = Vec::new();
        self.last_excess.clear();
        self.last_damage = table.0.iter().map(|h| h.2.max(0)).sum();
        let mut lost = vec![0; self.players.len()];
        let why = if combat { None } else { self.cause_now() };
        // counters come after everything else
        let (mut poisoned, mut withered) = (Vec::new(), Vec::new());
        for source in sources {
            let mut sum = 0;
            for (_, target, n) in table.0.iter().filter(|h| h.0.obj == source.obj && h.2 > 0) {
                let snap = match target {
                    Target::Player(p) if !self.player(*p).lost => {
                        // CR 120.3b
                        let infects = source.now.kws.has(Kw::Infect) || self.is_odd(Quirk::TakesPoison, None, Some(*p));
                        let toxic = if combat { source.rules.toxic() } else { 0 };
                        poisoned.push((*p, toxic + if infects { *n } else { 0 }, source.controller));
                        if !infects {
                            lost[usize::from(p.0)] += n;
                        }
                        self.player_mut(*p).damage_taken += n;
                        if combat {
                            self.commander_damage(&source, *p, *n);
                            self.hit_players.push(Arc::clone(&source));
                        }
                        None
                    }
                    Target::Card(o) if self.on_battlefield(*o) && self.card(o.id).rules.can_be_damaged() => {
                        // Java: `Card.addDamageAfterPrevention`
                        self.about_to(io, o.id, What::TakeDamage)?;
                        let snap = self.snap(o.id);
                        if lethal.iter().all(|(l, _)| l != o) {
                            lethal.push((*o, self.takes(o.id)));
                        }
                        if snap.types().is(CoreType::Creature) {
                            let wither = source.now.kws.has(Kw::Wither)
                                || source.now.kws.has(Kw::Infect)
                                || self.is_odd(Quirk::Withers, Some(&source), None);
                            if wither {
                                withered.push((source.controller, o.id, *n));
                            }
                            let card = self.card_mut(o.id);
                            if card.damage == 0 {
                                card.damage_from.clear();
                            }
                            if !wither {
                                match card.damage_from.iter_mut().find(|(by, _)| *by == source.obj) {
                                    Some((_, so_far)) => *so_far += n,
                                    None => card.damage_from.push((source.obj, *n)),
                                }
                            }
                            card.damage += if wither { 0 } else { *n };
                            card.deathtouched |= source.now.kws.has(Kw::Deathtouch);
                        }
                        self.card_mut(o.id).damaged_by.push(source.obj);
                        Some(snap)
                    }
                    _ => continue,
                };
                sum += n;
                self.note(Kind::Damage, |s| {
                    let g = s.g;
                    let said = s.named(source.obj.id, &source.rules.name).verb("deals");
                    let said = said.text(format!(" {n} damage to ")).target(*target);
                    match target {
                        Target::Player(p) => {
                            let left = g.player(*p).life - lost[usize::from(p.0)];
                            said.text(format!(" ({left} life left)"))
                        }
                        _ => said,
                    }
                });
                self.damage_this_turn.push((source.obj, *target, *n));
                let (by, snap_then) = (Arc::clone(&source), snap.clone());
                self.note_damage(crate::annals::Dealt { by, to: *target, snap: snap_then, n: *n, combat });
                if combat {
                    self.combat_damage_this_turn.push((Arc::clone(&source), *target, *n));
                }
                let cause = Cause {
                    card: Some(Arc::clone(&source)),
                    target: Some(*target),
                    target_snap: snap.clone(),
                    player: Some(source.controller),
                    defender: self.defender_of(&source),
                    amount: *n,
                    combat,
                    copies: true,
                    ..Cause::default()
                };
                let cause = cause.with(Key::Cause, why.clone().map(Thing::Spell));
                let event =
                    Happened::Damage { source: Arc::clone(&source), target: *target, snap: snap.clone(), combat };
                if combat || matches!(target, Target::Card(_)) {
                    self.happen_later(event, cause, Arc::default());
                } else {
                    self.happen(event, cause);
                }
                if let Target::Card(o) = target {
                    for (_, kind) in SHIELDED.iter().filter(|(t, _)| self.card(o.id).rules.is(*t)).collect::<Vec<_>>() {
                        self.damage_counters(io, o.id, kind, *n)?;
                    }
                }
                dealt.push((Arc::clone(&source), *target, snap, *n));
            }
            // lifelink is one gain for everything a source dealt
            if sum > 0 && source.now.kws.has(Kw::Lifelink) {
                self.gain_life_from(io, source.controller, sum, Some(Arc::clone(&source)))?;
            }
            // diving ends with combat damage that is dealt while attacking
            let attacks =
                || self.combat.as_ref().is_some_and(|c| c.attacks.iter().any(|a| a.attacker.id == source.obj.id));
            if sum > 0 && combat && source.marks.diving && self.is_current(source.obj) && attacks() {
                self.card_mut(source.obj.id).marks.diving = false;
            }
        }
        for (o, n) in lethal {
            let n = if self.card(o.id).deathtouched { 1 } else { n };
            let total: i32 = dealt.iter().filter(|d| d.1 == Target::Card(o)).map(|d| d.3).sum();
            self.last_excess.push((o, total - n));
        }
        self.excess_this_turn.extend(self.last_excess.iter().copied().filter(|(_, n)| *n > 0));
        for p in self.player_ids() {
            self.reduce_life(io, p, lost[usize::from(p.0)], true)?;
        }
        for (p, n, by) in poisoned {
            // in combat no effect does it. Java: `cause` is null
            self.put_counters_by(io, vec![(Target::Player(p), crate::poison::poison(), n)], (by, !combat))?;
        }
        for (by, id, n) in withered {
            let puts = vec![(Target::Card(self.obj(id)), CounterKind::M1M1, n)];
            self.put_counters_by(io, puts, (by, !combat))?;
        }
        self.prevented_events(&prevented, combat);
        self.damaged_once_events(&dealt, combat);
        self.excess_events(combat);
        if combat {
            self.run_waiting(io)?;
        }
        Ok(dealt.iter().map(|d| (d.0.obj.id, d.1)).collect())
    }

    /// Java: `CardDamageTable.triggerExcessDamage`.
    fn excess_events(&mut self, combat: bool) {
        let much: Vec<_> = self.last_excess.iter().copied().filter(|(_, n)| *n > 0).collect();
        let all: Vec<_> = much.iter().filter_map(|(o, _)| self.known(*o)).map(Thing::Card).collect();
        for ((_, amount), card) in much.iter().zip(&all) {
            let cause = Cause { amount: *amount, combat, ..Cause::default() }.with(Key::Target, [card.clone()]);
            self.happen_watched(TriggerType::ExcessDamage, cause);
        }
        if !all.is_empty() {
            let cause = Cause { combat, ..Cause::default() }.with(Key::Targets, all);
            self.happen_watched(TriggerType::ExcessDamageAll, cause);
        }
    }

    /// How much damage a creature needs to die. Java: `Card.getLethal`.
    pub(crate) fn lethal(&self, id: CardId) -> i32 {
        let now = self.card(id).now;
        if self.has(id, Kw::DiesByPower) { now.power } else { now.toughness }
    }

    /// Damage it takes to destroy a permanent. Java: `Card.getExcessDamageValue`.
    pub(crate) fn takes(&self, id: CardId) -> i32 {
        let c = self.card(id);
        let creature = c.rules.is(CoreType::Creature).then(|| {
            let left = (self.lethal(id) - c.damage).max(0);
            if c.deathtouched { 0 } else { left }
        });
        let counters = SHIELDED.iter().filter(|(t, _)| c.rules.is(*t));
        let counters = counters.map(|(_, kind)| self.count_on(Target::Card(self.obj(id)), kind));
        creature.into_iter().chain(counters).min().unwrap_or(0)
    }

    /// The same damage again, once for each source and once for everything that was damaged.
    fn damaged_once_events(&mut self, dealt: &[Dealt], combat: bool) {
        let once = |e: &Event| {
            matches!(
                e,
                Event::Watched(
                    TriggerType::DamageDealtOnce
                        | TriggerType::DamageDoneOnce
                        | TriggerType::DamageDoneOnceByController
                        | TriggerType::DamageAll
                )
            )
        };
        if dealt.is_empty() || !self.anything_triggers(once) {
            return;
        }
        let thing = |t: &Target, snap: &Option<Arc<Snap>>| match (t, snap) {
            (Target::Player(p), _) => Some(Thing::Player(*p)),
            (Target::Card(_), snap) => snap.clone().map(Thing::Card),
            (Target::Ability(_), _) => None,
        };
        let mut sources: Vec<&Arc<Snap>> = Vec::new();
        let mut targets: Vec<(Target, &Option<Arc<Snap>>)> = Vec::new();
        for (source, target, snap, _) in dealt {
            if sources.iter().all(|s| s.obj != source.obj) {
                sources.push(source);
            }
            if targets.iter().all(|(t, _)| t != target) {
                targets.push((*target, snap));
            }
        }
        let pairs = dealt.iter().filter_map(|(s, t, snap, n)| Some((Arc::clone(s), thing(t, snap)?, *n)));
        let all = Cause { combat, copies: true, damage: pairs.collect(), ..Cause::default() };
        for source in sources {
            let hit = dealt.iter().filter(|d| d.0.obj == source.obj);
            let hit = hit.filter_map(|(_, t, snap, n)| Some((thing(t, snap)?, *n))).collect();
            let cause = Cause { combat, ..Cause::default() }
                .with(Key::Source, [Thing::Card(Arc::clone(source))])
                .weighted(Key::Targets, hit);
            self.happen_watched(TriggerType::DamageDealtOnce, cause);
        }
        for (target, snap) in targets {
            let by = dealt.iter().filter(|d| d.1 == target);
            let by: Vec<_> = by.map(|(s, .., n)| (Thing::Card(Arc::clone(s)), *n)).collect();
            let attacker = dealt.iter().find(|d| d.1 == target).map(|d| Thing::Player(d.0.controller));
            // Java compares with all damage of that kind this turn
            let now: i32 = dealt.iter().filter(|d| d.1 == target).map(|d| d.3).sum();
            let all = self.annals.damage.iter().filter(|d| d.to == target && d.combat == combat);
            let first = all.map(|d| d.n).sum::<i32>() == now;
            let cause = Cause { combat, copies: true, ..Cause::default() }
                .flag(crate::watched::Flag::FirstTime, first)
                .with(Key::Target, thing(&target, snap))
                .with(Key::AttackingPlayer, attacker)
                .weighted(Key::Sources, by);
            self.happen_watched(TriggerType::DamageDoneOnce, cause);
            let mut players: Vec<PlayerId> = Vec::new();
            for (source, ..) in dealt.iter().filter(|d| d.1 == target) {
                if !players.contains(&source.controller) {
                    players.push(source.controller);
                }
            }
            for p in players {
                let cause = Cause { combat, copies: true, ..Cause::default() }
                    .with(Key::Target, thing(&target, snap))
                    .with(Key::Source, [Thing::Player(p)]);
                self.happen_watched(TriggerType::DamageDoneOnceByController, cause);
            }
        }
        self.happen_watched(TriggerType::DamageAll, all);
    }

    fn blow(&self, source: &Arc<Snap>, target: Target, amount: i32, combat: bool, no_prevention: bool) -> Blow {
        let preventable = !no_prevention && !self.cant_prevent_damage(source, target, combat);
        let damage = Damage {
            amount,
            sources: vec![Arc::clone(source)],
            more_targets: Vec::new(),
            combat,
            preventable,
            prevented: 0,
            share: None,
        };
        let card = match target {
            Target::Card(o) => Some(self.snap(o.id)),
            Target::Player(_) | Target::Ability(_) => None,
        };
        let event = Attempt { what: What::Damage(damage), affected: target, card, outcome: None, counting: None };
        Blow { event, tried: Vec::new() }
    }

    fn candidates_for(&self, blow: &Blow) -> Vec<(Arc<Snap>, Arc<Replacement>)> {
        self.replacers(&blow.event, Layer::Other)
    }

    /// Whose replacement effects and decisions come first for damage to this.
    fn seat(&self, players: &[PlayerId], target: Target) -> Option<usize> {
        let who = match target {
            Target::Player(p) => p,
            Target::Card(o) => self.card(o.id).controller,
            Target::Ability(a) => a.you,
        };
        players.iter().position(|p| *p == who)
    }

    ///
    /// Returns how much of it was prevented, for whom.
    fn replace_damage(
        &mut self,
        io: Io<'_, '_>,
        table: &mut Table,
        combat: bool,
        no_prevention: bool,
    ) -> Result<Vec<(Target, i32)>, Stop> {
        // Java: `Game.getPlayersInTurnOrder`, which does not begin with whose turn it is
        let mut players = self.alive();
        players.sort_by_key(|p| self.place_of(*p));
        let mut lists: Vec<Vec<Candidate>> = players.iter().map(|_| Vec::new()).collect();
        let mut blows: Vec<Blow> = Vec::new();
        for (source, target, n) in table.0.iter().filter(|h| h.2 > 0) {
            let Some(seat) = self.seat(&players, *target) else { continue };
            let blow = self.blow(source, *target, *n, combat, no_prevention);
            offer(&mut lists[seat], self.candidates_for(&blow), blows.len());
            blows.push(blow);
        }

        // what was applied, to which damage
        let mut applied: Vec<Candidate> = Vec::new();
        let mut saved: Vec<(Target, i32)> = Vec::new();
        while let Some(seat) = lists.iter().position(|l| !l.is_empty()) {
            let decider = players[seat];
            let choices = lists[seat].iter().map(|c| Choice::Replacement {
                source: c.host.obj.id,
                text: c.effect.text.replace("CARDNAME", &c.host.rules.name),
            });
            let about = lists[seat].first().map(|c| self.about_event(&blows[c.blows[0]].event, decider));
            let picked = self.ask_about(io, decider, Question::Replacement, None, choices.collect(), 1, 1, about)?;
            let chosen = &lists[seat][picked.first().copied().unwrap_or(0)];
            let (host, r, mut mine) = (Arc::clone(&chosen.host), Arc::clone(&chosen.effect), chosen.blows.clone());
            let key = applied_as(&host, &r);
            if !applied.iter().any(|a| a.is(&key)) {
                applied.push(Candidate { host: Arc::clone(&host), effect: Arc::clone(&r), blows: Vec::new() });
            }
            self.applying.push(key.clone());

            // a shield that is too small for everything is used up in an order its owner chooses
            if let Some(shield) = &r.shield {
                let mut left = self.amount(shield, &self.ctx_of(Arc::clone(&host)), &[]);
                let counts = |b: &&usize| r.split == Split::Damage || blows[**b].preventable();
                let total: i32 = mine.iter().filter(counts).map(|b| blows[*b].amount()).sum();
                let mut sources: Vec<CardId> = Vec::new();
                for b in mine.iter().filter(counts) {
                    let id = blows[*b].source().obj.id;
                    if !sources.contains(&id) {
                        sources.push(id);
                    }
                }
                let shares = if r.divides && total > left {
                    self.divide_shield(io, decider, &host, &blows, &mine, left)?
                } else {
                    None
                };
                let share = |blows: &[Blow], b: usize| {
                    let target = blows[b].event.affected;
                    shares.as_ref().map(|s| s.iter().find(|(t, _)| *t == target).map_or(0, |(_, n)| *n))
                };
                let many = sources.len() > 1;
                if total > left && many {
                    let mut order = Vec::new();
                    while left > 0 && !sources.is_empty() {
                        let choices = sources.iter().copied().map(Choice::Card).collect();
                        let question = Question::DamageSource;
                        let picked = self.ask(io, decider, question, Some(host.obj.id), choices, 1, 1)?;
                        let id = sources.remove(picked.first().copied().unwrap_or(0));
                        for b in mine.iter().filter(|b| blows[**b].source().obj.id == id) {
                            let n = share(&blows, *b);
                            if n == Some(0) {
                                continue;
                            }
                            left -= n.unwrap_or_else(|| blows[*b].amount());
                            order.push(*b);
                        }
                    }
                    mine = order;
                } else {
                    mine.retain(|b| share(&blows, *b) != Some(0));
                }
                for b in &mine {
                    // Java never takes that back
                    if let (n @ Some(_), What::Damage(d)) = (share(&blows, *b), &mut blows[*b].event.what) {
                        d.share = n;
                    }
                }
            }

            for b in mine {
                let (target, amount, source) = (blows[b].event.affected, blows[b].amount(), blows[b].source());
                let outcome = self.apply(io, &mut blows[b].event, &host, &r, decider)?;
                let (new_target, new_amount) = (blows[b].event.affected, blows[b].amount());
                let split = r.split == Split::Damage;
                let mut rest = None;
                if outcome.is_some() {
                    for other in lists[seat].iter_mut().filter(|c| !c.is(&key)) {
                        other.blows.retain(|x| *x != b);
                    }
                    lists[seat].retain(|c| c.is(&key) || !c.blows.is_empty());
                    if outcome == Some(Outcome::Updated) || split {
                        let seat = if target == new_target { Some(seat) } else { self.seat(&players, new_target) };
                        let mut found = self.candidates_for(&blows[b]);
                        found.retain(|(h, r)| {
                            let again = applied_as(h, r);
                            !applied.iter().any(|a| a.is(&again) && a.blows.contains(&b))
                        });
                        if let Some(seat) = seat {
                            offer(&mut lists[seat], found, b);
                        }
                    }
                    if split && outcome == Some(Outcome::Updated) {
                        let blow = self.blow(&source, target, amount - new_amount, combat, no_prevention);
                        let found = self.candidates_for(&blow);
                        offer(&mut lists[seat], found, blows.len());
                        rest = Some(blows.len());
                        blows.push(blow);
                    }
                }
                blows[b].tried.push((key.clone(), outcome));
                let shrinks = r.split == Split::Prevention;
                let mut prevented = None;
                match outcome {
                    None => {}
                    Some(Outcome::Updated) => {
                        if target == new_target {
                            table.add(&source, target, new_amount - amount);
                        } else {
                            if split {
                                table.add(&source, target, -new_amount);
                            } else {
                                table.remove(&source, target);
                            }
                            table.add(&source, new_target, new_amount);
                        }
                        prevented = shrinks.then_some(amount - new_amount);
                    }
                    Some(_) => {
                        table.remove(&source, target);
                        prevented = (shrinks || r.prevents).then_some(amount);
                        if split {
                            table.add(&source, new_target, new_amount);
                        }
                    }
                }
                if let (Some(n), What::Damage(d)) = (prevented, &mut blows[b].event.what) {
                    d.prevented = n;
                    match saved.iter_mut().find(|(t, _)| *t == target) {
                        Some((_, all)) => *all += n,
                        None => saved.push((target, n)),
                    }
                }
                if let Some(done) = applied.iter_mut().find(|a| a.is(&key)) {
                    done.blows.push(b);
                    done.blows.extend(rest);
                }
            }
            self.applying.pop();
            lists[seat].retain(|c| !c.is(&key));
        }
        self.after_replacing_damage(io, &applied, &blows, combat)?;
        Ok(saved)
    }

    /// Java: `CardDamageTable.triggerPreventDamage`.
    fn prevented_events(&mut self, prevented: &[(Target, i32)], combat: bool) {
        for (t, n) in prevented.iter().filter(|(_, n)| *n > 0) {
            let cause = Cause { amount: *n, combat, ..Cause::default() };
            let who = self.as_thing(*t);
            self.happen_watched(TriggerType::DamagePreventedOnce, cause.with(Key::Target, who));
        }
    }

    /// How much of a shield that is too small each player and permanent gets, or `None` if there is only one.
    /// Java: `PlayerController.divideShield`.
    fn divide_shield(
        &self,
        io: Io<'_, '_>,
        decider: PlayerId,
        host: &Snap,
        blows: &[Blow],
        mine: &[usize],
        mut left: i32,
    ) -> Result<Option<Vec<(Target, i32)>>, Stop> {
        let mut dealt: Vec<(Target, i32)> = Vec::new();
        for b in mine {
            let (target, n) = (blows[*b].event.affected, blows[*b].amount());
            match dealt.iter_mut().find(|(t, _)| *t == target) {
                Some((_, sum)) => *sum += n,
                None => dealt.push((target, n)),
            }
        }
        if dealt.len() < 2 {
            return Ok(None);
        }
        for (target, n) in &mut dealt {
            let choices = (0..=left.min(*n)).map(Choice::Number).collect();
            let question = Question::Shield { name: self.target_name(*target), of: *target };
            let picked = self.ask(io, decider, question, Some(host.obj.id), choices, 1, 1)?;
            *n = picked.first().map_or(0, |i| *i as i32);
            left -= *n;
        }
        Ok(Some(dealt))
    }

    /// What replacement effects do besides changing the damage. Java: `executeReplaceDamageBufferedSA`.
    fn after_replacing_damage(
        &mut self,
        io: Io<'_, '_>,
        applied: &[Candidate],
        blows: &[Blow],
        combat: bool,
    ) -> Result<(), Stop> {
        for a in applied {
            let Some(after) = &a.effect.after else { continue };
            let mut left = a.blows.clone();
            while !left.is_empty() {
                let mut sum = 0;
                let (mut sources, mut targets) = (Vec::<Arc<Snap>>::new(), Vec::<Target>::new());
                let mut later = Vec::new();
                for b in left {
                    let blow = &blows[b];
                    let key = |t: &&(Applied, Option<Outcome>)| a.is(&t.0);
                    let nothing = blow.tried.iter().rev().find(key).is_none_or(|t| t.1.is_none());
                    if nothing && !(a.effect.prevents && !blow.preventable()) {
                        continue;
                    }
                    let (source, target) = (blow.source(), blow.event.affected);
                    let known = sources.iter().any(|s| s.obj == source.obj);
                    if a.effect.per_source && !sources.is_empty() && !known
                        || a.effect.per_target && !targets.is_empty() && !targets.contains(&target)
                    {
                        later.push(b);
                        continue;
                    }
                    if let What::Damage(d) = &blow.event.what {
                        sum += if a.effect.prevents { d.prevented } else { d.amount };
                    }
                    if !known {
                        sources.push(source);
                    }
                    if !targets.contains(&target) {
                        targets.push(target);
                    }
                }
                left = later;
                if sum > 0 {
                    let affected = targets.remove(0);
                    let card = match affected {
                        Target::Card(o) => Some(self.snap(o.id)),
                        Target::Player(_) | Target::Ability(_) => None,
                    };
                    let what = Damage {
                        amount: sum,
                        sources,
                        more_targets: targets,
                        combat,
                        preventable: true,
                        prevented: 0,
                        share: None,
                    };
                    let event = Attempt { what: What::Damage(what), affected, card, outcome: None, counting: None };
                    let host = self.known(a.host.obj).unwrap_or_else(|| Arc::clone(&a.host));
                    let ctx = self.replacing(&host, &event);
                    self.run_now(io, after, ctx)?;
                }
            }
        }
        Ok(())
    }
}

fn offer(list: &mut Vec<Candidate>, found: Vec<(Arc<Snap>, Arc<Replacement>)>, blow: usize) {
    for (host, effect) in found {
        let key = applied_as(&host, &effect);
        match list.iter_mut().find(|c| c.is(&key)) {
            Some(c) => c.blows.push(blow),
            None => list.push(Candidate { host, effect, blows: vec![blow] }),
        }
    }
}

/// Whether something is where it can be dealt damage.
pub(crate) fn can_take(g: &Game, t: Target) -> bool {
    match t {
        Target::Player(p) => !g.player(p).lost,
        Target::Ability(_) => false,
        Target::Card(o) => {
            g.is_current(o) && g.card(o.id).zone == Zone::Battlefield && g.card(o.id).rules.can_be_damaged()
        }
    }
}
