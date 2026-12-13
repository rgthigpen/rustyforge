//! Effects that decide which other effects happen, and how often.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question, Wanted};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Condition, Defined, Effect, Filter, Op, Zone};
use crate::state::{Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;

/// Java: `BranchEffect`.
#[derive(Debug)]
struct Branch {
    condition: Condition,
    yes: Option<Arc<Effect>>,
    no: Option<Arc<Effect>>,
}

/// Java: `RepeatEachEffect`.
#[derive(Debug)]
struct RepeatEach {
    cards: Option<Defined>,
    players: Option<Defined>,
    targets: bool,
    effect: Arc<Effect>,
    starting_with: Option<Defined>,
    /// Forget everything first, or only before going through the players.
    forget: bool,
    forget_before_players: bool,
    together: Together,
    optional: Option<String>,
}

/// What the repeated effects do at the same time.
#[derive(Clone, Copy, Debug, Default)]
struct Together {
    moves: bool,
    damage: bool,
}

/// Java: `RepeatEffect`.
#[derive(Debug)]
struct Repeat {
    effect: Arc<Effect>,
    most: Option<Amount>,
    present: Option<(Defined, Filter, crate::rules::Cmp, Amount)>,
    condition: Option<Condition>,
    optional: Option<Defined>,
}

/// Java: `ChooseGenericEffect`.
#[derive(Debug)]
struct Generic {
    who: Defined,
    choices: Vec<(Arc<Effect>, String)>,
    fallback: Option<Arc<Effect>>,
    amount: Amount,
    remember_chooser: bool,
    together: Together,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let nested = |key: &str| r.get(key).map(|name| l.nested(name)).transpose();
    let op: Arc<dyn Act> = match api {
        ApiType::Branch => {
            aim.mark();
            let (cmp, to) = l.compare(r.get("BranchConditionSVarCompare").unwrap_or("GE1"))?;
            let condition = Condition { value: l.amount(r.need("BranchConditionSVar")?)?, cmp, to };
            Arc::new(Branch { condition, yes: nested("TrueSubAbility")?, no: nested("FalseSubAbility")? })
        }
        ApiType::RepeatEach => {
            aim.mark();
            let cards = match (r.get("RepeatCards"), r.get("DefinedCards")) {
                (Some(f), _) => {
                    let zones = r.get("Zone").unwrap_or("Battlefield").split(',').map(crate::lower::zone);
                    let filter = l.filter(f)?;
                    let from = zones.map(|z| Ok(Defined::Cards(z?, filter.clone())));
                    Some(Defined::Several(from.collect::<Lowered<_>>()?))
                }
                (None, Some(d)) => Some(l.defined_with(d, aim.targets)?),
                (None, None) => None,
            };
            let players = match r.get("RepeatPlayers") {
                Some(d) => Some(l.defined_with(d, aim.targets)?),
                None => None,
            };
            let targets = r.flag("RepeatTargeted")?;
            if cards.is_none() && players.is_none() && !targets {
                return Err("value RepeatEach of something else".to_owned());
            }
            let optional = r.flag("RepeatOptionalForEachPlayer")?;
            let message = r.get("RepeatOptionalMessage").unwrap_or_default().to_owned();
            Arc::new(RepeatEach {
                cards,
                players,
                targets,
                effect: l.nested(r.need("RepeatSubAbility")?)?,
                starting_with: r.get("StartingWith").map(|d| l.defined(d)).transpose()?,
                forget: r.flag("ClearRemembered")?,
                forget_before_players: r.flag("ClearRememberedBeforeLoop")?,
                together: together(r)?,
                optional: optional.then_some(message),
            })
        }
        ApiType::Repeat => {
            aim.mark();
            let present = match r.get("RepeatPresent") {
                Some(f) => {
                    let filter = l.filter(f)?;
                    let of = match r.get("RepeatDefined") {
                        Some(d) => l.defined_with(d, aim.targets)?,
                        None => Defined::Cards(Zone::Battlefield, filter.clone()),
                    };
                    let (cmp, n) = l.compare(r.get("RepeatCompare").unwrap_or("GE1"))?;
                    Some((of, filter, cmp, n))
                }
                None => None,
            };
            let condition = match r.get("RepeatCheckSVar") {
                Some(value) => {
                    let (cmp, to) = l.compare(r.get("RepeatSVarCompare").unwrap_or("GE1"))?;
                    Some(Condition { value: l.amount(value)?, cmp, to })
                }
                None => None,
            };
            let decider = l.defined(r.get("RepeatOptionalDecider").unwrap_or("You"))?;
            Arc::new(Repeat {
                effect: l.nested(r.need("RepeatSubAbility")?)?,
                most: r.get("MaxRepeat").map(|n| l.amount(n)).transpose()?,
                present,
                condition,
                optional: r.flag("RepeatOptional")?.then_some(decider),
            })
        }
        ApiType::GenericChoice => {
            r.get("ShowChoice");
            let who = match r.get("Defined") {
                Some(d) => {
                    aim.mark();
                    l.defined_with(d, aim.targets)?
                }
                None => aim.who("You")?,
            };
            let choices = r.need("Choices")?.split(',').map(|name| {
                let effect = l.nested(name)?;
                Ok((effect, l.description(name)))
            });
            Arc::new(Generic {
                who,
                choices: choices.collect::<Lowered<_>>()?,
                fallback: nested("FallbackAbility")?,
                amount: l.amount(r.get("ChoiceAmount").unwrap_or("1"))?,
                remember_chooser: r.flag("TempRemember")? || r.get("TempRemember") == Some("Chooser"),
                together: together(r)?,
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

fn together(r: &Reader<'_>) -> Lowered<Together> {
    Ok(Together { moves: r.flag("ChangeZoneTable")?, damage: r.flag("DamageMap")? })
}

impl Game {
    /// Does something during which cards move and damage is dealt as if all at once.
    fn together(&mut self, how: Together, what: impl FnOnce(&mut Self) -> Result<(), Stop>) -> Result<(), Stop> {
        self.holding_moves += u32::from(how.moves);
        let outer = if how.damage { self.held_damage.replace(Vec::new()) } else { None };
        let out = what(self);
        self.holding_moves -= u32::from(how.moves);
        if how.damage {
            let held = std::mem::replace(&mut self.held_damage, outer).unwrap_or_default();
            self.deal_damage(&held, false);
        }
        out
    }

    /// Goes through players starting with the active player, or with someone else.
    pub(crate) fn in_turn_order(&self, mut players: Vec<PlayerId>, first: Option<PlayerId>) -> Vec<PlayerId> {
        let n = self.players.len();
        let first = usize::from(first.unwrap_or(self.active).0);
        players.sort_by_key(|p| (usize::from(p.0) + n - first) % n);
        players
    }

    /// Runs an effect while the source remembers one player and no other.
    pub(crate) fn run_for(
        &mut self,
        io: Io<'_, '_>,
        effect: &Arc<Effect>,
        p: PlayerId,
        ctx: &mut Ctx,
        steps: &[Step],
    ) -> Result<(), Stop> {
        let others: Vec<_> = self.memory(ctx).into_iter().filter(|t| matches!(t, Target::Player(_))).collect();
        others.iter().for_each(|t| self.forget(ctx, *t));
        self.remember(ctx, [Target::Player(p)]);
        self.run_nested(io, effect, ctx, steps)?;
        self.forget(ctx, Target::Player(p));
        self.remember(ctx, others);
        Ok(())
    }
}

impl Act for Branch {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let holds = g.all_hold_in(std::slice::from_ref(&self.condition), ctx, steps);
        match if holds { &self.yes } else { &self.no } {
            Some(effect) => g.run_nested(io, effect, ctx, steps),
            None => Ok(()),
        }
    }
}

impl Act for RepeatEach {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let cards = self.cards.as_ref().map(|d| g.defined(d, ctx, steps)).unwrap_or_default();
        if self.forget {
            g.forget_all(ctx);
        }
        g.together(self.together, |g| {
            let targets = if self.targets { g.defined(&Defined::Targets, ctx, steps) } else { Vec::new() };
            let cards = cards.into_iter().filter(|t| matches!(t, Target::Card(_)));
            for t in cards.chain(targets) {
                g.remember(ctx, [t]);
                g.run_nested(io, &self.effect, ctx, steps)?;
                g.forget(ctx, t);
            }
            let Some(players) = &self.players else { return Ok(()) };
            if self.forget_before_players {
                g.forget_all(ctx);
            }
            let first = self.starting_with.as_ref().and_then(|d| g.defined_players(d, ctx, steps).first().copied());
            for p in g.in_turn_order(g.defined_players(players, ctx, steps), first) {
                if let Some(message) = &self.optional
                    && !g.ask_yes(io, p, Question::May(message.clone()), Some(ctx.source.obj.id))?
                {
                    continue;
                }
                g.run_for(io, &self.effect, p, ctx, steps)?;
            }
            Ok(())
        })
    }
}

impl Act for Repeat {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let most = self.most.as_ref().map(|n| g.amount(n, ctx, steps));
        if most == Some(0) {
            return Ok(());
        }
        let mut times = 0;
        loop {
            g.run_nested(io, &self.effect, ctx, steps)?;
            times += 1;
            if most.is_some_and(|n| n <= times) {
                return Ok(());
            }
            if times > 2000 {
                return Err(Stop::Endless);
            }
            if let Some((of, filter, cmp, n)) = &self.present {
                let found = g.defined(of, ctx, steps).into_iter().filter(|t| g.target_matches(filter, *t, ctx)).count();
                if !cmp.test(found as i32, g.amount(n, ctx, steps)) {
                    return Ok(());
                }
            }
            if let Some(c) = &self.condition
                && !g.all_hold_in(std::slice::from_ref(c), ctx, steps)
            {
                return Ok(());
            }
            if let Some(decider) = &self.optional {
                let Some(&p) = g.defined_players(decider, ctx, steps).first() else { return Ok(()) };
                if !g.ask_yes(io, p, Question::May("Repeat this".to_owned()), Some(ctx.source.obj.id))? {
                    return Ok(());
                }
            }
        }
    }
}

impl Act for Generic {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = usize::try_from(g.amount(&self.amount, ctx, steps)).unwrap_or(0);
        let source = Some(ctx.source.obj.id);
        g.together(self.together, |g| {
            for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
                // what nobody could pay for cannot be chosen
                let open: Vec<_> = self
                    .choices
                    .iter()
                    .filter(|(e, _)| e.unless.as_ref().is_none_or(|u| g.can_pay(&u.cost, ctx.x, p, ctx)))
                    .collect();
                let n = n.min(open.len());
                let choices = open.iter().map(|(_, text)| Choice::Mode(text.clone())).collect();
                let picked = g.ask(io, p, Question::Choose(Wanted::Ability), source, choices, n, n)?;
                let effects: Vec<_> = picked.into_iter().map(|i| &open[i].0).collect();
                let effects = if effects.is_empty() { self.fallback.iter().collect() } else { effects };
                for effect in effects {
                    if self.remember_chooser {
                        g.run_for(io, effect, p, ctx, steps)?;
                    } else {
                        g.run_nested(io, effect, ctx, steps)?;
                    }
                }
            }
            Ok(())
        })
    }
}
