//! Keeping permanents and players from harm for a turn: preventing damage and regenerating.

use std::sync::Arc;

use forge_cards::{ApiType, ReplacementType};

use super::effect::{End, Forget};
use super::{Act, Io, effect_rules};
use crate::lasting::Until;
use crate::lower::{Aim, Lower, Lowered, Reader, simple};
use crate::replace::{Occasion, Outcome, Replacement, Split};
use crate::rules::{
    Amount, CardRules, Condition, Count, Defined, Effect, Event, Filter, Group, Measure, Op, Trigger, Zone,
};
use crate::state::{CardId, Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;

/// Java: `DamagePreventEffect`. Each target gets a shield of its own.
#[derive(Debug)]
struct Prevent {
    rules: Arc<CardRules>,
    whom: Defined,
    /// One of these at random instead.
    random: Option<(Option<Filter>, Option<Defined>)>,
    amount: Amount,
    divided: bool,
    /// Something that the shield's own effect refers to.
    about: Option<Defined>,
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
    /// What it remembers besides that.
    also: Option<Defined>,
}

/// Java: `RegenerationEffect`. What happens instead of being destroyed.
#[derive(Debug)]
struct Regeneration {
    what: Defined,
}

/// Java: `HealDamageEffect`.
#[derive(Debug)]
struct Heal {
    what: Defined,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let name = |what: &str| format!("CARDNAME's {what}");
    let here = || Some(vec![Zone::Command]);
    let act: Arc<dyn Act> = match api {
        ApiType::PreventDamage => {
            let shield = || Amount::Count(Box::new(Count::Shield(Amount::Fixed(0))));
            let on = Occasion::Damaged {
                source: None,
                target: Some(l.filter("Card.IsRemembered,Player.IsRemembered")?),
                combat: None,
                amount: None,
                to: None,
                cause: None,
                like_source: None,
            };
            let inside = Lower { in_effect: true, trigger: None, replacing: Some(ReplacementType::DamageDone), ..l };
            let after = r.get("PreventionSubAbility").map(|name| inside.sub(name)).transpose()?;
            if after.as_ref().is_some_and(|e| e.chain().any(|e| e.target.is_some())) {
                return Err("value PreventDamage PreventionSubAbility with targets".to_owned());
            }
            let mut rules = effect_rules(name("Effect"));
            rules.colors = l.face.colors;
            rules.replacements.push(Arc::new(Replacement {
                prevents: true,
                after,
                shield: Some(shield()),
                split: Split::Prevention,
                zones: here(),
                effect: Some(simple(Op::Act(super::replacing::shrink(shield())))),
                ..Replacement::new(on, "Prevent the next damage.".to_owned())
            }));
            forget_on_moved(&mut rules);
            Arc::new(Prevent {
                rules: Arc::new(rules),
                whom: aim.who("Self")?,
                random: if r.get("Random").is_some() {
                    let cards = r.get("CardChoices").map(|f| l.filter(f)).transpose()?;
                    Some((cards, r.get("PlayerChoices").map(|d| l.defined(d)).transpose()?))
                } else {
                    None
                },
                amount: l.amount(r.need("Amount")?)?,
                divided: r.get("DividedAsYouChoose").is_some(),
                about: r.get("ShieldEffectTarget").map(|d| l.defined_with(d, aim.targets)).transpose()?,
            })
        }
        ApiType::Fog => {
            let on = Occasion::Damaged {
                source: None,
                target: None,
                combat: Some(true),
                amount: None,
                to: None,
                cause: None,
                like_source: None,
            };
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
                value: Amount::Count(Box::new(Count::Of(Group::Defined(Defined::Remembered), Measure::Cards))),
                cmp: crate::rules::Cmp::Eq,
                to: Amount::Fixed(0),
            };
            let end = Effect { conditions: vec![none_left], ..Effect::clone(&simple(Op::Act(Arc::new(End)))) };
            let inside = Lower { in_effect: true, trigger: None, replacing: Some(ReplacementType::Destroy), ..l };
            let then = r.get("RegenerationAbility").map(|name| inside.sub(name)).transpose()?;
            if then.as_ref().is_some_and(|e| e.chain().any(|e| e.target.is_some())) {
                return Err("value Regenerate RegenerationAbility with targets".to_owned());
            }
            let end = Effect { next: then, ..end };
            let also = r.get("RememberObjects").map(|d| l.defined_with(d, aim.targets)).transpose()?;
            let regenerate = Op::Act(Arc::new(Regeneration { what: Defined::Replaced }));
            let mut rules = effect_rules(name("Regeneration"));
            rules.colors = l.face.colors;
            rules.replacements.push(Arc::new(Replacement {
                zones: here(),
                effect: Some(Arc::new(Effect { next: Some(Arc::new(end)), ..Effect::clone(&simple(regenerate)) })),
                ..Replacement::new(on, "Regeneration".to_owned())
            }));
            forget_on_moved(&mut rules);
            Arc::new(Regenerate { rules: Arc::new(rules), what: aim.defined_or_targets("Self")?, also })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(act)))
}

/// The same effect where a script spells it out.
pub(super) fn regeneration(l: Lower<'_>, api: ApiType, r: &Reader<'_>) -> Lowered<Option<Op>> {
    let what = || l.defined(r.get("Defined").unwrap_or("Self"));
    Ok(Some(Op::Act(match api {
        ApiType::Regeneration => Arc::new(Regeneration { what: what()? }),
        ApiType::HealDamage => Arc::new(Heal { what: what()? }),
        _ => return Ok(None),
    })))
}

/// Java: `addForgetOnMovedTrigger(eff, "Battlefield")`.
pub(super) fn forget_on_moved(rules: &mut CardRules) {
    let event = Event::RememberedLeft { from: vec![Zone::Battlefield], to_any: false };
    let trigger = Trigger::new(event, simple(Op::Act(Arc::new(Forget))), String::new());
    rules.triggers.push(Arc::new(Trigger { zones: Some(vec![Zone::Command]), immediate: true, ..trigger }));
}

impl Game {
    /// An effect for this turn that remembers something.
    pub(super) fn shield_effect(
        &mut self,
        rules: &Arc<CardRules>,
        p: PlayerId,
        ctx: &Ctx,
        what: Vec<Target>,
        shield: i32,
    ) -> CardId {
        let source = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let id = self.add_effect(Arc::clone(rules), p, &source, vec![Until::EndOfTurn]);
        let card = self.card_mut(id);
        (card.remembered, card.shield) = (what, Some(shield));
        id
    }

    /// Who controls the source, which these effects use instead of who used the ability.
    fn source_controller(&self, ctx: &Ctx) -> PlayerId {
        self.known(ctx.source.obj).map_or(ctx.source.controller, |s| s.controller)
    }
}

impl Act for Prevent {
    fn divided(&self) -> Option<&Amount> {
        self.divided.then_some(&self.amount)
    }

    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let (n, p) = (g.amount(&self.amount, ctx, steps), g.source_controller(ctx));
        // Java only remembers the last of several
        let about = self.about.as_ref().and_then(|d| g.defined(d, ctx, steps).last().copied());
        let shares = steps.last().filter(|_| self.divided).map_or(&[][..], |s| &s.shares);
        let mut whom = g.defined(&self.whom, ctx, steps);
        if let Some((cards, players)) = &self.random {
            let mut open: Vec<Target> = Vec::new();
            if let Some(f) = cards {
                open.extend(g.find(Zone::Battlefield, f, ctx).into_iter().map(|id| Target::Card(g.obj(id))));
            }
            if let Some(d) = players {
                let mut players = g.defined_players(d, ctx, steps);
                players.sort_unstable_by_key(|p| p.0);
                open.extend(players.into_iter().map(Target::Player));
            }
            whom = g.random_one("DamagePreventEffect", &open).into_iter().collect();
            g.remember(ctx, whom.clone());
        }
        // Java: `getDefinedEntities` has the players in the order they sit in, whoever's turn it is
        if !self.divided && whom.len() > 1 {
            let mut players: Vec<_> = whom.iter().copied().filter(|t| matches!(t, Target::Player(_))).collect();
            players.sort_by_key(|t| if let Target::Player(p) = t { g.place_of(*p) } else { 0 });
            let places = whom.iter_mut().filter(|t| matches!(t, Target::Player(_)));
            places.zip(players).for_each(|(place, p)| *place = p);
        }
        for (i, t) in whom.into_iter().enumerate() {
            let n = shares.get(i).copied().unwrap_or(n);
            if matches!(t, Target::Player(_)) || matches!(t, Target::Card(o) if g.on_battlefield(o)) {
                let id = g.shield_effect(&self.rules, p, ctx, vec![t], n);
                g.card_mut(id).imprinted.extend(about);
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
        let mut cards: Vec<_> = cards.map(Target::Card).collect();
        if !cards.is_empty() {
            cards.extend(self.also.iter().flat_map(|d| g.defined(d, ctx, steps)));
            g.shield_effect(&self.rules, ctx.you, ctx, cards, 0);
        }
        Ok(())
    }
}

impl Act for Heal {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut cards = g.defined_cards(&self.what, ctx, steps);
        cards.retain(|o| g.is_current(*o));
        for o in cards {
            let card = g.card_mut(o.id);
            (card.damage, card.deathtouched) = (0, false);
        }
        Ok(())
    }
}

impl Act for Regeneration {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut tapped = Vec::new();
        for o in g.defined_cards(&self.what, ctx, steps) {
            let card = g.card_mut(o.id);
            (card.damage, card.deathtouched) = (0, false);
            let controller = g.card(o.id).controller;
            if g.tap_by(io, o.id, Some(controller))? {
                tapped.push(o.id);
            }
            g.annals.regenerated.push(o);
            if let Some(combat) = &mut g.combat {
                combat.withdraw(o);
            }
            if g.card(ctx.source.obj.id).effect_of.is_some() {
                let effect = g.card_mut(ctx.source.obj.id);
                effect.remembered.retain(|t| !matches!(t, Target::Card(r) if r.id == o.id));
            }
        }
        g.tapped_together(&tapped);
        Ok(())
    }
}
