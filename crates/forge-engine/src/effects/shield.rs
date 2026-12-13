//! Keeping permanents and players from harm for a turn: preventing damage and regenerating.

use std::sync::Arc;

use forge_cards::ApiType;

use super::effect::{End, Forget};
use super::{Act, Io, effect_rules};
use crate::lasting::Span;
use crate::lower::{Aim, Lower, Lowered, Reader, simple};
use crate::replace::{Occasion, Outcome, Replacement, Split};
use crate::rules::{Amount, CardRules, Condition, Count, Defined, Effect, Event, Filter, Op, Trigger, Zone};
use crate::state::{Ctx, Game, Obj, PlayerId, Step, Target};
use crate::turn::Stop;

/// Java: `DamagePreventEffect`. Each target gets a shield of its own.
#[derive(Debug)]
struct Prevent {
    rules: Arc<CardRules>,
    whom: Defined,
    amount: Amount,
}

/// Java: `FogEffect`.
#[derive(Debug)]
struct Fog {
    rules: Arc<CardRules>,
}

/// Java: `RegenerateEffect`. All of them share one effect.
#[derive(Debug)]
struct Regenerate {
    rules: Arc<CardRules>,
    what: Defined,
}

/// Java: `RegenerationEffect`. What happens instead of being destroyed.
#[derive(Debug)]
struct Regeneration {
    what: Defined,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let name = |what: &str| format!("{}'s {what}", l.face.name);
    let here = || Some(vec![Zone::Command]);
    let act: Arc<dyn Act> = match api {
        ApiType::PreventDamage => {
            let shield = || Amount::Count(Box::new(Count::Shield(0)));
            let on = Occasion::Damaged {
                source: None,
                target: Some(l.filter("Card.IsRemembered,Player.IsRemembered")?),
                combat: None,
                amount: None,
                to: None,
            };
            let mut rules = effect_rules(name("Effect"));
            rules.colors = l.face.colors;
            rules.replacements.push(Arc::new(Replacement {
                prevents: true,
                shield: Some(shield()),
                split: Split::Prevention,
                zones: here(),
                effect: Some(simple(Op::Act(super::replacing::shrink(shield())))),
                ..Replacement::new(on, "Prevent the next damage.".to_owned())
            }));
            forget_on_moved(l, &mut rules)?;
            let amount = l.amount(r.need("Amount")?)?;
            Arc::new(Prevent { rules: Arc::new(rules), whom: aim.who("Self")?, amount })
        }
        ApiType::Fog => {
            let on = Occasion::Damaged { source: None, target: None, combat: Some(true), amount: None, to: None };
            let mut rules = effect_rules(name("Effect"));
            rules.colors = l.face.colors;
            rules.replacements.push(Arc::new(Replacement {
                prevents: true,
                outcome: Outcome::Prevented,
                zones: here(),
                ..Replacement::new(on, "Prevent all combat damage this turn.".to_owned())
            }));
            Arc::new(Fog { rules: Arc::new(rules) })
        }
        ApiType::Regenerate => {
            let on = Occasion::Destroyed { card: Some(Filter::remembered()), shield: true };
            let none_left = Condition {
                value: Amount::Count(Box::new(Count::Matching(Defined::Remembered, l.filter("Card")?))),
                cmp: crate::rules::Cmp::Eq,
                to: Amount::Fixed(0),
            };
            let end = Effect { conditions: vec![none_left], ..Effect::clone(&simple(Op::Act(Arc::new(End)))) };
            let regenerate = Op::Act(Arc::new(Regeneration { what: Defined::Replaced }));
            let mut rules = effect_rules(name("Regeneration"));
            rules.colors = l.face.colors;
            rules.replacements.push(Arc::new(Replacement {
                zones: here(),
                effect: Some(Arc::new(Effect { next: Some(Arc::new(end)), ..Effect::clone(&simple(regenerate)) })),
                ..Replacement::new(on, "Regeneration".to_owned())
            }));
            forget_on_moved(l, &mut rules)?;
            Arc::new(Regenerate { rules: Arc::new(rules), what: aim.who("Self")? })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(act)))
}

/// The same effect where a script spells it out.
pub(super) fn regeneration(l: Lower<'_>, api: ApiType, r: &Reader<'_>) -> Lowered<Option<Op>> {
    if api != ApiType::Regeneration {
        return Ok(None);
    }
    let what = l.defined(r.get("Defined").unwrap_or("Self"))?;
    Ok(Some(Op::Act(Arc::new(Regeneration { what }))))
}

/// Java: `addForgetOnMovedTrigger(eff, "Battlefield")`.
fn forget_on_moved(_: Lower<'_>, rules: &mut CardRules) -> Lowered<()> {
    let event = Event::RememberedLeft { from: vec![Zone::Battlefield], to_any: false };
    let trigger = Trigger::new(event, simple(Op::Act(Arc::new(Forget))), String::new());
    rules.triggers.push(Arc::new(Trigger { zones: Some(vec![Zone::Command]), immediate: true, ..trigger }));
    Ok(())
}

impl Game {
    fn shield_effect(&mut self, rules: &Arc<CardRules>, p: PlayerId, ctx: &Ctx, what: Vec<Target>, shield: i32) {
        let source = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let id = self.add_effect(Arc::clone(rules), p, &source);
        let card = self.card_mut(id);
        (card.remembered, card.shield) = (what, Some(shield));
        self.end_later(id, Span::EndOfTurn, ctx, p);
    }

    /// Who controls the source, which these effects use instead of who used the ability.
    fn source_controller(&self, ctx: &Ctx) -> PlayerId {
        self.known(ctx.source.obj).map_or(ctx.source.controller, |s| s.controller)
    }
}

impl Act for Prevent {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let (n, p) = (g.amount(&self.amount, ctx, steps), g.source_controller(ctx));
        for t in g.defined(&self.whom, ctx, steps) {
            if matches!(t, Target::Player(_)) || matches!(t, Target::Card(o) if g.on_battlefield(o)) {
                g.shield_effect(&self.rules, p, ctx, vec![t], n);
            }
        }
        Ok(())
    }
}

impl Act for Fog {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let p = g.source_controller(ctx);
        g.shield_effect(&self.rules, p, ctx, Vec::new(), 0);
        Ok(())
    }
}

impl Act for Regenerate {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let cards = g.defined_cards(&self.what, ctx, steps).into_iter().filter(|o| g.on_battlefield(*o));
        let cards: Vec<_> = cards.map(Target::Card).collect();
        if !cards.is_empty() {
            g.shield_effect(&self.rules, ctx.you, ctx, cards, 0);
        }
        Ok(())
    }
}

impl Act for Regeneration {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.what, ctx, steps) {
            let card = g.card_mut(o.id);
            (card.damage, card.deathtouched) = (0, false);
            g.tap(o.id);
            g.remove_from_combat(o);
            if g.card(ctx.source.obj.id).effect_of.is_some() {
                let effect = g.card_mut(ctx.source.obj.id);
                effect.remembered.retain(|t| !matches!(t, Target::Card(r) if r.id == o.id));
            }
        }
        Ok(())
    }
}

impl Game {
    pub(crate) fn remove_from_combat(&mut self, o: Obj) {
        if let Some(c) = &mut self.combat {
            c.attacks.retain(|a| a.attacker != o);
            c.attacks.iter_mut().for_each(|a| a.blockers.retain(|b| *b != o));
        }
    }
}
