//! Playing lands, casting spells, activating abilities and choosing targets.

use std::sync::Arc;

use forge_cards::mana::ManaSymbol;
use forge_cards::{CoreType, TriggerType};

use crate::chars::mana_value;
use crate::decide::{Agent, Choice, Question};
use crate::rules::{Activated, Base, Cost, Defined, Effect, Filter, Fresh, Kw, Op, Phase, TargetSpec, Together, Zone};
use crate::state::{AbilityRef, CardId, Cause, Ctx, Game, PlayerId, Snap, StackItem, Step, Target};
use crate::triggers::{Key, Thing};
use crate::turn::Stop;

type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

/// Chosen targets and, for a divided effect, the share of each.
type Aimed = (Vec<Target>, Vec<i32>);

impl Game {
    fn sorcery_time(&self, p: PlayerId) -> bool {
        self.active == p && matches!(self.phase, Phase::Main1 | Phase::Main2) && self.stack.is_empty()
    }

    /// Everything `p` can do with priority, passing first. Mana abilities only if `offer_mana`.
    pub(crate) fn actions(&self, p: PlayerId, offer_mana: bool) -> Vec<Choice> {
        let mut out = vec![Choice::Pass];
        let player = self.player(p);
        for &id in &player.hand {
            let rules = &self.card(id).rules;
            if rules.is(CoreType::Land) {
                if self.sorcery_time(p) && player.lands_played == 0 {
                    out.push(Choice::PlayLand(id));
                }
            } else if self.can_cast(p, id) {
                out.push(Choice::Cast(id));
            }
        }
        let own = |zone: Zone| -> &[CardId] {
            match zone {
                Zone::Battlefield => &self.battlefield,
                Zone::Hand => &player.hand,
                _ => &player.graveyard,
            }
        };
        for zone in [Zone::Battlefield, Zone::Hand, Zone::Graveyard] {
            let usable = |id: &&CardId| self.card(**id).controller == p && self.card(**id).detained.is_empty();
            for &id in own(zone).iter().filter(usable) {
                for (i, a) in self.card(id).rules.activated.iter().enumerate() {
                    let mana = matches!(a.effect.op, Op::Mana(_));
                    // these are normally used while paying
                    if a.zone == zone && (!mana || offer_mana) && self.can_activate(p, id, i, a) {
                        out.push(if mana { Choice::MakeMana(id, i) } else { Choice::Activate(id, i) });
                    }
                }
            }
        }
        out
    }

    fn can_cast(&self, p: PlayerId, id: CardId) -> bool {
        let rules = &self.card(id).rules;
        let instant = rules.is(CoreType::Instant) || rules.kws.has(Kw::Flash);
        if rules.mana_cost.is_none() || !(instant || self.sorcery_time(p)) {
            return false;
        }
        let ctx = self.ctx(id);
        // paying the kicker can change how many targets are needed, and X which
        [false, true].into_iter().filter(|kicked| !kicked || rules.kicker.is_some()).any(|kicked| {
            let cost = self.spell_cost(id, kicked);
            self.can_start(p, &cost, rules.spell.as_deref(), &Ctx { kicked, ..ctx.clone() })
        })
    }

    /// Whether some X allows both paying the cost and choosing targets.
    fn can_start(&self, p: PlayerId, cost: &Cost, effect: Option<&Effect>, ctx: &Ctx) -> bool {
        let targets = |ctx: &Ctx| effect.is_none_or(|e| self.has_targets(e, ctx));
        if !cost.mana.symbols.contains(&ManaSymbol::X) {
            return self.can_pay(cost, 0, p, ctx) && targets(ctx);
        }
        // discarding a card with mana value X, for example, need not work for every smaller X
        let with = |x| Ctx { x, ..ctx.clone() };
        let mana = |x: &i32| self.plan(&cost.mana, *x, p, &[], true).is_some();
        (0..).take_while(mana).any(|x| self.can_pay(cost, x, p, &with(x)) && targets(&with(x)))
    }

    fn can_activate(&self, p: PlayerId, id: CardId, index: usize, a: &Activated) -> bool {
        let used = self.uses(id, AbilityRef::Activated(index));
        if a.sorcery_speed && !self.sorcery_time(p)
            || a.your_turn && self.active != p
            || a.first_combat && self.combats > u32::from(self.combat.is_some())
            || a.phases.as_ref().is_some_and(|l| !l.contains(&self.phase))
            || a.per_turn.is_some_and(|n| used >= n)
            || a.loyalty && self.used_loyalty(id)
            || a.once && self.card(id).used_up.contains(&index)
        {
            return false;
        }
        let ctx = self.ctx(id);
        self.all_hold(&a.conditions, &ctx) && self.can_start(p, &a.cost, Some(&a.effect), &ctx)
    }

    /// Whether one of its loyalty abilities was activated this turn.
    fn used_loyalty(&self, id: CardId) -> bool {
        let c = self.card(id);
        c.uses
            .iter()
            .any(|(a, _)| matches!(a, AbilityRef::Activated(i) if c.rules.activated.get(*i).is_some_and(|a| a.loyalty)))
    }

    pub(crate) fn uses(&self, id: CardId, ability: AbilityRef) -> u32 {
        self.card(id).uses.iter().find(|(a, _)| *a == ability).map_or(0, |(_, n)| *n)
    }

    pub(crate) fn count_use(&mut self, id: CardId, ability: AbilityRef) {
        let uses = &mut self.card_mut(id).uses;
        match uses.iter_mut().find(|(a, _)| *a == ability) {
            Some((_, n)) => *n += 1,
            None => uses.push((ability, 1)),
        }
    }

    fn spell_cost(&self, id: CardId, kicked: bool) -> Cost {
        let rules = &self.card(id).rules;
        let mut cost = rules.extra_cost.clone();
        let kicker = rules.kicker.as_ref().filter(|_| kicked);
        for mana in rules.mana_cost.iter().chain(kicker.map(|k| &k.mana)) {
            cost.mana.generic += mana.generic;
            cost.mana.symbols.extend(&mana.symbols);
        }
        if let Some(k) = kicker {
            cost.life = cost.life.or_else(|| k.life.clone());
            cost.sacrifice = cost.sacrifice.or_else(|| k.sacrifice.clone());
            cost.discard = cost.discard.or_else(|| k.discard.clone());
        }
        cost
    }

    pub(crate) fn play_land(&mut self, p: PlayerId, id: CardId) {
        self.player_mut(p).lands_played += 1;
        self.say(|g| format!("{} plays {}", g.player(p).name, g.name(id)));
        self.not_batched(|g| g.move_cards(&[id], Zone::Battlefield));
        let card = self.snap(id);
        self.card_event(TriggerType::LandPlayed, card, Some(p));
    }

    /// CR 601.2. False if it could not be completed; the caller then undoes everything.
    pub(crate) fn cast(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId) -> Result<bool, Stop> {
        let rules = Arc::clone(&self.card(id).rules);
        let mut ctx = self.ctx(id);
        if rules.kicker.is_some() && self.can_pay(&self.spell_cost(id, true), 0, p, &ctx) {
            ctx.kicked = self.ask_yes(io, p, Question::Kick, Some(id))?;
        }
        let cost = self.spell_cost(id, ctx.kicked);
        ctx.x = self.choose_x(io, p, &cost, &ctx)?;
        self.not_batched(|g| g.move_cards(&[id], Zone::Stack));
        let card = self.card_mut(id);
        (card.kicked, card.x_paid, card.controller) = (ctx.kicked, ctx.x, p);
        ctx.source = self.snap(id);

        let steps = match &rules.spell {
            Some(effect) => match self.choose_steps(io, p, effect, &ctx)? {
                Some(steps) => steps,
                None => return Ok(false),
            },
            None => Vec::new(),
        };
        if !self.pay(io, &cost, ctx.x, p, &ctx)? {
            return Ok(false);
        }
        let aimed = self.aimed(&steps);
        self.say(|g| format!("{} casts {}{aimed}", g.player(p).name, rules.name));
        self.stack.push(StackItem { spell: Some(id), ctx, steps, trigger: None, text: rules.name.clone() });
        io[usize::from(p.0)].stacked(self, p);
        self.dilemma_event();
        self.cast_event(id, p);
        self.targets_event();
        self.moves_event();
        Ok(true)
    }

    pub(crate) fn activate(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, index: usize) -> Result<bool, Stop> {
        let ability = Arc::clone(&self.card(id).rules.activated[index]);
        let mut ctx = self.ctx(id);
        ctx.you = p;
        ctx.x = self.choose_x(io, p, &ability.cost, &ctx)?;
        let Some(steps) = self.choose_steps(io, p, &ability.effect, &ctx)? else { return Ok(false) };
        if !self.pay(io, &ability.cost, ctx.x, p, &ctx)? {
            return Ok(false);
        }
        if ability.discard_source {
            self.discard(&[id]);
        }
        self.count_use(id, AbilityRef::Activated(index));
        if ability.once {
            self.card_mut(id).used_up.push(index);
        }
        let aimed = self.aimed(&steps);
        self.say(|g| format!("{} activates {}{aimed}", g.player(p).name, g.name(id)));
        let x = ctx.x;
        self.stack.push(StackItem { spell: None, ctx, steps, trigger: None, text: ability.text.clone() });
        io[usize::from(p.0)].stacked(self, p);
        if ability.discard_source {
            let cause = Cause { player: Some(p), x: Some(x), ..Cause::default() }
                .with(Key::Card, [Thing::Card(self.snap(id))])
                .with(Key::Player, [Thing::Player(p)]);
            self.happen_watched(TriggerType::Cycled, &cause);
        }
        self.dilemma_event();
        self.targets_event();
        self.moves_event();
        Ok(true)
    }

    /// Mana abilities do not use the stack.
    pub(crate) fn make_mana(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, index: usize) -> Result<bool, Stop> {
        let ability = Arc::clone(&self.card(id).rules.activated[index]);
        let mut ctx = self.ctx(id);
        ctx.you = p;
        if !self.pay(io, &ability.cost, 0, p, &ctx)? {
            return Ok(false);
        }
        self.run(io, &ability.effect.op, &mut ctx, &[])?;
        Ok(true)
    }

    fn choose_x(&self, io: Io<'_, '_>, p: PlayerId, cost: &Cost, ctx: &Ctx) -> Result<i32, Stop> {
        if !cost.mana.symbols.contains(&ManaSymbol::X) {
            return Ok(ctx.x);
        }
        let mana = |x: &i32| self.plan(&cost.mana, *x, p, &[], true).is_some();
        let possible = |x: &i32| self.can_pay(cost, *x, p, &Ctx { x: *x, ..ctx.clone() });
        let amounts: Vec<_> = (0..).take_while(mana).filter(possible).collect();
        let choices = amounts.iter().copied().map(Choice::Number).collect();
        let picked = self.ask(io, p, Question::X, Some(ctx.source.obj.id), choices, 1, 1)?;
        Ok(picked.first().map_or(0, |i| amounts[*i]))
    }

    fn aimed(&self, steps: &[Step]) -> String {
        let names: Vec<_> = steps.iter().flat_map(|s| &s.targets).map(|t| self.target_name(*t)).collect();
        if names.is_empty() { String::new() } else { format!(" targeting {}", names.join(", ")) }
    }

    // --- targets ---

    /// Whether every required target could be chosen.
    pub(crate) fn has_targets(&self, effect: &Effect, ctx: &Ctx) -> bool {
        let mut before: Vec<Target> = Vec::new();
        effect.chain().all(|e| {
            let modes = match &e.op {
                Op::Charm { min, repeat, .. } => {
                    let open = self.open_modes(e, ctx).len();
                    let min = usize::try_from(self.amount(min, ctx, &[])).unwrap_or(0);
                    open >= if *repeat { min.min(1) } else { min }
                }
                _ => true,
            };
            let targets = e.target.as_ref().is_none_or(|t| {
                let min = usize::try_from(self.amount(&t.min, ctx, &[])).unwrap_or(0);
                let enough = |ctx: &Ctx| self.largest_together(t, &self.legal_targets(t, ctx, &[])).len() >= min;
                // what the part before could target may matter here
                let possible = min == 0
                    || enough(ctx)
                    || before.iter().any(|b| enough(&Ctx { parent: vec![*b], targets: vec![*b], ..ctx.clone() }));
                before = self.legal_targets(t, ctx, &[]);
                possible
            });
            modes && targets
        })
    }

    /// Modes that can be chosen now.
    fn open_modes<'a>(&self, charm: &'a Effect, ctx: &Ctx) -> Vec<&'a (Arc<Effect>, String)> {
        let Op::Charm { modes, fresh, .. } = &charm.op else { return Vec::new() };
        let card = self.card(ctx.source.obj.id);
        let this = std::ptr::from_ref(charm) as usize;
        let used = |text: &String| match fresh {
            None => false,
            Some(fresh) => card
                .modes_chosen
                .iter()
                .any(|(of, t, turn)| *of == this && t == text && (*fresh == Fresh::EverSince || *turn == self.turn)),
        };
        modes.iter().filter(|(m, text)| !used(text) && self.has_targets(m, ctx)).collect()
    }

    pub(crate) fn legal_targets(&self, spec: &TargetSpec, ctx: &Ctx, steps: &[Step]) -> Vec<Target> {
        let mut out = Vec::new();
        if spec.zone == Zone::Battlefield {
            out.extend(self.alive().into_iter().map(Target::Player));
        }
        out.extend(self.cards_in(spec.zone).into_iter().map(|id| Target::Card(self.obj(id))));
        out.retain(|t| self.is_legal(*t, spec, ctx, steps));
        out
    }

    pub(crate) fn is_legal(&self, t: Target, spec: &TargetSpec, ctx: &Ctx, steps: &[Step]) -> bool {
        let mut known = None;
        if let Some(parent) = steps.iter().rev().find(|s| s.effect.target.is_some()) {
            let targets = steps.iter().flat_map(|s| &s.targets).copied().collect();
            known = Some(Ctx { parent: parent.targets.clone(), targets, ..ctx.clone() });
        }
        let ctx = known.as_ref().unwrap_or(ctx);
        if spec.unique && steps.iter().any(|s| s.targets.contains(&t)) {
            return false;
        }
        match t {
            Target::Player(p) => !self.player(p).lost && self.player_matches(&spec.filter, p, ctx),
            Target::Card(o) => {
                if !self.is_current(o) || self.card(o.id).zone != spec.zone {
                    return false;
                }
                let card = self.sized_snap(o.id);
                if card.zone == Zone::Stack && o == ctx.source.obj {
                    return false;
                }
                let protected = card.zone == Zone::Battlefield
                    && (card.now.kws.has(Kw::Shroud) || card.now.kws.has(Kw::Hexproof) && card.controller != ctx.you);
                // before anything is targeted, whoever will be could control it
                let whose = spec.whose.as_ref().filter(|d| !steps.is_empty() || **d != Defined::Targets);
                let right = whose.is_none_or(|d| self.defined_players(d, ctx, steps).contains(&card.controller));
                let aims = spec.targeting.as_ref().is_none_or(|f| {
                    let item = self.stack.iter().find(|i| i.spell == Some(o.id));
                    let mut targets = item.into_iter().flat_map(|i| &i.steps).flat_map(|s| &s.targets);
                    targets.any(|t| self.target_matches(f, *t, ctx))
                });
                !protected && right && aims && self.matches(&spec.filter, &card, ctx)
            }
        }
    }

    /// Whether a card can be a target along with another one.
    pub(crate) fn fit_together(&self, spec: &TargetSpec, a: Target, b: Target) -> bool {
        let (Target::Card(a), Target::Card(b)) = (a, b) else { return true };
        if a == b || spec.together.is_empty() {
            return true;
        }
        let (Some(a), Some(b)) = (self.known(a), self.known(b)) else { return true };
        let creature = |s: &Snap| s.types().is(CoreType::Creature) || s.types().is(CoreType::Kindred);
        let shares = || creature(&a) && creature(&b) && a.types().subtypes.iter().any(|t| b.types().has_subtype(t));
        spec.together.iter().all(|rule| match rule {
            Together::SameController => a.controller == b.controller,
            Together::DifferentControllers | Together::ForEachPlayer => a.controller != b.controller,
            Together::DifferentNames => a.rules.name != b.rules.name,
            Together::DifferentManaValues => mana_value(&a) != mana_value(&b),
            Together::SameToughness => a.now.toughness == b.now.toughness,
            Together::ShareCardType => CoreType::ALL.iter().any(|t| a.types().is(*t) && b.types().is(*t)),
            Together::ShareCreatureType => shares(),
            Together::NoSharedCreatureType => !shares(),
        })
    }

    /// As many of these as can be targets together, or close to that many.
    fn largest_together(&self, spec: &TargetSpec, legal: &[Target]) -> Vec<Target> {
        if spec.together.is_empty() {
            return legal.to_vec();
        }
        let from = |first: usize| {
            let mut out: Vec<Target> = Vec::new();
            for t in legal[first..].iter().chain(&legal[..first]) {
                if out.iter().all(|o| self.fit_together(spec, *o, *t)) {
                    out.push(*t);
                }
            }
            out
        };
        (0..legal.len()).map(from).max_by_key(Vec::len).unwrap_or_default()
    }

    /// Chooses modes and targets. `None` if a required target does not exist.
    pub(crate) fn choose_steps(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        effect: &Arc<Effect>,
        ctx: &Ctx,
    ) -> Result<Option<Vec<Step>>, Stop> {
        let mut steps = Vec::new();
        Ok(self.add_steps(io, p, effect, ctx, &mut steps)?.then_some(steps))
    }

    fn add_steps(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        effect: &Arc<Effect>,
        ctx: &Ctx,
        steps: &mut Vec<Step>,
    ) -> Result<bool, Stop> {
        let mut next = Some(effect);
        while let Some(e) = next {
            let (targets, shares) = match &e.target {
                Some(spec) => match self.choose_targets(io, p, e, spec, ctx, steps)? {
                    Some(chosen) => chosen,
                    None => return Ok(false),
                },
                None => Default::default(),
            };
            let controller = |t: &Target| if let Target::Card(o) = t { Some(self.card(o.id).controller) } else { None };
            let controllers = targets.iter().map(controller).collect();
            steps.push(Step { effect: Arc::clone(e), targets, shares, controllers });
            if let Op::Charm { min, max, repeat, .. } = &e.op {
                let size = |a| usize::try_from(self.amount(a, ctx, &[])).unwrap_or(0);
                let (min, max) = (size(min), size(max));
                let mut open = self.open_modes(e, ctx);
                if *repeat {
                    // each mode as often as it could be chosen, the same ones next to each other
                    open = open.into_iter().flat_map(|m| std::iter::repeat_n(m, max)).collect();
                }
                if open.len() < min {
                    return Ok(false);
                }
                let choices = open.iter().map(|(_, text)| Choice::Mode(text.clone())).collect();
                let source = Some(ctx.source.obj.id);
                let mut picked = self.ask(io, p, Question::Mode, source, choices, min, max.min(open.len()))?;
                // modes happen in printed order
                picked.sort_unstable();
                for i in picked {
                    if !self.add_steps(io, p, &open[i].0, ctx, steps)? {
                        return Ok(false);
                    }
                }
            }
            next = e.next.as_ref();
        }
        Ok(true)
    }

    pub(crate) fn choose_targets(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        effect: &Effect,
        spec: &TargetSpec,
        ctx: &Ctx,
        steps: &[Step],
    ) -> Result<Option<Aimed>, Stop> {
        let p = match &spec.chooser {
            None => p,
            Some(d) => {
                let open: Vec<_> = self.defined_players(d, ctx, steps).into_iter().map(Target::Player).collect();
                match self.choose_objects(io, p, ctx.source.obj.id, &open, (1, 1))?.first() {
                    Some(Target::Player(p)) => *p,
                    _ => return Ok(None),
                }
            }
        };
        let legal = self.legal_targets(spec, ctx, steps);
        let size = |a| usize::try_from(self.amount(a, ctx, steps)).unwrap_or(0);
        let most = self.largest_together(spec, &legal);
        let (min, mut max) = (size(&spec.min), size(&spec.max).min(most.len()));
        let total = match &effect.op {
            Op::Damage { amount, divided: true, .. } => Some(self.amount(amount, ctx, steps).max(0)),
            _ => spec.divide.as_ref().map(|n| self.amount(n, ctx, steps).max(0)),
        };
        if let Some(total) = total {
            // everything chosen gets at least one
            max = max.min(total as usize);
        }
        if legal.len() < min || max < min {
            return Ok(None);
        }
        let choices = legal.iter().map(|t| match t {
            Target::Card(o) => Choice::Card(o.id),
            Target::Player(p) => Choice::Player(*p),
        });
        let source = Some(ctx.source.obj.id);
        let part = steps.iter().filter(|s| s.effect.target.is_some()).count();
        let question = Question::Target { what: describe(&spec.filter), part, harmful: effect.is_harmful() };
        let choices: Vec<_> = choices.collect();
        let mut targets: Vec<Target> = Vec::new();
        for attempt in 0.. {
            let picked = self.ask(io, p, question.clone(), source, choices.clone(), min, max)?;
            targets = picked.into_iter().map(|i| legal[i]).collect();
            if targets.iter().all(|a| targets.iter().all(|b| self.fit_together(spec, *a, *b))) {
                break;
            }
            // they do not go together, so ask again, but not forever
            if attempt == 20 {
                targets = most.iter().copied().take(min.max(1).min(max)).collect();
                break;
            }
        }

        let mut shares = Vec::new();
        if let Some(mut left) = total {
            for (i, t) in targets.iter().enumerate() {
                let others = (targets.len() - i - 1) as i32;
                let share = if others == 0 {
                    left
                } else {
                    let choices = (1..=left - others).map(Choice::Number).collect();
                    let question = Question::Share(self.target_name(*t));
                    1 + self.ask(io, p, question, source, choices, 1, 1)?.first().map_or(0, |i| *i as i32)
                };
                shares.push(share);
                left -= share;
            }
        }
        Ok(Some((targets, shares)))
    }
}

/// A rough name for what a filter wants.
fn describe(f: &Filter) -> String {
    let names = f.0.iter().map(|a| match &a.base {
        Base::Any => "any target".to_owned(),
        Base::Core(t) => t.name().to_lowercase(),
        Base::Super(t) => t.name().to_lowercase(),
        Base::Sub(t) => t.clone(),
        base => format!("{base:?}").to_lowercase(),
    });
    names.collect::<Vec<_>>().join(" or ")
}
