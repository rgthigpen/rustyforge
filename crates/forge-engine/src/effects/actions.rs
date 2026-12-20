//! Keyword actions: connive, clash, endure.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType, TriggerType};

use super::{Act, Io};
use crate::chars::mana_value;
use crate::decide::{Choice, Question, Wanted};
use crate::lasting::Until;
use crate::layers::What;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::replace::Doing;
use crate::rules::{Amount, CardRules, CounterKind, Defined, Duration, Effect, Op};
use crate::state::{CardId, Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;
use crate::watched::Flag;

/// Java: `RecruitEffect`.
#[derive(Debug)]
struct Recruit {
    soldier: Arc<CardRules>,
    who: Defined,
}

/// Java: `ConniveEffect`.
#[derive(Debug)]
struct Connive {
    who: Defined,
    amount: Amount,
}

/// Java: `EndureEffect`.
#[derive(Debug)]
struct Endure {
    who: Defined,
    amount: Amount,
    spirit: Arc<CardRules>,
}

/// Java: `ClashEffect`.
#[derive(Debug)]
struct Clash {
    with: Option<Defined>,
    won: Option<Arc<Effect>>,
    otherwise: Option<Arc<Effect>>,
    remember: bool,
}

/// Java: `RemoveFromCombatEffect`.
#[derive(Debug)]
struct Withdraw {
    who: Defined,
    /// What only this blocks is no longer blocked.
    unblocks: Option<Defined>,
    remember: bool,
}

/// Java: `GoadEffect`.
#[derive(Debug)]
struct Goad {
    who: Defined,
    duration: Duration,
    stop: bool,
    remember: bool,
}

/// Java: `DetainEffect`.
#[derive(Debug)]
struct Detain(Defined);

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let nested = |key: &str| r.get(key).map(|name| l.nested(name)).transpose();
    let op: Arc<dyn Act> = match api {
        ApiType::Recruit => {
            Arc::new(Recruit { soldier: l.token("w_1_1_human_soldier")?, who: aim.targets_first("You")? })
        }
        ApiType::Connive => {
            Arc::new(Connive { who: aim.who("Self")?, amount: l.amount(r.get("ConniveNum").unwrap_or("1"))? })
        }
        ApiType::RemoveFromCombat => {
            let unblocks =
                r.get("UnblockCreaturesBlockedOnlyBy").map(|d| l.defined_with(d, aim.targets)).transpose()?;
            Arc::new(Withdraw { who: aim.who("Self")?, unblocks, remember: r.flag("RememberRemovedFromCombat")? })
        }
        ApiType::Goad => Arc::new(Goad {
            duration: if r.peek("Duration").is_some() { l.duration(r)? } else { Duration::YourNextTurn },
            // Java: `GoadEffect` asks for `Defined$` first
            who: aim.defined_first("Self")?,
            stop: r.flag("NoLonger")?,
            remember: r.flag("RememberGoaded")?,
        }),
        ApiType::Detain => Arc::new(Detain(aim.who("Self")?)),
        ApiType::Endure => Arc::new(Endure {
            who: aim.who("Self")?,
            amount: l.amount(r.get("Num").unwrap_or("1"))?,
            spirit: l.token("w_x_x_spirit")?,
        }),
        ApiType::Clash => {
            aim.mark();
            Arc::new(Clash {
                with: r.get("Defined").map(|d| l.defined_with(d, aim.targets)).transpose()?,
                won: nested("WinSubAbility")?,
                otherwise: nested("OtherwiseSubAbility")?,
                remember: r.flag("RememberClasher")?,
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Act for Recruit {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            g.draw(io, p, 1)?;
            g.moves_event();
            g.collect_triggers(false);
            let choices: Vec<_> = g.player(p).hand.iter().copied().map(Choice::Card).collect();
            if choices.is_empty() || g.cant_discard(p, ctx.you) {
                continue;
            }
            let gone = g.ask_cards(io, p, Question::Discard, Some(ctx.source.obj.id), choices, 1, 1)?;
            let spell = gone.iter().any(|id| !g.card(*id).rules.is(CoreType::Land));
            g.discard_by(io, &gone, Some(ctx.you))?;
            g.moves_event();
            if spell {
                g.enter_tokens(io, &self.soldier, p, 1)?;
                g.moves_event();
            }
        }
        Ok(())
    }
}

impl Act for Connive {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj.id;
        let n = g.amount(&self.amount, ctx, steps).max(0);
        // Java goes by who controlled them last, even if they are gone
        let all: Vec<_> = g.as_they_were(&self.who, ctx, steps).into_iter().map(|s| (s.controller, s.obj)).collect();
        for p in g.in_turn_order(g.alive(), Some(g.active)) {
            let mut left: Vec<_> = all.iter().filter(|(c, _)| *c == p).map(|(_, o)| Target::Card(*o)).collect();
            while !left.is_empty() {
                // Java: `ConniveEffect` asks nobody if there is only one
                let chosen =
                    if let [one] = left[..] { one } else { g.choose_objects(io, p, source, &left, (1, 1))?[0] };
                let Target::Card(o) = chosen else { break };
                left.retain(|t| *t != Target::Card(o));
                if g.does(io, Target::Card(o), Doing::Connive, 1)?.is_none() {
                    continue;
                }
                g.draw(io, p, n)?;
                g.moves_event();
                g.collect_triggers(false);
                let hand = g.player(p).hand.clone();
                if !hand.is_empty() && !g.cant_discard(p, ctx.you) {
                    let n = usize::try_from(n).unwrap_or(0).min(hand.len());
                    let choices = hand.into_iter().map(Choice::Card).collect();
                    let gone = g.ask_cards(io, p, Question::Discard, Some(source), choices, n, n)?;
                    let gone = g.in_graveyard_order(io, &gone);
                    let land = |id: &CardId| g.card(*id).rules.is(CoreType::Land);
                    let spells = gone.iter().filter(|id| !land(id)).count() as i32;
                    let still_there = g.on_battlefield(o);
                    g.discard_by(io, &gone, Some(ctx.you))?;
                    if still_there && g.on_battlefield(o) {
                        g.add_counters(io, p, o.id, &CounterKind::P1P1, spells)?;
                    }
                    g.moves_event();
                }
                if let Some(snap) = g.known(o) {
                    g.card_event(TriggerType::Connives, snap, None);
                }
            }
        }
        Ok(())
    }
}

impl Act for Endure {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.amount, ctx, steps);
        if n < 1 {
            return Ok(());
        }
        let (mut puts, mut spirits) = (Vec::new(), Vec::new());
        for s in g.as_they_were(&self.who, ctx, steps) {
            let p = s.controller;
            let question = Question::May(format!("Put {n} +1/+1 counters on {}", s.rules.name));
            if g.on_battlefield(s.obj) && g.ask_yes(io, p, question, Some(ctx.source.obj.id))? {
                puts.push((s.obj.id, p));
            } else {
                spirits.push(p);
            }
        }
        for (id, p) in puts {
            g.add_counters(io, p, id, &CounterKind::P1P1, n)?;
        }
        let mut spirit = CardRules::clone(&self.spirit);
        (spirit.power, spirit.toughness) = (n, n);
        let spirit = Arc::new(spirit);
        for p in spirits {
            g.enter_tokens(io, &spirit, p, 1)?;
        }
        g.moves_event();
        Ok(())
    }
}

impl Act for Clash {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        // Java asks the controller of the card, not of the ability
        let you = g.known(ctx.source.obj).map_or(ctx.you, |s| s.controller);
        let other = match &self.with {
            Some(d) => g.defined_players(d, ctx, steps).first().copied(),
            None => {
                let open: Vec<_> = g.opponents(you).into_iter().map(Target::Player).collect();
                match g.choose_objects(io, ctx.you, ctx.source.obj.id, &open, (1, 1))?.first() {
                    Some(Target::Player(p)) => Some(*p),
                    _ => None,
                }
            }
        };
        let Some(other) = other else { return Ok(()) };
        if self.remember {
            g.remember(ctx, [Target::Player(other)]);
        }
        let top = |g: &Game, p: PlayerId| g.player(p).library.first().copied();
        let tops = [(you, top(g, you)), (other, top(g, other))];
        let cost = |g: &Game, id: Option<CardId>| id.map_or(-1, |id| mana_value(&g.snap(id)));
        let (mine, theirs) = (cost(g, tops[0].1), cost(g, tops[1].1));
        let winner = match mine.cmp(&theirs) {
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(you),
            std::cmp::Ordering::Less => Some(other),
        };
        for (p, id) in tops {
            let Some(id) = id else { continue };
            g.note(Kind::Other, |s| s.player(p).verb("reveals").t(" ").real(id));
            g.reveal_cards(&[id]);
            let choices = vec![Choice::Text("top".to_owned()), Choice::Text("bottom".to_owned())];
            let bottom = g.ask(io, p, Question::Choose(Wanted::Either), Some(id), choices, 1, 1)? == [1];
            if bottom {
                let library = &mut g.player_mut(p).library;
                library.retain(|c| *c != id);
                library.push(id);
            }
        }
        let then = if winner == Some(you) { &self.won } else { &self.otherwise };
        if let Some(effect) = then {
            g.run_nested(io, effect, ctx, steps)?;
        }
        for p in [you, other] {
            g.player_event(TriggerType::Clashed, p, 0, (winner == Some(p)).then_some(Flag::Won));
        }
        Ok(())
    }
}

impl Act for Withdraw {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.who, ctx, steps) {
            if !g.on_battlefield(o) {
                continue;
            }
            if let Some(d) = &self.unblocks
                && let Some(blocker) = g.defined_cards(d, ctx, steps).first()
            {
                g.unblock_only_by(*blocker);
            }
            let Some(combat) = &mut g.combat else { return Ok(()) };
            combat.withdraw(o);
            if self.remember {
                g.remember(ctx, [Target::Card(o)]);
            }
        }
        Ok(())
    }
}

impl Act for Goad {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.who, ctx, steps) {
            if !g.on_battlefield(o) {
                continue;
            }
            if self.stop {
                for l in g.lasting.iter_mut().filter(|l| l.what.iter().any(|w| matches!(w, What::Goad(_)))) {
                    l.affected.retain(|a| *a != o);
                }
                continue;
            }
            g.note(Kind::Other, |s| s.player(ctx.you).verb("goads").t(" ").card(o.id));
            let host = ctx.source.obj;
            let until = match self.duration {
                // Java does not ask whether it can begin: Vislor Turlough is another player's by now
                Duration::WhileControlled => {
                    Some(vec![Until::Leaves(host), Until::PhasesOut(host), Until::ControlOf(host)])
                }
                duration => g.until(duration, ctx),
            };
            let Some(until) = until else { continue };
            g.alter(vec![o], vec![What::Goad(ctx.you)], until);
            if self.remember {
                g.remember(ctx, [Target::Card(o)]);
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Act for Detain {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.0, ctx, steps).into_iter().filter(|o| g.on_battlefield(*o)).collect::<Vec<_>>() {
            g.card_mut(o.id).detained.push(ctx.you);
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}
