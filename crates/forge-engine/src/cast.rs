//! Playing lands, casting spells, activating abilities and choosing targets.

use std::sync::Arc;

use forge_cards::mana::{ManaCost, ManaSymbol};
use forge_cards::script::Layout;
use forge_cards::{CoreType, Supertype};

use crate::chars::{mana_value, same_creature_type, shares};
use crate::decide::{Agent, Choice, Question};
use crate::effects::play::{Price, Terms};
use crate::events::Arrival;
use crate::rules::{
    ALL_MODES, Activated, Affected, Alt, AltCast, Base, CardRules, Cost, Effect, Face, Filter, Kw, Op, Pays, Permit,
    Phase, Prop, Shared, Static, TargetLimit, TargetSpec, Way, Whose, Zone,
};
use crate::state::{AbilityRef, CardId, Cast, Ctx, Game, PlayerId, Root, Snap, StackItem, Step, Target};
use crate::turn::Stop;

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
                    if self.sorcery_time(p) && self.has_land_play(p) {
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
                _ => &player.graveyard,
            }
        };
        out.extend(self.specials(p).into_iter().map(|(id, kind)| Choice::Special(id, kind)));
        for zone in [Zone::Battlefield, Zone::Hand, Zone::Graveyard] {
            for &id in own(zone).iter().filter(|id| self.card(**id).controller == p) {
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
                let spells = rules.ways.iter().enumerate().filter(|(_, alt)| alt.is_spell() && alt.alt != Alt::Warp);
                out.extend(spells.map(|(i, _)| Way { alt: Some(i), permit: Some(Permit::Warped), ..way }));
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
        let mut snap = if c.face == face || c.original().face(face).is_none() {
            snap
        } else {
            let c = c.with_face(face);
            Arc::new(Snap { base: Arc::clone(c.base()), rules: c.rules, now: c.now, ..Snap::clone(&snap) })
        };
        if !matches!(snap.zone, Zone::Battlefield | Zone::Stack) {
            let more = self.more_ways(&snap);
            if !more.is_empty() {
                Arc::make_mut(&mut Arc::make_mut(&mut snap).rules).ways.extend(more);
            }
        }
        snap
    }

    /// Ways to cast a card that it only has in combination, or only would have as a spell.
    fn more_ways(&self, card: &Snap) -> Vec<Arc<AltCast>> {
        let mut out = Vec::new();
        // CR 601.3e: it can be cast as what it will be. Java: the end of `GameActionUtil.getAlternativeCosts`.
        let cast = Cast { way: Way::default(), alt: None, from: card.zone, by: card.owner };
        let mut spell = None;
        for source in self.battlefield.iter().copied().chain(self.cards_in(Zone::Command)) {
            for s in &self.card(source).rules.statics {
                let Static::Continuous {
                    affected: Affected::Filter(f),
                    modifiers,
                    conditions,
                    affected_zones,
                    zones,
                    ..
                } = &**s
                else {
                    continue;
                };
                let Some(change) = modifiers.abilities.as_ref().filter(|_| affected_zones.contains(&Zone::Stack))
                else {
                    continue;
                };
                let ways =
                    change.gain.casting.ways.iter().chain(change.gain.named.iter().flat_map(|n| &n.gain.casting.ways));
                let ways: Vec<_> = ways.filter(|w| w.is_spell()).cloned().collect();
                if ways.is_empty() || !zones.contains(&self.card(source).zone) {
                    continue;
                }
                let spell =
                    spell.get_or_insert_with(|| Snap { zone: Zone::Stack, cast: Some(cast), ..Snap::clone(card) });
                let ctx = self.ctx(source);
                if self.all_hold(conditions, &ctx) && self.matches(f, spell, &ctx) {
                    out.extend(ways);
                }
            }
        }
        // what is paid in addition to cast it from a graveyard goes with every other cost
        if card.zone == Zone::Graveyard {
            let adds = card.rules.ways.iter().filter(|w| w.pays == Pays::Adds && w.from == Zone::Graveyard);
            for more in adds {
                let others = card.rules.ways.iter().chain(&out).filter(|w| w.is_spell() && w.pays != Pays::Adds);
                let both: Vec<_> = others
                    .map(|w| {
                        Arc::new(AltCast { cost: w.cost.and(&more.cost), from: Zone::Graveyard, ..AltCast::clone(w) })
                    })
                    .collect();
                out.extend(both);
            }
        }
        out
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
        let instant = rules.is(CoreType::Instant) || source.now.kws.has(Kw::Flash) || flash || self.flashes(p, &source);
        // CR 205.4e
        let legendary = !rules.is_permanent() && rules.types.supertypes.contains(&Supertype::Legendary);
        if legendary && !self.battlefield.iter().any(|id| self.is_legend(p, *id)) {
            return false;
        }
        let terms = self.permit_terms(way.permit);
        let priced = way.alt.is_some_and(|i| !listed.rules.ways[i].pays.is_more())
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
        let ctx = Ctx { you: p, ..self.ctx_of(source) };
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

    /// Whether a static ability lets `p` cast this as if it had flash. Java:
    /// `StaticAbilityCastWithFlash.anyWithFlash`.
    fn flashes(&self, p: PlayerId, card: &Arc<Snap>) -> bool {
        let holds = |source: &Arc<Snap>, s: &Static, own: bool| {
            let Static::Flash { cards, caster, everywhere, conditions } = s else { return false };
            if own != *everywhere {
                return false;
            }
            let mut ctx = self.ctx_of(Arc::clone(source));
            if own {
                ctx.you = p;
            }
            self.matches(cards, card, &ctx) && self.player_matches(caster, p, &ctx) && self.all_hold(conditions, &ctx)
        };
        card.rules.statics.iter().any(|s| holds(card, s, true))
            || self.battlefield.iter().any(|id| {
                let statics = &self.card(*id).rules.statics;
                statics.iter().any(|s| matches!(**s, Static::Flash { .. }) && holds(&self.snap(*id), s, false))
            })
    }

    fn is_legend(&self, p: PlayerId, id: CardId) -> bool {
        let c = self.card(id);
        c.controller == p
            && (c.rules.is(CoreType::Creature) || c.rules.is(CoreType::Planeswalker))
            && c.rules.types.supertypes.contains(&Supertype::Legendary)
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
            || a.per_turn.is_some_and(|n| used >= n)
        {
            return false;
        }
        let ctx = self.ctx(id);
        let Some(cost) = self.full_cost(id, &a.cost) else { return false };
        self.all_hold(&a.conditions, &ctx) && self.can_start(p, &cost, Some(&a.effect), &ctx)
    }

    /// A cost with the card's own mana cost, if it asks for that. `None` if the card has none.
    pub(crate) fn full_cost<'a>(&self, id: CardId, cost: &'a Cost) -> Option<std::borrow::Cow<'a, Cost>> {
        use std::borrow::Cow;
        if !cost.own_mana {
            return Some(Cow::Borrowed(cost));
        }
        let mana = self.card(id).rules.mana_cost.clone()?;
        Some(Cow::Owned(Cost { own_mana: false, ..cost.clone() }.and(&Cost { mana, ..Cost::default() })))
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

    pub(crate) fn play_land(&mut self, p: PlayerId, id: CardId, way: Way) {
        self.player_mut(p).lands_played += 1;
        self.use_permit(way.permit);
        self.say(|g| format!("{} plays {}", g.player(p).name, g.as_face(id, way.face).rules.name));
        let how = Arrival { face: Some(way.face), controller: Some(p), ..Arrival::default() };
        self.move_cards_with(&[id], Zone::Battlefield, how);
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
        let mut ctx = Ctx { you: p, ..self.ctx_of(Arc::clone(&source)) };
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
        let from = self.card(id).zone;
        self.move_cards_with(&[id], Zone::Stack, Arrival { face: Some(face), ..Arrival::default() });
        let card = self.card_mut(id);
        (card.kicked, card.x_paid, card.controller) = (ctx.kicked, ctx.x, p);
        let alt = terms.and_then(|t| t.alt).or(way.alt.map(|i| listed.ways[i].alt));
        card.cast = Some(Cast { way, alt, from, by: p });
        card.exile_after = terms.is_some_and(|t| t.exile);
        card.marks.gift = gift;
        // what other cards give to spells like this one
        self.refresh();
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
            text: self.name(id).to_owned(),
        });
        io[usize::from(p.0)].stacked(self, p);
        let brief = self.may_play(way.permit).is_some_and(|m| m.untimely);
        self.use_permit(way.permit);
        self.cast_event(id, p);
        if brief {
            self.sacrifice_after_flash(id, p);
        }
        self.targets_event();
        Ok(true)
    }

    pub(crate) fn activate(&mut self, io: Io<'_, '_>, p: PlayerId, id: CardId, index: usize) -> Result<bool, Stop> {
        let ability = Arc::clone(&self.card(id).rules.activated[index]);
        let used = AbilityRef::activated(&self.card(id).rules, index);
        let mut ctx = self.ctx(id);
        ctx.root = Some(Root::Activated(Arc::clone(&ability)));
        ctx.you = p;
        let Some(cost) = self.full_cost(id, &ability.cost).map(|c| c.into_owned()) else { return Ok(false) };
        ctx.x = self.choose_x(io, p, &cost, &ctx)?;
        let Some(steps) = self.choose_steps(io, p, &ability.effect, &ctx)? else { return Ok(false) };
        if !self.pay(io, &cost, ctx.x, p, &ctx)? {
            return Ok(false);
        }
        if ability.discard_source {
            self.discard(&[id]);
        }
        self.count_use(id, used);
        let aimed = self.aimed(&steps);
        self.say(|g| format!("{} activates {}{aimed}", g.player(p).name, g.name(id)));
        self.stack.push(StackItem {
            spell: None,
            lost_card: false,
            ctx,
            steps,
            trigger: None,
            text: ability.text.clone(),
        });
        io[usize::from(p.0)].stacked(self, p);
        self.targets_event();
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
                Op::Charm { modes, min, .. } => {
                    let open = modes.iter().filter(|(m, _)| self.has_targets(m, ctx)).count();
                    open >= if *min == ALL_MODES { 1 } else { *min }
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
                let (min, max) = if *min == ALL_MODES { (open.len(), open.len()) } else { (*min, *max) };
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

/// What a card does when it is cast this way. `rules` are those of the face it is cast as.
fn spell_of(listed: &CardRules, rules: &CardRules, way: Way) -> Option<Arc<Effect>> {
    way.alt.and_then(|i| listed.ways[i].instead.clone()).or_else(|| rules.spell.clone())
}

fn spell_cost(rules: &CardRules, way: Way, kicked: bool, terms: Option<&Terms>) -> Cost {
    if let Some(added) = way.alt.map(|i| &rules.ways[i]).filter(|w| w.pays.is_more()) {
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
