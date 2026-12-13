//! Copying spells and countering them.

use std::sync::Arc;

use forge_cards::ApiType;

use super::copy::Except;
use super::{Act, Io};
use crate::chars::mana_value;
use crate::decide::Question;
use crate::events::Arrival;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::quirks::Quirk;
use crate::rules::{Amount, CardRules, Defined, Op, Zone};
use crate::state::{CardId, Cast, Ctx, Game, PlayerId, StackItem, Step, Target};
use crate::turn::Stop;
use crate::watched::Thing;

/// Java: `CopySpellAbilityEffect`.
#[derive(Debug)]
struct Copy {
    what: What,
    who: Defined,
    amount: Amount,
    new_targets: bool,
    optional: bool,
    remember: bool,
    /// How the copies of the card differ from it.
    except: Option<Except>,
}

#[derive(Clone, Debug)]
enum What {
    /// The spell this effect is part of.
    Itself,
    /// The spell with epic that made the effect in the command zone, without its last part.
    Epic,
    /// Wherever it is by now.
    Spells(Defined),
}

/// Java: `CounterEffect`, for what the plain one does not know.
#[derive(Debug)]
struct Counter {
    what: Defined,
    to: Zone,
    bottom: bool,
    optional: bool,
    remember: bool,
    /// Whether it can be countered or not.
    remember_anyway: bool,
    remember_cost: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let op: Arc<dyn Act> = match api {
        ApiType::CopySpellAbility => {
            let kinds = r.get("TargetType").unwrap_or("Spell");
            if aim.targets && kinds != "Spell" {
                return Err(r.bad("TargetType", kinds));
            }
            let what = match r.get("Defined") {
                Some("Parent") => What::Itself,
                Some("EffectSource") if r.flag("Epic")? => What::Epic,
                Some(d @ ("TriggeredSpellAbility" | "Targeted")) => {
                    aim.mark();
                    What::Spells(l.defined_with(d, aim.targets)?)
                }
                Some(d) => return Err(r.bad("Defined", d)),
                None if aim.targets => What::Spells(aim.who("Self")?),
                None => return Err("param CopySpellAbility without Defined".to_owned()),
            };
            let differs = ["NonLegendary", "SetPower", "SetToughness", "AddTypes", "SetColor"];
            Arc::new(Copy {
                what,
                except: differs.iter().any(|key| r.get(key).is_some()).then(|| Except::lower(l, r)).transpose()?,
                who: l.defined_with(r.get("Controller").unwrap_or("You"), aim.targets)?,
                amount: l.amount(r.get("Amount").unwrap_or("1"))?,
                new_targets: r.get("MayChooseTarget").is_some(),
                optional: r.get("Optional").is_some(),
                remember: r.get("RememberNewCard").is_some() || r.get("RememberCopies").is_some(),
            })
        }
        ApiType::Counter => {
            let what = match r.get("Defined") {
                Some(d @ ("TriggeredSpellAbility" | "TriggeredSourceSA" | "Targeted")) => {
                    aim.mark();
                    l.defined_with(d, aim.targets)?
                }
                // abilities have no card of their own there
                Some("ValidStack Spell.Other") => Defined::Valid(Zone::Stack, l.filter("Card.Other")?),
                Some(d) => return Err(r.bad("Defined", d)),
                None => {
                    if !aim.targets {
                        return Err("param Counter without Defined".to_owned());
                    }
                    if r.get("TargetType").is_some_and(|t| t != "Spell") {
                        return Err("value Counter TargetType".to_owned());
                    }
                    aim.who("Self")?
                }
            };
            let (to, bottom) = match r.get("Destination").unwrap_or("Graveyard") {
                "Graveyard" => (Zone::Graveyard, false),
                "Exile" => (Zone::Exile, false),
                "Hand" => (Zone::Hand, false),
                "TopOfLibrary" => (Zone::Library, false),
                "BottomOfLibrary" => (Zone::Library, true),
                z => return Err(r.bad("Destination", z)),
            };
            Arc::new(Counter {
                what,
                to,
                bottom,
                optional: r.get("Optional").is_some(),
                remember: r.get("RememberCountered").is_some(),
                remember_anyway: r.get("RememberForCounter").is_some(),
                remember_cost: r.get("RememberCounteredCMC").is_some(),
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Game {
    /// Spells an effect refers to, as they were on the stack.
    fn spells(&self, what: &What, ctx: &Ctx, steps: &[Step]) -> Vec<StackItem> {
        let d = match what {
            What::Itself => return self.resolving_item.iter().map(|i| StackItem::clone(i)).collect(),
            What::Epic => {
                let made_by = self.card(ctx.source.obj.id).made_by.iter();
                let without = |i: &Arc<StackItem>| {
                    let mut item = StackItem::clone(i);
                    item.steps.pop();
                    item
                };
                return made_by.map(without).collect();
            }
            What::Spells(d) => d,
        };
        let event = match d {
            Defined::Now(d) => d,
            d => d,
        };
        if let Defined::Event(key) = event {
            let things = ctx.cause.iter().flat_map(|c| c.under(*key));
            return things.filter_map(spell_item).collect();
        }
        let mut cards = self.defined_cards(d, ctx, steps);
        if matches!(d, Defined::Valid(Zone::Stack, _)) {
            // Java looks through the stack from the top
            cards.reverse();
        }
        let on_stack = cards.iter().filter_map(|o| self.stack.iter().find(|i| i.spell == Some(o.id)));
        on_stack.cloned().collect()
    }

    /// Puts a copy of a spell on the stack. Java: `CardFactory.copySpellAbilityAndPossiblyHost`.
    pub(crate) fn copy_spell(
        &mut self,
        io: Io<'_, '_>,
        item: &StackItem,
        you: PlayerId,
        new_targets: bool,
        change: &dyn Fn(Arc<CardRules>) -> Arc<CardRules>,
    ) -> Result<Option<CardId>, Stop> {
        let Some(original) = item.spell else {
            let ctx = Ctx { you, ..item.ctx.clone() };
            return self.stack_copy(io, item, None, ctx, new_targets).map(|()| None);
        };
        let (printed, extras) = (change(Arc::clone(&self.card(original).printed)), item.ctx.extras);
        let copy = self.create(printed, you, Zone::Stack, true);
        let time = self.tick();
        let card = self.card_mut(copy);
        (card.x_paid, card.extras, card.timestamp) = (item.ctx.x, extras, time);
        // it is not cast, but still knows for which cost the original was
        card.cast = item.ctx.source.cast.map(|c| Cast { copied: true, ..c });
        let ctx = Ctx { source: self.snap(copy), you, ..item.ctx.clone() };
        io[usize::from(you.0)].copied(self, copy);
        self.stack_copy(io, item, Some(copy), ctx, new_targets)?;
        Ok(Some(copy))
    }

    fn stack_copy(
        &mut self,
        io: Io<'_, '_>,
        item: &StackItem,
        spell: Option<CardId>,
        ctx: Ctx,
        new_targets: bool,
    ) -> Result<(), Stop> {
        let you = ctx.you;
        let mut steps = item.steps.clone();
        if new_targets && steps.iter().any(|s| !s.targets.is_empty()) {
            for i in 0..steps.len() {
                let Some(spec) = steps[i].effect.target.clone() else { continue };
                let effect = Arc::clone(&steps[i].effect);
                let old = steps[i].targets.clone();
                if old.iter().any(|t| !self.is_legal(*t, &spec, &ctx, &steps[..i], &[])) {
                    let part = steps[..i].iter().filter(|s| s.effect.target.is_some()).count();
                    if self.ask_yes(io, you, Question::KeepTargets { old, part }, Some(ctx.source.obj.id))? {
                        continue;
                    }
                }
                // with nothing else to aim at, it keeps its targets
                if let Some((targets, shares)) = self.choose_targets(io, you, &effect, &spec, &ctx, &steps[..i])? {
                    steps[i].controllers = self.controllers(&targets);
                    (steps[i].targets, steps[i].shares) = (targets, shares);
                }
            }
        }
        self.say(|g| format!("{} copies {}", g.player(you).name, ctx.source.rules.name));
        self.stack.push(StackItem { spell, ctx, steps, ..item.clone() });
        self.note_stack();
        io[usize::from(you.0)].stacked(self, you);
        self.copied_event(true);
        self.targets_event();
        Ok(())
    }

    /// A copy of a spell stops existing instead of going anywhere.
    pub(crate) fn end_spell_copy(&mut self, id: CardId) {
        self.stack.retain(|s| s.spell != Some(id));
        let card = self.card_mut(id);
        card.zone = Zone::Nowhere;
        card.stay += 1;
    }
}

fn spell_item(t: &Thing) -> Option<StackItem> {
    match t {
        Thing::Spell(s) => Some(StackItem::clone(&s.item)),
        _ => None,
    }
}

impl Act for Copy {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.amount, ctx, steps);
        let mut spells = g.spells(&self.what, ctx, steps);
        spells.retain(|item| !g.is_odd(Quirk::CantBeCopied, Some(&item.ctx.source), None));
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            for item in &spells {
                if self.optional
                    && !g.ask_yes(io, p, Question::May(format!("Copy {}", item.text)), Some(ctx.source.obj.id))?
                {
                    continue;
                }
                for _ in 0..n {
                    let sizes: Vec<_> =
                        self.except.iter().flat_map(Except::sizes).map(|a| (a, g.amount(a, ctx, steps))).collect();
                    let amount = |a: &Amount| sizes.iter().find(|(b, _)| *b == a).map_or(0, |(_, n)| *n);
                    let change = |rules: Arc<CardRules>| match &self.except {
                        Some(except) => Arc::new(except.copy(&rules, amount)),
                        None => rules,
                    };
                    let copy = g.copy_spell(io, item, p, self.new_targets, &change)?;
                    if self.remember {
                        let copy = copy.map(|id| Target::Card(g.obj(id)));
                        g.remember(ctx, copy);
                    }
                }
            }
        }
        Ok(())
    }
}

impl Act for Counter {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for item in g.spells(&What::Spells(self.what.clone()), ctx, steps) {
            let Some(id) = item.spell else {
                let same = |s: &StackItem| s.ctx.item != 0 && s.ctx.item == item.ctx.item;
                if let Some(at) = g.stack.iter().position(same) {
                    let gone = g.stack.remove(at);
                    g.say(|_| format!("{} is countered", gone.text));
                }
                continue;
            };
            if self.optional
                && !g.ask_yes(io, ctx.you, Question::May("Counter it".to_owned()), Some(ctx.source.obj.id))?
            {
                return Ok(());
            }
            if self.remember_cost {
                let cost = mana_value(&g.snap(id));
                g.chosen_mut(ctx).numbers.push(cost);
            }
            if self.remember_anyway {
                let card = Target::Card(g.obj(id));
                g.remember(ctx, [card]);
            }
            let there = g.stack.iter().any(|s| s.spell == Some(id));
            let how = Arrival { position: if self.bottom { -1 } else { 0 }, ..Arrival::default() };
            if !there || !g.counter_spell(io, g.obj(id), self.to, &how)? {
                continue;
            }
            if self.remember {
                let card = Target::Card(g.obj(id));
                g.remember(ctx, [card]);
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}
