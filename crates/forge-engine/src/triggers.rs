//! Triggered abilities on their way from the event to the stack. Java: `trigger/TriggerHandler`.
//!
//! While something resolves or is paid for, events only wait ([`Game::happen`]). At certain points
//! the abilities that trigger on them are looked for ([`Game::collect_triggers`]), and once the
//! stack is free again they get in line for it ([`Game::run_waiting`]).

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use forge_cards::TriggerType;

use crate::effects::Io;
use crate::events::Happened;
use crate::rules::{CardRules, Defined, Event, Trigger, Zone};
use crate::state::{
    AbilityKind, AbilityRef, CardId, Cause, Ctx, Game, MovedTogether, Obj, PendingTrigger, PlayerId, Root, Snap,
};
use crate::turn::Stop;
use crate::watched::{Flag, Key, Spell, Thing};

/// Something that happened and whose triggers are not in line for the stack yet.
#[derive(Clone, Debug)]
pub struct Waiting {
    event: Happened,
    pub(crate) cause: Arc<Cause>,
    /// The battlefield as abilities that look back in time see it.
    before: Arc<Vec<Arc<Snap>>>,
    /// What the same effect put onto the battlefield, which does not look back at it. Java:
    /// `CardZoneTable.triggerChangesZoneAll`.
    newcomers: Arc<Vec<Obj>>,
    /// The abilities that trigger, once that is settled.
    found: Option<Vec<PendingTrigger>>,
    /// It happened while something was resolving.
    pub resolving: bool,
}

/// A triggered ability that a spell or ability made. It triggers once.
#[derive(Clone, Debug)]
pub struct Delayed {
    pub trigger: Arc<Trigger>,
    /// The spell or ability it comes from, with what the trigger remembers.
    pub from: Ctx,
    /// Whether it is gone once the turn is over.
    pub this_turn: bool,
    pub starts: Starts,
    /// Tells it from others with the same trigger.
    pub number: u64,
}

/// A turn that someone takes, with what triggers only in it.
#[derive(Clone, Debug)]
pub struct ExtraTurn {
    pub player: PlayerId,
    pub triggers: Vec<Delayed>,
    pub skips_untap: bool,
}

/// When a delayed trigger starts to look for its event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Starts {
    Now,
    NextTurn,
    NextTurnOf(PlayerId),
}

/// Where each card is in [`Waiting::before`], once that is asked.
type Then = OnceCell<HashMap<Obj, usize>>;

/// Everything that decides whether it triggers said yes.
fn noticed(source: &Snap, trigger: &Trigger) {
    crate::seen::fired(&source.rules.name, trigger);
    crate::seen::worked(&trigger.event);
    crate::seen::worked(&trigger.conditions);
    crate::seen::worked(&trigger.tests);
}

impl Game {
    /// Something happened. Triggers are looked for now, unless the stack is frozen.
    pub(crate) fn happen(&mut self, event: Happened, cause: Cause) {
        self.happen_after(event, cause, Arc::default());
    }

    /// Something happened, and triggers are looked for later in any case. `before` is the
    /// battlefield as abilities that look back in time see it.
    pub(crate) fn happen_later(&mut self, event: Happened, cause: Cause, before: Arc<Vec<Arc<Snap>>>) {
        self.happen_together(event, cause, before, Arc::default());
    }

    pub(crate) fn happen_together(
        &mut self,
        event: Happened,
        cause: Cause,
        before: Arc<Vec<Arc<Snap>>>,
        newcomers: Arc<Vec<Obj>>,
    ) {
        self.waiting.push(Waiting {
            event,
            cause: Arc::new(cause),
            before,
            newcomers,
            found: None,
            resolving: self.resolving.is_some(),
        });
    }

    /// Something happened after `before`, which is the battlefield as abilities that look back see it.
    pub(crate) fn happen_after(&mut self, event: Happened, cause: Cause, before: Arc<Vec<Arc<Snap>>>) {
        let newcomers = Arc::default();
        let mut waiting = Waiting {
            event,
            cause: Arc::new(cause),
            before,
            newcomers,
            found: None,
            resolving: self.resolving.is_some(),
        };
        if !self.frozen {
            waiting.found = Some(self.find_triggers(&waiting, false));
        }
        self.waiting.push(waiting);
    }

    /// Settles what triggers on everything that happened so far. What enters the battlefield can be
    /// left out, because what sees it enter is only clear once everything entering with it has.
    pub(crate) fn collect_triggers(&mut self, except_entering: bool) {
        for i in 0..self.waiting.len() {
            let w = &self.waiting[i];
            if w.found.is_none() && !(except_entering && w.event.is_entering()) {
                let found = self.find_triggers(w, false);
                self.waiting[i].found = Some(found);
            }
        }
        if self.waiting.iter().all(|w| w.found.is_some()) {
            self.lost_triggers.clear();
        }
    }

    /// The abilities that could trigger on what has happened and was not looked at yet. Java:
    /// `TriggerHandler.activeTriggers`.
    pub(crate) fn known_triggers(&self) -> Vec<(Obj, Arc<CardRules>)> {
        if self.waiting.iter().all(|w| w.found.is_some()) { Vec::new() } else { self.able_to_trigger() }
    }

    pub(crate) fn able_to_trigger(&self) -> Vec<(Obj, Arc<CardRules>)> {
        // what has just entered is judged by what it is there
        let new =
            |o: Obj| self.waiting.iter().any(|w| matches!(&w.event, Happened::Moved { after, .. } if after.obj == o));
        let field = self.battlefield.iter().map(|id| (self.obj(*id), &self.card(*id).rules));
        let able = field.filter(|(o, rules)| !rules.triggers.is_empty() && !new(*o));
        able.map(|(o, rules)| (o, Arc::clone(rules))).collect()
    }

    /// Keeps those that are gone now. The creature that an Aura takes all abilities from still sees that Aura enter.
    /// Java: `resetActiveTriggers` first asks the triggers that it knew. But turning into something else takes them away
    /// at once (`clearActiveTriggers`).
    pub(crate) fn note_lost_triggers(&mut self, before: Vec<(Obj, Arc<CardRules>)>) {
        for (o, old) in before {
            let now = &self.card(o.id).rules;
            if !self.is_current(o) || Arc::ptr_eq(&old, now) || old.face != now.face || old.name != now.name {
                continue;
            }
            let left = |t: &Arc<Trigger>| now.triggers.iter().any(|n| Arc::ptr_eq(n, t) || **n == **t);
            let lost: Vec<_> = old.triggers.iter().filter(|t| !t.event.looks_back() && !left(t)).cloned().collect();
            self.lost_triggers.extend(lost.into_iter().map(|t| (o, t)));
        }
    }

    /// Works out what everything is after counters were put on something, and then says what happened. Only abilities
    /// that were there before can trigger on that, but whether they do depends on what everything is now. Java:
    /// `checkStaticAbilities` comes before `TriggerHandler.resetActiveTriggers`, which first asks the triggers that it
    /// knew.
    pub(crate) fn refresh_with_old_triggers(&mut self, happens: impl FnOnce(&mut Self)) {
        let before: Vec<_> = self.cards.iter().map(|c| Arc::clone(&c.rules)).collect();
        self.refresh();
        let changed = |(i, old): &(usize, Arc<CardRules>)| {
            let now = &self.cards[*i].rules;
            !Arc::ptr_eq(old, now)
                && (old.triggers.len() != now.triggers.len()
                    || old.triggers.iter().zip(&now.triggers).any(|(a, b)| !Arc::ptr_eq(a, b)))
        };
        let changed: Vec<_> = before.into_iter().enumerate().filter(changed).collect();
        if changed.is_empty() {
            return happens(self);
        }
        let mut now = Vec::new();
        for (i, old) in changed {
            let rules = &mut self.cards[i].rules;
            let with_old = Arc::new(CardRules { triggers: old.triggers.clone(), ..CardRules::clone(rules) });
            now.push((i, std::mem::replace(rules, with_old)));
        }
        happens(self);
        self.collect_triggers(false);
        for (i, rules) in now {
            self.cards[i].rules = rules;
        }
    }

    /// Whether an ability that has triggered like this is not in line for the stack yet.
    pub(crate) fn is_waiting(&self, like: impl Fn(&PendingTrigger) -> bool) -> bool {
        self.waiting.iter().flat_map(|w| w.found.iter().flatten()).any(like)
    }

    /// Like [`Game::collect_triggers`], and what has left by now no longer sees what happens next.
    pub(crate) fn reset_triggers(&mut self) {
        self.collect_triggers(false);
        self.departed.clear();
        self.seen_leaving.clear();
    }

    /// The stack is free again.
    pub(crate) fn unfreeze(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        self.frozen = false;
        self.reset_triggers();
        self.show_drawn();
        self.run_waiting(io).map(drop)
    }

    /// The same without what happens as something goes on the stack. Java: `runTrigger` with `holdTrigger`.
    pub(crate) fn run_waiting_now(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let held = |w: &Waiting| matches!(w.event, Happened::Watched(TriggerType::SpellAbilityCast));
        let (held, now): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting).into_iter().partition(held);
        self.waiting = now;
        self.run_waiting(io)?;
        self.waiting.splice(0..0, held);
        Ok(())
    }

    /// Whether something that phased in waits for triggers to be looked at.
    pub(crate) fn phased_in_waits(&self) -> bool {
        self.waiting.iter().any(|w| matches!(w.event, Happened::PhasedIn { .. }))
    }

    /// What triggers because something phased in, before anything else goes on.
    pub(crate) fn run_phased_in(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let came = |w: &Waiting| matches!(w.event, Happened::PhasedIn { .. });
        let (now, held): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waiting).into_iter().partition(came);
        self.waiting = now;
        self.run_waiting(io)?;
        self.waiting.splice(0..0, held);
        Ok(())
    }

    /// What triggers without using the stack.
    /// Java: `TriggerHandler.runSingleTriggerInternal` does nothing for a player who has lost, so the effect that a
    /// player who lost has made does not see the planeswalk that ends it (rec-p6200, games 26 and 57).
    fn run_static(&mut self, io: Io<'_, '_>, w: &Waiting) -> Result<bool, Stop> {
        // those for mana did not wait
        if matches!(w.event, Happened::TappedForMana { .. } | Happened::ManaAdded { .. }) {
            return Ok(false);
        }
        let mut changed = false;
        for t in self.find_triggers(w, true) {
            if self.player(t.ctx.you).lost {
                continue;
            }
            if self.use_trigger(&t) {
                let (once, host) = (self.is_over(&t), t.ctx.source.obj.id);
                self.trigger_now(io, &t.trigger, t.ctx)?;
                if once {
                    self.end_effect(host);
                }
                changed = true;
            }
        }
        Ok(changed)
    }

    /// What triggers at once on what has happened, and nothing else. For a game that is over, where nothing is put on
    /// the stack any more but Java has played those already as it went (`TriggerHandler.runSingleTriggerInternal`).
    pub(crate) fn run_static_waiting(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        for w in std::mem::take(&mut self.waiting) {
            self.run_static(io, &w)?;
        }
        Ok(())
    }

    /// Puts what triggered in line for the stack. True if anything might have to be checked again.
    pub(crate) fn run_waiting(&mut self, io: Io<'_, '_>) -> Result<bool, Stop> {
        let mut changed = false;
        for mut w in std::mem::take(&mut self.waiting) {
            changed |= w.event.is_entering();
            // what triggers at once can still change which there are. Java: `delayedTriggersWorkingCopy`
            let delayed = self.delayed.clone();
            changed |= self.run_static(io, &w)?;
            let found = w.found.take().unwrap_or_else(|| self.find_triggers(&w, false));
            for t in found {
                if self.use_trigger(&t) {
                    if self.is_over(&t) {
                        self.end_effect(t.ctx.source.obj.id);
                    }
                    self.add_pending(t, Some(&w));
                    changed = true;
                }
            }
            self.run_delayed(io, Some(&w), delayed)?;
        }
        if self.waiting.is_empty() {
            self.lost_triggers.clear();
        }
        self.run_delayed(io, None, self.delayed.clone())?;
        Ok(changed)
    }

    /// Puts a triggered ability in line for the stack, which can trigger others.
    ///
    /// Java: `TriggerHandler.runSingleTriggerInternal` and `TriggerAbilityTriggered.getRunParams`.
    fn add_pending(&mut self, mut t: PendingTrigger, w: Option<&Waiting>) {
        let mode = TriggerType::AbilityTriggered;
        if self.anything_triggers(|e| *e == Event::Watched(mode)) {
            let number = self.tick();
            t.ctx.item = number;
            self.lined_up.push(number);
            let source = self.known(t.ctx.source.obj).unwrap_or_else(|| Arc::clone(&t.ctx.source));
            let spell = Spell::waiting(&t, Arc::clone(&source));
            let (causes, moves): (Vec<_>, Vec<_>) = match w.map(|w| (&w.event, &w.cause)) {
                Some((Happened::Moved { from, to, card, after }, _)) => {
                    (vec![Thing::Card(Arc::clone(after))], vec![(*from, *to, Arc::clone(card), Arc::clone(after))])
                }
                Some((Happened::Moves, cause)) => {
                    (cause.moves.iter().map(|(.., new)| Thing::Card(Arc::clone(new))).collect(), cause.moves.clone())
                }
                Some((Happened::Attacks { card, .. }, _)) => (vec![Thing::Card(Arc::clone(card))], Vec::new()),
                Some((
                    Happened::Watched(TriggerType::AttackersDeclared | TriggerType::AttackersDeclaredOneTarget),
                    _,
                )) => {
                    // those that the trigger was about
                    (t.ctx.cause.iter().flat_map(|c| c.under(Key::Attackers)).cloned().collect(), Vec::new())
                }
                _ => (Vec::new(), Vec::new()),
            };
            let own = causes.iter().any(|c| matches!(c, Thing::Card(s) if s.obj.id == source.obj.id));
            let cause = Cause { player: Some(t.ctx.you), moves, ..Cause::default() }
                .with(Key::SpellAbility, [Thing::Spell(Arc::new(spell))])
                .with(Key::Source, [Thing::Card(source)])
                .with(Key::Cause, causes);
            self.happen_watched(mode, cause.flag(Flag::Own, own));
        }
        self.pending.push(t);
    }

    /// Delayed triggers for this event, or the ones that were only waiting for the stack.
    fn run_delayed(&mut self, io: Io<'_, '_>, w: Option<&Waiting>, all: Vec<Delayed>) -> Result<(), Stop> {
        for d in all.into_iter().filter(|d| d.starts == Starts::Now) {
            let mut ctx = d.from.clone();
            ctx.kind = AbilityKind::Triggered;
            ctx.source = self.known(ctx.source.obj).unwrap_or(ctx.source);
            let fires = match w {
                Some(w) => {
                    let matches = self.event_matches(&d.trigger.event, &w.event, &ctx);
                    let cause = if matches { self.cause_for(&d.trigger, w, &ctx) } else { None };
                    let cause = cause.map(|c| Arc::new(Cause { spawner: d.from.cause.clone(), ..Cause::clone(&c) }));
                    ctx.cause.clone_from(&cause);
                    cause.is_some()
                }
                None => d.trigger.event == Event::Reflexive,
            };
            let phase = d.trigger.phases.as_ref().is_none_or(|p| p.contains(&self.phase));
            if fires && phase && self.all_hold(&d.trigger.conditions, &ctx) {
                noticed(&ctx.source, &d.trigger);
                self.delayed.retain(|x| x.number != d.number);
                if d.trigger.immediate {
                    self.trigger_now(io, &d.trigger, ctx)?;
                } else {
                    self.add_pending(PendingTrigger { trigger: d.trigger, ctx, ability: None, ask_first: false }, w);
                }
            }
        }
        Ok(())
    }

    /// Delayed triggers that are only about one turn come and go with it.
    pub(crate) fn next_turn_triggers(&mut self) {
        let active = self.active;
        self.delayed.retain(|d| !d.this_turn || d.starts != Starts::Now);
        for d in &mut self.delayed {
            if d.starts == Starts::NextTurn || d.starts == Starts::NextTurnOf(active) {
                d.starts = Starts::Now;
            }
        }
    }

    /// What has to happen during this event, such as adding mana while something is paid for.
    pub(crate) fn triggers_at_once(&self, event: &Happened, cause: &Cause) -> Vec<PendingTrigger> {
        let w = Waiting {
            event: event.clone(),
            cause: Arc::new(cause.clone()),
            before: Arc::default(),
            newcomers: Arc::default(),
            found: None,
            resolving: self.resolving.is_some(),
        };
        self.find_triggers(&w, true)
    }

    fn find_triggers(&self, w: &Waiting, immediate: bool) -> Vec<PendingTrigger> {
        let (mut out, mut left) = (Vec::new(), None);
        let wanted = |t: &Trigger| t.immediate == immediate && t.event.is_about(&w.event);
        let any =
            |id: CardId, list: &[Arc<Trigger>]| list.iter().any(|t| wanted(t) && t.event.could_be_for(id, &w.event));
        let had: HashSet<CardId> =
            w.before.iter().filter(|s| any(s.obj.id, &s.rules.triggers)).map(|s| s.obj.id).collect();
        let then = Then::default();
        let lost = |id: CardId| self.lost_triggers.iter().any(|(o, t)| o.id == id && wanted(t));
        let active = |id: CardId| any(id, &self.card(id).rules.triggers) || had.contains(&id) || lost(id);
        let others = (0..self.cards.len()).map(|i| CardId(i as u32));
        // Java: `Game.forEachCardInGame`
        let elsewhere = |zone| !matches!(zone, Zone::Battlefield | Zone::Nowhere | Zone::Sideboard);
        let others = others.filter(|id| elsewhere(self.card(*id).zone));
        for id in self.battlefield.iter().copied().chain(others).filter(|id| active(*id)) {
            self.triggers_of(&self.snap(id), w, &then, false, &wanted, (&mut left, &mut out));
        }
        // hundreds can have left, and most of them never had any
        let able: HashSet<Obj> = w.before.iter().filter(|s| !s.rules.triggers.is_empty()).map(|s| s.obj).collect();
        for gone in self.departed.iter().filter(|s| !s.rules.triggers.is_empty() || able.contains(&s.obj)) {
            self.triggers_of(gone, w, &then, true, &wanted, (&mut left, &mut out));
        }
        out
    }

    fn triggers_of(
        &self,
        now: &Arc<Snap>,
        w: &Waiting,
        places: &Then,
        gone: bool,
        wanted: &impl Fn(&Trigger) -> bool,
        (moves, out): (&mut Option<Vec<MovedTogether>>, &mut Vec<PendingTrigger>),
    ) {
        let places = places.get_or_init(|| w.before.iter().enumerate().rev().map(|(i, s)| (s.obj, i)).collect());
        let then = places.get(&now.obj).map(|i| &w.before[*i]);
        // `GameAction.moveTo` forgets what moved together for the command zone, and so Java does not
        // look at what a card that went there could do on the battlefield, unless something else moved as well
        let to_command = gone && self.card(now.obj.id).zone == Zone::Command;
        let unseen = to_command && !self.seen_leaving.contains(&now.obj);
        // what it had before counts for abilities that look back, even if it has lost them since
        let had = then.unwrap_or(now);
        let here = now.rules.triggers.iter().enumerate().filter(|(_, t)| !t.event.looks_back());
        let before = had.rules.triggers.iter().enumerate().filter(|(_, t)| t.event.looks_back());
        // and so does what it has got because of this very event, such as threshold from what just died. Java:
        // `checkStaticAbilities` registers it before `collectTriggerForWaiting` looks. But `checkStateEffects` holds
        // that back until all of it is done
        let at_once = w.resolving;
        let new = |t: &&Arc<Trigger>| {
            t.event.looks_back() && then.is_some() && !had.rules.triggers.iter().any(|old| Arc::ptr_eq(old, t))
        };
        let gained = now.rules.triggers.iter().enumerate().filter(|(_, t)| at_once && !gone && new(t));
        let lost = self.lost_triggers.iter().filter(|(o, _)| !gone && *o == now.obj).map(|(_, t)| (usize::MAX, t));
        let all = here.chain(before).chain(lost).map(|t| (t, false)).chain(gained.map(|t| (t, true)));
        for ((index, trigger), gained) in all {
            // chaos can ensue for a plane that is somewhere else
            let named = matches!(w.event, Happened::Watched(TriggerType::ChaosEnsues))
                && w.cause.under(Key::Affected).any(|t| matches!(t, Thing::Card(s) if s.obj.id == now.obj.id));
            if !wanted(trigger) || !(trigger.works_in(now.zone) || named) || unseen && trigger.zones.is_some() {
                continue;
            }
            let looks_back = trigger.event.looks_back();
            // what arrived during the event does not look back at it, and what left only does that
            // what has left is not what arrived: Grand Nagus Zek, sacrificed by the first player of an effect, sees what
            // the second one sacrifices (seed 97200, game 210)
            let arrived = !gone
                && now.zone == Zone::Battlefield
                && then.is_none()
                && (!w.before.is_empty() || w.newcomers.contains(&now.obj));
            // nor does something in a graveyard notice what died together with it, unless it is about all of that at
            // once. Java: `CardZoneTable.triggerChangesZoneAll` looks at what is there by then, and at how it was.
            let along = now.zone == Zone::Graveyard
                && !matches!(trigger.event, Event::Moves { .. })
                && w.before.iter().any(|s| s.obj.id == now.obj.id);
            if looks_back && (arrived || along) || !looks_back && gone {
                continue;
            }
            // nor does a permanent notice the cards it left a graveyard with
            let left_with = |zones: &[Zone]| {
                zones == [Zone::Graveyard]
                    && now.zone == Zone::Battlefield
                    && w.cause.moves.iter().any(|(.., new)| new.obj == now.obj)
            };
            if matches!(&trigger.event, Event::Moves { from: Some(from), .. } if left_with(from)) {
                continue;
            }
            let source = then.filter(|_| looks_back && !gained).unwrap_or(now);
            // Java looks back at copies of the cards
            let trigger = &if looks_back { Trigger::in_copies(trigger) } else { Arc::clone(trigger) };
            let mut ctx = self.ctx_of(Arc::clone(source));
            ctx.kind = AbilityKind::Triggered;
            // the event itself may ask about its cause
            ctx.cause = Some(Arc::clone(&w.cause));
            // and about what has given it
            ctx.root = trigger.giver.map(|_| Root::Trigger(Arc::clone(trigger)));
            if !self.event_matches(&trigger.event, &w.event, &ctx) {
                continue;
            }
            let Some(cause) = self.cause_for(trigger, w, &ctx) else { continue };
            ctx.x = cause.x.unwrap_or(ctx.x);
            ctx.cause = Some(cause);
            ctx.root = Some(Root::Trigger(Arc::clone(trigger)));
            // triggers that do the same thing share the limit
            let same = source.rules.triggers.iter().position(|t| !t.name.is_empty() && t.name == trigger.name);
            let ability = match same.or(Some(index).filter(|i| *i < source.rules.triggers.len())) {
                Some(i) => AbilityRef::trigger(&source.rules, i),
                None => AbilityRef::lost(trigger),
            };
            let phase = trigger.phases.as_ref().is_none_or(|p| p.contains(&self.phase));
            let used_up = || {
                trigger.per_turn.is_some_and(|n| self.trigger_uses(now.obj, ability) >= n)
                    || trigger.per_game.is_some_and(|n| self.trigger_uses_ever(now.obj, ability) >= n)
            };
            if phase
                && self.all_hold(&trigger.conditions, &ctx)
                && !self.resolved_too_often(trigger, &ctx)
                && !used_up()
            {
                // what happens at once is not a triggered ability, except for mana
                let more = match (trigger.immediate, &w.event) {
                    (true, Happened::TappedForMana { .. } | Happened::ManaAdded { .. }) => {
                        Some(self.trigger_counts(trigger, &ctx, (&w.event, &w.cause), &w.before, moves).1)
                    }
                    (true, _) => Some(0),
                    _ => self.trigger_count(trigger, &ctx, (&w.event, &w.cause), &w.before, moves),
                };
                let Some(more) = more else { continue };
                if let Some(who) = &trigger.controller {
                    let Some(p) = self.defined_players(who, &ctx, &[]).first().copied() else { continue };
                    ctx.you = p;
                }
                // each time counts against a limit, and an ability about to reach it does not trigger again
                let left = trigger.per_turn.map(|n| n.saturating_sub(self.trigger_uses(now.obj, ability)));
                let times = if left.is_some_and(|n| n < 2) { 1 } else { 1 + more };
                noticed(source, trigger);
                // Java: `TriggerHandler.runSingleTrigger`. What does not ask for the battlefield triggers for each
                // card of a merged permanent.
                if let (Event::ZoneChange { from, .. }, Happened::Moved { card, .. }) = (&trigger.event, &w.event)
                    && from.as_deref() != Some(&[Zone::Battlefield])
                {
                    for part in self.other_parts(card.obj) {
                        let cause = ctx.cause.as_deref().cloned().unwrap_or_default();
                        let cause = Cause { card: Some(self.snap(part.id)), moved: Some(part), ..cause };
                        out.push(PendingTrigger {
                            trigger: Arc::clone(trigger),
                            ctx: Ctx { cause: Some(Arc::new(cause)), ..ctx.clone() },
                            ability: Some(ability),
                            ask_first: false,
                        });
                    }
                }
                // Java: `RunChaosEffect` wraps each chaos ability with its activator as the one who decides
                let trigger = if w.cause.flags.contains(&Flag::Asked) && trigger.optional.is_none() {
                    Arc::new(Trigger { optional: Some(Defined::You), ..Trigger::clone(trigger) })
                } else {
                    Arc::clone(trigger)
                };
                for _ in 0..times {
                    out.push(PendingTrigger {
                        trigger: Arc::clone(&trigger),
                        ctx: ctx.clone(),
                        ability: Some(ability),
                        ask_first: false,
                    });
                }
            }
        }
    }

    /// What an ability knows about the event, or `None` if it asks for something else. Only what it is
    /// about counts for it.
    fn cause_for(&self, trigger: &Trigger, w: &Waiting, ctx: &Ctx) -> Option<Arc<Cause>> {
        if let (Event::Did { card: Some(f), .. }, Happened::Did { cards, .. }) = (&trigger.event, &w.event) {
            let amount = cards.iter().filter(|c| self.matches(f, c, ctx)).count() as i32;
            return Some(Arc::new(Cause { amount, ..Cause::clone(&w.cause) }));
        }
        if trigger.tests.is_empty() {
            return Some(Arc::clone(&w.cause));
        }
        self.passes(&trigger.tests, &w.cause, ctx).map(Arc::new)
    }

    fn trigger_uses(&self, source: Obj, ability: AbilityRef) -> u32 {
        if self.is_current(source) {
            return self.uses(source.id, ability);
        }
        let since = self.gone_uses.iter().find(|(o, a, _)| *o == source && *a == ability).map_or(0, |(.., n)| *n);
        let before =
            self.known(source).map_or(0, |s| s.uses.iter().find(|(a, _)| *a == ability).map_or(0, |(_, n)| *n));
        before + since
    }

    fn trigger_uses_ever(&self, source: Obj, ability: AbilityRef) -> u32 {
        let card = self.card(source.id);
        card.uses_ever.iter().find(|(a, _)| *a == ability).map_or(0, |(_, n)| *n)
    }

    /// Whether the effect that has it is over now that it has triggered. Java: the end of
    /// `TriggerHandler.runSingleTriggerInternal`, which has just counted this time.
    fn is_over(&self, t: &PendingTrigger) -> bool {
        let often = |a| self.trigger_uses_ever(t.ctx.source.obj, a);
        t.trigger.once || t.trigger.lasts.is_some_and(|n| t.ability.is_some_and(|a| often(a) >= n))
    }

    /// Counts a use of an ability that has a limit per turn. False if it was used up.
    fn use_trigger(&mut self, t: &PendingTrigger) -> bool {
        let Some(ability) = t.ability else { return true };
        let source = t.ctx.source.obj;
        if t.trigger.per_game.is_some_and(|n| self.trigger_uses_ever(source, ability) >= n) {
            return false;
        }
        let limit = match t.trigger.per_turn {
            Some(limit) => limit,
            None if t.trigger.per_game.or(t.trigger.lasts).is_some() => u32::MAX,
            None => return true,
        };
        if self.trigger_uses(source, ability) >= limit {
            return false;
        }
        if self.is_current(source) {
            self.count_use(source.id, ability);
        } else {
            match self.gone_uses.iter_mut().find(|(o, a, _)| *o == source && *a == ability) {
                Some((.., n)) => *n += 1,
                None => self.gone_uses.push((source, ability, 1)),
            }
        }
        true
    }
}
