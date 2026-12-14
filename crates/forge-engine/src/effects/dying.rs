//! "If that creature would die this turn, exile it instead", which several effects end with. Java:
//! `SpellAbilityEffect.replaceDying`.

use std::sync::Arc;

use forge_cards::{ApiType, ReplacementType};

use super::shield::forget_on_moved;
use super::{Act, Io, effect_rules};
use crate::lower::{Lower, Lowered, Reader};
use crate::replace::{Occasion, Replacement};
use crate::rules::{Amount, CardRules, Condition, Defined, Filter, Op, Zone};
use crate::state::{Ctx, Game, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
pub(super) struct Dying {
    rules: Arc<CardRules>,
    what: Defined,
    condition: Option<Condition>,
    /// One effect for each of them.
    apart: bool,
}

/// An effect and then this.
#[derive(Debug)]
struct Then {
    first: Op,
    dying: Dying,
}

/// Damage that can't be prevented.
#[derive(Debug)]
struct Unpreventable(Op);

impl Act for Unpreventable {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        g.no_prevention = true;
        g.run(io, &self.0, ctx, steps)?;
        // it may only have been gathered, to be dealt by something else
        g.no_prevention = false;
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }

    fn divided(&self) -> Option<&Amount> {
        self.0.divided()
    }
}

impl Dying {
    pub(super) fn lower(l: Lower<'_>, r: &Reader<'_>, targets: bool) -> Lowered<Option<Self>> {
        let Some(what) = r.get("ReplaceDyingDefined") else { return Ok(None) };
        let condition = match r.get("ReplaceDyingCondition") {
            None => None,
            Some("Kicked") => Some(Condition::kicked()),
            Some(other) => return Err(r.bad("ReplaceDyingCondition", other)),
        };
        let exile = "Defined$ ReplacedCard | Origin$ Battlefield | Destination$ Exile";
        let with = if r.get("ReplaceDyingExiledWith").is_some() { " | ExiledWithEffectSource$ True" } else { "" };
        let inside = Lower { replacing: Some(ReplacementType::Moved), trigger: None, in_effect: true, ..l };
        let exile = inside.scripted_effect(ApiType::ChangeZone, &format!("{exile}{with}"))?;
        let on = Occasion::Moved {
            card: None,
            was: Some(Filter::remembered()),
            from: Some(vec![Zone::Battlefield]),
            to: Some(vec![Zone::Graveyard]),
            not_to: None,
            fizzled: None,
            discarded: None,
            cycled: None,
            found: false,
            by: None,
        };
        let mut rules = effect_rules("CARDNAME's Effect".to_owned());
        rules.colors = l.face.colors;
        rules.replacements.push(Arc::new(Replacement {
            zones: Some(vec![Zone::Command]),
            effect: Some(exile),
            ..Replacement::new(on, "If that permanent would die this turn, exile it instead.".to_owned())
        }));
        forget_on_moved(&mut rules);
        Ok(Some(Self { rules: Arc::new(rules), what: l.defined_with(what, targets)?, condition, apart: false }))
    }

    /// `LeaveBattlefield$ Exile`. Java: `SpellAbilityEffect.addLeaveBattlefieldReplacement`.
    fn leaving(l: Lower<'_>, r: &Reader<'_>, targets: bool) -> Lowered<Option<Self>> {
        match r.get("LeaveBattlefield") {
            None => return Ok(None),
            Some("Exile") => {}
            Some(zone) => return Err(r.bad("LeaveBattlefield", zone)),
        }
        let exile = "Defined$ ReplacedCard | Origin$ Battlefield | Destination$ Exile";
        let inside = Lower { replacing: Some(ReplacementType::Moved), trigger: None, in_effect: true, ..l };
        let exile = inside.scripted_effect(ApiType::ChangeZone, exile)?;
        let on = Occasion::Moved {
            card: None,
            was: Some(Filter::remembered()),
            from: Some(vec![Zone::Battlefield]),
            to: None,
            not_to: Some(vec![Zone::Exile]),
            fizzled: None,
            discarded: None,
            cycled: None,
            found: false,
            by: None,
        };
        let mut rules = effect_rules("CARDNAME's Effect".to_owned());
        rules.colors = l.face.colors;
        let text = "If that permanent would leave the battlefield, exile it instead of putting it anywhere else.";
        rules.replacements.push(Arc::new(Replacement {
            zones: Some(vec![Zone::Command]),
            effect: Some(exile),
            ..Replacement::new(on, text.to_owned())
        }));
        forget_on_moved(&mut rules);
        let what = r.get("Defined").unwrap_or(if targets { "Targeted" } else { "Self" });
        Ok(Some(Self { rules: Arc::new(rules), what: l.defined_with(what, targets)?, condition: None, apart: true }))
    }

    pub(super) fn begin(&self, g: &mut Game, ctx: &Ctx, steps: &[Step]) {
        if self.condition.as_ref().is_some_and(|c| !g.all_hold_in(std::slice::from_ref(c), ctx, steps)) {
            return;
        }
        let cards = g.defined_cards(&self.what, ctx, steps);
        if self.apart {
            // these are there for as long as the permanent is
            let source = g.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
            for o in cards {
                let id = g.add_effect(Arc::clone(&self.rules), ctx.you, &source, Vec::new());
                g.card_mut(id).remembered = vec![Target::Card(o)];
            }
        } else if !cards.is_empty() {
            g.shield_effect(&self.rules, ctx.you, ctx, cards.into_iter().map(Target::Card).collect(), 0);
        }
    }
}

/// Adds it to an effect that Forge lets have it.
pub(crate) fn then_dying(l: Lower<'_>, api: ApiType, r: &Reader<'_>, targets: bool, first: Op) -> Lowered<Op> {
    use ApiType as A;
    let first = match api {
        A::DealDamage | A::DamageResolve if r.get("NoPrevention").is_some() => Op::Act(Arc::new(Unpreventable(first))),
        _ => first,
    };
    if matches!(api, A::Animate | A::Pump)
        && let Some(dying) = Dying::leaving(l, r, targets)?
    {
        return Ok(Op::Act(Arc::new(Then { first, dying })));
    }
    if !matches!(api, A::DealDamage | A::DamageAll | A::DamageResolve | A::Pump | A::PumpAll) {
        return Ok(first);
    }
    Ok(match Dying::lower(l, r, targets)? {
        Some(dying) => Op::Act(Arc::new(Then { first, dying })),
        None => first,
    })
}

impl Act for Then {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        // nothing at all happens without anyone to deal the damage
        if let Op::Damage { by: Some(by), .. } = &self.first
            && g.defined(by, ctx, steps).is_empty()
        {
            return Ok(());
        }
        g.run(io, &self.first, ctx, steps)?;
        self.dying.begin(g, ctx, steps);
        Ok(())
    }

    fn divided(&self) -> Option<&Amount> {
        self.first.divided()
    }

    fn is_harmful(&self) -> bool {
        match &self.first {
            Op::Act(act) => act.is_harmful(),
            first => matches!(first, Op::Damage { .. }),
        }
    }
}
