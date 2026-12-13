//! Effects that outlive what made them: rules and abilities in the command zone, and triggers that
//! wait for something.

use std::sync::Arc;

use forge_cards::ApiType;
use forge_cards::ability::SVar;
use forge_cards::mana::ManaCost;
use forge_cards::types::TypeLine;

use super::{Act, Io};
use crate::lasting::Span;
use crate::lower::{Aim, Lower, Lowered, Reader, any_zones, simple};
use crate::rules::{Amount, CardRules, Defined, Event, KwSet, Op, Static, Trigger, Zone};
use crate::state::{Ctx, Game, Step, Target};
use crate::triggers::Delayed;
use crate::turn::Stop;

/// Java: `EffectEffect`.
#[derive(Debug)]
struct MakeEffect {
    rules: Arc<CardRules>,
    owner: Defined,
    remember: Vec<Defined>,
    /// Without anything to remember it would do nothing.
    needs_memory: bool,
    span: Span,
    /// Not if the player already has one.
    unique: bool,
    number: Option<Amount>,
    imprint: Option<Defined>,
}

/// Takes the triggering card out of what an effect remembers, and ends the effect once no card is
/// left. Java: `getForgetSpellAbility`.
#[derive(Debug)]
pub(super) struct Forget;

/// Java: `getExileSpellAbility`.
#[derive(Debug)]
pub(super) struct End;

/// Java: `DelayedTriggerEffect` and `ImmediateTriggerEffect`.
#[derive(Debug)]
struct Later {
    trigger: Arc<Trigger>,
    remember: Vec<Defined>,
    amount: Option<Amount>,
    times: Amount,
    this_turn: bool,
    next_turn: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let act: Arc<dyn Act> = match api {
        ApiType::Effect => Arc::new(make_effect(l, r)?),
        ApiType::DelayedTrigger | ApiType::ImmediateTrigger => Arc::new(later(l, r, api)?),
        _ => return Ok(None),
    };
    // they only refer to targets by name
    aim.mark();
    Ok(Some(Op::Act(act)))
}

fn remembered(l: Lower<'_>, r: &Reader<'_>) -> Lowered<Vec<Defined>> {
    r.get("RememberObjects").map_or(Ok(Vec::new()), |list| list.split(" & ").map(|d| l.defined(d)).collect())
}

fn make_effect(l: Lower<'_>, r: &Reader<'_>) -> Lowered<MakeEffect> {
    let inside = Lower { in_effect: true, trigger: None, replacing: None, replaces_self: false, ..l };
    let names = |key: &str| r.get(key).into_iter().flat_map(|list| list.split(',')).map(str::trim);
    let name = r.get("Name").map_or_else(|| format!("{}'s Effect", l.face.name), str::to_owned);
    let mut rules = effect_rules(name);
    rules.colors = if rules.name.starts_with("Emblem") { rules.colors } else { l.face.colors };
    let here = || Some(vec![Zone::Command]);
    for name in names("StaticAbilities") {
        let Some(SVar::Static(s)) = l.face.svars.get(name) else { return Err(format!("static {name}")) };
        for mut s in inside.static_ability(s)? {
            if let Static::Law(law) = &mut s {
                law.zones = here();
            }
            rules.statics.push(Arc::new(s));
        }
    }
    for name in names("Triggers") {
        let Some(SVar::Trigger(t)) = l.face.svars.get(name) else { return Err(format!("trigger {name}")) };
        rules.triggers.push(Arc::new(Trigger { zones: here(), ..inside.trigger(t)? }));
    }
    for name in names("ReplacementEffects") {
        let Some(SVar::Replacement(s)) = l.face.svars.get(name) else { return Err(format!("replacement {name}")) };
        rules.replacements.push(Arc::new(crate::replace::Replacement { zones: here(), ..inside.replacement(s)? }));
    }
    let remember = remembered(l, r)?;
    let (forget, exile) = (r.get("ForgetOnMoved"), r.get("ExileOnMoved"));
    let on_cast = r.get("ForgetOnCast");
    if remember.is_empty() && (forget.is_some() || exile.is_some() || on_cast.is_some()) {
        return Err("value Effect RememberObjects".to_owned());
    }
    let mut watch = |event: Event, act: Arc<dyn Act>| {
        let trigger = Trigger::new(event, simple(Op::Act(act)), String::new());
        rules.triggers.push(Arc::new(Trigger { zones: here(), immediate: true, ..trigger }));
    };
    if let Some(from) = forget {
        watch(Event::RememberedLeft { from: any_zones(from)?, to_any: false }, Arc::new(Forget));
        if from != "Stack" && !on_cast.is_some_and(|v| v.eq_ignore_ascii_case("False")) {
            let card = Some(inside.filter("Card.IsRemembered")?);
            watch(Event::SpellCast { card, player: None }, Arc::new(Forget));
        }
    } else if let Some(from) = exile {
        watch(Event::RememberedLeft { from: any_zones(from)?, to_any: true }, Arc::new(End));
    }
    rules.complete();
    Ok(MakeEffect {
        rules: Arc::new(rules),
        owner: r.get("EffectOwner").map_or(Ok(Defined::You), |d| l.defined(d))?,
        remember,
        needs_memory: forget.is_some() || exile.is_some(),
        span: Span::parse(r.get("Duration"))?,
        unique: r.get("Unique").is_some(),
        number: r.get("SetChosenNumber").map(|n| l.amount(n)).transpose()?,
        imprint: r.get("ImprintCards").map(|d| l.defined(d)).transpose()?,
    })
}

/// Something in the command zone that is no card.
pub(crate) fn effect_rules(name: String) -> CardRules {
    CardRules {
        name,
        mana_cost: None::<ManaCost>,
        colors: Default::default(),
        types: Arc::new(TypeLine::default()),
        power: 0,
        toughness: 0,
        sized: false,
        kws: KwSet::EMPTY,
        named: Vec::new(),
        spell: None,
        extra_cost: Default::default(),
        kicker: None,
        activated: Vec::new(),
        triggers: Vec::new(),
        statics: Vec::new(),
        replacements: Vec::new(),
        enchant: None,
        works_elsewhere: false,
        oracle: String::new(),
    }
}

fn later(l: Lower<'_>, r: &Reader<'_>, api: ApiType) -> Lowered<Later> {
    for key in ["DelayedTriggerDefinedPlayer", "RememberNumber", "RememberEach"] {
        if r.get(key).is_some() {
            return Err(format!("param {api} {key}"));
        }
    }
    let text = r.get("TriggerDescription").or_else(|| r.get("SpellDescription")).unwrap_or_default();
    let trigger = if api == ApiType::DelayedTrigger {
        l.delayed_trigger(r)?
    } else {
        let (effect, cost) = l.recalling().executed(r.need("Execute")?)?;
        Trigger { optional: cost.is_some(), cost, ..Trigger::new(Event::Reflexive, effect, String::new()) }
    };
    Ok(Later {
        trigger: Arc::new(Trigger { zones: None, text: text.replace("CARDNAME", &l.face.name), ..trigger }),
        remember: remembered(l, r)?,
        amount: r.get("RememberSVarAmount").map(|n| l.amount(n)).transpose()?,
        times: l.amount(r.get("TriggerAmount").unwrap_or("1"))?,
        this_turn: r.get("ThisTurn").is_some() || r.get("NextTurn").is_some(),
        next_turn: r.get("NextTurn").is_some() || r.get("UpcomingTurn").is_some(),
    })
}

impl Act for MakeEffect {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if !g.can_begin(self.span, ctx) {
            return Ok(());
        }
        let mut memory: Vec<Target> = Vec::new();
        for t in self.remember.iter().flat_map(|d| g.defined(d, ctx, steps)) {
            if !memory.contains(&t) {
                memory.push(t);
            }
        }
        if memory.is_empty() && self.needs_memory {
            return Ok(());
        }
        let number = self.number.as_ref().map(|n| g.amount(n, ctx, steps));
        let chosen = g.chosen(ctx);
        let imprinted = self.imprint.as_ref().map_or_else(Vec::new, |d| g.defined_cards(d, ctx, steps));
        let source = g.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        for p in g.defined_players(&self.owner, ctx, steps) {
            if self.unique && g.player(p).command.iter().any(|id| g.name(*id) == self.rules.name) {
                continue;
            }
            let id = g.add_effect(Arc::clone(&self.rules), p, &source);
            let card = g.card_mut(id);
            card.remembered.clone_from(&memory);
            card.chosen_number = number;
            card.chosen = chosen.clone();
            card.imprinted = imprinted.iter().copied().map(Target::Card).collect();
            g.end_later(id, self.span, ctx, p);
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
            Target::Player(_) => false,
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
        let amount = self.amount.as_ref().map_or(0, |n| g.amount(n, ctx, steps));
        for _ in 0..g.amount(&self.times, ctx, steps) {
            let from = Ctx {
                // only what was paid for the spell or ability itself counts
                x: if ctx.cause.is_some() { 0 } else { ctx.x },
                recalled: recalled.clone(),
                recalled_amount: amount,
                targets: Vec::new(),
                attempt: None,
                before_event: false,
                ..ctx.clone()
            };
            g.delayed.push(Delayed {
                trigger: Arc::clone(&self.trigger),
                from,
                this_turn: self.this_turn,
                next_turn: self.next_turn,
            });
        }
        Ok(())
    }
}
