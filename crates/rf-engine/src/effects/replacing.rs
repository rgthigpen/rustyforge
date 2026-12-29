//! Effects that change the event a replacement effect applies to.

use crate::decide::{Choice, Question};
use std::sync::Arc;

use rf_cards::ApiType;

use super::{Act, Io};
use crate::lower::{Lower, Lowered, Reader};
use crate::replace::{Attempt, Occasion, Outcome, What};
use crate::rules::{Amount, CardRules, CounterKind, Defined, Filter, MathOp, Op, Zone};
use crate::state::{Ctx, Game, Step, Target};
use crate::turn::Stop;

/// Java: `ReplaceEffect`. How much of something happens, or to whom.
#[derive(Debug)]
enum Change {
    Nothing,
    Amount(Amount),
    Affected(Defined),
    /// How many of the lowest dice do not count.
    Ignored(Amount),
    /// The planar die shows this.
    PlanarResult(crate::planechase::PlanarDie),
    /// This player chooses some that do not count.
    Chosen(Defined, Amount),
    /// This card may exchange one result with its base power or toughness.
    Swaps(Defined),
}

/// Java: `ReplaceDamageEffect`.
#[derive(Debug)]
struct Shrink {
    by: Amount,
    divides: bool,
}

/// Java: `ReplaceSplitDamageEffect`.
#[derive(Debug)]
struct Redirect {
    up_to: Amount,
    to: Defined,
    divides: bool,
}

/// Java: `ReplaceCounterEffect`.
#[derive(Debug)]
struct Counters {
    kind: Option<CounterKind>,
    /// Only those that this player puts.
    by: Option<crate::rules::Filter>,
    amount: Amount,
}

/// Java: `ReplaceTokenEffect`.
#[derive(Debug)]
enum Tokens {
    Number(MathOp),
    Also(Vec<Arc<CardRules>>, Option<Amount>),
    Instead(Vec<Arc<CardRules>>),
    /// Copies of one of these permanents, which the player chooses.
    Copies(Filter),
    For(Defined),
}

/// How much damage a replacement effect takes care of altogether, if that is limited.
pub(crate) fn shield_of(op: &Op) -> Option<Amount> {
    let Op::Act(act) = op else { return None };
    act.shield()
}

pub(super) fn shrink(by: Amount) -> Arc<dyn Act> {
    Arc::new(Shrink { by, divides: false })
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>) -> Lowered<Option<Op>> {
    use rf_cards::ReplacementType as T;
    let event = l.replacing;
    let tokens = || -> Lowered<Vec<_>> { r.need("TokenScript")?.split(',').map(|t| (l.tokens)(t)).collect() };
    let act: Arc<dyn Act> = match (api, event) {
        // changes nothing but that it still happens
        (ApiType::ReplaceEffect, Some(T::Moved)) if r.get("VarName").is_none() => Arc::new(Change::Nothing),
        (ApiType::ReplaceEffect, Some(event)) => {
            let (name, value) = (r.need("VarName")?, r.need("VarValue")?);
            let fits = matches!(
                (name, event),
                ("DamageAmount", T::DamageDone)
                    | ("LifeGained", T::GainLife)
                    | ("Amount", T::LifeReduced | T::CopySpell)
                    | ("Number", T::RollDice | T::RollPlanarDice | T::Mill | T::DrawCards)
                    | ("Num", T::Scry | T::Proliferate)
                    | ("Result", T::RemoveCounter)
            );
            Arc::new(match r.get("VarType").unwrap_or("amount") {
                "amount" if fits => Change::Amount(l.amount(value)?),
                "amount" if name == "Ignore" && event == T::RollDice => Change::Ignored(l.amount(value)?),
                "PlanarDice" if name == "Result" && event == T::PlanarDiceResult => Change::PlanarResult(
                    crate::planechase::PlanarDie::named(value).ok_or_else(|| r.bad("VarValue", value))?,
                ),
                "Map" if name == "IgnoreChosen" && matches!(event, T::RollDice | T::RollPlanarDice) => {
                    Change::Chosen(l.defined(r.need("VarKey")?)?, l.amount(value)?)
                }
                "CardSet" if name == "DicePTExchanges" && event == T::RollDice => Change::Swaps(l.defined(value)?),
                "Card" | "Player" | "GameEntity" if name == "Affected" => Change::Affected(l.defined(value)?),
                kind => return Err(format!("value ReplaceEffect VarName$ {name} VarType$ {kind}")),
            })
        }
        (ApiType::ReplaceDamage, Some(T::DamageDone)) => {
            Arc::new(Shrink { by: l.shield_amount(r.get("Amount").unwrap_or("1"))?, divides: r.flag("DivideShield")? })
        }
        (ApiType::ReplaceSplitDamage, Some(T::DamageDone)) => Arc::new(Redirect {
            up_to: l.shield_amount(r.get("VarName").unwrap_or("1"))?,
            to: l.defined(r.need("DamageTarget")?)?,
            divides: r.flag("DivideShield")?,
        }),
        (ApiType::ReplaceCounter, Some(T::AddCounter)) => {
            // only asked if several players put counters at once
            r.get("ChooseCounter");
            Arc::new(Counters {
                kind: r.get("ValidCounterType").map(crate::lower::any_counter_kind).transpose()?,
                by: r.get("ValidSource").map(|f| l.filter(f)).transpose()?,
                amount: l.amount(r.need("Amount")?)?,
            })
        }
        (ApiType::ReplaceToken, Some(T::CreateToken)) => Arc::new(match r.need("Type")? {
            "Amount" => Tokens::Number(l.math(r.get("Amount").unwrap_or("Twice"))?),
            "AddToken" => Tokens::Also(tokens()?, r.get("Amount").map(|n| l.amount(n)).transpose()?),
            "ReplaceToken" if r.get("TokenScript") != Some("Chosen") => Tokens::Instead(tokens()?),
            "ReplaceToken" => Tokens::Copies(l.filter(r.need("ValidChoices")?)?),
            "ReplaceController" => Tokens::For(l.defined(r.get("NewController").unwrap_or("You"))?),
            kind => return Err(r.bad("Type", kind)),
        }),
        (ApiType::ReplaceMana, _) => return super::mana_change::lower(l, api, r),
        _ => return super::shield::regeneration(l, api, r),
    };
    Ok(Some(Op::Act(act)))
}

impl Act for Change {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        match self {
            Self::Amount(n) => {
                let n = g.amount(n, ctx, steps);
                ctx.attempt.iter_mut().for_each(|e| e.set_amount(n));
            }
            Self::Ignored(n) => {
                let n = g.amount(n, ctx, steps);
                if let Some(Attempt { what: What::Roll(r), .. }) = ctx.attempt.as_deref_mut() {
                    r.ignored = n;
                }
            }
            Self::PlanarResult(die) => {
                if let Some(Attempt { what: What::PlanarResult(d), .. }) = ctx.attempt.as_deref_mut() {
                    *d = *die;
                }
            }
            Self::Chosen(who, n) => {
                let (who, n) = (g.defined_players(who, ctx, steps), g.amount(n, ctx, steps));
                let chosen = match ctx.attempt.as_deref_mut() {
                    Some(Attempt { what: What::Roll(r), .. }) => Some(&mut r.chosen),
                    Some(Attempt { what: What::PlanarRoll { chosen, .. }, .. }) => Some(chosen),
                    _ => None,
                };
                if let Some(chosen) = chosen {
                    chosen.retain(|(p, _)| !who.contains(p));
                    chosen.extend(who.into_iter().map(|p| (p, n)));
                }
            }
            Self::Swaps(card) => {
                // Java adds the first one to a set
                let first = g.defined_cards(card, ctx, steps).first().map(|o| o.id);
                let attempt = ctx.attempt.as_deref_mut();
                if let (Some(Attempt { what: What::Roll(r), .. }), Some(id)) = (attempt, first)
                    && !r.swaps.contains(&id)
                {
                    r.swaps.push(id);
                }
            }
            Self::Nothing => {}
            Self::Affected(to) => {
                let to = g.defined(to, ctx, steps).first().copied();
                if let (Some(to), Some(event)) = (to, &mut ctx.attempt) {
                    event.affected = to;
                    event.card = if let Target::Card(o) = to { Some(g.snap(o.id)) } else { None };
                }
            }
        }
        ctx.attempt.iter_mut().for_each(|e| e.outcome = Some(Outcome::Updated));
        Ok(())
    }
}

impl Game {
    /// Uses up part of a shield. Java changes an SVar of the effect that says how much is left.
    fn use_shield(&mut self, ctx: &Ctx, amount: &Amount, left: i32) {
        if matches!(amount, Amount::Count(c) if matches!(**c, crate::rules::Count::Shield(_))) {
            let id = ctx.source.obj.id;
            if self.card(id).effect_of.is_some() && left <= 0 {
                self.end_effect(id);
            } else {
                self.card_mut(id).shield = Some(left);
            }
        }
    }
}

/// How much of a shield was meant for what this damage is dealt to.
fn share_of(ctx: &Ctx) -> i32 {
    match ctx.attempt.as_ref().map(|e| &e.what) {
        Some(What::Damage(d)) => d.share.unwrap_or(i32::MAX),
        _ => i32::MAX,
    }
}

impl Act for Shrink {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let prevent = g.amount(&self.by, ctx, steps);
        let mut damage = ctx.attempt.as_ref().map_or(0, |e| e.amount());
        if prevent > 0 {
            let n = damage.min(prevent).min(share_of(ctx));
            damage -= n;
            g.use_shield(ctx, &self.by, prevent - n);
            g.card_mut(ctx.source.obj.id).prevented = n;
        }
        if let Some(event) = &mut ctx.attempt {
            if damage > 0 {
                event.set_amount(damage);
            }
            event.outcome = Some(if damage > 0 { Outcome::Updated } else { Outcome::Replaced });
        }
        Ok(())
    }

    fn shield(&self) -> Option<Amount> {
        Some(self.by.clone())
    }

    fn divides_shield(&self) -> bool {
        self.divides
    }
}

impl Act for Redirect {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let up_to = g.amount(&self.up_to, ctx, steps);
        let to = g.defined(&self.to, ctx, steps).first().copied();
        let mut damage = ctx.attempt.as_ref().map_or(0, |e| e.amount());
        if let (true, Some(to)) = (up_to > 0, to) {
            let n = damage.min(up_to).min(share_of(ctx));
            damage -= n;
            // an effect is over once its shield is used up, even if that is always 1
            if g.card(ctx.source.obj.id).effect_of.is_some() && up_to <= n {
                g.end_effect(ctx.source.obj.id);
            } else {
                g.use_shield(ctx, &self.up_to, up_to - n);
            }
            if let Some(event) = &mut ctx.attempt {
                event.affected = to;
                event.card = if let Target::Card(o) = to { Some(g.snap(o.id)) } else { None };
                event.set_amount(n);
            }
        }
        if let Some(event) = &mut ctx.attempt {
            event.outcome = Some(if damage > 0 { Outcome::Updated } else { Outcome::Replaced });
        }
        Ok(())
    }

    fn shield(&self) -> Option<Amount> {
        Some(self.up_to.clone())
    }

    fn divides_shield(&self) -> bool {
        self.divides
    }
}

impl Act for Counters {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        // everything comes from one player here
        let who = ctx.attempt.as_ref().and_then(|e| match &e.what {
            What::Counters { by, .. } => Some(*by),
            What::Move { .. } => e.card.as_ref().map(|c| c.controller),
            _ => None,
        });
        let meant = self.by.as_ref().is_none_or(|f| who.is_some_and(|p| g.player_matches(f, p, ctx)));
        let list = |e: &mut crate::replace::Attempt| match &mut e.what {
            What::Counters { list, .. } => std::mem::take(list),
            What::Move { how, .. } => std::mem::take(&mut how.counters),
            _ => Vec::new(),
        };
        let mut counters = ctx.attempt.as_deref_mut().map_or_else(Vec::new, list);
        for (kind, n) in &mut counters {
            if meant && self.kind.as_ref().is_none_or(|k| k == kind) {
                ctx.attempt.iter_mut().for_each(|e| e.counting = Some(*n));
                *n = g.amount(&self.amount, ctx, steps).max(0);
            }
        }
        if let Some(event) = &mut ctx.attempt {
            match &mut event.what {
                What::Counters { list, .. } => *list = counters,
                What::Move { how, .. } => how.counters = counters,
                _ => {}
            }
            (event.counting, event.outcome) = (None, Some(Outcome::Updated));
        }
        Ok(())
    }
}

impl Act for Tokens {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(What::Tokens(mut list)) = ctx.attempt.as_ref().map(|e| e.what.clone()) else { return Ok(()) };
        // the effect only counts the tokens it is about
        let valid = g.applying.last().and_then(|(_, r)| match &r.on {
            Occasion::TokensMade { token, .. } => token.clone(),
            _ => None,
        });
        let fits: Vec<_> = list.iter().map(|(rules, p, _)| g.token_fits(&valid, rules, *p, ctx)).collect();
        match self {
            Self::Number(op) => {
                for ((.., n), fits) in list.iter_mut().zip(&fits) {
                    if *fits {
                        let changed = Amount::Math(Box::new(Amount::Fixed(*n)), vec![op.clone()]);
                        *n = g.amount(&changed, ctx, steps);
                    }
                }
            }
            Self::Also(tokens, amount) => {
                let mut by_player = Vec::new();
                for ((_, p, n), _) in list.iter().zip(&fits).filter(|(_, fits)| **fits) {
                    match by_player.iter_mut().find(|(q, _)| q == p) {
                        Some((_, sum)) => *sum += n,
                        None => by_player.push((*p, *n)),
                    }
                }
                let amount = amount.as_ref().map(|n| g.amount(n, ctx, steps));
                for (p, n) in by_player {
                    list.extend(tokens.iter().map(|t| (Arc::clone(t), p, amount.unwrap_or(n))));
                }
            }
            Self::Copies(filter) => {
                let open = g.find(Zone::Battlefield, filter, ctx);
                // Java: with nothing to copy the event goes on as it was
                let Some(&first) = open.first() else { return Ok(()) };
                let by =
                    ctx.attempt.as_ref().and_then(|e| if let Target::Player(p) = e.affected { Some(p) } else { None });
                let choices = open.iter().copied().map(Choice::Card).collect();
                let source = Some(ctx.source.obj.id);
                let question = Question::Find("a permanent to copy".to_owned());
                let picked = g.ask(io, by.unwrap_or(ctx.you), question, source, choices, 1, 1)?;
                let chosen = picked.first().map_or(first, |i| open[*i]);
                let rules = Arc::new(super::copy::copied(g, &g.snap(chosen), true).0);
                for ((token, ..), _) in list.iter_mut().zip(fits).filter(|(_, fits)| *fits) {
                    *token = Arc::clone(&rules);
                }
                list.retain(|(.., n)| *n > 0);
            }
            Self::For(who) => {
                let new = g.defined_players(who, ctx, steps).first().copied().unwrap_or(ctx.you);
                for ((_, p, _), _) in list.iter_mut().zip(&fits).filter(|(_, fits)| **fits) {
                    *p = new;
                }
            }
            Self::Instead(tokens) => {
                let mut kept = Vec::new();
                let mut made = Vec::new();
                for ((rules, p, n), fits) in list.into_iter().zip(fits) {
                    if !fits {
                        kept.push((rules, p, n));
                    } else if n > 0 {
                        made.extend(tokens.iter().map(|t| (Arc::clone(t), p, n)));
                    }
                }
                list = kept;
                list.extend(made);
            }
        }
        if let Some(event) = &mut ctx.attempt {
            (event.what, event.outcome) = (What::Tokens(list), Some(Outcome::Updated));
        }
        Ok(())
    }
}
