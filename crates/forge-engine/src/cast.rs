//! Playing lands, casting spells, activating abilities and choosing targets.

use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::mana::ManaSymbol;

use crate::chars::{mana_value, same_creature_type, shares};
use crate::cost::{Bill, Of};
use crate::decide::{Agent, Choice, Question};
use crate::events::Arrival;
use crate::mana::ManaUse;
use crate::rules::{
    Activated, Base, Cost, Duration, Effect, Extra, Extras, Filter, Kw, Op, Phase, Prop, Shared, TargetLimit,
    TargetSpec, Whose, Zone,
};
use crate::state::{AbilityRef, CardId, Ctx, Game, Mana, PlayerId, Root, Snap, StackItem, Step, Target};
use crate::turn::Stop;

type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

/// Chosen targets and, for a divided effect, the share of each.
type Aimed = (Vec<Target>, Vec<i32>);

/// Nobody needs a larger X, and some could go on forever.
const MOST_X: i32 = 100;

impl Game {
    pub(crate) fn sorcery_time(&self, p: PlayerId) -> bool {
        self.active == p && matches!(self.phase, Phase::Main1 | Phase::Main2) && self.stack.is_empty()
    }

    /// Everything `p` can do with priority, passing first. Mana abilities only if `offer_mana`.
    pub(crate) fn actions(&self, p: PlayerId, offer_mana: bool) -> Vec<Choice> {
        let mut out = vec![Choice::Pass];
        let player = self.player(p);
        let split = |s: &StackItem| s.spell.is_some_and(|id| self.card(id).rules.kws.has(Kw::SplitSecond));
        let split_second = self.stack.iter().any(split);
        for &id in &player.hand {
            let rules = &self.card(id).rules;
            if rules.is(CoreType::Land) {
                if self.sorcery_time(p)
                    && player.land_plays.is_none_or(|n| i64::from(player.lands_played) < i64::from(n))
                {
                    out.push(Choice::PlayLand(id));
                }
            } else if !split_second && self.can_cast(p, id) {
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
            for &id in own(zone) {
                let own = self.card(id).controller == p;
                let usable = |a: &&Arc<Activated>| own || a.activator.is_some();
                for (i, a) in self.card(id).rules.activated.iter().enumerate().filter(|(_, a)| usable(a)) {
                    let mana = a.is_mana;
                    // these are normally used while paying
                    if a.zone == zone
                        && (!mana || offer_mana)
                        && (mana || !split_second)
                        && self.can_activate(p, id, i, a)
                    {
                        out.push(if mana { Choice::MakeMana(id, i) } else { Choice::Activate(id, i) });
                    }
                }
            }
        }
        out
    }

    fn can_cast(&self, p: PlayerId, id: CardId) -> bool {
        let rules = &self.card(id).rules;
        let instant = rules.is(CoreType::Instant) || self.has(id, Kw::Flash);
        if rules.mana_cost.is_none() || !(instant || self.sorcery_time(p)) {
            return false;
        }
        let ctx = self.ctx(id);
        // an extra payment or a promise can change how many targets are needed, and X which
        let mut promised = ctx.clone();
        Arc::make_mut(&mut promised.source).marks.gift = rules.gift.as_ref().and(self.opponents(p).first().copied());
        let promises = if rules.gift.is_some() { vec![ctx, promised] } else { vec![ctx] };
        let none = Extras::default();
        let mut ways = std::iter::once(none).chain(rules.optional.iter().map(|(e, _)| none.with(*e, 1)));
        ways.any(|extras| {
            let costs = self.spell_costs(id, extras);
            promises.iter().any(|ctx| {
                let ctx = Ctx { extras, ..ctx.clone() };
                costs.iter().any(|cost| self.can_start(p, cost, Of::Spell, rules.spell.as_deref(), &ctx))
            })
        })
    }

    /// Whether some X allows both paying the cost and choosing targets.
    fn can_start(&self, p: PlayerId, cost: &Cost, of: Of<'_>, effect: Option<&Effect>, ctx: &Ctx) -> bool {
        // discarding a card with mana value X, for example, need not work for every smaller X
        self.payable_x(p, cost, of, ctx, &mut |x| {
            let ctx = Ctx { x, ..ctx.clone() };
            effect.is_none_or(|e| self.has_targets(e, &ctx))
        })
    }

    /// Goes through every X that could be paid for until `found` says to stop, and whether it did.
    /// Costs without one are tried once.
    fn payable_x(&self, p: PlayerId, cost: &Cost, of: Of<'_>, ctx: &Ctx, found: &mut dyn FnMut(i32) -> bool) -> bool {
        let bill = Bill { ctx, payer: p, of, steps: None };
        if !cost.asks_x() {
            return self.can_pay(cost, &bill) && found(ctx.x);
        }
        let in_mana = cost.x.is_none() && cost.mana.symbols.contains(&ManaSymbol::X);
        for x in cost.x_min..=MOST_X {
            let ctx = Ctx { x, ..ctx.clone() };
            let bill = bill.with(&ctx);
            if self.can_pay(cost, &bill) {
                if found(x) {
                    return true;
                }
            } else if !in_mana || !self.can_pay_mana(cost, &bill) {
                break;
            }
        }
        false
    }

    fn can_activate(&self, p: PlayerId, id: CardId, index: usize, a: &Activated) -> bool {
        self.usable_now(p, id, index, a)
            && self.can_start(p, &a.cost, Of::Ability(a), Some(&a.effect), &Ctx { you: p, ..self.ctx(id) })
    }

    pub(crate) fn uses(&self, id: CardId, ability: AbilityRef) -> u32 {
        self.card(id).uses.iter().find(|(a, _)| *a == ability).map_or(0, |(_, n)| *n)
    }

    pub(crate) fn count_use(&mut self, id: CardId, ability: AbilityRef) {
        let card = self.card_mut(id);
        for uses in [&mut card.uses, &mut card.uses_ever] {
            match uses.iter_mut().find(|(a, _)| *a == ability) {
                Some((_, n)) => *n += 1,
                None => uses.push((ability, 1)),
            }
        }
    }

    /// What casting it costs with these extras, for each thing that can be paid in addition.
    fn spell_costs(&self, id: CardId, extras: Extras) -> Vec<Cost> {
        let rules = &self.card(id).rules;
        let mut cost = rules.extra_cost.clone();
        if let Some(mana) = &rules.mana_cost {
            cost.add(&Cost { mana: mana.clone(), ..Cost::default() }, true);
        }
        for (extra, more) in &rules.optional {
            for _ in 0..extras.get(*extra) {
                cost.add(more, true);
            }
        }
        if rules.one_of.is_empty() {
            return vec![cost];
        }
        let with = |(_, more): &(String, Cost)| {
            let mut cost = cost.clone();
            cost.add(more, true);
            cost
        };
        rules.one_of.iter().map(with).collect()
    }

    /// Asks which extra costs to pay and, if one of several has to be paid, which.
    fn choose_costs(&self, io: Io<'_, '_>, p: PlayerId, id: CardId, ctx: &mut Ctx) -> Result<Option<Cost>, Stop> {
        let rules = &self.card(id).rules;
        for (extra, _) in &rules.optional {
            let can = |n: i32| {
                let ctx = Ctx { extras: ctx.extras.with(*extra, n), ..ctx.clone() };
                self.spell_costs(id, ctx.extras).iter().any(|c| self.can_start(p, c, Of::Spell, None, &ctx))
            };
            let n = if extra.repeats() {
                let choices: Vec<_> =
                    std::iter::once(0).chain((1..=MOST_X).take_while(|n| can(*n))).map(Choice::Number).collect();
                self.ask(io, p, Question::Times(*extra), Some(id), choices, 1, 1)?.first().map_or(0, |i| *i as i32)
            } else {
                i32::from(can(1) && self.ask_yes(io, p, Question::Extra(*extra), Some(id))?)
            };
            ctx.extras = ctx.extras.with(*extra, n);
        }
        let costs = self.spell_costs(id, ctx.extras);
        if rules.one_of.is_empty() {
            return Ok(costs.into_iter().next());
        }
        let open = |c: &&(Cost, &(String, Cost))| self.can_start(p, &c.0, Of::Spell, None, ctx);
        let all: Vec<_> = costs.into_iter().zip(&rules.one_of).collect();
        let open: Vec<_> = all.iter().filter(open).collect();
        let choices = open.iter().map(|(_, (text, _))| Choice::Text(text.clone())).collect();
        let picked = self.ask(io, p, Question::OneCost, Some(id), choices, 1, 1)?;
        Ok(picked.first().map(|i| open[*i].0.clone()))
    }

    pub(crate) fn play_land(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId) -> Result<(), Stop> {
        self.player_mut(p).lands_played += 1;
        self.say(|g| format!("{} plays {}", g.player(p).name, g.name(id)));
        let mut how = Arrival::default();
        self.choose_entry(io, &[id], &mut how)?;
        self.move_cards_with(&[id], Zone::Battlefield, how);
        Ok(())
    }

    /// Cards in hand whose text this spell gains, with what that costs. Java: `AbilityUtils.addSpliceEffects`.
    fn choose_splices(&self, io: Io<'_, '_>, p: PlayerId, id: CardId) -> Result<Vec<(Arc<Effect>, Cost)>, Stop> {
        let spell = self.snap(id);
        let fits = |c: &CardId| {
            let splice = self.card(*c).rules.splice.as_ref();
            *c != id && splice.is_some_and(|(onto, _)| self.matches(onto, &spell, &self.ctx(*c)))
        };
        let choices: Vec<_> = self.player(p).hand.iter().copied().filter(fits).map(Choice::Card).collect();
        let n = choices.len();
        let chosen = self.ask_cards(io, p, Question::Splice, Some(id), choices, 0, n)?;
        let of = |c: CardId| {
            let rules = &self.card(c).rules;
            Some((rules.spell.clone()?, rules.splice.as_ref()?.1.clone()))
        };
        Ok(chosen.into_iter().filter_map(of).collect())
    }

    /// CR 601.2. False if it could not be completed; the caller then undoes everything.
    pub(crate) fn cast(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId) -> Result<bool, Stop> {
        let rules = Arc::clone(&self.card(id).rules);
        let mut ctx = self.ctx(id);
        let Some(mut cost) = self.choose_costs(io, p, id, &mut ctx)? else { return Ok(false) };
        let mut gift = None;
        if rules.gift.is_some() {
            let others = self.opponents(p);
            let choices = others.iter().copied().map(Choice::Player).collect();
            gift = self.ask(io, p, Question::Gift, Some(id), choices, 0, 1)?.first().map(|i| others[*i]);
        }
        let spliced = self.choose_splices(io, p, id)?;
        for (_, more) in &spliced {
            cost.add(more, true);
        }
        ctx.x = self.choose_x(io, p, &cost, Of::Spell, &ctx)?;
        self.move_cards(&[id], Zone::Stack);
        let card = self.card_mut(id);
        (card.extras, card.x_paid, card.controller) = (ctx.extras, ctx.x, p);
        card.marks.gift = gift;
        ctx.source = self.snap(id);

        let mut steps = match &rules.spell {
            Some(effect) => match self.choose_steps(io, p, effect, &ctx)? {
                Some(steps) => steps,
                None => return Ok(false),
            },
            None => Vec::new(),
        };
        // what is spliced onto a spell with modes is paid for and lost: `CharmEffect.makeChoices` starts by
        // taking away every effect that follows
        let modal = rules.spell.as_ref().is_some_and(|e| matches!(e.op, Op::Charm { .. }));
        for (effect, _) in spliced.iter().filter(|_| !modal) {
            if !self.add_steps(io, p, effect, &ctx, &mut steps)? {
                return Ok(false);
            }
        }
        if let Some(x) = &cost.x {
            ctx.x = self.amount(x, &ctx, &steps).max(0);
            self.card_mut(id).x_paid = ctx.x;
            ctx.source = self.snap(id);
        }
        let bill = Bill { ctx: &ctx, payer: p, of: Of::Spell, steps: Some(&steps) };
        let Some(receipt) = self.pay(io, &cost, &bill, None)? else { return Ok(false) };
        self.spent_on(&receipt.mana, &bill);
        let spent = i32::try_from(receipt.mana.len()).unwrap_or(0);
        ctx.spent = Arc::new(receipt.mana);
        ctx.source = self.snap(id);
        ctx.paid = receipt.cards;
        let aimed = self.aimed(&steps);
        self.say(|g| format!("{} casts {}{aimed}", g.player(p).name, rules.name));
        self.stack.push(StackItem { spell: Some(id), ctx, steps, trigger: None, text: rules.name.clone() });
        io[usize::from(p.0)].stacked(self, p);
        self.expend(p, spent);
        self.cast_event(id, p);
        self.targets_event();
        Ok(true)
    }

    pub(crate) fn activate(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, index: usize) -> Result<bool, Stop> {
        let ability = Arc::clone(&self.card(id).rules.activated[index]);
        let used = AbilityRef::activated(&self.card(id).rules, index);
        let mut ctx = self.ctx(id);
        ctx.root = Some(Root::Activated(Arc::clone(&ability)));
        ctx.you = p;
        ctx.x = self.choose_x(io, p, &ability.cost, Of::Ability(&ability), &ctx)?;
        let Some(steps) = self.choose_steps(io, p, &ability.effect, &ctx)? else { return Ok(false) };
        if let Some(x) = &ability.cost.x {
            ctx.x = self.amount(x, &ctx, &steps).max(0);
        }
        let bill = Bill { ctx: &ctx, payer: p, of: Of::Ability(&ability), steps: Some(&steps) };
        let Some(receipt) = self.pay(io, &ability.cost, &bill, None)? else { return Ok(false) };
        ctx.spent = Arc::new(receipt.mana);
        ctx.paid = receipt.cards;
        self.count_use(id, used);
        let aimed = self.aimed(&steps);
        self.say(|g| format!("{} activates {}{aimed}", g.player(p).name, g.name(id)));
        self.stack.push(StackItem { spell: None, ctx, steps, trigger: None, text: ability.text.clone() });
        io[usize::from(p.0)].stacked(self, p);
        self.targets_event();
        Ok(true)
    }

    /// Mana abilities do not use the stack.
    pub(crate) fn make_mana(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, index: usize) -> Result<bool, Stop> {
        let ability = Arc::clone(&self.card(id).rules.activated[index]);
        let ctx = Ctx { you: p, ..self.ctx(id) };
        let x = self.choose_x(io, p, &ability.cost, Of::Ability(&ability), &ctx)?;
        let mut u = ManaUse { card: id, ability: index, made: Vec::new(), x };
        io[usize::from(p.0)].mana_use(self, p, &mut u);
        self.use_mana(io, p, &u, None)
    }

    /// What special mana does to the spell it was spent on (Java: `applyPayingManaEffects`).
    fn spent_on(&mut self, mana: &[Mana], bill: &Bill<'_>) {
        let id = bill.source();
        self.card_mut(id).spent = Arc::new(mana.to_vec());
        for m in mana {
            let Some(spec) = &m.spec else { continue };
            let ctx = self.ctx_of(Arc::clone(&m.source));
            let card = self.snap(id);
            if let Some((f, kind, n)) = &spec.counters
                && self.matches(f, &card, &ctx)
            {
                let n = self.amount(n, &ctx, &[]);
                self.card_mut(id).enters_with.push((kind.clone(), n));
            }
            if spec.no_counter.as_ref().is_some_and(|f| self.matches(f, &card, &ctx)) {
                self.card_mut(id).cant_be_countered = true;
            }
            if let Some((f, kws, duration)) = &spec.keywords
                && self.sa_matches(f, bill, &ctx)
            {
                self.card_mut(id).gains.push((*kws, *duration == Duration::EndOfTurn));
            }
        }
    }

    fn choose_x(&self, io: Io<'_, '_>, p: PlayerId, cost: &Cost, of: Of<'_>, ctx: &Ctx) -> Result<i32, Stop> {
        if !cost.asks_x() {
            return Ok(ctx.x);
        }
        let mut amounts = Vec::new();
        self.payable_x(p, cost, of, ctx, &mut |x| {
            amounts.push(x);
            false
        });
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
        effect.chain().all(|e| {
            let modes = match &e.op {
                Op::Charm { modes, min, .. } => modes.iter().filter(|(m, _)| self.has_targets(m, ctx)).count() >= *min,
                _ => true,
            };
            let targets = e.target.as_ref().is_none_or(|t| {
                let min = usize::try_from(self.amount(&t.min, ctx, &[])).unwrap_or(0);
                // what depends on targets chosen before this one is only known while choosing
                min == 0 || depends_on_targets(t) || self.enough_targets(t, ctx, min)
            });
            modes && targets
        })
    }

    pub(crate) fn legal_targets(&self, spec: &TargetSpec, ctx: &Ctx, steps: &[Step]) -> Vec<Target> {
        let mut out: Vec<_> = self.alive().into_iter().map(Target::Player).collect();
        for zone in &spec.zones {
            out.extend(self.cards_in(*zone).into_iter().map(|id| Target::Card(self.obj(id))));
        }
        out.retain(|t| self.is_legal(*t, spec, ctx, steps, &[]));
        out
    }

    /// Whether `min` legal targets that go together exist.
    fn enough_targets(&self, spec: &TargetSpec, ctx: &Ctx, min: usize) -> bool {
        fn more(g: &Game, spec: &TargetSpec, ctx: &Ctx, legal: &[Target], have: &mut Vec<Target>, min: usize) -> bool {
            have.len() >= min
                || legal.iter().enumerate().any(|(i, t)| {
                    g.within_limits(*t, spec, ctx, &[], have) && {
                        have.push(*t);
                        let found = more(g, spec, ctx, &legal[i + 1..], have, min);
                        have.pop();
                        found
                    }
                })
        }
        let legal = self.legal_targets(spec, ctx, &[]);
        legal.len() >= min && (spec.limits.is_empty() || more(self, spec, ctx, &legal, &mut Vec::new(), min))
    }

    /// Whether a target still has the controller it was chosen for, if that matters.
    pub(crate) fn kept_controller(&self, t: Target, spec: &TargetSpec, step: &Step) -> bool {
        let Target::Card(o) = t else { return true };
        let now = (o.id, self.card(o.id).controller);
        !spec.limits.contains(&TargetLimit::EachPlayer) || step.controllers.contains(&now)
    }

    /// Whether a target goes together with the others of the same effect.
    fn within_limits(&self, t: Target, spec: &TargetSpec, ctx: &Ctx, steps: &[Step], others: &[Target]) -> bool {
        let Target::Card(o) = t else { return true };
        let Some(card) = self.known(o) else { return false };
        let others: Vec<_> = others
            .iter()
            .filter_map(|t| match t {
                Target::Card(c) if *c != o => self.known(*c),
                _ => None,
            })
            .collect();
        let size = |s: &Arc<Snap>| s.now.power;
        spec.limits.iter().all(|l| match l {
            TargetLimit::ControllerIn(d) => self.defined_players(d, ctx, steps).contains(&card.controller),
            TargetLimit::SameController => others.iter().all(|c| c.controller == card.controller),
            TargetLimit::DifferentControllers => others.iter().all(|c| c.controller != card.controller),
            TargetLimit::EachPlayer => others.iter().all(|c| c.controller != card.controller),
            TargetLimit::DifferentManaValue => others.iter().all(|c| mana_value(c) != mana_value(&card)),
            TargetLimit::DifferentNames => others.iter().all(|c| c.rules.name != card.rules.name),
            TargetLimit::SameCardType => others.iter().all(|c| shares(Shared::CardType, c, &card)),
            TargetLimit::TypeOf(d, kinds) => self.defined_cards(d, ctx, steps).iter().all(|o| {
                let other = self.snap(o.id);
                if kinds.is_empty() {
                    shares(Shared::CardType, &other, &card)
                } else {
                    kinds.iter().any(|t| card.types().is(*t) && other.types().is(*t))
                }
            }),
            TargetLimit::SameCreatureType => others.iter().all(|c| same_creature_type(c, &card)),
            TargetLimit::TotalManaValue(n) => {
                others.iter().map(|c| mana_value(c)).sum::<i32>() + mana_value(&card) <= self.amount(n, ctx, steps)
            }
            TargetLimit::TotalPower(n) => {
                others.iter().map(size).sum::<i32>() + size(&card) <= self.amount(n, ctx, steps)
            }
            TargetLimit::Kind(f) => self.matches(f, &card, ctx),
        })
    }

    /// `others` are targets of the same effect, which can rule this one out.
    pub(crate) fn is_legal(&self, t: Target, spec: &TargetSpec, ctx: &Ctx, steps: &[Step], others: &[Target]) -> bool {
        if spec.unique && steps.iter().any(|s| s.targets.contains(&t)) {
            return false;
        }
        // once they are chosen, it only matters that nobody else controls them
        let each_player = spec.limits.contains(&TargetLimit::EachPlayer);
        // filters can refer to what was targeted before
        let before: Vec<_> = steps.iter().flat_map(|s| &s.targets).copied().collect();
        let ctx = &if before.is_empty() { ctx.clone() } else { Ctx { targets: before, ..ctx.clone() } };
        match t {
            Target::Player(p) => {
                let kws = self.player(p).kws;
                let protected = kws.has(Kw::Shroud) || kws.has(Kw::Hexproof) && p != ctx.you;
                !self.player(p).lost && !protected && self.player_matches(&spec.filter, p, ctx)
            }
            Target::Card(o) => {
                if !self.is_current(o)
                    || !spec.zones.contains(&self.card(o.id).zone)
                    || !self.within_limits(t, spec, ctx, steps, if each_player { &[] } else { others })
                {
                    return false;
                }
                let card = self.snap(o.id);
                if card.zone == Zone::Stack && o == ctx.source.obj {
                    return false;
                }
                let protected = card.zone == Zone::Battlefield
                    && (card.now.kws.has(Kw::Shroud) || card.now.kws.has(Kw::Hexproof) && card.controller != ctx.you);
                !protected
                    && !(card.zone == Zone::Battlefield && self.guarded_from_targets(o.id, ctx))
                    && self.matches(&spec.filter, &card, ctx)
            }
        }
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
            let cards = targets.iter().filter_map(|t| match t {
                Target::Card(o) => Some((o.id, self.card(o.id).controller)),
                Target::Player(_) => None,
            });
            let controllers = cards.collect();
            steps.push(Step { effect: Arc::clone(e), targets, controllers, shares });
            if let Op::Charm { modes, min, max } = &e.op {
                let open: Vec<_> = modes.iter().filter(|(m, _)| self.has_targets(m, ctx)).collect();
                if open.len() < *min && ctx.extras.get(Extra::Entwine) == 0 {
                    return Ok(false);
                }
                let choices = open.iter().map(|(_, text)| Choice::Mode(text.clone())).collect();
                let source = Some(ctx.source.obj.id);
                let all = ctx.extras.get(Extra::Entwine) > 0;
                let mut picked = if all {
                    (0..open.len()).collect()
                } else {
                    self.ask(io, p, Question::Mode, source, choices, *min, (*max).min(open.len()))?
                };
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

    fn choose_targets(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        effect: &Effect,
        spec: &TargetSpec,
        ctx: &Ctx,
        steps: &[Step],
    ) -> Result<Option<Aimed>, Stop> {
        let legal = self.legal_targets(spec, ctx, steps);
        // how many there can be may depend on what was targeted before
        let ctx = &Ctx { targets: steps.iter().flat_map(|s| &s.targets).copied().collect(), ..ctx.clone() };
        let size = |a| usize::try_from(self.amount(a, ctx, steps)).unwrap_or(0);
        let (min, mut max) = (size(&spec.min), size(&spec.max).min(legal.len()));
        let total = match &effect.op {
            Op::Damage { amount, divided: true, .. } => Some(self.amount(amount, ctx, steps).max(0)),
            _ => None,
        };
        if let Some(total) = total {
            // everything chosen gets at least one
            max = max.min(total as usize);
        }
        if legal.len() < min || max < min {
            return Ok(None);
        }
        let choices = |legal: &[Target]| {
            let choice = |t: &Target| match t {
                Target::Card(o) => Choice::Card(o.id),
                Target::Player(p) => Choice::Player(*p),
            };
            legal.iter().map(choice).collect::<Vec<_>>()
        };
        let source = Some(ctx.source.obj.id);
        let part = steps.iter().filter(|s| s.effect.target.is_some()).count();
        let harmful = effect.is_harmful();
        let question = |chosen| Question::Target { what: describe(&spec.filter), part, chosen, harmful };
        let mut targets: Vec<Target> = Vec::new();
        if spec.limits.is_empty() || max <= 1 {
            let picked = self.ask(io, p, question(0), source, choices(&legal), min, max)?;
            targets.extend(picked.into_iter().map(|i| legal[i]));
        } else {
            // each one decides what can go with it
            while targets.len() < max {
                let fits = |t: &&Target| !targets.contains(t) && self.within_limits(**t, spec, ctx, steps, &targets);
                let open: Vec<_> = legal.iter().filter(fits).copied().collect();
                let needed = usize::from(targets.len() < min);
                if open.len() < needed {
                    return Ok(None);
                }
                let picked = self.ask(io, p, question(targets.len()), source, choices(&open), needed, 1)?;
                let Some(i) = picked.first() else { break };
                targets.push(open[*i]);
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

/// Whether what is legal depends on what earlier parts of the spell or ability target.
fn depends_on_targets(spec: &TargetSpec) -> bool {
    use crate::rules::Defined as D;
    fn refers(d: &D) -> bool {
        match d {
            D::Targets | D::AllTargets | D::ParentTargets => true,
            D::Now(d) | D::ControllerOf(d) | D::OwnerOf(d) | D::HostOf(d) | D::AttachmentsOf(d) | D::Where(d, _) => {
                refers(d)
            }
            D::All(list) => list.iter().any(refers),
            _ => false,
        }
    }
    spec.limits.iter().any(|l| matches!(l, TargetLimit::ControllerIn(d) if refers(d)))
        || spec.filter.0.iter().flat_map(|a| &a.props).any(|(_, p)| match p {
            Prop::ControlledBy(Whose::Defined(d)) | Prop::OwnedBy(Whose::Defined(d)) | Prop::In(d) => refers(d),
            Prop::Shares(_, Some(d)) => refers(d),
            Prop::AttachedTo(w) => matches!(&**w, Whose::Defined(d) if refers(d)),
            _ => false,
        })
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
