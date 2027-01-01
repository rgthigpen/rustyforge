//! Effects that outlive what made them: rules and abilities in the command zone, and triggers that
//! wait for something.

use std::sync::Arc;

use rf_cards::ApiType;
use rf_cards::ability::SVar;

use super::{Act, Io};
use crate::at_end::{self, AtEnd};
use crate::lower::{Aim, Lower, Lowered, Reader, any_zones, counter_kind, simple};
use crate::rules::{Amount, CardRules, CounterKind, Defined, Duration, Event, Op, Static, Trigger, Zone};
use crate::state::{Ctx, Game, StackItem, Step, Target};
use crate::triggers::{Delayed, Starts};
use crate::turn::Stop;

/// Java: `EffectEffect`.
#[derive(Debug)]
struct MakeEffect {
    rules: Arc<CardRules>,
    owner: Defined,
    remember: Vec<Defined>,
    /// Also how they are now, whatever happens to them later. Java: `RememberLKI$`.
    as_they_are: bool,
    /// Without anything to remember it would do nothing.
    needs_memory: bool,
    /// Only cards with one of these counters, and only as long as they have it.
    needs_counter: Option<CounterKind>,
    duration: Duration,
    /// Not if the player already has one.
    unique: bool,
    number: Option<Amount>,
    imprint: Option<Defined>,
    /// The effect keeps in mind which counters this has.
    note_counters: Option<Defined>,
    /// The source keeps it in mind as well.
    on_host: bool,
    /// Spells it remembers as they are on the stack, or were before they left it.
    keep_spells: Option<Defined>,
    /// What happens later to the card that made it.
    at_end: Option<AtEnd>,
}

/// Takes the triggering card out of what an effect remembers, and ends the effect once no card is
/// left. Java: `getForgetSpellAbility`.
#[derive(Debug)]
pub(super) struct Forget;

/// Java: `getExileSpellAbility`.
#[derive(Debug)]
pub(super) struct End;

/// An ability that runs the one of which it is a part, as Java finds it by name. See `Lower::running`.
pub(crate) struct Again {
    pub name: String,
    /// Filled in once all of it is translated.
    pub slot: Arc<std::sync::OnceLock<Arc<crate::rules::Effect>>>,
}

/// Only the name, as what it stands for contains it.
impl std::fmt::Debug for Again {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Again({})", self.name)
    }
}

impl Act for Again {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        match self.slot.get() {
            Some(effect) => g.run_nested(io, effect, ctx, steps),
            None => Ok(()),
        }
    }
}

/// Java: `DelayedTriggerEffect` and `ImmediateTriggerEffect`.
#[derive(Debug)]
struct Later {
    trigger: Arc<Trigger>,
    remember: Vec<Defined>,
    /// Each of them remembers one.
    each: bool,
    amount: Option<Amount>,
    /// The numbers that the source remembers as well.
    numbers: bool,
    times: Amount,
    this_turn: bool,
    next_turn: bool,
    /// Only during this player's next turn, or from then on.
    turn_of: Option<Defined>,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let act: Arc<dyn Act> = match api {
        ApiType::Effect => Arc::new(make_effect(l, r, aim.targets)?),
        ApiType::DelayedTrigger | ApiType::ImmediateTrigger => Arc::new(later(l, r, api, aim.targets)?),
        _ => return Ok(None),
    };
    // they only refer to targets by name
    aim.mark();
    Ok(Some(Op::Act(act)))
}

fn remembered(l: Lower<'_>, r: &Reader<'_>, targets: bool) -> Lowered<Vec<Defined>> {
    r.get("RememberObjects")
        .map_or(Ok(Vec::new()), |list| list.split(" & ").map(|d| l.defined_with(d, targets)).collect())
}

fn make_effect(l: Lower<'_>, r: &Reader<'_>, targets: bool) -> Lowered<MakeEffect> {
    let inside = Lower { in_effect: true, trigger: None, replacing: None, replaces_self: false, inside: 0, ..l };
    let names = |key: &str| r.get(key).into_iter().flat_map(|list| list.split(',')).map(str::trim);
    // a boon is over once it has triggered
    let boon = r.get("Boon").is_some();
    let usual = if boon { "CARDNAME's Boon" } else { "CARDNAME's Effect" };
    let name = r.get("Name").unwrap_or(usual).to_owned();
    // only Forge's AI looks at the first of these, and nothing at the second
    r.get("Stackable");
    r.get("Defined");
    let mut rules = effect_rules(name);
    if rules.name.starts_with("Emblem") {
        rules.emblem = r.peek("Image").map(str::to_owned);
    } else {
        rules.colors = l.face.colors;
    }
    let here = || Some(vec![Zone::Command]);
    for name in names("StaticAbilities") {
        let Some(SVar::Static(s)) = l.face.svars.get(name) else { return Err(format!("static {name}")) };
        rules.says.extend(s.params.get("Description").map(str::to_owned));
        for s in inside.static_ability(s)? {
            rules.statics.push(Arc::new(in_command_zone(s)?));
        }
    }
    for name in names("Triggers") {
        let Some(SVar::Trigger(t)) = l.face.svars.get(name) else { return Err(format!("trigger {name}")) };
        let trigger = inside.trigger(t)?;
        // or that many times
        let boon = boon && trigger.lasts.is_none();
        rules.triggers.push(Arc::new(Trigger { zones: here(), once: trigger.once || boon, ..trigger }));
    }
    for name in names("ReplacementEffects") {
        let Some(SVar::Replacement(s)) = l.face.svars.get(name) else { return Err(format!("replacement {name}")) };
        rules.replacements.push(Arc::new(crate::replace::Replacement { zones: here(), ..inside.replacement(s)? }));
    }
    for name in names("Abilities") {
        let Some(SVar::Ability(a)) = l.face.svars.get(name) else { return Err(format!("sub-ability {name}")) };
        let before = rules.activated.len();
        inside.ability(a, &mut rules)?;
        for a in &mut rules.activated[before..] {
            if !matches!(a.zone, Zone::Battlefield | Zone::Command) {
                return Err("param Effect Abilities".to_owned());
            }
            Arc::make_mut(a).zone = Zone::Command;
        }
    }
    let keep_spells = match r.get("RememberSpell") {
        None => None,
        Some(d @ "Targeted") => Some(l.defined_with(d, targets)?),
        Some(d) => return Err(r.bad("RememberSpell", d)),
    };
    let phased_in = r.get("ForgetOnPhasedIn").is_some();
    let needs_counter = r.get("ForgetCounter").map(counter_kind).transpose()?;
    // what belongs to a player who has lost is gone anyway
    r.get("ExileOnLost");
    let copied = r.get("RememberLKI").into_iter().flat_map(|list| list.split(','));
    let copied: Vec<_> = copied.map(|d| l.defined_with(d, targets)).collect::<Lowered<_>>()?;
    let as_they_are = !copied.is_empty();
    let remember = if as_they_are { copied } else { remembered(l, r, targets)? };
    let (forget, exile) = (r.get("ForgetOnMoved"), r.get("ExileOnMoved"));
    let on_cast = r.get("ForgetOnCast");
    // Java only looks at these if there can be something to remember
    let known = !remember.is_empty();
    let (forget, exile) = (forget.filter(|_| known), exile.filter(|_| known));
    let needs_counter = needs_counter.filter(|_| known);
    let mut watch = |event: Event, act: Arc<dyn Act>| {
        let trigger = Trigger::new(event, simple(Op::Act(act)), String::new());
        rules.triggers.push(Arc::new(Trigger { zones: here(), immediate: true, ..trigger }));
    };
    if let Some(from) = forget {
        // Java compares the word with the name of the zone a card left, so that `True` is a zone that nothing leaves
        if from != "True" {
            watch(Event::RememberedLeft { from: any_zones(from)?, to_any: false }, Arc::new(Forget));
        }
        if from != "Stack" && !on_cast.is_some_and(|v| v.eq_ignore_ascii_case("False")) {
            let card = Some(inside.filter("Card.IsRemembered")?);
            watch(Event::SpellCast { card, player: None }, Arc::new(Forget));
        }
    } else if let Some(from) = exile {
        watch(Event::RememberedLeft { from: any_zones(from)?, to_any: true }, Arc::new(End));
    } else if let Some(card) = on_cast.filter(|_| !known) {
        watch(Event::SpellCast { card: Some(inside.filter(card)?), player: None }, Arc::new(Forget));
    }
    if phased_in && known {
        let card = Some(inside.filter("Card.IsRemembered")?);
        let trigger = Trigger::new(Event::PhasedIn { card }, simple(Op::Act(Arc::new(Forget))), String::new());
        rules.triggers.push(Arc::new(Trigger { zones: here(), immediate: true, ..trigger }));
    }
    rules.complete();
    Ok(MakeEffect {
        rules: Arc::new(rules),
        owner: r.get("EffectOwner").map_or(Ok(Defined::You), |d| l.defined(d))?,
        remember,
        as_they_are,
        needs_memory: forget.is_some() || exile.is_some() || needs_counter.is_some() || phased_in && known,
        needs_counter,
        duration: l.duration(r)?,
        unique: r.get("Unique").is_some(),
        number: r.get("SetChosenNumber").map(|n| l.amount(n)).transpose()?,
        on_host: r.get("ImprintOnHost").is_some(),
        keep_spells,
        note_counters: r.get("NoteCounterDefined").map(|d| l.defined_with(d, targets)).transpose()?,
        imprint: r.get("ImprintCards").map(|d| l.defined_with(d, targets)).transpose()?,
        at_end: at_end::lower(l, r)?,
    })
}

/// A static ability as an effect in the command zone has it. Every kind is listed, so that a new one
/// makes somebody look whether it is found there: `Game::static_sources` is for that.
fn in_command_zone(mut s: Static) -> Lowered<Static> {
    match &mut s {
        Static::Law(law) => law.zones = Some(vec![Zone::Command]),
        Static::MayPlay(m) => m.active = Some(Zone::Command),
        Static::Price(p) => p.zones = vec![Zone::Command],
        // read with that zone already
        Static::Continuous { zones, .. } if zones[..] == [Zone::Command] => {}
        Static::Look { .. }
        | Static::AttackCost { .. }
        | Static::BlockCost { .. }
        | Static::ActivateAsIfHaste(..)
        | Static::KeepMana { .. } => {}
        // these are only looked for on the card they are about
        Static::Continuous { .. } | Static::Guard(_) | Static::ExertToAttack { .. } | Static::BandsWith(_) => {
            return Err("param Effect StaticAbilities about its own card".to_owned());
        }
    }
    Ok(s)
}

/// `StaticEffect$` of something that moves cards to the battlefield. Java: `GameAction.setupStaticEffect`.
pub(super) fn for_what_enters(l: Lower<'_>, name: &str) -> Lowered<Arc<CardRules>> {
    let Some(SVar::Static(s)) = l.face.svars.get(name) else { return Err(format!("static {name}")) };
    let inside = Lower { in_effect: true, trigger: None, replacing: None, replaces_self: false, inside: 0, ..l };
    let mut rules = effect_rules("Static Effect".to_owned());
    rules.colors = l.face.colors;
    rules.says.extend(s.params.get("Description").map(str::to_owned));
    for s in inside.static_ability(s)? {
        rules.statics.push(Arc::new(in_command_zone(s)?));
    }
    rules.complete();
    Ok(Arc::new(rules))
}

/// Something in the command zone that is no card.
pub(crate) fn effect_rules(name: String) -> CardRules {
    CardRules { name, ..CardRules::default() }
}

fn later(l: Lower<'_>, r: &Reader<'_>, api: ApiType, targets: bool) -> Lowered<Later> {
    let each = r.flag("RememberEach")?;
    if each && api == ApiType::DelayedTrigger {
        return Err(format!("param {api} RememberEach"));
    }
    let text = r.get("TriggerDescription").or_else(|| r.get("SpellDescription")).unwrap_or_default();
    let trigger = if api == ApiType::DelayedTrigger {
        l.delayed_trigger(r)?
    } else {
        let inside = Lower { reflexive: true, inside: 0, ..l.recalling() };
        // nothing looks at that without `IsPresent$`
        if r.peek("IsPresent").is_none() {
            r.get("PresentZone");
        }
        let (effect, cost) = inside.executed(r.need("Execute")?)?;
        Trigger {
            // `TriggerHandler` asks for these when it triggers, like for any other one
            conditions: l.conditions(r, "")?,
            immediate: {
                r.get("AfterReplacement");
                r.get("Static").is_some()
            },
            optional: match r.get("OptionalDecider") {
                Some(d) => Some(l.defined(d)?),
                None => cost.as_ref().filter(|c| !c.mandatory).map(|_| Defined::You),
            },
            cost,
            ..Trigger::new(Event::Reflexive, effect, String::new())
        }
    };
    let turn_of = r.get("DelayedTriggerDefinedPlayer").map(|d| l.defined(d)).transpose()?;
    Ok(Later {
        trigger: Arc::new(Trigger { zones: None, text: text.replace("CARDNAME", &l.face.name), ..trigger }),
        remember: remembered(l, r, targets)?,
        each,
        amount: r.get("RememberSVarAmount").map(|n| l.amount(n)).transpose()?,
        numbers: r.flag("RememberNumber")?,
        times: l.amount(r.get("TriggerAmount").unwrap_or("1"))?,
        this_turn: r.get("ThisTurn").is_some() || turn_of.is_none() && r.get("NextTurn").is_some(),
        next_turn: r.get("NextTurn").is_some() || r.get("UpcomingTurn").is_some(),
        turn_of,
    })
}

impl Act for MakeEffect {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if g.until(self.duration, ctx).is_none() {
            return Ok(());
        }
        let mut memory: Vec<Target> = Vec::new();
        for t in self.remember.iter().flat_map(|d| g.defined(d, ctx, steps)) {
            if !memory.contains(&t) {
                memory.push(t);
            }
        }
        if let Some(kind) = &self.needs_counter {
            memory.retain(|t| g.still_has(*t, kind));
        }
        if memory.is_empty() && self.needs_memory {
            return Ok(());
        }
        let copies: Vec<_> = if self.as_they_are {
            memory.iter().filter_map(|t| if let Target::Card(o) = t { Some(g.snap(o.id)) } else { None }).collect()
        } else {
            Vec::new()
        };
        let number = self.number.as_ref().map(|n| g.amount(n, ctx, steps));
        let chosen = g.chosen(ctx).clone();
        let prevented = g.card(ctx.source.obj.id).prevented;
        let imprinted = self.imprint.as_ref().map_or_else(Vec::new, |d| g.defined_cards(d, ctx, steps));
        let mut noted: Vec<(crate::rules::CounterKind, i32)> = Vec::new();
        for id in self.note_counters.iter().flat_map(|d| g.defined_cards(d, ctx, steps)) {
            for (kind, n) in g.counters_on(Target::Card(id)) {
                // one number for each kind
                noted.retain(|(k, _)| k != kind);
                noted.push((kind.clone(), *n));
            }
        }
        let source = g.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        // the spells themselves, also if they have left the stack. Java: `AbilityUtils.getDefinedSpellAbilities`
        let mut kept: Vec<Arc<StackItem>> = Vec::new();
        for t in self.keep_spells.iter().flat_map(|d| g.defined(d, ctx, steps)) {
            let Target::Card(o) = t else { continue };
            let on_stack = g.stack.iter().find(|s| s.spell == Some(o.id) && g.is_current(o)).cloned().map(Arc::new);
            let gone = || g.taken_off_stack.iter().rev().find(|s| s.spell == Some(o.id)).cloned();
            kept.extend(on_stack.or_else(gone));
        }
        for p in g.defined_players(&self.owner, ctx, steps) {
            if self.unique && g.player(p).command.iter().any(|id| g.name(*id) == self.rules.name) {
                continue;
            }
            let until = g.until_of(self.duration, ctx, p).unwrap_or_default();
            let id = g.add_effect(Arc::clone(&self.rules), p, &source, until);
            let card = g.card_mut(id);
            card.remembered.clone_from(&memory);
            card.remembered_as.clone_from(&copies);
            card.prevented = prevented;
            card.needs_counter.clone_from(&self.needs_counter);
            card.chosen = chosen.clone();
            card.chosen.number = number.or(card.chosen.number);
            card.chosen.noted_counters.clone_from(&noted);
            card.imprinted = imprinted.iter().copied().map(Target::Card).collect();
            card.kept_spells.clone_from(&kept);
            if self.on_host {
                let effect = g.obj(id);
                g.imprint(ctx, [effect]);
            }
            // what made it, not the effect
            g.at_end(&self.at_end, &[ctx.source.obj], ctx);
        }
        Ok(())
    }
}

impl Act for Forget {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let gone = g.defined(&Defined::TriggerCard, ctx, steps);
        let effect = ctx.source.obj.id;
        let is_gone = |t: &Target| match t {
            Target::Card(o) => gone.iter().any(|t| matches!(t, Target::Card(g) if g.id == o.id)),
            Target::Player(_) | Target::Ability(_) => false,
        };
        let card = g.card_mut(effect);
        card.remembered.retain(|t| !is_gone(t));
        if !card.remembered.iter().any(|t| matches!(t, Target::Card(_))) {
            g.end_effect(effect);
        }
        Ok(())
    }
}

impl Act for End {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        g.end_effect(ctx.source.obj.id);
        Ok(())
    }
}

impl Act for Later {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut recalled: Vec<Target> = Vec::new();
        for t in self.remember.iter().flat_map(|d| g.defined(d, ctx, steps)) {
            if !recalled.contains(&t) {
                recalled.push(t);
            }
        }
        // `TriggeredCardLKICopy` is a copy of the card as it was
        let copied = self.remember.contains(&Defined::TriggerCard);
        let recalled_then = if copied { g.as_they_were(&Defined::TriggerCard, ctx, steps) } else { Vec::new() };
        let starts = match &self.turn_of {
            Some(who) => match g.defined_players(who, ctx, steps)[..] {
                [p, ..] => Starts::NextTurnOf(p),
                [] => return Ok(()),
            },
            None if self.next_turn => Starts::NextTurn,
            None => Starts::Now,
        };
        let mut amount = self.amount.as_ref().map_or(0, |n| g.amount(n, ctx, steps));
        if self.numbers {
            amount += g.chosen(ctx).numbers.iter().sum::<i32>();
        }
        for i in 0..g.amount(&self.times, ctx, steps) {
            let recalled =
                if self.each { recalled.get(i as usize).copied().into_iter().collect() } else { recalled.clone() };
            let from = Ctx {
                // only what was paid for the spell or ability itself counts
                x: if ctx.cause.is_some() && !ctx.x_is_own { 0 } else { ctx.x },
                recalled,
                recalled_amount: amount,
                recalled_then: recalled_then.clone(),
                targets: Vec::new(),
                attempt: None,
                before_event: false,
                ..ctx.clone()
            };
            let (trigger, number) = (Arc::clone(&self.trigger), g.tick());
            g.delayed.push(Delayed { trigger, from, this_turn: self.this_turn, starts, number });
        }
        Ok(())
    }
}
