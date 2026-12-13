//! Playing lands, casting spells, activating abilities and choosing targets.

use std::sync::Arc;

use forge_cards::mana::ManaSymbol;
use forge_cards::{CoreType, TriggerType};

use crate::chars::{mana_value, same_creature_type, shares};
use crate::decide::{Agent, Choice, Question};
use crate::rules::{
    Activated, Base, Cost, Effect, Filter, Fresh, Kw, Op, Phase, Prop, Shared, TargetLimit, TargetSpec, Whose, Zone,
};
use crate::state::{AbilityRef, CardId, Cause, Ctx, Game, PlayerId, Root, Snap, StackItem, Step, Target};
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
            let usable = |id: &&CardId| self.card(**id).controller == p && self.card(**id).detained.is_empty();
            for &id in own(zone).iter().filter(usable) {
                for (i, a) in self.card(id).rules.activated.iter().enumerate() {
                    let mana = matches!(a.effect.op, Op::Mana(_));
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
        // paying the kicker can change how many targets are needed, and X which
        let mut promised = ctx.clone();
        Arc::make_mut(&mut promised.source).marks.gift = rules.gift.as_ref().and(self.opponents(p).first().copied());
        let ways = if rules.gift.is_some() { vec![ctx, promised] } else { vec![ctx] };
        [false, true].into_iter().filter(|kicked| !kicked || rules.kicker.is_some()).any(|kicked| {
            let cost = self.spell_cost(id, kicked);
            let can = |ctx: &Ctx| self.can_start(p, &cost, rules.spell.as_deref(), &Ctx { kicked, ..ctx.clone() });
            ways.iter().any(can)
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
        let used = self.uses(id, AbilityRef::activated(&self.card(id).rules, index));
        if a.sorcery_speed && !self.sorcery_time(p)
            || a.your_turn && self.active != p
            || a.first_combat && self.combats > u32::from(self.combat.is_some())
            || a.per_turn.is_some_and(|n| used >= n)
            || a.loyalty && self.used_loyalty(id)
            || a.once && self.is_used_up(id, index)
        {
            return false;
        }
        let ctx = self.ctx(id);
        self.all_hold(&a.conditions, &ctx) && self.can_start(p, &self.activation_cost(id, a), Some(&a.effect), &ctx)
    }

    /// Java: the part about power-up in `CostAdjustment.adjust`.
    fn activation_cost(&self, id: CardId, a: &Activated) -> Cost {
        let mut cost = a.cost.clone();
        let c = self.card(id);
        if a.power_up && c.entered_turn == self.turn {
            for symbol in c.rules.mana_cost.iter().flat_map(|m| &m.symbols).filter(|s| **s != ManaSymbol::X) {
                match cost.mana.symbols.iter().position(|s| s == symbol) {
                    Some(i) => drop(cost.mana.symbols.remove(i)),
                    None => cost.mana.generic -= symbol.mana_value(),
                }
            }
            cost.mana.generic -= c.rules.mana_cost.as_ref().map_or(0, |m| m.generic);
            cost.mana.generic = cost.mana.generic.max(0);
        }
        cost
    }

    /// Whether it has used an ability that works only once.
    pub fn is_used_up(&self, id: CardId, index: usize) -> bool {
        let card = self.card(id);
        card.used_up.contains(&AbilityRef::activated(&card.rules, index))
    }

    /// Whether one of its loyalty abilities was activated this turn.
    fn used_loyalty(&self, id: CardId) -> bool {
        let c = self.card(id);
        let loyal = |i: &usize| c.rules.activated[*i].loyalty;
        let mut own = (0..c.rules.activated.len()).filter(loyal).map(|i| AbilityRef::activated(&c.rules, i));
        own.any(|a| c.uses.iter().any(|(used, _)| *used == a))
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
        // Java: after `playChosenSpellAbility` in `PhaseHandler`
        let moved = self.moved_apart(|g| drop(g.move_cards(&[id], Zone::Battlefield)));
        let card = self.snap(id);
        self.card_event(TriggerType::LandPlayed, card, Some(p));
        self.batch = moved;
        self.moves_event();
    }

    /// CR 601.2. False if it could not be completed; the caller then undoes everything.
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

    pub(crate) fn cast(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId) -> Result<bool, Stop> {
        let rules = Arc::clone(&self.card(id).rules);
        let mut ctx = self.ctx(id);
        if rules.kicker.is_some() && self.can_pay(&self.spell_cost(id, true), 0, p, &ctx) {
            ctx.kicked = self.ask_yes(io, p, Question::Kick, Some(id))?;
        }
        let mut gift = None;
        if rules.gift.is_some() {
            let others = self.opponents(p);
            let choices = others.iter().copied().map(Choice::Player).collect();
            gift = self.ask(io, p, Question::Gift, Some(id), choices, 0, 1)?.first().map(|i| others[*i]);
        }
        let spliced = self.choose_splices(io, p, id)?;
        let mut cost = self.spell_cost(id, ctx.kicked);
        for (_, more) in &spliced {
            cost.mana.generic += more.mana.generic;
            cost.mana.symbols.extend(&more.mana.symbols);
        }
        ctx.x = self.choose_x(io, p, &cost, &ctx)?;
        let moved = self.moved_apart(|g| drop(g.move_cards(&[id], Zone::Stack)));
        let card = self.card_mut(id);
        (card.kicked, card.x_paid, card.controller) = (ctx.kicked, ctx.x, p);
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
        if !self.pay(io, &cost, ctx.x, p, &ctx)? {
            return Ok(false);
        }
        let aimed = self.aimed(&steps);
        self.say(|g| format!("{} casts {}{aimed}", g.player(p).name, rules.name));
        self.stack.push(StackItem {
            spell: Some(id),
            ctx,
            steps,
            trigger: None,
            loyalty: false,
            text: rules.name.clone(),
        });
        io[usize::from(p.0)].stacked(self, p);
        self.dilemma_event();
        self.cast_event(id, p);
        self.targets_event();
        self.moves_event();
        self.batch = moved;
        self.moves_event();
        Ok(true)
    }

    pub(crate) fn activate(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, index: usize) -> Result<bool, Stop> {
        let ability = Arc::clone(&self.card(id).rules.activated[index]);
        let used = AbilityRef::activated(&self.card(id).rules, index);
        let mut ctx = self.ctx(id);
        ctx.root = Some(Root::Activated(Arc::clone(&ability)));
        ctx.you = p;
        let cost = self.activation_cost(id, &ability);
        ctx.x = self.choose_x(io, p, &cost, &ctx)?;
        let Some(steps) = self.choose_steps(io, p, &ability.effect, &ctx)? else { return Ok(false) };
        if !self.pay(io, &cost, ctx.x, p, &ctx)? {
            return Ok(false);
        }
        if ability.discard_source {
            self.discard(&[id]);
        }
        self.count_use(id, used);
        if ability.once {
            self.card_mut(id).used_up.push(used);
        }
        let aimed = self.aimed(&steps);
        self.say(|g| format!("{} activates {}{aimed}", g.player(p).name, g.name(id)));
        let x = ctx.x;
        let (loyalty, text) = (ability.loyalty, ability.text.clone());
        self.stack.push(StackItem { spell: None, ctx, steps, trigger: None, loyalty, text });
        io[usize::from(p.0)].stacked(self, p);
        self.activated_event();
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
                // what depends on targets chosen before this one is only known while choosing
                min == 0 || depends_on_targets(t) || self.enough_targets(t, ctx, min)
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
            TargetLimit::NoSharedCreatureType => !others.iter().any(|c| same_creature_type(c, &card)),
            TargetLimit::SameToughness => others.iter().all(|c| c.now.toughness == card.now.toughness),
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
        let parent =
            steps.iter().rev().find(|s| s.effect.target.is_some()).map_or_else(Vec::new, |s| s.targets.clone());
        let ctx = &if before.is_empty() { ctx.clone() } else { Ctx { targets: before, parent, ..ctx.clone() } };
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
                let aims = spec.targeting.as_ref().is_none_or(|f| {
                    let item = self.stack.iter().find(|i| i.spell == Some(o.id));
                    let mut targets = item.into_iter().flat_map(|i| &i.steps).flat_map(|s| &s.targets);
                    targets.any(|t| self.target_matches(f, *t, ctx))
                });
                !protected
                    && !(card.zone == Zone::Battlefield && self.guarded_from_targets(o.id, ctx))
                    && aims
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
            let controllers = self.controllers(&targets);
            steps.push(Step { effect: Arc::clone(e), targets, controllers, shares });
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

    /// Who controls the cards among these.
    pub(crate) fn controllers(&self, targets: &[Target]) -> Vec<(CardId, PlayerId)> {
        let cards = targets.iter().filter_map(|t| match t {
            Target::Card(o) => Some((o.id, self.card(o.id).controller)),
            Target::Player(_) => None,
        });
        cards.collect()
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
        // how many there can be may depend on what was targeted before
        let ctx = &Ctx { targets: steps.iter().flat_map(|s| &s.targets).copied().collect(), ..ctx.clone() };
        let size = |a| usize::try_from(self.amount(a, ctx, steps)).unwrap_or(0);
        let (min, mut max) = (size(&spec.min), size(&spec.max).min(legal.len()));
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
