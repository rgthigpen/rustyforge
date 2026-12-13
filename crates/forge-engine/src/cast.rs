//! Playing lands, casting spells, activating abilities and choosing targets.

use std::sync::Arc;

use forge_cards::mana::{ManaCost, ManaSymbol};
use forge_cards::script::Layout;
use forge_cards::{CoreType, Supertype, TriggerType};

use crate::chars::{mana_value, same_creature_type, shares};
use crate::decide::{Agent, Choice, Question};
use crate::effects::play::{Price, Terms};
use crate::events::{Arrival, By};
use crate::rules::{
    Activated, Alt, Base, CardRules, Cost, Effect, Face, Filter, Fresh, Kw, Op, Pays, Permit, Phase, Prop, Shared,
    TargetLimit, TargetSpec, Way, Whose, Zone,
};
use crate::state::{
    AbilityKind, AbilityRef, CardId, Cast, Cause, Ctx, Game, PlayerId, Root, Snap, StackItem, Step, Target,
};
use crate::turn::Stop;
use crate::watched::{Key, Thing};

type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

/// Chosen targets and, for a divided effect, the share of each.
type Aimed = (Vec<Target>, Vec<i32>);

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
        let others = self.players.iter().flat_map(|o| &o.exile).filter(|id| !player.exile.contains(id));
        let own = player.hand.iter().chain(&player.graveyard).chain(&player.exile).chain(player.library.first());
        for id in own.chain(others).copied() {
            for way in self.ways(p, id) {
                let usual = way == Way::default();
                if way.alt.is_none() && self.as_face(id, way.face).rules.is(CoreType::Land) {
                    if self.sorcery_time(p) && self.has_land_play(p) && !self.cant_play_land(p, id) {
                        out.push(if usual { Choice::PlayLand(id) } else { Choice::PlayLandAs(id, way) });
                    }
                } else if !split_second && self.can_cast(p, id, way) {
                    out.push(if usual { Choice::Cast(id) } else { Choice::CastAs(id, way) });
                }
            }
        }
        let own = |zone: Zone| -> &[CardId] {
            match zone {
                Zone::Battlefield => &self.battlefield,
                Zone::Hand => &player.hand,
                Zone::Command => &player.command,
                _ => &player.graveyard,
            }
        };
        out.extend(self.specials(p).into_iter().map(|(id, kind)| Choice::Special(id, kind)));
        for zone in [Zone::Battlefield, Zone::Hand, Zone::Graveyard, Zone::Command] {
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

    /// Every way to play a card that its zone allows `p`, whether or not it could be paid for now.
    /// Java: `Card.getAllPossibleAbilities`.
    fn ways(&self, p: PlayerId, id: CardId) -> Vec<Way> {
        let c = self.card(id);
        let mut faces = vec![Face::Original];
        match c.whole.layout {
            Layout::Split => faces.extend([Face::LeftSplit, Face::RightSplit]),
            Layout::Modal => faces.push(Face::Backside),
            Layout::Adventure | Layout::Omen => faces.push(Face::Secondary),
            _ => {}
        }
        let mut out = Vec::new();
        if let Some(permanent) = c.prepared_by {
            if c.zone == Zone::Exile && self.card(permanent).controller == p {
                out.push(Way { face: Face::PreparedSpell, alt: None, permit: Some(Permit::Prepared) });
            }
            return out;
        }
        let warped = c.zone == Zone::Exile && c.warped && c.owner == p && c.entered_turn < self.turn;
        let allowed = warped || c.zone == Zone::Exile && c.adventurer == Some(p);
        for face in faces {
            if c.whole.face(face).is_none() {
                continue;
            }
            // something can have taken its abilities away
            let now = self.as_face(id, face);
            let rules = &now.rules;
            let halves = face == Face::Original && c.whole.layout == Layout::Split;
            let way = Way { face, alt: None, permit: None };
            let home = if rules.aftermath { Zone::Graveyard } else { Zone::Hand };
            if c.zone == home && c.owner == p && !halves {
                out.push(way);
            }
            let usual = (!halves && (!rules.aftermath || c.zone == Zone::Graveyard)).then_some(None);
            let listed = rules.ways.iter().enumerate().filter(|(_, alt)| alt.is_spell()).map(|(i, _)| Some(i));
            for alt in usual.into_iter().chain(listed) {
                let way = Way { alt, ..way };
                for permit in self.permits(p, &self.as_face(id, self.face_cast(id, way)), allowed) {
                    let fits = match self.permit_terms(Some(permit)).map(|t| t.price) {
                        Some(Price::Free) => alt.is_none_or(|i| rules.ways[i].can_be_free()),
                        Some(Price::Instead(_)) => alt.is_none_or(|i| rules.ways[i].takes_other_cost()),
                        Some(Price::Usual) | None => true,
                    };
                    if fits {
                        out.push(Way { permit: Some(permit), ..way });
                    }
                }
            }
            let adventurer = c.zone == Zone::Exile && c.adventurer == Some(p) && face == Face::Original;
            for (i, alt) in rules.ways.iter().enumerate() {
                if self.offers(p, id, alt) {
                    out.push(Way { alt: Some(i), ..way });
                    // what only adds to the cost goes with something that replaces the rest of it
                    if alt.pays == Pays::Adds && alt.from != Zone::Hand {
                        for permit in self.permits(p, &now, true) {
                            if self.permit_terms(Some(permit)).is_some_and(|t| t.price != Price::Usual) {
                                out.push(Way { alt: Some(i), permit: Some(permit), ..way });
                            }
                        }
                    }
                }
                if adventurer && alt.is_spell() {
                    out.push(Way { alt: Some(i), permit: Some(Permit::Adventure), ..way });
                }
            }
            if warped && !rules.is(CoreType::Land) {
                out.push(Way { permit: Some(Permit::Warped), ..way });
            }
            if adventurer {
                out.push(Way { permit: Some(Permit::Adventure), ..way });
            }
        }
        out
    }

    /// A card as it would be if it showed another face.
    pub fn as_face(&self, id: CardId, face: Face) -> Arc<Snap> {
        let snap = self.snap(id);
        let c = self.card(id);
        if c.face == face || c.original().face(face).is_none() {
            return snap;
        }
        let c = c.with_face(face);
        Arc::new(Snap { base: Arc::clone(c.base()), rules: c.rules, now: c.now, ..Snap::clone(&snap) })
    }

    /// Whether the player can play one more land this turn.
    pub(crate) fn has_land_play(&self, p: PlayerId) -> bool {
        let player = self.player(p);
        player.land_plays.is_none_or(|n| i64::from(player.lands_played) < i64::from(n))
    }

    fn can_cast(&self, p: PlayerId, id: CardId, way: Way) -> bool {
        let listed = self.as_face(id, way.face);
        let source = self.as_face(id, self.face_cast(id, way));
        let rules = &source.rules;
        let permit = self.may_play(way.permit);
        let flash = permit.as_ref().is_some_and(|m| m.flash)
            || way.alt.is_some_and(|i| matches!(listed.rules.ways[i].alt, Alt::MayFlash | Alt::Sneak));
        let instant =
            rules.is(CoreType::Instant) || source.now.kws.has(Kw::Flash) || flash || self.with_flash(p, &source);
        // CR 205.4e
        let legendary = !rules.is_permanent() && rules.types.supertypes.contains(&Supertype::Legendary);
        if legendary && !self.battlefield.iter().any(|id| self.is_legend(p, *id)) {
            return false;
        }
        if self.cant_cast(p, &source, self.sorcery_time(p)) {
            return false;
        }
        if !self.can_be_cast_now(p, &source) {
            return false;
        }
        let terms = self.permit_terms(way.permit);
        let priced = way.alt.is_some_and(|i| listed.rules.ways[i].pays != Pays::Adds)
            || terms.as_ref().is_some_and(|t| t.price != Price::Usual);
        if let Some(f) = permit.and_then(|m| m.spell) {
            let spell = Snap { zone: Zone::Stack, controller: p, ..Snap::clone(&source) };
            if !self.matches(&f, &spell, &self.ctx(id)) {
                return false;
            }
        }
        if !priced && rules.mana_cost.is_none() || !(instant || self.sorcery_time(p)) {
            return false;
        }
        let spell = spell_of(&listed.rules, rules, way);
        let ctx = Ctx { you: p, kind: AbilityKind::Spell, ..self.ctx_of(source) };
        if let Some(i) = way.alt {
            let alt = &listed.rules.ways[i];
            if alt.alt == Alt::Plotted && !self.sorcery_time(p) || !self.all_hold(&alt.conditions, &ctx) {
                return false;
            }
        }
        let rules = Arc::clone(&ctx.source.rules);
        // paying the kicker can change how many targets are needed, and X which
        let mut promised = ctx.clone();
        Arc::make_mut(&mut promised.source).marks.gift = rules.gift.as_ref().and(self.opponents(p).first().copied());
        let ways = if rules.gift.is_some() { vec![ctx, promised] } else { vec![ctx] };
        [false, true].into_iter().filter(|kicked| !kicked || rules.kicker.is_some()).any(|kicked| {
            let cost = spell_cost(&listed.rules, way, kicked, terms.as_ref());
            let can = |ctx: &Ctx| self.can_start(p, &cost, spell.as_deref(), &Ctx { kicked, ..ctx.clone() });
            ways.iter().any(can)
        })
    }

    fn is_legend(&self, p: PlayerId, id: CardId) -> bool {
        let c = self.card(id);
        c.controller == p
            && (c.rules.is(CoreType::Creature) || c.rules.is(CoreType::Planeswalker))
            && c.rules.types.supertypes.contains(&Supertype::Legendary)
    }

    /// Whether some X allows both paying the cost and choosing targets.
    /// "Cast this spell only if ..."
    pub(crate) fn can_be_cast_now(&self, p: PlayerId, spell: &Arc<Snap>) -> bool {
        spell.rules.cast_only.is_empty()
            || self.all_hold(&spell.rules.cast_only, &Ctx { you: p, ..self.ctx_of(Arc::clone(spell)) })
    }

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
            || self.cant_activate(p, id, matches!(a.effect.op, Op::Mana(_)))
        {
            return false;
        }
        let ctx = Ctx { kind: AbilityKind::Activated, ..self.ctx(id) };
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

    pub(crate) fn play_land(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, way: Way) -> Result<(), Stop> {
        self.player_mut(p).lands_played += 1;
        self.use_permit(way.permit);
        self.say(|g| format!("{} plays {}", g.player(p).name, g.as_face(id, way.face).rules.name));
        let how = Arrival { face: Some(way.face), controller: Some(p), by: Some((By::Land, p)), ..Arrival::default() };
        self.arrive(io, &[id], Zone::Battlefield, how)?;
        // Java: after `playChosenSpellAbility` in `PhaseHandler`
        let card = self.snap(id);
        self.card_event(TriggerType::LandPlayed, card, Some(p));
        self.moves_event();
        Ok(())
    }

    /// CR 601.2. False if it could not be completed; the caller then undoes everything.
    /// Cards in hand whose text this spell gains, with what that costs. Java: `AbilityUtils.addSpliceEffects`.
    fn choose_splices(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        id: CardId,
        spell: &Arc<Snap>,
    ) -> Result<Vec<(Arc<Effect>, Cost)>, Stop> {
        let fits = |c: &CardId| {
            let splice = self.card(*c).rules.splice.as_ref();
            *c != id && splice.is_some_and(|(onto, _)| self.matches(onto, spell, &self.ctx(*c)))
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

    pub(crate) fn cast(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        id: CardId,
        way: Way,
        terms: Option<&Terms>,
    ) -> Result<bool, Stop> {
        let permitted = self.permit_terms(way.permit);
        let terms = terms.or(permitted.as_ref());
        let listed = Arc::clone(&self.as_face(id, way.face).rules);
        let face = self.face_cast(id, way);
        let source = self.as_face(id, face);
        let rules = Arc::clone(&source.rules);
        let mut ctx = Ctx { you: p, kind: AbilityKind::Spell, ..self.ctx_of(Arc::clone(&source)) };
        if rules.kicker.is_some() && self.can_pay(&spell_cost(&listed, way, true, terms), 0, p, &ctx) {
            ctx.kicked = self.ask_yes(io, p, Question::Kick, Some(id))?;
        }
        let mut gift = None;
        if rules.gift.is_some() {
            let others = self.opponents(p);
            let choices = others.iter().copied().map(Choice::Player).collect();
            gift = self.ask(io, p, Question::Gift, Some(id), choices, 0, 1)?.first().map(|i| others[*i]);
        }
        let spliced = self.choose_splices(io, p, id, &source)?;
        let mut cost = spell_cost(&listed, way, ctx.kicked, terms);
        for (_, more) in &spliced {
            cost.mana.generic += more.mana.generic;
            cost.mana.symbols.extend(&more.mana.symbols);
        }
        ctx.x = self.choose_x(io, p, &cost, &ctx)?;
        self.frozen = true;
        let from = self.card(id).zone;
        let how = Arrival { face: Some(face), ..Arrival::default() };
        let before = std::mem::take(&mut self.table);
        self.move_cards_with(io, &[id], Zone::Stack, &how)?;
        let moved = std::mem::replace(&mut self.table, before);
        let card = self.card_mut(id);
        (card.kicked, card.x_paid, card.controller) = (ctx.kicked, ctx.x, p);
        let alt = terms.and_then(|t| t.alt).or(way.alt.map(|i| listed.ways[i].alt));
        card.cast = Some(Cast { way, alt, from, by: p });
        card.exile_after = terms.is_some_and(|t| t.exile);
        card.marks.gift = gift;
        ctx.source = self.snap(id);

        let spell = spell_of(&listed, &rules, way);
        let mut steps = match &spell {
            Some(effect) => match self.choose_steps(io, p, effect, &ctx)? {
                Some(steps) => steps,
                None => return Ok(false),
            },
            None => Vec::new(),
        };
        // what is spliced onto a spell with modes is paid for and lost: `CharmEffect.makeChoices` starts by
        // taking away every effect that follows
        let modal = spell.as_ref().is_some_and(|e| matches!(e.op, Op::Charm { .. }));
        for (effect, _) in spliced.iter().filter(|_| !modal) {
            if !self.add_steps(io, p, effect, &ctx, &mut steps)? {
                return Ok(false);
            }
        }
        if !self.pay(io, &cost, ctx.x, p, &ctx)? {
            return Ok(false);
        }
        let aimed = self.aimed(&steps);
        self.say(|g| format!("{} casts {}{aimed}", g.player(p).name, g.name(id)));
        self.stack.push(StackItem {
            spell: Some(id),
            lost_card: false,
            ctx,
            steps,
            trigger: None,
            loyalty: false,
            text: self.name(id).to_owned(),
        });
        self.show_stacked(io, p);
        self.use_permit(way.permit);
        self.refresh();
        self.reset_triggers();
        self.dilemma_event();
        self.cast_event(id, p);
        self.targets_event();
        self.moves_event();
        self.table = moved;
        self.moves_event();
        self.unfreeze(io)?;
        Ok(true)
    }

    /// Tells the controller of what went on the stack last.
    pub(crate) fn show_stacked(&mut self, io: Io<'_, '_>, p: PlayerId) {
        let x = io[usize::from(p.0)].stacked(self, p);
        if let (Some(x), Some(top)) = (x, self.stack.last_mut()) {
            top.ctx.x = x;
        }
    }

    pub(crate) fn activate(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, index: usize) -> Result<bool, Stop> {
        let ability = Arc::clone(&self.card(id).rules.activated[index]);
        let used = AbilityRef::activated(&self.card(id).rules, index);
        let mut ctx = Ctx { kind: AbilityKind::Activated, ..self.ctx(id) };
        ctx.root = Some(Root::Activated(Arc::clone(&ability)));
        ctx.you = p;
        let cost = self.activation_cost(id, &ability);
        ctx.x = self.choose_x(io, p, &cost, &ctx)?;
        self.frozen = true;
        let Some(steps) = self.choose_steps(io, p, &ability.effect, &ctx)? else { return Ok(false) };
        if !self.pay(io, &cost, ctx.x, p, &ctx)? {
            return Ok(false);
        }
        if ability.discard_source {
            self.discard(io, &[id])?;
        }
        self.count_use(id, used);
        if ability.once {
            self.card_mut(id).used_up.push(used);
        }
        let aimed = self.aimed(&steps);
        self.say(|g| format!("{} activates {}{aimed}", g.player(p).name, g.name(id)));
        let x = ctx.x;
        self.stack.push(StackItem {
            spell: None,
            lost_card: false,
            ctx,
            steps,
            trigger: None,
            loyalty: ability.loyalty,
            text: ability.text.clone(),
        });
        self.show_stacked(io, p);
        self.activated_event();
        if ability.discard_source {
            let cause = Cause { player: Some(p), x: Some(x), ..Cause::default() }
                .with(Key::Card, [Thing::Card(self.snap(id))])
                .with(Key::Player, [Thing::Player(p)]);
            self.happen_watched(TriggerType::Cycled, cause);
        }
        self.dilemma_event();
        self.targets_event();
        self.moves_event();
        self.refresh();
        self.unfreeze(io)?;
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

    pub(crate) fn choose_x(&self, io: Io<'_, '_>, p: PlayerId, cost: &Cost, ctx: &Ctx) -> Result<i32, Stop> {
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
                    let least = usize::try_from(self.amount(min, ctx, &[])).unwrap_or(0);
                    open >= if *repeat || e.is_all_modes() { least.min(1) } else { least }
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
                let protected =
                    kws.has(Kw::Shroud) || kws.has(Kw::Hexproof) && p != ctx.you && !self.ignores_hexproof(ctx.you, t);
                !self.player(p).lost
                    && !protected
                    && self.player_matches(&spec.filter, p, ctx)
                    && !self.cant_target(t, None, ctx)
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
                    && (card.now.kws.has(Kw::Shroud)
                        || card.now.kws.has(Kw::Hexproof)
                            && card.controller != ctx.you
                            && !self.ignores_hexproof(ctx.you, t));
                let aims = spec.targeting.as_ref().is_none_or(|f| {
                    let item = self.stack.iter().find(|i| i.spell == Some(o.id));
                    let mut targets = item.into_iter().flat_map(|i| &i.steps).flat_map(|s| &s.targets);
                    targets.any(|t| self.target_matches(f, *t, ctx))
                });
                !protected
                    && !(card.zone == Zone::Battlefield && self.guarded_from_targets(o.id, ctx))
                    && aims
                    && self.matches(&spec.filter, &card, ctx)
                    && !self.cant_target(t, Some(&card), ctx)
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
                let (min, max) = if e.is_all_modes() { (open.len(), open.len()) } else { (min, max) };
                if open.len() < min {
                    return Ok(false);
                }
                let choices = open.iter().map(|(_, text)| Choice::Mode(text.clone())).collect();
                let source = Some(ctx.source.obj.id);
                // entwined spells have every mode without asking
                let mut picked = if e.is_all_modes() {
                    (0..min).collect()
                } else {
                    self.ask(io, p, Question::Mode, source, choices, min, max.min(open.len()))?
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
        let total = effect.op.divided().or(spec.divide.as_ref()).map(|n| self.amount(n, ctx, steps).max(0));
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

/// What a card does when it is cast this way. `rules` are those of the face it is cast as.
fn spell_of(listed: &CardRules, rules: &CardRules, way: Way) -> Option<Arc<Effect>> {
    way.alt.and_then(|i| listed.ways[i].instead.clone()).or_else(|| rules.spell.clone())
}

fn spell_cost(rules: &CardRules, way: Way, kicked: bool, terms: Option<&Terms>) -> Cost {
    if let Some(added) = way.alt.map(|i| &rules.ways[i]).filter(|w| w.pays == Pays::Adds) {
        return spell_cost(rules, Way { alt: None, ..way }, kicked, terms).and(&added.cost);
    }
    let kicker = rules.kicker.as_ref().filter(|_| kicked);
    let (mut cost, printed) = match way.alt {
        // an effect replaces the mana, and everything else still has to be paid
        _ if terms.is_some_and(|t| t.price != Price::Usual) => {
            let mut cost = way.alt.map_or_else(|| rules.extra_cost.clone(), |i| rules.ways[i].cost.clone());
            cost.mana = ManaCost::default();
            if let Some(Terms { price: Price::Instead(other), .. }) = terms {
                cost = other.and(&cost);
            }
            (cost, None)
        }
        Some(i) if rules.ways[i].pays == Pays::WithExtras => (rules.ways[i].cost.and(&rules.extra_cost), None),
        Some(i) => (rules.ways[i].cost.clone(), None),
        None => (rules.extra_cost.clone(), rules.mana_cost.as_ref()),
    };
    if let Some(mana) = printed {
        cost.mana.generic += mana.generic;
        cost.mana.symbols.extend(&mana.symbols);
    }
    if let Some(raise) = terms.and_then(|t| t.raise.as_ref()) {
        cost = cost.and(raise);
    }
    if let Some(k) = kicker {
        cost = cost.and(k);
    }
    cost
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
