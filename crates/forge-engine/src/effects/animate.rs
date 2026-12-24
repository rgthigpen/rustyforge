//! Turning permanents into something else: types, colours, size and abilities.

use std::sync::Arc;

use forge_cards::ApiType;
use forge_cards::cost::Cost as ScriptCost;
use forge_cards::mana::ManaCost;
use forge_cards::types::{TypeChange, TypeLine};

use super::pump::On;
use super::{Act, Io};
use crate::at_end::{self, AtEnd};
use crate::continuous::{adds_chosen_type, color_change, hidden_keywords, lost_keywords, plain_keywords};
use crate::decide::Question;
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader, activated, simple};
use crate::rules::{
    AbilityChange, Activated, Alternative, Amount, Base, ColorChange, Cost, Defined, Duration, Filter, KwSet, Losing,
    Op, Prop, Tag, Zone,
};
use crate::state::{Ctx, Game, Paid, Root, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
struct Animate {
    on: On,
    /// Where to look for what matches.
    zones: Vec<Zone>,
    power: Option<Amount>,
    toughness: Option<Amount>,
    types: Option<Arc<TypeChange>>,
    /// The chosen type, and then no other.
    chosen_type: Option<bool>,
    colors: Option<ColorChange>,
    abilities: Option<Arc<AbilityChange>>,
    hidden: KwSet,
    duration: Duration,
    /// What to ask its controller first, if this is optional.
    ask: Option<String>,
    name: Option<Arc<str>>,
    /// It loses the ability that does this.
    lose_this: bool,
    /// They get the ability that does this.
    itself: bool,
    /// Another mana cost, or more of it.
    mana: Option<(Arc<ManaCost>, bool)>,
    /// Its controller can end it for this at any time.
    revert: Option<Cost>,
    remember: bool,
    /// What the cards themselves remember and have imprinted.
    remembers: Vec<Defined>,
    imprints: Option<Defined>,
    at_end: Option<AtEnd>,
    /// Only the player who made it gain the abilities may use them. Java: `TransferActivator`.
    transfer_activator: bool,
}

/// Java: `AnimateEffect`, `AnimateAllEffect` and `AnimateEffectBase`.
pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let (on, zones) = match api {
        ApiType::Animate => (On::These(aim.who("Self")?), Vec::new()),
        ApiType::AnimateAll => {
            let zones = crate::lower::zones(r.get("Zone").unwrap_or("Battlefield"))?;
            (On::All(aim.whose()?, l.filter_by_type(r.need("ValidCards")?)?), zones)
        }
        _ => return Ok(None),
    };
    let granted = l.granted(r.get("Keywords").unwrap_or_default())?;
    let (lose_kws, lose_named) = lost_keywords(r.get("RemoveKeywords"))?;
    let mut change = AbilityChange {
        lose: match (r.flag("RemoveAllAbilities")?, r.flag("RemoveNonManaAbilities")?) {
            (true, _) => Losing::All,
            (false, true) => Losing::NonMana,
            (false, false) => Losing::Nothing,
        },
        lose_this: None,
        lose_kws,
        lose_named,
        cant_have: r.get("CantHaveKeyword").map_or(Ok(KwSet::EMPTY), plain_keywords)?,
        gain: granted.gain,
    };
    let names = |key: &str| r.get(key).into_iter().flat_map(|v| v.split(',')).map(str::trim);
    let mut itself = false;
    for name in names("Abilities") {
        if l.gives_itself(name) {
            itself = true;
        } else {
            l.gain_ability(name, &mut change.gain)?;
        }
    }
    for name in names("Triggers") {
        if l.gives_itself(name) {
            itself = true;
        } else {
            l.gain_trigger(name, &mut change.gain)?;
        }
    }
    for name in names("staticAbilities") {
        l.gain_static(name, &mut change.gain)?;
    }
    for name in names("Replacements") {
        l.gain_replacement(name, &mut change.gain)?;
    }
    // whatever uses them has been translated together with them
    r.get("AddSVar");
    if let Some(name) = names("sVars").find(|name| l.svar(name).is_none()) {
        return Err(format!("sub-ability {name}"));
    }
    let overwrite = r.flag("OverwriteColors")?;
    let hidden = r.get("HiddenKeywords").map_or(Ok(KwSet::EMPTY), hidden_keywords)?;
    let duration = l.duration(r)?;
    let types = l.type_change(r, "Types", "RemoveTypes", ",")?;
    // Java does not carry these along
    if duration == Duration::Perpetual
        && (hidden.union(granted.hidden) != KwSet::EMPTY
            || change.cant_have != KwSet::EMPTY
            || types.as_ref().is_some_and(|t| t.every_creature))
    {
        return Err(r.bad("Duration", "Perpetual"));
    }
    let lose_this = r.flag("RemoveThisAbility")?;
    let mana = |key: &str, more: bool| match r.get(key) {
        None => Ok(None),
        // Java only does this for good
        Some(_) if duration != Duration::Perpetual => Err(r.bad("Duration", key)),
        Some(text) => Ok(Some((Arc::new(ManaCost::parse(text).map_err(|_| r.bad(key, text))?), more))),
    };
    let mana = mana("Incorporate", true)?.or(mana("ManaCost", false)?);
    let revert = match r.get("RevertCost") {
        None => None,
        Some(text) => Some(l.cost(&ScriptCost::parse(text).map_err(|_| r.bad("RevertCost", text))?)?),
    };
    if revert.is_some() && duration != Duration::Permanent {
        return Err(r.bad("Duration", r.get("Duration").unwrap_or_default()));
    }
    let ask = api == ApiType::Animate && r.flag("Optional")?;
    r.get("OptionQuestion");
    Ok(Some(Op::Act(Arc::new(Animate {
        on,
        zones,
        chosen_type: adds_chosen_type(r, "Types", ","),
        power: r.get("Power").map(|n| l.amount(n)).transpose()?,
        toughness: r.get("Toughness").map(|n| l.amount(n)).transpose()?,
        types,
        colors: match r.get("Colors") {
            None => None,
            Some(c) => Some(color_change(c, ",", !overwrite)?),
        },
        name: r.get("Name").map(Arc::from),
        lose_this,
        itself,
        mana,
        revert,
        abilities: (change != AbilityChange::default()).then(|| Arc::new(change)),
        hidden: hidden.union(granted.hidden),
        duration,
        ask: ask.then(|| r.get("SpellDescription").unwrap_or("change it").to_owned()),
        remember: r.flag("RememberAnimated")?,
        remembers: match r.get("RememberObjects") {
            None => Vec::new(),
            Some(list) => list.split(" & ").map(|d| l.defined_with(d, aim.targets)).collect::<Lowered<_>>()?,
        },
        imprints: r.get("ImprintCards").map(|d| l.defined_with(d, aim.targets)).transpose()?,
        at_end: if api == ApiType::Animate { at_end::lower(l, r)? } else { None },
        transfer_activator: r.flag("TransferActivator")?,
    }))))
}

/// Ends all changes that were made at some time.
#[derive(Debug)]
struct EndChanges(u64);

impl Act for EndChanges {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, _: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        g.end_changes_of(self.0);
        Ok(())
    }
}

impl Act for Animate {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(until) = g.until(self.duration, ctx) else { return Ok(()) };
        let time = g.tick();
        let amount = |n: &Option<Amount>| n.as_ref().map(|n| g.amount(n, ctx, steps));
        let size = (amount(&self.power), amount(&self.toughness));
        let mut cards = self.on.cards(&self.zones, g, ctx, steps);
        // Java: `AnimateEffect` asks `equalsWithGameTimestamp`, so not for a source that has moved since. Only what
        // enters the battlefield stays the same card (`GameAction.changeZone`)
        let there = g.card(ctx.source.obj.id).zone == Zone::Battlefield;
        // what happens at the end of turn is for these all the same
        let meant = cards.clone();
        if matches!(self.on, On::These(Defined::Source)) && !g.is_current(ctx.source.obj) && !there {
            cards.clear();
        }
        if let Some(text) = &self.ask
            && !g.ask_yes(io, ctx.you, Question::May(text.clone()), Some(ctx.source.obj.id))?
        {
            return Ok(());
        }
        let mut what = Vec::new();
        what.extend(self.name.clone().map(What::Name));
        what.extend(self.mana.clone().map(|(mana, more)| What::Mana(mana, more)));
        if let Some(change) = &self.types {
            let mut change = Arc::clone(change);
            if change.joined {
                g.java_mistake(
                    "an Animate with two types written as one gives none, Subversive Acolyte has no type left",
                );
            }
            if self.chosen_type.is_some() {
                Arc::make_mut(&mut change).add = TypeLine::default();
                change = g.with_chosen_type(&change, self.chosen_type, ctx);
            }
            what.push(What::Types(change));
        }
        if let Some(change) = self.colors {
            // without a choice it has no color
            let none = ColorChange { chosen: false, ..change };
            what.push(What::Colors(g.with_chosen_color(change, ctx).unwrap_or(none)));
        }
        if self.lose_this || self.itself || self.revert.is_some() {
            // these depend on what is resolving
            let mut change = self.abilities.as_deref().cloned().unwrap_or_default();
            if let (true, Some(Root::Activated(this))) = (self.lose_this, &ctx.root) {
                change.lose_this = Some(Arc::clone(this));
            }
            match &ctx.root {
                Some(Root::Activated(this)) if self.itself => change.gain.activated.push(Arc::clone(this)),
                Some(Root::Trigger(this)) if self.itself => change.gain.triggers.push(Arc::clone(this)),
                _ => {}
            }
            if let Some(cost) = &self.revert {
                let end = simple(Op::Act(Arc::new(EndChanges(time))));
                let text = "end this effect".to_owned();
                change
                    .gain
                    .activated
                    .push(Arc::new(Activated { immediate: true, ..activated(cost.clone(), end, text) }));
            }
            what.push(What::Abilities(Arc::new(change)));
        } else if let (true, Some(change)) = (self.transfer_activator, &self.abilities) {
            // Java: `sSA.getRestrictions().setActivator("Player.PlayerUID_...")`
            let only = Filter(vec![Alternative {
                negated: false,
                base: Base::Player,
                props: vec![(false, Prop::Seat(ctx.you.0))],
            }]);
            let mut change = AbilityChange::clone(change);
            for a in &mut change.gain.activated {
                Arc::make_mut(a).activator = Some(only.clone());
            }
            what.push(What::Abilities(Arc::new(change)));
        } else {
            what.extend(self.abilities.clone().map(What::Abilities));
        }
        if size != (None, None) {
            what.push(What::SetSize(size.0, size.1));
        }
        if self.hidden != KwSet::EMPTY {
            what.push(What::Hidden(self.hidden));
        }
        let objects: Vec<_> = self.remembers.iter().flat_map(|d| g.defined(d, ctx, steps)).collect();
        let imprinted = self.imprints.as_ref().map_or_else(Vec::new, |d| g.defined_cards(d, ctx, steps));
        for o in &cards {
            let card = g.card_mut(o.id);
            card.remembered.extend(objects.iter().copied());
            card.imprinted.extend(imprinted.iter().copied().map(Target::Card));
        }
        if self.remember {
            g.remember(ctx, cards.iter().copied().map(Target::Card));
        }
        if !meant.is_empty() {
            g.at_end(&self.at_end, &meant, ctx);
        }
        if self.duration == Duration::WhileFaceDown {
            for o in &cards {
                // Java: `Card.addFaceupCommand`, which is only run as it is turned up
                g.alter_at(time, vec![*o], what.clone(), vec![crate::lasting::Until::TurnsUp(*o)]);
            }
        } else {
            g.alter_at(time, cards.clone(), what, until);
        }
        if matches!(&ctx.root, Some(Root::Activated(a)) if a.tag == Tag::Crew) {
            let by: Vec<_> = ctx.paid.iter().filter(|(how, _)| *how == Paid::Tapped).map(|(_, c)| c.clone()).collect();
            cards.iter().for_each(|o| g.ridden(o.id, false, by.clone()));
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        self.abilities.as_ref().is_some_and(|a| a.lose != Losing::Nothing)
    }
}
