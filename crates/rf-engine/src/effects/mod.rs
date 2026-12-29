//! Resolving spells and abilities.

use crate::log::Kind;
use crate::watched::{Key, Spell, Thing};
use std::sync::Arc;

use rf_cards::{ApiType, CoreType, TriggerType};

use crate::cost::{Bill, Of};
use crate::decide::{Agent, Choice, Question};
use crate::events::{Arrival, By, Joins};
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::replace::{self, Attempt, Outcome};
use crate::rules::{
    AbilityChange, Alt, Amount, CardRules, Deed, Defined, Effect, Face, Op, Produced, Tag, Trigger, Zone,
};
use crate::state::{CardId, Cause, Ctx, Game, Moved, Obj, PlayerId, Root, StackItem, Step, Target};
use crate::turn::Stop;

mod actions;
mod animate;
mod assimilate;
mod attach;
mod attractions;
pub(crate) mod attributes;
mod blocking;
mod cards;
mod cascade;
pub(crate) mod chance;
pub(crate) use chance::Faces;
mod change_zone;
mod choose;
pub(crate) mod cipher;
mod contraptions;
pub(crate) mod control;
mod copy;
pub(crate) mod counters;
mod damage;
mod dig;
mod digital;
pub(crate) mod dungeon;
mod dying;
mod earthbend;
mod effect;
mod entering;
mod exchange_text;
mod exchange_zone;
mod fight;
mod flip_onto;
mod gain_control;
mod gone;
pub(crate) mod haunt;
mod lessen;
mod life;
mod make_card;
mod mana_change;
mod manifest;
mod many_piles;
pub(crate) mod merge;
pub(crate) mod named;
mod notes;
mod odds;
mod phasing;
mod plain;
mod planes;
pub(crate) mod play;
mod poison;
pub(crate) mod protect;
mod pump;
mod put_kinds;
mod reorder;
mod replacing;
mod restart;
mod retarget;
mod reveal;
mod rooms;
mod sectors;
pub(crate) mod set_state;
mod shield;
mod small;
mod stack;
pub(crate) mod stickers;
mod text;
pub(crate) mod tokens;
mod turns;
pub(crate) mod upkeep;

pub(crate) use contraptions::Sprocket;
pub(crate) use control::stored_for;
pub(crate) use dying::then_dying;
pub(crate) use effect::{Again, effect_rules};
pub(crate) use entering::{enters_tapped, enters_with, riot};
pub(crate) use named::Unattach;

/// `DB$ Mana` that its controller can do without. Java: `ManaEffect`.
#[derive(Debug)]
pub(crate) struct MayMakeMana(pub Produced);

impl Act for MayMakeMana {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if g.ask_yes(io, ctx.you, Question::May("add that mana".to_owned()), Some(ctx.source.obj.id))? {
            g.make(io, &self.0, ctx, steps)?;
        }
        Ok(())
    }
}

pub(crate) use replacing::shield_of;

pub(crate) type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

/// An effect in a file of its own: its data, how it is read from a script and what it does.
pub trait Act: std::fmt::Debug + Send + Sync + std::panic::RefUnwindSafe {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop>;

    /// Whether this is bad for what it targets. Only a hint for players choosing targets.
    fn is_harmful(&self) -> bool {
        false
    }

    /// What is divided among its targets, if anything is.
    fn divided(&self) -> Option<&Amount> {
        None
    }

    /// For effects that destroy permanents: which, and whether they can be regenerated.
    fn destroys(&self, _g: &Game, _ctx: &Ctx, _steps: &[Step]) -> Option<(Vec<CardId>, bool)> {
        None
    }

    /// Whether no effect can copy a spell or ability with this.
    fn cant_be_copied(&self) -> bool {
        false
    }

    /// For effects that change damage: how much of it at most.
    fn shield(&self) -> Option<Amount> {
        None
    }

    /// Whether the spell or ability goes on even if none of its targets is legal any more.
    fn never_fizzles(&self) -> bool {
        false
    }

    /// Whether a player says how that is divided.
    fn divides_shield(&self) -> bool {
        false
    }

    /// For effects that change mana: how.
    fn mana_change(&self) -> Option<&mana_change::ManaChange> {
        None
    }

    /// Whether this rolls the planar die, which the AI decides about by what the plane says.
    fn rolls_planar_die(&self) -> bool {
        false
    }

    /// For choosing a color: out of these, as kinds of mana.
    fn colors(&self) -> Option<u8> {
        None
    }
}

/// Reads an effect, or says `None` if it is not one of its own.
type Family = fn(Lower<'_>, ApiType, &Reader<'_>, &Aim<'_, '_>) -> Lowered<Option<Op>>;

/// One line per file. The order does not matter.
const FAMILIES: &[Family] = &[
    // before what else is kept in mind
    notes::lower,
    small::lower,
    odds::lower,
    actions::lower,
    animate::lower,
    assimilate::lower,
    attach::lower,
    attractions::lower,
    attributes::lower,
    blocking::lower,
    cards::lower,
    cascade::lower,
    chance::lower,
    change_zone::lower,
    choose::lower,
    contraptions::lower,
    sectors::lower,
    control::lower,
    control::lower_more,
    copy::lower,
    digital::lower,
    counters::lower,
    damage::lower,
    damage::lower_tap,
    gain_control::lower,
    gone::lower,
    life::lower,
    make_card::lower,
    manifest::lower,
    merge::lower,
    play::lower,
    pump::lower,
    exchange_text::lower,
    exchange_zone::lower,
    fight::lower,
    restart::lower,
    effect::lower,
    shield::lower,
    turns::lower,
    choose::lower,
    dig::lower,
    dungeon::lower,
    reorder::lower,
    reveal::lower,
    set_state::lower,
    stack::lower,
    stickers::lower,
    text::lower,
    flip_onto::lower,
    many_piles::lower,
    tokens::lower,
    poison::lower,
    named::lower,
    phasing::lower,
    plain::lower,
    planes::lower,
    lessen::lower,
    retarget::lower,
    rooms::lower,
    protect::lower,
    earthbend::lower,
    crate::at_end::effect,
];

pub(crate) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Op> {
    for family in FAMILIES {
        if let Some(op) = family(l, api, r, aim)? {
            return Ok(op);
        }
    }
    Err(format!("effect {api}"))
}

/// The same, for effects that usually are plain ones.
pub(crate) fn richer(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    match api {
        ApiType::Counter => stack::lower(l, api, r, aim),
        ApiType::DealDamage | ApiType::DamageAll => damage::lower(l, api, r, aim),
        ApiType::Sacrifice | ApiType::Destroy | ApiType::DestroyAll => gone::lower(l, api, r, aim),
        ApiType::Tap | ApiType::Untap => damage::lower_tap(l, api, r, aim),
        _ => counters::lower(l, api, r, aim),
    }
}

/// Effects that do something else, or only make sense, as part of a replacement effect.
pub(crate) fn lower_replacing(l: Lower<'_>, api: ApiType, r: &Reader<'_>) -> Lowered<Option<Op>> {
    match entering::lower(l, api, r)? {
        None => replacing::lower(l, api, r),
        op => Ok(op),
    }
}

impl Game {
    /// CR 608: resolves the top of the stack. Java: `MagicStack.resolveStack`.
    pub(crate) fn resolve_top(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let Some(mut item) = self.stack.pop() else { return Ok(()) };
        self.frozen = true;
        self.countered.clear();
        self.reset_triggers();
        let this = self.tick();
        let before = self.resolving.replace(this);
        let graves = self.cards_in(Zone::Graveyard).into_iter().map(|id| self.obj(id)).collect();
        let graves_before = self.graves_then.replace(Arc::new(graves));
        // Java: `MagicStack.resolveStack` gives the player to whoever controlled them as it was cast
        let ruled = item.spell.and_then(|id| self.card_mut(id).decided_while_resolving.take());
        let reign = ruled.map(|by| self.give_reign(item.ctx.you, by));
        let fizzled = self.resolve_item(io, &mut item)?;
        if let Some(reign) = reign {
            self.end_reign(item.ctx.you, reign);
        }
        if self.restarted {
            return Err(Stop::Restarted);
        }
        self.resolving = before;
        self.graves_then = graves_before;
        self.refresh();
        // Java: `resolveStack` ends with `checkStaticAbilities`, which runs `TriggerType.Always`
        self.bless();
        self.reset_triggers();
        if let Some(id) = item.spell
            && self.card(id).zone == Zone::Stack
        {
            let reached = if fizzled { Moved::Fizzled } else { Moved::Resolved };
            let how = Arrival { fizzled: Some(fizzled), how: Some(reached), ..Arrival::default() };
            // a copy of a card that an effect let somebody cast is no copy of a spell: it goes where a card would, and its
            // replacement effects apply. A copy of an Omen shuffles the library (seed 99140, game 21). Java:
            // `MagicStack.removeCardFromStack` asks `isCopiedSpell`
            if self.card(id).token && self.card(id).cast.is_none_or(|c| c.copied) {
                self.end_spell_copy(id);
            } else {
                // Nothing looks at that as cards moving together, unless the spell goes somewhere else: that is a
                // replacement effect that moves it. Java: `MagicStack.removeCardFromStack`, and
                // `CardFactoryUtil.setupAdventureAbility` for one of them.
                let before = std::mem::take(&mut self.table);
                self.leave_stack(io, id, Zone::Graveyard, fizzled, &how)?;
                if self.card(id).zone != Zone::Graveyard {
                    self.moves_event();
                }
                self.table = before;
            }
        }
        self.unfreeze(io)
    }

    /// True if nothing happened because no target is legal any more.
    fn resolve_item(&mut self, io: Io<'_, '_>, item: &mut StackItem) -> Result<bool, Stop> {
        // CR 608.2b: without a single legal target left, nothing happens
        let mut aimed = false;
        // they are all judged while the others are still there. Java: `MagicStack.hasFizzled`
        let mut legal = vec![Vec::new(); item.steps.len()];
        for (i, step) in item.steps.iter().enumerate() {
            let before = &item.steps[..i];
            if let Some(spec) = &step.effect.target {
                // Java: `isZeroTargets`. A copy can be without targets that it has to have
                aimed |= !step.targets.is_empty() || self.amount(&spec.min, &item.ctx, before) > 0;
                let still = |t: &Target| {
                    // it is still on the stack in Java, and a triggered ability can have become its own target
                    let itself = item.trigger.is_some()
                        && matches!(t, Target::Ability(a) if a.item != 0 && a.item == item.ctx.item);
                    itself
                        || self.is_legal(*t, spec, &item.ctx, before, &step.targets)
                            && self.kept_controller(*t, spec, step)
                };
                legal[i] = step.targets.iter().map(still).collect();
            }
        }
        for (step, legal) in item.steps.iter_mut().zip(legal).filter(|(step, _)| step.effect.target.is_some()) {
            let mut keep = legal.iter();
            step.targets.retain(|_| *keep.next().unwrap_or(&false));
            let mut keep = legal.iter();
            step.shares.retain(|_| *keep.next().unwrap_or(&false));
        }
        aimed &= !item.steps.iter().any(|s| matches!(&s.effect.op, Op::Act(a) if a.never_fizzles()));
        let lost = aimed && item.steps.iter().all(|s| s.targets.is_empty());
        let mutates = |id: CardId| self.card(id).cast.is_some_and(|c| c.alt == Some(Alt::Mutate));
        let mutating = item.spell.is_some_and(mutates);
        let alone = item.spell.filter(|id| self.card(*id).face == Face::Bestowed || mutates(*id));
        if let (true, Some(id)) = (lost, alone) {
            // CR 702.103e, 702.140b: without anything to enchant or mutate it is a creature after all
            self.show_face(id, Face::Original);
            item.steps.clear();
        } else if lost {
            let key = crate::log::item_key(self, item);
            self.note(Kind::Fizzle, |s| s.stacked(item).verb("has").t(" no legal target left").item(key));
            return Ok(true);
        }

        if let Some(t) = item.trigger.clone().filter(|_| !item.bare) {
            let checked = self.all_hold(&t.resolving, &item.ctx);
            // Java: `Trigger.requirementsCheck` asks about the controller of the source, not the one that the
            // trigger gave the ability
            let owner = match t.controller {
                None => item.ctx.clone(),
                Some(_) => {
                    let source = item.ctx.source.obj;
                    let you = self.known(source).map_or(item.ctx.source.controller, |s| s.controller);
                    Ctx { you, ..item.ctx.clone() }
                }
            };
            if !checked || t.recheck && !self.all_hold(&t.conditions, &owner) || self.resolved_too_often(&t, &item.ctx)
            {
                self.said_nothing(item);
                return Ok(false);
            }
            if !self.pay_for_trigger(io, &t.clone(), &mut item.ctx, &item.steps, false)? {
                self.said_nothing(item);
                return Ok(false);
            }
            // what it paid, such as a creature sacrificed, is in the graveyard when its effect counts what is there
            // (Industrial Advancement and Golgari Grave-Troll, seed 88657)
            if self.graves_then.is_some() {
                let graves = self.cards_in(Zone::Graveyard).into_iter().map(|id| self.obj(id)).collect();
                self.graves_then = Some(Arc::new(graves));
            }
        }

        let key = crate::log::item_key(self, item);
        self.note(Kind::Resolve, |s| s.stacked(item).verb("resolves").item(key));
        if let Some(id) = item.spell
            && self.card(id).rules.is_permanent()
            && !(mutating && !lost)
        {
            let attach_to = item.steps.first().and_then(|s| s.targets.first()).and_then(|t| self.target_card(*t));
            let sneaks = self.card(id).cast.is_some_and(|c| c.alt == Some(Alt::Sneak));
            let by = item.ctx.source.cast.is_some_and(|c| !c.copied).then_some((By::Cast, item.ctx.you));
            let thanks_to = item.ctx.source.cast.and_then(|c| c.way.allowed_by());
            let mut how = Arrival { attach_to, tapped: sneaks, by, thanks_to, ..Arrival::default() };
            let player = item.steps.first().and_then(|s| s.targets.first());
            how.enchants.extend(player.and_then(|t| if let Target::Player(p) = t { Some((id, *p)) } else { None }));
            if sneaks {
                let whom = self.instead_of_paid(item.ctx.source.obj);
                how.attacks.extend(whom.map(|defender| (id, Joins::Instead(defender))));
            }
            // an Aura that cannot be attached to what it targets. Java: `AttachEffect` leaves it as it is then, and
            // `GameAction.changeZone` looks for something else that it can enchant
            let enchant = self.card(id).rules.enchant.clone();
            if let (Some(host), Some(enchant)) = (attach_to, enchant.filter(|_| how.enchants.is_empty()))
                && !self.can_attach_for(item.ctx.you, id, None, host, false)
            {
                how.attach_to = None;
                if !self.choose_host(io, id, item.ctx.you, &enchant, &mut how)? {
                    self.move_cards(io, &[id], Zone::Graveyard)?;
                    return Ok(false);
                }
            }
            self.choose_entry(io, &[id], &mut how)?;
            self.move_cards_with(io, &[id], Zone::Battlefield, &how)?;
            self.moves_event();
            self.settle_in(id, item.ctx.you);
            let door = self.card(id).face;
            if matches!(door, Face::LeftSplit | Face::RightSplit) && self.card(id).zone == Zone::Battlefield {
                self.unlocked_event(id, item.ctx.you, door);
            }
            return Ok(false);
        }

        item.ctx.targets = item.steps.iter().flat_map(|s| &s.targets).copied().collect();
        if item.spell.is_some() && item.ctx.source.now.kws.has(crate::rules::Kw::Ascend) {
            self.try_bless(item.ctx.you);
        }
        if let Some(gift) = item.spell.and_then(|id| self.card(id).rules.gift.clone())
            && item.ctx.source.marks.gift.is_some()
        {
            self.player_event(TriggerType::GiveGift, item.ctx.you, 0, None);
            self.run_now(io, &gift, item.ctx.clone())?;
        }
        // a permanent gives it as it enters
        let gives = |t: &Arc<Trigger>| {
            let gift = item.ctx.source.rules.gift.as_ref();
            gift.is_some_and(|gift| Arc::ptr_eq(gift, &t.effect))
        };
        if item.trigger.as_ref().is_some_and(gives) {
            self.player_event(TriggerType::GiveGift, item.ctx.you, 0, None);
        }
        if item.spell.is_none()
            && let Some(first) = item.steps.first()
        {
            let id = crate::chars::ability_id(&first.effect);
            self.abilities_resolved.push((item.ctx.source.obj, id, item.ctx.you));
        }
        self.resolving_item = Some(Arc::new(item.clone()));
        self.taken_off_stack.clear();
        self.run_steps(io, &mut item.ctx, &item.steps, 0, &item.text)?;
        self.settle_attached(io)?;
        self.resolving_item = None;
        self.taken_off_stack.clear();
        let source = self.known(item.ctx.source.obj).unwrap_or_else(|| Arc::clone(&item.ctx.source));
        let cause = Cause { player: Some(item.ctx.you), ..Cause::default() }
            .with(Key::SpellAbility, [Thing::Spell(Arc::new(Spell::of(item, Arc::clone(&source))))])
            .with(Key::Source, [Thing::Card(source)]);
        self.happen_watched(TriggerType::AbilityResolves, cause);
        Ok(false)
    }

    /// Asks about an optional triggered ability and pays what it costs. False if nothing is to happen.
    fn pay_for_trigger(
        &mut self,
        io: Io<'_, '_>,
        t: &Trigger,
        ctx: &mut Ctx,
        steps: &[Step],
        at_once: bool,
    ) -> Result<bool, Stop> {
        if let Some(decider) = &t.optional {
            let decider = self.defined_players(decider, ctx, steps).first().copied();
            // who is to decide can be gone by the time this resolves
            let Some(decider) = decider.or(at_once.then_some(ctx.you)) else { return Ok(false) };
            let question = if at_once { Question::PayTrigger(t.text.clone()) } else { Question::May(t.text.clone()) };
            if !self.ask_yes(io, decider, question, Some(ctx.source.obj.id))? {
                return Ok(false);
            }
        }
        let Some(cost) = &t.cost else { return Ok(true) };
        if cost.asks_x() {
            (ctx.x, ctx.x_is_own) = (self.choose_x(io, ctx.you, cost, Of::Effect, ctx)?, true);
        }
        let own = ctx.clone();
        let bill = Bill { ctx: &own, payer: ctx.you, of: Of::Effect, steps: Some(steps) };
        let Some(receipt) = self.pay(io, cost, &bill, None)? else { return Ok(false) };
        ctx.paid = receipt.cards;
        ctx.spent = Arc::new(receipt.mana);
        ctx.counters_paid = receipt.counters;
        self.refresh();
        // Java: `AbilityUtils.resolve`. What triggered because of the cost is settled before the effect
        self.reset_triggers();
        Ok(true)
    }

    /// A triggered ability that happens at once instead of using the stack. Returns its context as it is
    /// afterwards.
    pub(crate) fn trigger_now(&mut self, io: Io<'_, '_>, t: &Trigger, mut ctx: Ctx) -> Result<Ctx, Stop> {
        // nobody is asked about what cannot be paid for
        if let Some(cost) = &t.cost {
            let bill = Bill { ctx: &ctx, payer: ctx.you, of: Of::Effect, steps: Some(&[]) };
            if !self.can_pay(cost, &bill) {
                return Ok(ctx);
            }
        }
        if !self.pay_for_trigger(io, t, &mut ctx, &[], true)? {
            return Ok(ctx);
        }
        self.run_now(io, &t.effect, ctx)
    }

    /// Carries out an effect right away, without the stack. Nothing is targeted. Returns its context
    /// as it is afterwards.
    pub(crate) fn run_now(&mut self, io: Io<'_, '_>, effect: &Arc<Effect>, mut ctx: Ctx) -> Result<Ctx, Stop> {
        let mut steps = Vec::new();
        let mut next = Some(effect);
        while let Some(e) = next {
            steps.push(Step {
                effect: Arc::clone(e),
                targets: Vec::new(),
                controllers: Vec::new(),
                chooser: None,
                shares: Vec::new(),
            });
            next = e.next.as_ref();
        }
        let text = ctx.source.rules.name.clone();
        let this = self.tick();
        let before = self.resolving.replace(this);
        self.run_steps(io, &mut ctx, &steps, 0, &text)?;
        self.resolving = before;
        Ok(ctx)
    }

    /// Carries out an effect that another one contains, and what follows it. Such effects have no
    /// targets of their own; what they call targeted are those of the effects around them.
    pub(crate) fn run_nested(
        &mut self,
        io: Io<'_, '_>,
        effect: &Arc<Effect>,
        ctx: &mut Ctx,
        steps: &[Step],
    ) -> Result<(), Stop> {
        let mut all = steps.to_vec();
        let mut next = Some(effect);
        while let Some(e) = next {
            all.push(Step {
                effect: Arc::clone(e),
                targets: Vec::new(),
                shares: Vec::new(),
                controllers: Vec::new(),
                chooser: None,
            });
            next = e.next.as_ref();
        }
        self.refresh();
        self.run_steps(io, ctx, &all, steps.len(), "")
    }

    /// Carries out the steps after the first `from`.
    pub(crate) fn run_steps(
        &mut self,
        io: Io<'_, '_>,
        ctx: &mut Ctx,
        all: &[Step],
        from: usize,
        text: &str,
    ) -> Result<(), Stop> {
        let mut skipped: Vec<Arc<Effect>> = Vec::new();
        for i in from..all.len() {
            if self.winner.is_some() {
                break;
            }
            let steps = &all[..=i];
            // Java: `AbilityUtils.resolveSubAbilities`. What a replacement effect does is still part of the event
            // it changes, but what it triggered is settled before that event goes on.
            if i > from && ctx.attempt.is_some() {
                self.collect_triggers(true);
            } else if i > from {
                self.reset_triggers();
            }
            ctx.this.clone_from(&steps[i].targets);
            // what filters in this part mean by `ParentTarget`
            if let Some(before) = all[..i].iter().rev().find(|s| s.effect.target.is_some()) {
                ctx.parent.clone_from(&before.targets);
            }
            let effect = Arc::clone(&steps[i].effect);
            if skipped.iter().any(|s| Arc::ptr_eq(s, &effect)) {
                continue;
            }
            if i > 0 {
                // for filters, which do not know about steps
                ctx.parent = self.defined(&Defined::ParentTargets, ctx, steps);
            }
            // Java: `AbilityUtils.handleRemembering`, which comes before anything else
            if effect.remember_targets {
                if effect.forget_others {
                    self.change_memory(ctx, |remembered, _| remembered.clear());
                }
                let targets = steps[i].targets.clone();
                self.remember(ctx, targets);
            }
            if let Some((fixed, per_x)) = effect.remember_mana {
                self.change_memory(ctx, |remembered, _| remembered.clear());
                // even if it cost more than usual. Forge takes the first of it
                let n = usize::try_from(fixed + per_x * ctx.x).unwrap_or(0);
                let spent = ctx.spent.iter().take(n).map(|m| m.kind as u8).collect();
                self.chosen_mut(ctx).mana = spent;
            }
            if !self.all_hold_in(&effect.conditions, ctx, steps) {
                continue;
            }
            if let Some(unless) = &effect.unless {
                let mut paid = false;
                let mut unless = unless.clone();
                if let Some((of, more)) = &unless.cost_of {
                    // nobody can pay for a card that is not there
                    let card = self.as_they_were(of, ctx, steps).into_iter().next();
                    // Java: `ManaCost.NO_COST` is a cost of nothing, which anybody can pay
                    match card.map(|c| c.rules.mana_cost.clone().unwrap_or_default()) {
                        Some(mut mana) => {
                            mana.generic = (mana.generic + more).max(0);
                            unless.cost = crate::rules::Cost { mana, ..Default::default() };
                        }
                        None => unless.payer = Defined::All(Vec::new()),
                    }
                }
                for p in self.defined_players(&unless.payer, ctx, steps) {
                    let own = ctx.clone();
                    let bill = Bill { ctx: &own, payer: p, of: Of::Effect, steps: Some(steps) };
                    // the others may pay as well, for nothing
                    if self.can_pay(&unless.cost, &bill) {
                        let question = Question::PayUnless { text: text.to_owned(), paid, switched: unless.switched };
                        let words = crate::describe::cost_words(&unless.cost, &|a| Some(self.amount(a, ctx, steps)));
                        let source = Some(ctx.source.obj.id);
                        if (unless.cost.mandatory || self.ask_yes_about(io, p, question, source, words)?)
                            && let Some(receipt) = self.pay(io, &unless.cost, &bill, None)?
                        {
                            paid = true;
                            // what follows can be about what was given up
                            if unless.remember {
                                // Java: `Player.discard` asks the ability that is being paid for
                                let discarded =
                                    receipt.cards.iter().filter(|(how, _)| *how == crate::state::Paid::Discarded);
                                let cards: Vec<_> = discarded.map(|(_, c)| Target::Card(self.obj(c.obj.id))).collect();
                                self.remember(ctx, cards);
                            }
                            ctx.paid.extend(receipt.cards);
                        }
                    }
                }
                if unless.then.is_some_and(|then| then != paid) {
                    let after = std::iter::successors(effect.next.clone(), |e| e.next.clone());
                    skipped.extend(after);
                }
                if paid {
                    // what was paid has moved as one event of its own. Java: `CostPartWithList.payAsDecided`
                    if ctx.attempt.is_none() {
                        self.moves_event();
                    }
                    self.collect_triggers(ctx.attempt.is_some());
                }
                if paid != unless.switched {
                    continue;
                }
            }
            crate::seen::worked(&*effect);
            let before = self.digest(ctx);
            self.run(io, &effect.op, ctx, steps)?;
            self.ran(before, &effect.op, ctx);
            if ctx.attempt.is_none() {
                self.return_cards(io)?;
                self.forget_departed();
                self.moves_event();
            }
            self.refresh();
            // Java: a static trigger that is always looked at
            self.bless();
            self.state_triggers();
            // Java: ascend is an ability of that kind, which does not use the stack
            self.bless();
        }
        Ok(())
    }

    pub(crate) fn run(&mut self, io: Io<'_, '_>, op: &Op, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let amount = |g: &Self, a: &Amount| g.amount(a, ctx, steps).max(0);
        let count = |g: &Self, a: &Amount| usize::try_from(g.amount(a, ctx, steps)).unwrap_or(0);
        match op {
            Op::Nothing | Op::Charm { .. } => {}
            Op::Damage { to, amount: n, divided, by, gather } => {
                let find = |g: &Self| -> Vec<_> {
                    match by {
                        None => vec![g.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source))],
                        Some(by) => {
                            let cards = g.defined(by, ctx, steps).into_iter();
                            cards.filter_map(|t| if let Target::Card(o) = t { g.known(o) } else { None }).collect()
                        }
                    }
                };
                let mut dealers = find(self);
                if !dealers.is_empty() && self.about_to_deal(io, &dealers)? {
                    dealers = find(self);
                }
                let n = amount(self, n);
                // without anyone to deal it, nothing is gathered either
                if *gather && !dealers.is_empty() && ctx.gathered.is_none() {
                    ctx.gathered = Some(Vec::new());
                }
                let mut hits = Vec::new();
                for dealer in dealers {
                    if *divided {
                        let step = &steps[steps.len() - 1];
                        hits.extend(step.targets.iter().zip(&step.shares).map(|(t, n)| (Arc::clone(&dealer), *t, *n)));
                    } else {
                        hits.extend(self.defined(to, ctx, steps).into_iter().map(|t| (Arc::clone(&dealer), t, n)));
                    }
                }
                self.deal(io, ctx, hits)?;
            }
            Op::DamageAll { whose, cards, players, amount: n } => {
                let n = amount(self, n);
                let dealer = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
                let mut targets = Vec::new();
                if let Some(f) = cards {
                    let found = self.find_of_any(Zone::Battlefield, whose, f, ctx, steps);
                    targets.extend(found.iter().map(|id| Target::Card(self.obj(*id))));
                }
                if let Some(players) = players {
                    targets.extend(self.defined_players(players, ctx, steps).into_iter().map(Target::Player));
                }
                let hits: Vec<_> = targets.into_iter().map(|t| (Arc::clone(&dealer), t, n)).collect();
                self.deal(io, ctx, hits)?;
            }
            Op::Draw { who, amount: n } => {
                let n = amount(self, n);
                for p in self.defined_players_each_time(who, ctx, steps) {
                    self.draw(io, p, n)?;
                }
            }
            Op::GainLife { who, amount: n } => {
                let n = amount(self, n);
                let each = self.defined_players_each_time(who, ctx, steps);
                for p in self.defined_players(who, ctx, steps) {
                    // one gain, however often they are referred to
                    let times = each.iter().filter(|q| **q == p).count();
                    self.gain_life(io, p, n * times as i32)?;
                }
            }
            Op::LoseLife { who, amount: n } => {
                let n = amount(self, n);
                let mut lost = 0;
                for p in self.defined_players(who, ctx, steps) {
                    lost += self.lose_life(io, p, n)?;
                }
                ctx.life_lost = lost;
            }
            Op::Pump { what, power, toughness, kws, duration } => {
                // Java: `PumpEffect`, whose `PumpZone$` is the battlefield if nothing else is said
                let mut affected = self.defined_cards(what, ctx, steps);
                affected.retain(|o| self.on_battlefield(*o));
                let (p, t) = (self.amount(power, ctx, steps), self.amount(toughness, ctx, steps));
                if let Some(until) = self.until(*duration, ctx) {
                    let what = vec![What::Size(p, t), What::Abilities(Arc::new(AbilityChange::keywords(*kws)))];
                    self.alter(affected, what, until);
                }
            }
            Op::PutCounters { what, kind, amount: n } => {
                let n = amount(self, n);
                // Java: `getDefinedEntities`. With several names the same card can be there twice
                let objects: Vec<_> = match what {
                    Defined::All(list) => list.iter().flat_map(|d| self.with_counters(d, ctx, steps)).collect(),
                    what => self.with_counters(what, ctx, steps),
                };
                let puts = objects.into_iter().map(|t| (t, kind.clone(), n));
                self.put_counters(io, puts.collect(), ctx.you)?;
            }
            Op::PutCountersAll { whose, filter, kind, amount: n } => {
                let n = amount(self, n);
                let cards = self.find_of(Zone::Battlefield, whose, filter, ctx, steps);
                let puts = cards.into_iter().map(|id| (Target::Card(self.obj(id)), kind.clone(), n));
                self.put_counters(io, puts.collect(), ctx.you)?;
            }
            Op::Destroy { what, regenerate } => {
                let cards = self.on_battlefield_only(self.defined_cards(what, ctx, steps));
                let cards = self.in_graveyard_order(io, &cards);
                self.destroy(io, &cards, *regenerate, Some(ctx.you))?;
            }
            Op::DestroyAll { whose, filter, regenerate } => {
                let cards = self.find_of_any(Zone::Battlefield, whose, filter, ctx, steps);
                let cards = self.in_graveyard_order(io, &cards);
                self.destroy(io, &cards, *regenerate, Some(ctx.you))?;
            }
            Op::SacrificeSource => {
                let o = ctx.source.obj;
                if self.on_battlefield(o) && self.card(o.id).controller == ctx.you {
                    self.sacrifice(io, &[o.id])?;
                }
            }
            Op::Sacrifice { who, filter, amount: n } => {
                let n = count(self, n);
                // nobody can sacrifice what arrived because of an earlier player's sacrifice, nor what that player
                // sacrificed: in the graveyard it is its owner's again
                let before = self.find(Zone::Battlefield, filter, ctx);
                for p in self.defined_players(who, ctx, steps) {
                    let there =
                        |id: &CardId| self.card(*id).zone == Zone::Battlefield && self.card(*id).controller == p;
                    let mut own: Vec<_> = before.iter().copied().filter(there).collect();
                    own.retain(|id| !self.cant_sacrifice(*id, None));
                    let n = n.min(own.len());
                    let choices = own.into_iter().map(Choice::Card).collect();
                    let chosen = self.ask_cards(io, p, Question::Sacrifice, source, choices, n, n)?;
                    let chosen = self.in_graveyard_order(io, &chosen);
                    self.sacrifice(io, &chosen)?;
                }
            }
            Op::Tap { what } => {
                let mut tapped = Vec::new();
                for id in self.on_battlefield_only(self.defined_cards(what, ctx, steps)) {
                    if self.tap_by(io, id, Some(ctx.you))? {
                        tapped.push(id);
                    }
                }
                self.tapped_together(&tapped);
            }
            Op::Untap { what } => {
                for id in self.on_battlefield_only(self.defined_cards(what, ctx, steps)) {
                    self.untap(id, None);
                }
            }
            Op::TapAll { whose, filter, untap } => {
                let cards = self.find_of(Zone::Battlefield, whose, filter, ctx, steps);
                if *untap {
                    for id in cards {
                        self.untap(id, None);
                    }
                } else {
                    let mut tapped = Vec::new();
                    for id in cards {
                        if self.tap_by(io, id, Some(ctx.you))? {
                            tapped.push(id);
                        }
                    }
                    self.tapped_together(&tapped);
                }
            }
            Op::Act(act) => act.run(self, io, ctx, steps)?,
            Op::CounterSpell => {
                for o in self.defined_cards(&Defined::Targets, ctx, steps) {
                    self.counter_spell(io, o, Zone::Graveyard, &Arrival::default())?;
                }
            }
            Op::AttachSource => {
                let host = steps.last().and_then(|s| s.targets.first()).and_then(|t| self.target_card(*t));
                if let Some(host) = host {
                    // the target is the only choice, and it has to be taken
                    self.ask(io, ctx.you, Question::AttachTo, Some(ctx.source.obj.id), vec![Choice::Card(host)], 1, 1)?;
                }
                let equips = matches!(&ctx.root, Some(Root::Activated(a)) if a.tag == Tag::Equip);
                let source = ctx.source.obj.id;
                if let Some(host) = host
                    && self.on_battlefield(ctx.source.obj)
                    && (self.can_attach(source, host, false) || equips && self.can_equip(source, host))
                    && self.card(ctx.source.obj.id).attached_to != Some(host)
                {
                    self.set_host(ctx.source.obj.id, host);
                    self.settle_attached(io)?;
                    self.reconfigured(ctx.source.obj.id, ctx.you);
                }
            }
            Op::Mana(made) => self.make(io, made, ctx, steps)?,
        }
        Ok(())
    }

    fn make(&mut self, io: Io<'_, '_>, made: &Produced, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut kinds = 0;
        for p in self.defined_players(&made.who, ctx, steps) {
            let these = self.add_mana(io, made, p, ctx, steps)?;
            kinds |= these;
            if these != 0 {
                self.mana_added(io, ctx, p, these)?;
            }
        }
        if ctx.tapped_for_mana && kinds != 0 {
            self.tapped_for_mana(io, ctx, kinds)?;
        }
        if made.firebends {
            self.bent(ctx.you, crate::annals::Bend::Fire);
        }
        Ok(())
    }

    /// Makes tokens that are still nowhere, after replacement effects have changed which and how many.
    pub(crate) fn make_tokens(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        list: Vec<(Arc<CardRules>, PlayerId, i32)>,
    ) -> Result<Vec<CardId>, Stop> {
        let list = self.tokens_instead(io, p, list)?;
        Ok(self.new_tokens(list))
    }

    /// What replacement effects leave of the tokens that a player would create.
    pub(crate) fn tokens_instead(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        list: Vec<(Arc<CardRules>, PlayerId, i32)>,
    ) -> Result<Vec<(Arc<CardRules>, PlayerId, i32)>, Stop> {
        let mut event = Attempt::about_player(p, replace::What::Tokens(list));
        if self.replace(io, &mut event)?.is_some_and(|o| o != Outcome::Updated) {
            return Ok(Vec::new());
        }
        Ok(if let replace::What::Tokens(list) = event.what { list } else { Vec::new() })
    }

    /// Tokens that are still nowhere.
    pub(crate) fn new_tokens(&mut self, list: Vec<(Arc<CardRules>, PlayerId, i32)>) -> Vec<CardId> {
        let mut made = Vec::new();
        for (token, p, n) in list {
            self.note(Kind::Zone, |s| {
                let said = s.player(p).verb("creates");
                // some are called "Clue Token"
                let name = token.name.strip_suffix(" Token").unwrap_or(&token.name);
                if n == 1 {
                    said.text(format!(" {} token", crate::log::with_article(name)))
                } else {
                    said.text(format!(" {n} {name} tokens"))
                }
            });
            let batch = (n > 1).then(|| self.tick());
            for _ in 0..n {
                let id = self.create(Arc::clone(&token), p, Zone::Nowhere, true);
                self.card_mut(id).batch = batch;
                made.push(id);
            }
        }
        made
    }

    /// False if it can't be countered. Java: `CounterEffect.removeFromStack`.
    pub(crate) fn can_be_countered(&self, o: Obj) -> bool {
        let event = Attempt {
            what: replace::What::Counter,
            affected: Target::Card(o),
            card: Some(self.snap(o.id)),
            outcome: None,
            counting: None,
        };
        // the mana spent on a spell can keep it from being countered too
        !self.cant_happen(&event) && !self.card(o.id).cant_be_countered
    }

    pub(crate) fn counter_spell(&mut self, io: Io<'_, '_>, o: Obj, to: Zone, how: &Arrival) -> Result<bool, Stop> {
        if !self.can_be_countered(o) {
            return Ok(false);
        }
        let card = self.snap(o.id);
        let event = replace::What::Counter;
        if self.could_be_replaced(&event) {
            let card = Some(Arc::clone(&card));
            let mut event = Attempt { what: event, affected: Target::Card(o), card, outcome: None, counting: None };
            if self.replace(io, &mut event)?.is_some_and(|o| o != Outcome::Updated) {
                return Ok(false);
            }
        }
        let item = self.stack.iter().find(|s| s.spell == Some(o.id)).cloned();
        if let Some(item) = &item {
            self.said_counter(item);
        }
        self.stack.retain(|s| s.spell != Some(o.id));
        if self.card(o.id).token {
            self.end_spell_copy(o.id);
        } else {
            self.leave_stack(io, o.id, to, true, how)?;
        }
        if let Some(item) = item {
            self.countered_event(&item, card);
        }
        Ok(true)
    }

    /// Moves cards. An Aura that enters without being cast is attached to something its controller
    /// chooses. If there is nothing it could be attached to, not even in a graveyard, it stays where
    /// it is. With only something in a graveyard it enters, and then does not stay.
    pub(crate) fn arrive(&mut self, io: Io<'_, '_>, ids: &[CardId], to: Zone, how: Arrival) -> Result<Vec<Obj>, Stop> {
        let enchants = |g: &Self, id: CardId, how: &Arrival| match how.face {
            Some(face) => g.as_face(id, face).rules.enchant.clone(),
            None => g.card(id).rules.enchant.clone(),
        };
        let here: Vec<_> = ids.iter().copied().filter(|id| self.can_move(*id, to, how.face)).collect();
        let mut how = how;
        if to != Zone::Battlefield || here.iter().all(|id| enchants(self, *id, &how).is_none()) {
            if to == Zone::Battlefield {
                self.choose_entry(io, &here, &mut how)?;
            }
            self.move_cards_with(io, &here, to, &how)?;
            return Ok(ids.iter().map(|id| self.obj(*id)).collect());
        }
        // what each Aura is attached to is settled before any of them is there
        let mut entering = Vec::new();
        for id in here {
            let attached = how.attach_to.is_some()
                || how.hosts.iter().any(|(c, _)| *c == id)
                || how.enchants.iter().any(|(c, _)| *c == id);
            if let Some(enchant) = enchants(self, id, &how).filter(|_| !attached) {
                // a copy can be a creature, and those are never attached
                let creature = match how.face {
                    Some(face) => self.as_face(id, face).rules.is(CoreType::Creature),
                    None => self.card(id).rules.is(CoreType::Creature),
                };
                let you = how.controller.unwrap_or(self.card(id).owner);
                if creature || !self.choose_host(io, id, you, &enchant, &mut how)? {
                    continue;
                }
            }
            entering.push(id);
        }
        self.choose_entry(io, &entering, &mut how)?;
        // what it was to be attached to can have left to pay for how something else enters
        how.hosts.retain(|(_, host)| self.card(*host).zone == Zone::Battlefield);
        self.move_cards_with(io, &entering, to, &how)?;
        Ok(ids.iter().map(|id| self.obj(*id)).collect())
    }

    /// What an Aura is attached to as it enters. False if there is nothing. Java:
    /// `GameAction.attachAuraOnIndirectETB`.
    pub(crate) fn choose_host(
        &mut self,
        io: Io<'_, '_>,
        id: CardId,
        you: PlayerId,
        enchant: &crate::rules::Filter,
        how: &mut Arrival,
    ) -> Result<bool, Stop> {
        let ctx = Ctx { you, ..self.ctx(id) };
        let fits = |h: &CardId| {
            *h != id
                && self.matches(enchant, &self.snap(*h), &ctx)
                && !self.guarded_from_attachment(*h, id, false)
                && !self.cant_attach(id, *h, false)
        };
        let buried = self.cards_in(Zone::Graveyard).into_iter().filter(|_| enchant.names_zone(Zone::Graveyard));
        let hosts: Vec<_> = self.battlefield.iter().copied().chain(buried).filter(fits).collect();
        let players: Vec<_> = self
            .alive()
            .into_iter()
            .filter(|p| !self.player_guarded_from(*p, &self.snap(id), you) && self.player_matches(enchant, *p, &ctx))
            .collect();
        if !players.is_empty() {
            let choices = players.iter().copied().map(Choice::Player).collect();
            let picked = self.ask(io, you, Question::AttachTo, Some(id), choices, 1, 1)?;
            how.enchants.extend(picked.first().map(|i| (id, players[*i])));
            return Ok(true);
        }
        // Java: `Card.cantBeEnchantedByMsg`
        if hosts.is_empty() {
            return Ok(false);
        }
        let choices = hosts.into_iter().map(Choice::Card).collect();
        let host = self.ask_cards(io, you, Question::AttachTo, Some(id), choices, 1, 1)?;
        how.hosts.extend(host.first().map(|h| (id, *h)));
        Ok(true)
    }

    /// Instants and sorceries cannot enter the battlefield, and tokens that have left it stay gone.
    /// What counts is the face that would be there.
    fn can_move(&self, id: CardId, to: Zone, face: Option<Face>) -> bool {
        let c = self.card(id);
        let there = face.map(|f| self.as_face(id, f));
        let rules = there.as_ref().map_or(&c.rules, |s| &s.rules);
        let spell = rules.is(CoreType::Instant) || rules.is(CoreType::Sorcery);
        !(to == Zone::Battlefield && spell)
            && !(c.token && !matches!(c.zone, Zone::Battlefield | Zone::Stack | Zone::Nowhere))
    }

    /// Cards about to go to the graveyard together: the active player's first, each player's in the
    /// order they like.
    pub(crate) fn in_graveyard_order(&self, io: Io<'_, '_>, ids: &[CardId]) -> Vec<CardId> {
        self.in_zone_order(io, ids, Zone::Graveyard)
    }

    /// The same for another zone. Java: `GameActionUtil.orderCardsByTheirOwners`.
    pub(crate) fn in_zone_order(&self, io: Io<'_, '_>, ids: &[CardId], to: Zone) -> Vec<CardId> {
        let mut out = Vec::new();
        for p in self.alive() {
            let own: Vec<_> = ids.iter().copied().filter(|id| self.card(*id).owner == p).collect();
            let order = if own.len() > 1 { io[self.who_decides(p)].zone_order(self, p, &own, to) } else { None };
            out.extend(order.unwrap_or(own));
        }
        out
    }

    /// Words for the player who is asked `p` about the order of cards that are moved to this zone one after the
    /// other: a title, then what the first and what the last of the choices end up as. Nothing where it is only the
    /// order in which things are done. `position` is where in a library they go, as in [`Arrival::position`].
    pub(crate) fn order_words(&self, p: PlayerId, ids: &[CardId], to: Zone, position: i32) -> Option<String> {
        let owner = self.card(*ids.first()?).owner;
        let one = ids.iter().all(|id| self.card(*id).owner == owner);
        let whose = match one {
            true if usize::from(owner.0) == self.who_decides(p) => "your".to_owned(),
            true => format!("{}'s", self.player(owner).name),
            false => "their owners'".to_owned(),
        };
        let library = if one { "library" } else { "libraries" };
        match to {
            // the last one moved is on top of a graveyard
            Zone::Graveyard => {
                let graveyard = if one { "graveyard" } else { "graveyards" };
                Some(format!("Order in {whose} {graveyard}\nBottom\nTop"))
            }
            Zone::Library => Some(match usize::try_from(position) {
                // each goes on top of the one before
                Ok(0) => format!("Order on top of {whose} {library}\nBottom\nTop"),
                // or in at the same depth, above the one before
                Ok(1) => format!("Order in {whose} {library}, below the top card\nBottom\nTop"),
                Ok(n) => format!("Order in {whose} {library}, below the top {n} cards\nBottom\nTop"),
                // or under it
                Err(_) => format!("Order for the bottom of {whose} {library}\nTop\nBottom"),
            }),
            _ => None,
        }
    }

    /// Players put their own cards into a library in the order they like. `position` is where in it they go; nothing
    /// if the library is shuffled afterwards.
    pub(crate) fn in_owners_order(
        &self,
        io: Io<'_, '_>,
        ids: &[CardId],
        source: Option<CardId>,
        position: Option<i32>,
    ) -> Result<Vec<CardId>, Stop> {
        let mut out = Vec::new();
        for p in self.alive() {
            let own: Vec<_> = ids.iter().copied().filter(|id| self.card(*id).owner == p).collect();
            if own.len() > 1 {
                let words = position.and_then(|at| self.order_words(p, &own, Zone::Library, at));
                out.extend(self.in_order_of(io, p, own, source, words)?);
            } else {
                out.extend(own);
            }
        }
        Ok(out)
    }

    fn on_battlefield_only(&self, cards: Vec<Obj>) -> Vec<CardId> {
        cards.into_iter().filter(|o| self.on_battlefield(*o)).map(|o| o.id).collect()
    }

    pub(crate) fn shuffle(&mut self, io: Io<'_, '_>, p: PlayerId) {
        self.new_order(io, p);
        if self.hush != Some(None) {
            self.note(Kind::Other, |s| s.player(p).verb("shuffles").t(" ").their(p).t(" library"));
        }
        self.deed_event(Deed::Shuffle, p, Vec::new(), 0);
    }

    fn new_order(&mut self, io: Io<'_, '_>, p: PlayerId) {
        let given = io[self.who_decides(p)].shuffled(self, p).filter(|order| {
            let mut same = [order.clone(), self.player(p).library.clone()];
            same.iter_mut().for_each(|l| l.sort_unstable());
            same[0] == same[1]
        });
        let library = given.unwrap_or_else(|| {
            let mut library = std::mem::take(&mut self.player_mut(p).library);
            self.rng.shuffle(&mut library);
            library
        });
        self.player_mut(p).library = library;
        // nobody knows which card is where any more
        self.forget_order(p);
    }
}
