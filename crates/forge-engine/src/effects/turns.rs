//! Extra turns and phases, skipped ones, and the end of the game.

use std::sync::Arc;

use forge_cards::ApiType;

use super::effect::End;
use super::{Act, Io, effect_rules};
use crate::decide::Question;
use crate::events::Arrival;
use crate::lasting::Until;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader, phases, simple};
use crate::replace::{Attempt, Layer, Loss, Occasion, Outcome, Replacement, What};
use crate::rules::{Amount, Base, CardRules, Defined, Duration, Event, Filter, Op, Phase, Trigger, Zone};
use crate::state::{Ctx, Game, Step};
use crate::triggers::{Delayed, ExtraTurn, Starts};
use crate::turn::{COMBAT, Stop};

/// Java: `AddTurnEffect`.
#[derive(Debug)]
struct ExtraTurns {
    who: Defined,
    n: Amount,
    /// What triggers in each of them.
    trigger: Option<Arc<Trigger>>,
    /// Without an untap step.
    skips: bool,
}

/// Java: `AddPhaseEffect`.
#[derive(Debug)]
struct ExtraPhases {
    /// The current phase if there is none.
    after: Option<Phase>,
    phases: Vec<Phase>,
    /// What triggers in them.
    trigger: Option<Arc<Trigger>>,
    /// How often all of them.
    n: Amount,
    /// Only before the first main phase after combat has ended.
    in_time: bool,
}

/// Java: `SkipTurnEffect` and `SkipPhaseEffect`. The effect does it when the time comes.
#[derive(Debug)]
struct Skip {
    rules: Arc<CardRules>,
    who: Defined,
    /// How many turns. Not used for phases.
    n: Amount,
    duration: Duration,
    /// Not before their next upkeep.
    later: bool,
}

/// One of the turns to skip is skipped.
#[derive(Debug)]
struct CountSkipped;

/// Java: `GameWinEffect` and `GameLossEffect`.
#[derive(Debug)]
struct Over {
    who: Defined,
    wins: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let one = |key: &str| -> Lowered<Phase> {
        match phases(r.need(key)?)?[..] {
            [phase] => Ok(phase),
            _ => Err(format!("value {api} {key}")),
        }
    };
    let skip = |on: Occasion, act: Option<Op>, n: Amount, duration: Duration| -> Lowered<Arc<dyn Act>> {
        let mut rules = effect_rules(format!("{}'s Effect", l.face.name));
        rules.colors = l.face.colors;
        rules.replacements.push(Arc::new(Replacement {
            layer: Layer::Control,
            zones: Some(vec![Zone::Command]),
            outcome: if act.is_some() { Outcome::Replaced } else { Outcome::Skipped },
            effect: act.map(simple),
            ..Replacement::new(on, "Skip it.".to_owned())
        }));
        let later = r.get("Start").is_some();
        Ok(Arc::new(Skip { rules: Arc::new(rules), who: aim.who("You")?, n, duration, later }))
    };
    let act: Arc<dyn Act> = match api {
        ApiType::AddTurn => {
            r.get("ShowMessage");
            let trigger = match (r.get("ExtraTurnDelayedTrigger"), r.get("ExtraTurnDelayedTriggerExecute")) {
                (None, None) => None,
                (Some(trigger), Some(effect)) => Some(Arc::new(l.turn_trigger(trigger, effect)?)),
                _ => return Err("param AddTurn ExtraTurnDelayedTrigger".to_owned()),
            };
            let skips = r.flag("SkipUntap")?;
            Arc::new(ExtraTurns { who: aim.who("You")?, n: l.amount(r.need("NumTurns")?)?, trigger, skips })
        }
        ApiType::AddPhase => {
            aim.mark();
            let mut list = match r.need("ExtraPhase")? {
                "Beginning" => vec![Phase::Untap, Phase::Upkeep, Phase::Draw],
                "Combat" => COMBAT.to_vec(),
                _ => vec![one("ExtraPhase")?],
            };
            if r.get("FollowedBy").is_some() {
                list.push(one("FollowedBy")?);
            }
            let after = r.get("AfterPhase").map(|_| one("AfterPhase")).transpose()?;
            let trigger = match (r.get("ExtraPhaseDelayedTrigger"), r.get("ExtraPhaseDelayedTriggerExecute")) {
                (None, None) => None,
                (Some(trigger), Some(effect)) => Some(Arc::new(l.turn_trigger(trigger, effect)?)),
                _ => return Err("param AddPhase ExtraPhaseDelayedTrigger".to_owned()),
            };
            let n = l.amount(r.get("NumPhases").unwrap_or("1"))?;
            let in_time = r.flag("BeforeFirstPostCombatMainEnd")?;
            Arc::new(ExtraPhases { after, phases: list, trigger, n, in_time })
        }
        ApiType::SkipTurn => {
            let on = Occasion::TurnBegins { player: Some(l.filter("You")?), extra: None };
            let n = l.amount(r.need("NumTurns")?)?;
            skip(on, Some(Op::Act(Arc::new(CountSkipped))), n, Duration::Permanent)?
        }
        ApiType::SkipPhase => {
            let key = if r.get("Phase").is_some() { "Phase" } else { "Step" };
            let on = Occasion::PhaseBegins { player: Some(l.filter("You")?), phases: phases(r.need(key)?)? };
            let end = Op::Act(Arc::new(End) as Arc<dyn Act>);
            match r.get("Duration") {
                None => skip(on, Some(end), Amount::Fixed(0), Duration::Permanent)?,
                Some("NextThisTurn") => skip(on, Some(end), Amount::Fixed(0), Duration::EndOfTurn)?,
                // it begins in that turn, and so lasts until its end
                Some("UntilTheEndOfTargetedNextTurn") if r.get("Start").is_some() => {
                    skip(on, None, Amount::Fixed(0), Duration::EndOfTurn)?
                }
                Some(_) => skip(on, None, Amount::Fixed(0), l.duration(r)?)?,
            }
        }
        ApiType::EndTurn => {
            aim.mark();
            let who = if aim.targets { Some(Defined::Targets) } else { None };
            let who = r.get("Defined").map(|d| l.defined_with(d, aim.targets)).transpose()?.or(who);
            Arc::new(EndTurn { who, optional: r.flag("Optional")? })
        }
        ApiType::EndCombatPhase => {
            aim.mark();
            Arc::new(EndCombat { optional: r.get("Optional").is_some() })
        }
        ApiType::WinsGame => Arc::new(Over { who: aim.who("You")?, wins: true }),
        ApiType::LosesGame => Arc::new(Over { who: aim.who("You")?, wins: false }),
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(act)))
}

impl Act for ExtraTurns {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.n, ctx, steps);
        for p in g.defined_players(&self.who, ctx, steps) {
            for _ in 0..n {
                // the turn that would have come next waits below all extra ones
                if g.extra_turns.is_empty() {
                    let player = g.next_player(g.active);
                    g.extra_turns.push(ExtraTurn { player, triggers: Vec::new(), skips_untap: false });
                }
                let triggers = self.trigger.iter().map(|trigger| {
                    let from = Ctx { targets: Vec::new(), attempt: None, before_event: false, ..ctx.clone() };
                    let (trigger, number) = (Arc::clone(trigger), g.tick());
                    Delayed { trigger, from, this_turn: true, starts: Starts::NextTurn, number }
                });
                let triggers = triggers.collect();
                g.extra_turns.push(ExtraTurn { player: p, triggers, skips_untap: self.skips });
            }
        }
        Ok(())
    }
}

/// Java: `EndTurnEffect`.
#[derive(Debug)]
struct EndTurn {
    /// Who is asked, if it is optional.
    who: Option<Defined>,
    optional: bool,
}

/// Java: `EndCombatPhaseEffect`.
#[derive(Debug)]
struct EndCombat {
    optional: bool,
}

impl Act for EndCombat {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let question = || Question::May("end the combat phase".to_owned());
        // Java begins a combat with its first step, before anything attacks
        let combat = g.combat.is_some() || g.phase == Phase::BeginCombat;
        if !combat || self.optional && !g.ask_yes(io, ctx.you, question(), Some(ctx.source.obj.id))? {
            return Ok(());
        }
        g.exile_stack(io, ctx)?;
        g.state_actions(io)?;
        g.end(|u| *u == Until::EndOfCombat);
        if g.combat.take().is_some() {
            g.combats_over += 1;
        }
        g.state_actions(io)?;
        g.combat_over = true;
        Ok(())
    }
}

impl Act for EndTurn {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let who = self.who.as_ref().and_then(|d| g.defined_players(d, ctx, steps).first().copied()).unwrap_or(ctx.you);
        let question = || Question::May("End the turn".to_owned());
        if self.optional && !g.ask_yes(io, who, question(), Some(ctx.source.obj.id))? {
            return Ok(());
        }
        g.exile_stack(io, ctx)?;
        g.end(|u| *u == Until::EndOfCombat);
        g.combats_over += i32::from(g.combat.take().is_some());
        g.state_actions(io)?;
        g.turn_over = true;
        Ok(())
    }
}

impl Game {
    /// Everything on the stack is exiled, with the spell or ability that does this, and nothing triggers.
    fn exile_stack(&mut self, io: Io<'_, '_>, ctx: &Ctx) -> Result<(), Stop> {
        let g = self;
        g.waiting.clear();
        // everything on the stack, with the spell that does this
        let mut spells: Vec<_> = std::mem::take(&mut g.stack).into_iter().filter_map(|s| s.spell).collect();
        let this = ctx.source.obj;
        if g.is_current(this) && g.card(this.id).zone == Zone::Stack {
            spells.push(this.id);
        }
        for id in spells {
            g.leave_stack(io, id, Zone::Exile, true, &Arrival::default())?;
        }
        g.pending.clear();
        Ok(())
    }
}

impl Act for ExtraPhases {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        // Java: `PhaseHandler.beforeFirstPostCombatMainEnd`
        if self.in_time && g.mains > if g.phase == Phase::Main2 { 2 } else { 1 } {
            return Ok(());
        }
        let from = self.after.unwrap_or(g.phase);
        let last = self.phases.len() - 1;
        for _ in 0..g.amount(&self.n, ctx, steps) {
            for (i, phase) in self.phases.iter().enumerate() {
                let (next, triggers) = if i < last {
                    (self.phases[i + 1], Vec::new())
                } else {
                    // whatever was already added after that phase now comes after these
                    let added = g.extra_phases.iter().rposition(|(after, ..)| *after == from);
                    let added = added.map(|i| g.extra_phases.remove(i));
                    added.map_or_else(|| (g.after(from), Vec::new()), |(_, next, triggers)| (next, triggers))
                };
                g.extra_phases.push((*phase, next, triggers));
            }
            let triggers = self.trigger.iter().map(|trigger| {
                let from = Ctx { targets: Vec::new(), attempt: None, before_event: false, ..ctx.clone() };
                let (trigger, number) = (Arc::clone(trigger), g.tick());
                Delayed { trigger, from, this_turn: true, starts: Starts::Now, number }
            });
            let triggers = triggers.collect();
            g.extra_phases.push((from, self.phases[0], triggers));
        }
        Ok(())
    }
}

impl Act for Skip {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(until) = g.until(self.duration, ctx) else { return Ok(()) };
        let n = g.amount(&self.n, ctx, steps);
        let source = g.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        for p in g.defined_players(&self.who, ctx, steps) {
            if self.later {
                let (rules, duration) = (Arc::clone(&self.rules), self.duration);
                let then = Skip { rules, who: Defined::You, n: Amount::Fixed(n), duration, later: false };
                let phases = vec![Phase::Upkeep];
                let event = Event::Phase {
                    phases,
                    player: Filter(vec![crate::lower::alternative(Base::You)]),
                    second_main: false,
                    first_ever: false,
                };
                let trigger = Trigger::new(event, simple(Op::Act(Arc::new(then))), String::new());
                let trigger = Arc::new(Trigger { immediate: true, ..trigger });
                let from = Ctx { you: p, targets: Vec::new(), attempt: None, before_event: false, ..ctx.clone() };
                let number = g.tick();
                g.delayed.push(Delayed { trigger, from, this_turn: false, starts: Starts::Now, number });
                continue;
            }
            let id = g.add_effect(Arc::clone(&self.rules), p, &source, until.clone());
            g.card_mut(id).chosen.number = Some(n);
        }
        Ok(())
    }
}

impl Act for CountSkipped {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let effect = ctx.source.obj.id;
        let left = g.card(effect).chosen.number.unwrap_or(0) - 1;
        g.card_mut(effect).chosen.number = Some(left);
        if left == 0 {
            g.end_effect(effect);
        }
        Ok(())
    }
}

impl Act for Over {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.who, ctx, steps) {
            if self.wins {
                if g.winner.is_none() && g.replace(io, &mut Attempt::about_player(p, What::WinGame))?.is_none() {
                    g.note(Kind::Game, |s| s.player(p).verb("wins").t(" the game"));
                    g.winner = Some(Some(p));
                    // Java: `GameAction.checkGameOverCondition`: all the others lose, and nothing can stop that
                    let others: Vec<_> = g.alive().into_iter().filter(|q| *q != p).collect();
                    others.into_iter().for_each(|q| g.player_mut(q).lost = true);
                    g.remove_losers(io)?;
                }
            } else {
                g.lose_game(io, p, Loss::Effect)?;
            }
        }
        g.check_over(io)?;
        Ok(())
    }
}
