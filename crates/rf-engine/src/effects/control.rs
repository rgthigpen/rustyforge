//! Effects that decide which other effects happen, and how often.

use std::sync::Arc;

use rf_cards::ability::SVar;
use rf_cards::{ApiType, CoreType, TriggerType};

use super::{Act, Io};
use crate::cost::{Bill, Of};
use crate::decide::{Choice, Question, Wanted};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Condition, Defined, Effect, Filter, Op, Zone};
use crate::state::{CardId, Cause, Ctx, Game, PlayerId, StackItem, Step, Target, Voting};
use crate::turn::Stop;
use crate::watched::Spell;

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
    /// Each card is imprinted instead of remembered.
    imprint: bool,
    /// Who decides in which order.
    order: Option<Defined>,
    /// Spells and abilities on the stack.
    spells: Option<crate::watched::SpellFilter>,
    /// Once for each card type that one of these has.
    types: Option<Typed>,
    /// Asked before anything happens.
    ask_first: Option<String>,
    /// The effect knows how many votes each of them got.
    votes: bool,
    /// For each player it waits until that player's next turn begins.
    next_turn: bool,
}

/// Whose card types something is done for.
#[derive(Debug)]
enum Typed {
    These(Defined),
    CastThisTurn(Filter),
}

/// What the repeated effects do at the same time.
#[derive(Clone, Copy, Debug, Default)]
struct Together {
    moves: bool,
    damage: bool,
    /// Java: `LoseLifeMap`, which makes what is paid one event at the end.
    life: bool,
}

/// Java: `AssignGroupEffect`.
#[derive(Debug)]
struct AssignGroup {
    who: Defined,
    chooser: Defined,
    choices: Vec<(Arc<Effect>, String)>,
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
    /// Only the one who chooses knows what. Only for the log.
    secret: bool,
    /// It is a guess, which some cards count.
    guess: bool,
    who: Defined,
    /// What each does and says, and when it can be chosen.
    choices: Vec<(Arc<Effect>, String, Vec<Condition>)>,
    fallback: Option<Arc<Effect>>,
    amount: Amount,
    /// Some players choose more than once.
    villainous: bool,
    remember_chooser: bool,
    /// Nobody chooses.
    at_random: bool,
    /// What was chosen at random gets its targets as it is chosen. Java: `AtRandom$ Urza`.
    urza: bool,
    /// Only so many of them can be chosen, which is up to chance.
    offered: Option<Amount>,
    /// The source keeps what was chosen, for abilities that only it has then.
    sets_mode: bool,
    together: Together,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let nested = |key: &str| r.get(key).map(|name| l.nested(name)).transpose();
    let op: Arc<dyn Act> = match api {
        ApiType::Branch => {
            aim.mark();
            // Java does not look at that
            r.get("Defined");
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
                    let from = zones.map(|z| Ok(Defined::Valid(z?, filter.clone())));
                    Some(Defined::All(from.collect::<Lowered<_>>()?))
                }
                (None, Some(d)) => {
                    // Java only looks at it together with `RepeatCards$`
                    r.get("Zone");
                    Some(l.defined_with(d, aim.targets)?)
                }
                (None, None) => None,
            };
            let players = match r.get("RepeatPlayers") {
                Some(d) => Some(l.defined_with(d, aim.targets)?),
                None => None,
            };
            let targets = r.get("RepeatTargeted").is_some();
            let spells = r.get("RepeatSpellAbilities").map(|f| l.spell_filter(f)).transpose()?;
            let types = match r.get("RepeatTypesFrom") {
                None => None,
                Some(d) => Some(match d.strip_prefix("ThisTurnCast_") {
                    Some(f) => Typed::CastThisTurn(l.filter(f)?),
                    None => Typed::These(l.defined_with(d, aim.targets)?),
                }),
            };
            if cards.is_none() && players.is_none() && !targets && spells.is_none() && types.is_none() {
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
                imprint: r.flag("UseImprinted")?,
                order: match r.get("ChooseOrder") {
                    None => None,
                    Some("True") => Some(Defined::You),
                    Some(d) => Some(l.defined_with(d, aim.targets)?),
                },
                spells,
                types,
                votes: r.get("AmountFromVotes").is_some(),
                next_turn: r.flag("NextTurnForEachPlayer")?,
                ask_first: match (r.get("Optional"), r.get("OptionPrompt")) {
                    (Some(_), Some(text)) => Some(text.to_owned()),
                    _ => None,
                },
            })
        }
        ApiType::AssignGroup => {
            let choices = r.need("Choices")?.split(',').map(|name| {
                let text = match l.face.svars.get(name) {
                    Some(SVar::Ability(a)) => a.params.get("SpellDescription").unwrap_or(name),
                    _ => name,
                };
                Ok((l.nested(name)?, text.to_owned()))
            });
            Arc::new(AssignGroup {
                who: aim.defined_or_targets("You")?,
                chooser: l.defined(r.get("Chooser").unwrap_or("You"))?,
                choices: choices.collect::<Lowered<_>>()?,
            })
        }
        ApiType::Repeat => {
            aim.mark();
            let present = match r.get("RepeatPresent") {
                Some(f) => {
                    let filter = l.filter(f)?;
                    let of = match r.get("RepeatDefined") {
                        Some(d) => l.defined_with(d, aim.targets)?,
                        None => Defined::Valid(Zone::Battlefield, filter.clone()),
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
            // Java only compares with it if there is something to compare
            r.get("RepeatSVarCompare");
            let decider = l.defined(r.get("RepeatOptionalDecider").unwrap_or("You"))?;
            Arc::new(Repeat {
                effect: l.nested(r.need("RepeatSubAbility")?)?,
                most: r.get("MaxRepeat").map(|n| l.amount(n)).transpose()?,
                present,
                condition,
                optional: r.flag("RepeatOptional")?.then_some(decider),
            })
        }
        ApiType::GenericChoice | ApiType::VillainousChoice => {
            // for what people see
            r.get("ShowChoice");
            r.get("ShowCurrentCard");
            let secret = r.get("Secretly").is_some();
            let who = match r.get("Defined") {
                Some(d) => {
                    aim.mark();
                    l.defined_with(d, aim.targets)?
                }
                None => aim.who("You")?,
            };
            let urza = r.get("AtRandom") == Some("Urza");
            let choices = r.need("Choices")?.split(',').map(|name| {
                // Urza has some that target, which are asked as they are chosen
                let (effect, conditions) = if urza { (l.sub(name)?, Vec::new()) } else { l.restricted(name)? };
                Ok((effect, l.description(name), conditions))
            });
            Arc::new(Generic {
                secret,
                guess: r.get("Guess").is_some(),
                who,
                choices: choices.collect::<Lowered<_>>()?,
                fallback: nested("FallbackAbility")?,
                amount: l.amount(r.get("ChoiceAmount").unwrap_or("1"))?,
                villainous: api == ApiType::VillainousChoice,
                remember_chooser: r.get("TempRemember").is_some() || api == ApiType::VillainousChoice,
                at_random: r.get("AtRandom").is_some(),
                urza,
                sets_mode: r.get("SetChosenMode").is_some(),
                offered: r.get("NumRandomChoices").map(|n| l.amount(n)).transpose()?,
                together: together(r)?,
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

/// These players choose one of these effects, or get the last one if they can choose none.
pub(crate) fn either(who: Defined, choices: Vec<(Arc<Effect>, String)>, fallback: Arc<Effect>) -> Arc<dyn Act> {
    Arc::new(Generic {
        secret: false,
        guess: false,
        offered: None,
        sets_mode: false,
        who,
        choices: choices.into_iter().map(|(effect, text)| (effect, text, Vec::new())).collect(),
        fallback: Some(fallback),
        amount: Amount::Fixed(1),
        villainous: false,
        at_random: false,
        urza: false,
        remember_chooser: false,
        together: Together::default(),
    })
}

fn together(r: &Reader<'_>) -> Lowered<Together> {
    Ok(Together { moves: r.flag("ChangeZoneTable")?, damage: r.flag("DamageMap")?, life: r.flag("LoseLifeMap")? })
}

impl Game {
    /// Does something during which cards move and damage is dealt as if all at once.
    fn together(
        &mut self,
        io: Io<'_, '_>,
        ctx: &mut Ctx,
        how: Together,
        what: impl FnOnce(&mut Self, Io<'_, '_>, &mut Ctx) -> Result<(), Stop>,
    ) -> Result<(), Stop> {
        self.holding_moves += u32::from(how.moves);
        let outer = if how.damage { ctx.gathered.replace(Vec::new()) } else { None };
        let outer_loss = if how.life { Some(self.loss_map.replace(Vec::new())) } else { None };
        let out = what(self, io, ctx);
        self.holding_moves -= u32::from(how.moves);
        if let Some(outer) = outer_loss {
            let lost = std::mem::replace(&mut self.loss_map, outer).unwrap_or_default();
            for (p, n) in lost {
                self.deed_event(crate::rules::Deed::LoseLife, p, Vec::new(), n);
            }
        }
        if how.damage {
            let hits = std::mem::replace(&mut ctx.gathered, outer).unwrap_or_default();
            self.deal(io, ctx, hits)?;
        }
        out
    }

    /// Goes through players starting with the active player, or with someone else.
    pub(crate) fn in_turn_order(&self, mut players: Vec<PlayerId>, first: Option<PlayerId>) -> Vec<PlayerId> {
        let n = self.players.len();
        let first = usize::from(first.unwrap_or(self.active).0);
        let after = |p: &PlayerId| (usize::from(p.0) + n - first) % n;
        players.sort_by_key(|p| if self.goes_right() { (n - after(p)) % n } else { after(p) });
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

impl RepeatEach {
    /// Java: `RepeatEachEffect.setVoteAmount`.
    fn count_votes(&self, ctx: &mut Ctx, t: Target) {
        if self.votes {
            let n = ctx.votes.iter().find(|(voted, _)| *voted == t).map_or(0, |(_, n)| *n);
            ctx.set("Votes", n);
        }
    }
}

impl Act for RepeatEach {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if let Some(text) = &self.ask_first
            && !g.ask_yes(io, ctx.you, Question::May(text.clone()), Some(ctx.source.obj.id))?
        {
            return Ok(());
        }
        let mut cards = self.cards.as_ref().map(|d| g.defined(d, ctx, steps)).unwrap_or_default();
        cards.retain(|t| matches!(t, Target::Card(_)));
        if let Some(f) = &self.spells {
            let fits = |i: &&StackItem| g.spell_matches(f, &Spell::of(i, Arc::clone(&i.ctx.source)), ctx);
            cards.extend(g.stack.iter().rev().filter(fits).map(|i| i.as_target(g)));
        }
        if self.forget {
            g.forget_all(ctx);
        }
        g.together(io, ctx, self.together, |g, io, ctx| {
            let targets = if self.targets { g.defined(&Defined::Targets, ctx, steps) } else { Vec::new() };
            if let Some(d) = &self.order
                && cards.len() > 1
                && let Some(p) = g.defined_players(d, ctx, steps).first()
            {
                // as they were, if they are not there any more
                let cards_now = cards.iter().filter_map(|t| if let Target::Card(o) = t { Some(*o) } else { None });
                let then: Vec<_> = cards_now.collect();
                let ids = then.iter().map(|o| o.id).collect();
                let order = g.in_order_of(io, *p, ids, Some(ctx.source.obj.id), None)?;
                let was = |id: CardId| then.iter().copied().find(|o| o.id == id);
                cards = order.into_iter().filter_map(was).map(Target::Card).collect();
            }
            for t in cards.into_iter().chain(targets) {
                match t {
                    Target::Card(o) if self.imprint => {
                        g.imprint(ctx, [o]);
                        self.count_votes(ctx, t);
                        g.run_nested(io, &self.effect, ctx, steps)?;
                        let this = |t: &Target| matches!(t, Target::Card(i) if i.id == o.id);
                        g.change_memory(ctx, |_, imprinted| imprinted.retain(|t| !this(t)));
                    }
                    t => {
                        g.remember(ctx, [t]);
                        self.count_votes(ctx, t);
                        g.run_nested(io, &self.effect, ctx, steps)?;
                        g.forget(ctx, t);
                    }
                }
            }
            if let Some(d) = &self.types {
                let p = match &self.order {
                    Some(d) => g.defined_players(d, ctx, steps).first().copied().unwrap_or(ctx.you),
                    None => ctx.you,
                };
                let of = match d {
                    Typed::These(d) => g.as_they_were(d, ctx, steps),
                    Typed::CastThisTurn(f) => {
                        g.cast_this_turn.iter().filter(|s| g.matches(f, s, ctx)).cloned().collect()
                    }
                };
                let has = |t: &&CoreType| of.iter().any(|c| c.types().is(**t));
                let mut types: Vec<_> = CoreType::ALL.iter().filter(has).map(|t| t.name().to_owned()).collect();
                let before = g.chosen(ctx).types.clone();
                while !types.is_empty() {
                    let choices = types.iter().cloned().map(Choice::Text).collect();
                    let source = Some(ctx.source.obj.id);
                    let picked = g.ask(io, p, Question::Choose(Wanted::Type), source, choices, 1, 1)?;
                    let chosen = types.remove(picked.first().copied().unwrap_or(0));
                    g.chosen_mut(ctx).types = Some(chosen);
                    g.run_nested(io, &self.effect, ctx, steps)?;
                }
                g.chosen_mut(ctx).types = before;
            }
            let Some(players) = &self.players else { return Ok(()) };
            // who they are is settled before that
            let players = g.defined_players(players, ctx, steps);
            if self.forget_before_players {
                g.forget_all(ctx);
            }
            let first = self.starting_with.as_ref().and_then(|d| g.defined_players(d, ctx, steps).first().copied());
            for p in g.in_turn_order(players, first) {
                if let Some(message) = &self.optional
                    && !g.ask_yes(io, p, Question::May(message.clone()), Some(ctx.source.obj.id))?
                {
                    continue;
                }
                if self.next_turn {
                    let later = Ctx { attempt: None, before_event: false, ..ctx.clone() };
                    g.at_turns.push((p, later, Arc::clone(&self.effect)));
                    continue;
                }
                self.count_votes(ctx, Target::Player(p));
                g.run_for(io, &self.effect, p, ctx, steps)?;
            }
            Ok(())
        })
    }
}

impl Game {
    /// What waited for this player's turn. Java: `Phase.executeUntil`.
    pub(crate) fn start_of_turn(&mut self, io: Io<'_, '_>, p: PlayerId) -> Result<(), Stop> {
        let (now, later) = std::mem::take(&mut self.at_turns).into_iter().partition(|(of, ..)| *of == p);
        self.at_turns = later;
        let now: Vec<_> = now;
        for (_, mut ctx, effect) in now {
            self.run_for(io, &effect, p, &mut ctx, &[])?;
        }
        Ok(())
    }
}

impl Act for AssignGroup {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let chooser = g.defined_players(&self.chooser, ctx, steps).first().copied().unwrap_or(ctx.you);
        let mut groups: Vec<Vec<Target>> = vec![Vec::new(); self.choices.len()];
        let mut affected = g.defined(&self.who, ctx, steps);
        // Java: `Game.getPlayersInTurnOrder` does not begin with whose turn it is
        affected.sort_by_key(|t| if let Target::Player(p) = t { g.place_of(*p) } else { 0 });
        for t in affected {
            let choices = self.choices.iter().map(|(_, text)| Choice::Mode(text.clone())).collect();
            let source = Some(ctx.source.obj.id);
            let picked = g.ask(io, chooser, Question::Choose(Wanted::Ability), source, choices, 1, 1)?;
            if let Some(i) = picked.first() {
                groups[*i].push(t);
            }
        }
        for ((effect, _), group) in self.choices.iter().zip(groups) {
            if group.is_empty() {
                continue;
            }
            g.remember(ctx, group.iter().copied());
            g.run_nested(io, effect, ctx, steps)?;
            group.iter().for_each(|t| g.forget(ctx, *t));
            g.refresh();
            g.reset_triggers();
        }
        Ok(())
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
            g.may_go_on()?;
            if g.guarded && times > g.longest_turn as i32 {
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
        let mut choices: Vec<_> = self.choices.iter().collect();
        if let Some(most) = &self.offered {
            let most = usize::try_from(g.amount(most, ctx, steps)).unwrap_or(0);
            while choices.len() > most {
                choices.remove(g.roll("ChooseGenericEffect", choices.len()));
            }
        }
        g.together(io, ctx, self.together, |g, io, ctx| {
            for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
                // What cannot be paid for cannot be chosen, but Java does not look at mana here.
                let payable = |u: &crate::rules::Unless| {
                    let mut cost = u.cost.clone();
                    cost.mana = Default::default();
                    g.can_pay(&cost, &Bill { ctx, payer: p, of: Of::Effect, steps: Some(steps) })
                };
                let mut open = choices.clone();
                // Java: `SpellAbilityRestriction.checkOtherRestrictions`
                open.retain(|(e, _, c)| e.unless.as_ref().is_none_or(payable) && g.all_hold_in(c, ctx, steps));
                let n = n.min(open.len());
                let texts: Vec<_> = open.iter().map(|(_, text, _)| Choice::Mode(text.clone())).collect();
                let picked = if self.at_random {
                    g.random_some("ChooseGenericEffect", &(0..open.len()).collect::<Vec<_>>(), n)
                } else {
                    let times = if self.villainous { 1 + g.player(p).votes.villainous } else { 1 };
                    let mut picked = Vec::new();
                    for _ in 0..times {
                        let texts = Vec::clone(&texts);
                        picked.extend(g.ask(io, p, Question::Choose(Wanted::Ability), source, texts, n, n)?);
                    }
                    picked
                };
                for i in &picked {
                    let text = open[*i].1.clone();
                    let name = g.card(ctx.source.obj.id).rules.name.clone();
                    g.said_choice(
                        p,
                        &format!("\u{201c}{}\u{201d}", crate::log::in_own_words(&text, &name)),
                        self.secret,
                    );
                }
                let mode = picked.last().map(|i| open[*i].1.clone()).filter(|_| self.sets_mode);
                if mode.is_some() {
                    g.chosen_mut(ctx).mode = mode;
                }
                let mut effects: Vec<_> = picked.into_iter().map(|i| &open[i].0).collect();
                // Java: those that target are asked now, and one that has nothing to target is replaced by another
                let mut prepared: Vec<Option<Vec<Step>>> = vec![None; effects.len()];
                if self.urza {
                    for i in 0..effects.len() {
                        while let Some(spec) = effects[i].target.as_ref() {
                            if g.legal_targets(spec, ctx, steps).is_empty() {
                                let all: Vec<_> = (0..self.choices.len()).collect();
                                match g.random_one("ChooseGenericEffect", &all) {
                                    Some(k) => effects[i] = &self.choices[k].0,
                                    None => break,
                                }
                                continue;
                            }
                            prepared[i] = g.choose_steps(io, p, effects[i], ctx)?;
                            break;
                        }
                    }
                }
                let effects: Vec<_> = if effects.is_empty() {
                    self.fallback.iter().map(|e| (e, None)).collect()
                } else {
                    effects.into_iter().zip(prepared).collect()
                };
                for (effect, chosen) in effects {
                    if let Some(chosen) = chosen {
                        let mut all = steps.to_vec();
                        let from = all.len();
                        all.extend(chosen);
                        g.run_steps(io, ctx, &all, from, "")?;
                        continue;
                    }
                    if self.remember_chooser {
                        g.run_for(io, effect, p, ctx, steps)?;
                    } else {
                        g.run_nested(io, effect, ctx, steps)?;
                    }
                }
            }
            Ok(())
        })?;
        g.piles_this_turn += i32::from(self.guess);
        Ok(())
    }
}

/// Java: `StoreSVarEffect`.
#[derive(Debug)]
struct Store {
    /// `EachPlayer` is for the one that is remembered.
    name: String,
    value: Amount,
    /// Add it to what is there.
    more: bool,
}

/// The name of what is stored for a player. Java takes what the player is called.
pub(crate) fn stored_for(p: PlayerId) -> String {
    format!("player {}", p.0)
}

/// Java: `VoteEffect`.
#[derive(Debug)]
struct Vote {
    who: Defined,
    /// Nobody knows how the others voted until all have.
    secret: bool,
    logic: Option<String>,
    /// Nobody can vote for themselves.
    others: bool,
    options: Options,
    up_to: bool,
    /// Every choice happens and knows how many votes it got, or happens once for each vote.
    count: bool,
    each: bool,
    tied: Option<Arc<Effect>>,
    then: Option<Arc<Effect>>,
    remember: bool,
}

/// Java: `BookkeepingEffect`, which `TargetOnlyEffect` does too.
#[derive(Debug)]
struct Note {
    remember: Option<Defined>,
    forget: Option<Defined>,
    imprint: Option<Defined>,
    forget_imprinted: Option<Defined>,
    all: Option<(Vec<Zone>, Filter)>,
    /// What the players note, which comes after what is remembered and before what is forgotten.
    notes: Option<Arc<dyn Act>>,
}

/// Java: `TwoPilesEffect`.
#[derive(Debug)]
struct Piles {
    who: Defined,
    pool: Pool,
    valid: Option<Filter>,
    separator: Option<Defined>,
    chooser: Option<Defined>,
    remember: bool,
    chosen: Option<Arc<Effect>>,
    other: Option<Arc<Effect>>,
    keep: bool,
    /// The separator names the left pile and the rest is the right one; nobody chooses between them.
    left_right: bool,
}

#[derive(Debug)]
enum Pool {
    In(Zone),
    These(Defined),
    Piles(Defined, Defined),
}

#[derive(Debug)]
enum Options {
    Effects(Vec<(Arc<Effect>, String)>),
    Objects(Defined),
}

pub(super) fn lower_more(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let nested = |key: &str| r.get(key).map(|name| l.nested(name)).transpose();
    let op: Arc<dyn Act> = match api {
        ApiType::StoreSVar => {
            aim.mark();
            let (kind, text) = (r.need("Type")?, r.need("Expression")?);
            let more = kind == "AdditiveForEach";
            let value = match kind {
                "AdditiveForEach" => l.amount(text)?,
                "Number" | "Calculate" => l.amount(text)?,
                "Count" => l.amount(&format!("Count${text}"))?,
                "CountSVar" => l.count_svar(text)?,
                "Targeted" => l.amount(&format!("Targeted${text}"))?,
                "Triggered" => l.amount(&format!("TriggeredCard${text}"))?,
                _ => return Err(r.bad("Type", kind)),
            };
            let name = r.need("SVar")?.to_owned();
            Arc::new(Store { name, value, more })
        }
        ApiType::Bookkeeping | ApiType::TargetOnly => {
            aim.mark();
            // only says for whom something is noted
            if ["NoteCardsFor", "ClearNotedCardsFor", "NoteNumber"].iter().all(|key| r.peek(key).is_none()) {
                r.get("Defined");
            }
            let with = |key: &str| {
                let parts = r.get(key).map(|d| d.split(" & ").map(|d| l.defined_with(d, aim.targets)));
                parts.map(|p| p.collect::<Lowered<_>>().map(Defined::All)).transpose()
            };
            let zones = crate::lower::zones(r.get("RememberZone").unwrap_or("Battlefield"))?;
            let all = r.get("RememberAll").map(|f| l.filter_by_type(f)).transpose()?.map(|f| (zones, f));
            let notes = if api == ApiType::Bookkeeping { super::notes::build(l, r, aim)? } else { None };
            Arc::new(Note {
                notes,
                remember: with("RememberObjects")?,
                forget: with("ForgetObjects")?,
                imprint: with("ImprintCards")?,
                forget_imprinted: with("ForgetImprinted")?,
                all,
            })
        }
        ApiType::TwoPiles => {
            r.get("FaceDown");
            let with = |key: &str| r.get(key).map(|d| l.defined_with(d, aim.targets)).transpose();
            let pool = match (r.get("DefinedPiles"), with("DefinedCards")?) {
                (Some(piles), _) => {
                    // Java knows where they are
                    r.get("Zone");
                    let (a, b) = piles.split_once(',').ok_or_else(|| r.bad("DefinedPiles", piles))?;
                    Pool::Piles(l.defined_with(a, aim.targets)?, l.defined_with(b, aim.targets)?)
                }
                (None, Some(d)) => {
                    r.get("Zone");
                    Pool::These(d)
                }
                (None, None) => Pool::In(crate::lower::zone(r.need("Zone")?)?),
            };
            Arc::new(Piles {
                // Java: `getTargetPlayers`, and only a separator and a chooser of their own keep it from mattering
                who: aim.targets_first("You")?,
                pool,
                valid: r.get("ValidCards").map(|f| l.filter(f)).transpose()?,
                separator: with("Separator")?,
                chooser: with("Chooser")?,
                remember: r.flag("RememberChosen")?,
                chosen: nested("ChosenPile")?,
                other: nested("UnchosenPile")?,
                keep: r.flag("KeepRemembered")?,
                left_right: r.flag("LeftRightPile")?,
            })
        }
        ApiType::Vote => {
            r.get("VoteMessage");
            let who = match r.get("Defined") {
                Some(d) => {
                    aim.mark();
                    l.defined_with(d, aim.targets)?
                }
                None => aim.who("You")?,
            };
            let options = if let Some(names) = r.get("Choices") {
                let effects = names.split(',').map(|n| Ok((l.nested(n)?, l.description(n))));
                Options::Effects(effects.collect::<Lowered<_>>()?)
            } else if let Some(f) = r.get("VoteCard") {
                let from = crate::lower::zone(r.get("Zone").unwrap_or("Battlefield"))?;
                Options::Objects(Defined::Valid(from, l.filter(f)?))
            } else {
                match r.need("VotePlayer")? {
                    "Other" => Options::Objects(Defined::Players),
                    d => Options::Objects(l.defined(d)?),
                }
            };
            let count = r.get("StoreVoteNum").is_some();
            Arc::new(Vote {
                who,
                secret: r.get("Secretly").is_some(),
                logic: r.get("AILogic").map(str::to_owned),
                others: r.get("VotePlayer") == Some("Other"),
                options,
                up_to: r.get("UpTo").is_some(),
                count,
                each: r.get("EachVote").is_some(),
                tied: nested("VoteTiedAbility")?,
                then: nested("VoteSubAbility")?,
                remember: r.get("RememberVotedObjects").is_some(),
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Act for Store {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut n = g.amount(&self.value, ctx, steps);
        let name = if self.name == "EachPlayer" {
            let players = g.defined_players(&Defined::Remembered, ctx, steps);
            let Some(p) = players.first() else { return Ok(()) };
            stored_for(*p)
        } else {
            self.name.clone()
        };
        if self.more {
            n += g.chosen(ctx).vars.iter().find(|(k, _)| *k == name).map_or(0, |(_, n)| *n);
        }
        ctx.set(&name, n);
        let vars = &mut g.chosen_mut(ctx).vars;
        vars.retain(|(k, _)| *k != name);
        vars.push((name, n));
        Ok(())
    }
}

impl Act for Vote {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj.id;
        let mut objects = match &self.options {
            Options::Effects(_) => Vec::new(),
            Options::Objects(d) => g.defined(d, ctx, steps),
        };
        // players are offered as they sit (`Game.getPlayersInTurnOrder`), whoever's turn it is
        objects.sort_by_key(|t| if let Target::Player(p) = t { g.place_of(*p) } else { 0 });
        let choices: Vec<_> = match &self.options {
            Options::Effects(list) => list.iter().map(|(_, text)| Choice::Mode(text.clone())).collect(),
            Options::Objects(_) => {
                let choice = |t: &Target| match t {
                    Target::Card(o) => Choice::Card(o.id),
                    Target::Player(p) => Choice::Player(*p),
                    Target::Ability(a) => g.ability_choice(*a),
                };
                objects.iter().map(choice).collect()
            }
        };
        if choices.is_empty() {
            return Ok(());
        }
        // the one who asks votes first if they vote at all
        let voters = g.defined_players(&self.who, ctx, steps);
        let first = voters.contains(&ctx.you).then_some(ctx.you);
        let mut votes: Vec<Vec<PlayerId>> = vec![Vec::new(); choices.len()];
        let controls = g.player_ids().find(|p| g.player(*p).votes.controls);
        g.voting = Some(Voting { by: ctx.you, logic: self.logic.clone(), cast: Vec::new() });
        for p in g.in_turn_order(voters, first) {
            let open: Vec<_> =
                (0..choices.len()).filter(|i| !(self.others && choices[*i] == Choice::Player(p))).collect();
            if open.is_empty() {
                continue;
            }
            let theirs = g.player(p).votes;
            let optional =
                if theirs.optional > 0 { g.choose_number(io, p, source, (0..=theirs.optional).collect())? } else { 0 };
            for _ in 0..1 + theirs.more + optional {
                let min = usize::from(!self.up_to);
                let options = open.iter().map(|i| choices[*i].clone()).collect();
                let asked = Question::Choose(Wanted::Vote);
                let picked = g.ask(io, controls.unwrap_or(p), asked, Some(source), options, min, 1)?;
                if let Some(i) = picked.first() {
                    votes[open[*i]].push(p);
                    if let Some(v) = g.voting.as_mut().filter(|_| !self.secret) {
                        v.cast.push((choices[open[*i]].clone(), p));
                    }
                }
            }
        }
        g.voting = None;
        let cast: Vec<_> = votes.iter().filter(|by| !by.is_empty()).cloned().collect();
        g.happen_watched(TriggerType::Vote, Cause { votes: cast, ..Cause::default() });
        let most = votes.iter().map(Vec::len).max().unwrap_or(0);
        let winners: Vec<usize> = (0..votes.len()).filter(|i| most > 0 && votes[*i].len() == most).collect();
        let mut then: Vec<(Arc<Effect>, i32)> = Vec::new();
        if let Options::Effects(list) = &self.options {
            if self.each {
                for (i, (effect, _)) in list.iter().enumerate() {
                    for p in &votes[i] {
                        g.remember(ctx, [Target::Player(*p)]);
                        g.run_nested(io, effect, ctx, steps)?;
                        g.forget(ctx, Target::Player(*p));
                    }
                }
                return Ok(());
            }
            if self.count {
                then.extend(list.iter().zip(&votes).map(|((e, _), v)| (Arc::clone(e), v.len() as i32)));
            }
        }
        if self.count && !objects.is_empty() {
            ctx.votes = objects.iter().zip(&votes).map(|(t, by)| (*t, by.len() as i32)).collect();
        }
        if !self.count {
            match (&self.tied, &self.then, &self.options) {
                (Some(tied), ..) if winners.len() > 1 => then.push((Arc::clone(tied), 0)),
                (_, Some(effect), _) => {
                    let won: Vec<_> = winners.iter().filter_map(|i| objects.get(*i).copied()).collect();
                    g.remember(ctx, won);
                    then.push((Arc::clone(effect), 0));
                }
                (_, None, Options::Effects(list)) => then.extend(winners.iter().map(|i| (Arc::clone(&list[*i].0), 0))),
                _ => {}
            }
        }
        for (effect, n) in then {
            ctx.set("VoteNum", n);
            g.run_nested(io, &effect, ctx, steps)?;
        }
        if self.then.is_some() {
            g.forget_all(ctx);
        }
        if self.remember {
            let voted: Vec<_> = (0..votes.len()).filter(|i| !votes[*i].is_empty()).collect();
            g.remember(ctx, voted.into_iter().filter_map(|i| objects.get(i).copied()).collect::<Vec<_>>());
        }
        Ok(())
    }
}

impl Act for Note {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if let Some(d) = &self.remember {
            g.remember(ctx, g.defined(d, ctx, steps));
        }
        if let Some((zones, f)) = &self.all {
            let found: Vec<_> =
                zones.iter().flat_map(|z| g.find(*z, f, ctx)).map(|id| Target::Card(g.obj(id))).collect();
            g.remember(ctx, found);
        }
        if let Some(notes) = &self.notes {
            notes.run(g, io, ctx, steps)?;
        }
        if let Some(d) = &self.forget {
            g.defined(d, ctx, steps).into_iter().for_each(|t| g.forget(ctx, t));
        }
        if let Some(d) = &self.imprint {
            g.imprint(ctx, g.defined_cards(d, ctx, steps));
        }
        if let Some(d) = &self.forget_imprinted {
            let gone: Vec<_> = g.defined_cards(d, ctx, steps).into_iter().map(|o| o.id).collect();
            let this = |t: &Target| matches!(t, Target::Card(o) if gone.contains(&o.id));
            g.change_memory(ctx, |_, imprinted| imprinted.retain(|t| !this(t)));
        }
        Ok(())
    }
}

impl Act for Piles {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj.id;
        let owner = g.known(ctx.source.obj).map_or(ctx.you, |s| s.controller);
        let players = g.in_turn_order(g.defined_players(&self.who, ctx, steps), None);
        let Some(&first) = players.first() else { return Ok(()) };
        let mut somebody = |g: &mut Game, d: &Option<Defined>, otherwise: PlayerId| -> Result<PlayerId, Stop> {
            let Some(d) = d else { return Ok(otherwise) };
            let open: Vec<_> = g.defined_players(d, ctx, steps).into_iter().map(Target::Player).collect();
            Ok(match g.choose_objects(io, ctx.you, source, &open, (1, 1))?.first() {
                Some(Target::Player(p)) => *p,
                _ => otherwise,
            })
        };
        let separator = somebody(g, &self.separator, owner)?;
        let chooser = somebody(g, &self.chooser, first)?;
        for p in players {
            let (one, two) = if let Pool::Piles(a, b) = &self.pool {
                (g.defined(a, ctx, steps), g.defined(b, ctx, steps))
            } else {
                let mut pool = match &self.pool {
                    Pool::In(zone) => {
                        let own = |id: &crate::state::CardId| match zone {
                            Zone::Battlefield => g.card(*id).controller == p,
                            _ => g.card(*id).owner == p,
                        };
                        let cards = g.cards_in(*zone).into_iter().filter(own);
                        cards.map(|id| Target::Card(g.obj(id))).collect()
                    }
                    Pool::These(d) | Pool::Piles(d, _) => g.defined(d, ctx, steps),
                };
                if let Some(f) = &self.valid {
                    pool.retain(|t| g.target_matches(f, *t, ctx));
                }
                if pool.is_empty() {
                    return Ok(());
                }
                let about = self.left_right.then_some("Choose the left pile");
                let one = g.choose_objects_about(io, separator, source, &pool, (0, pool.len()), about)?;
                pool.retain(|t| !one.contains(t));
                (one, pool)
            };
            let text = |g: &Game, pile: &[Target]| {
                let names = pile.iter().map(|t| g.target_name(*t));
                Choice::Text(format!("[{}]", names.collect::<Vec<_>>().join(", ")))
            };
            // Java: the left pile is the one that counts as chosen
            let first = self.left_right || {
                let choices = vec![text(g, &one), text(g, &two)];
                g.ask(io, chooser, Question::Choose(Wanted::Either), Some(source), choices, 1, 1)? == [0]
            };
            let (chosen, other) = if first { (one, two) } else { (two, one) };
            if self.remember {
                g.remember(ctx, chosen.clone());
            }
            for (effect, pile) in [(&self.chosen, chosen), (&self.other, other)] {
                let Some(effect) = effect else { continue };
                let before = g.memory(ctx);
                before.iter().for_each(|t| g.forget(ctx, *t));
                g.remember(ctx, pile.clone());
                g.run_nested(io, effect, ctx, steps)?;
                pile.into_iter().for_each(|t| g.forget(ctx, t));
                g.remember(ctx, before);
            }
        }
        if !self.keep && !self.remember {
            g.forget_all(ctx);
        }
        g.piles_this_turn += 1;
        Ok(())
    }
}
