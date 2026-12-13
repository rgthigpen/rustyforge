//! Amounts that hardly any card asks for. Java: `AbilityUtils.calculateAmount` and `xCount`.

use std::sync::Arc;

use forge_cards::expr::Expr;
use forge_cards::{TriggerType, mana::Colors};

use crate::amounts::{Group, Measured};
use crate::lower::{Lower, Lowered};
use crate::rules::{Amount, Defined, Op};
use crate::state::{Ctx, Game, Snap, Step, Target};
use crate::watched::{Key, Thing};

#[derive(Clone, Debug, PartialEq)]
pub enum Rare {
    /// Mana of these colors that the cumulative upkeep in the event was paid with.
    PaidUpkeep(Colors),
    /// Colors in the identity of your commanders.
    IdentityColors,
    /// What the spell or ability in the event targets, all its parts together.
    EventTargets,
    /// The X of the spell or ability in the event.
    EventX,
    /// How often this triggered ability has triggered, without this time if it does not use the stack.
    TimesTriggered,
    /// Piles that were chosen, and guesses, in this turn.
    Piles,
    /// Whether this is a game with commanders.
    Commanders,
    /// Something about the event that led to a delayed trigger.
    Spawned(Box<Amount>),
}

/// Whether it counts what the target targets itself.
pub(crate) fn is_about_target(a: &Amount) -> bool {
    use crate::rules::Count as C;
    let Amount::Count(c) = a else { return false };
    match &**c {
        C::Measured(Measured::Cards(group, _)) => *group == Group::TargetsOfTargets,
        C::Compare { a, b, .. } => is_about_target(a) || is_about_target(b),
        C::AtLeast(a, ..) => is_about_target(a),
        _ => false,
    }
}

impl Lower<'_> {
    /// `None` if this is not one of these.
    pub(crate) fn rare(self, e: &Expr) -> Lowered<Option<Measured>> {
        let body = e.body.trim();
        let missing = || format!("count {}", e.head());
        Ok(Some(match e.source.as_str() {
            "Count" if body.starts_with("TotalValue ") => {
                let own = Group::Of(Defined::Source);
                Measured::Cards(own, self.measure(body).ok_or_else(missing)??)
            }
            "Count" => {
                let (name, rest) = body.split_once('.').unwrap_or((body, ""));
                Measured::Rare(match name {
                    "TriggeredPayingMana" if self.trigger == Some(TriggerType::PayCumulativeUpkeep) => {
                        let mut colors = rest.split('.').map(Colors::from_name);
                        let all = colors.try_fold(Colors::NONE, |all, c| Some(all.union(c?)));
                        Rare::PaidUpkeep(all.ok_or_else(missing)?)
                    }
                    "NumPiledGuessedSA" => Rare::Piles,
                    "ColorsColorIdentity" => Rare::IdentityColors,
                    "ActivatedThisGame" if self.in_trigger() => Rare::TimesTriggered,
                    _ => return Ok(None),
                })
            }
            // either of them is nothing if the target is of the other kind
            "Targeted" | "SpellTargeted" if body == "CardManaCostLKI" => {
                let kind = if e.source == "SpellTargeted" { "Card.inZoneStack" } else { "Card.!inZoneStack" };
                let measure = self.measure(&format!("Valid {kind}$CardManaCost")).ok_or_else(missing)??;
                Measured::Cards(Group::Of(Defined::TargetedCards), measure)
            }
            "TargetedByTarget" => {
                let measure = self.measure(body).ok_or_else(missing)??;
                Measured::Cards(Group::TargetsOfTargets, measure)
            }
            "Emerged" => {
                // it is the only thing that is sacrificed for that
                let gone = Group::Of(Defined::PaidWhenCast(crate::state::Paid::Sacrificed));
                Measured::Cards(gone, self.measure(body).ok_or_else(missing)??)
            }
            "Crewed" => Measured::Cards(Group::Crew, self.measure(body).ok_or_else(missing)??),
            "CardTriggeredTarget" => {
                let target = Group::Of(self.defined("TriggeredTargetLKICopy")?);
                Measured::Cards(target, self.measure(body).ok_or_else(missing)??)
            }
            _ => return Ok(None),
        }))
    }

    /// What is asked of another spell or ability. Java: `AbilityUtils.adjustTriggerContext`.
    pub(crate) fn scoped(self, e: &Expr) -> Lowered<Option<Amount>> {
        let rare = |r| Amount::Count(Box::new(crate::rules::Count::Measured(Measured::Rare(r))));
        let own = || Expr { scope: None, ..e.clone() };
        Ok(match e.scope.as_deref() {
            Some("Spawner") if self.spawner.is_some() => {
                let then = Lower { trigger: self.spawner, spawner: None, recalls: false, ..self };
                Some(rare(Rare::Spawned(Box::new(then.expr(&own())?))))
            }
            Some("TriggeredSpellAbility") if e.source == "TargetedObjects" && e.body.trim() == "Amount" => {
                if !e.operators.is_empty() {
                    return Err(format!("count {}", e.head()));
                }
                Some(rare(Rare::EventTargets))
            }
            Some("TriggeredSpellAbility") if e.source == "Count" && e.body.trim() == "xPaid" => {
                let x = rare(Rare::EventX);
                match &e.operators[..] {
                    [] => Some(x),
                    [op] => Some(Amount::Math(Box::new(x), vec![self.math(op)?])),
                    _ => return Err(format!("count {}", e.head())),
                }
            }
            // of the spell itself, whatever is triggered
            Some("CastSA") if e.source == "Count" && e.body == "xPaid" => {
                Some(Lower { trigger: None, ..self }.expr(&own())?)
            }
            _ => None,
        })
    }
}

impl Game {
    pub(crate) fn rare_value(&self, rare: &Rare, ctx: &Ctx, steps: &[Step]) -> i32 {
        let cause = ctx.cause.as_deref();
        let count = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        match rare {
            Rare::PaidUpkeep(colors) => {
                let spent = cause.into_iter().flat_map(|c| &c.spent);
                count(spent.filter(|kind| **kind < 5 && colors.0 & (1 << **kind) != 0).count())
            }
            Rare::Piles => self.piles_this_turn,
            Rare::Commanders => i32::from(self.players.iter().any(|p| !p.commanders.is_empty())),
            Rare::IdentityColors => self.commander_identity(ctx.you).map_or(0, |c| c.count() as i32),
            Rare::EventTargets => {
                let things = cause.into_iter().flat_map(|c| c.under(Key::SpellAbility));
                let targets = |t: &Thing| {
                    let Thing::Spell(s) = t else { return 0 };
                    // as it is on the stack now, if it is there
                    let same = |i: &&crate::state::StackItem| match s.item.spell {
                        Some(id) => i.spell == Some(id),
                        None => i.spell.is_none() && i.ctx.item != 0 && i.ctx.item == s.item.ctx.item,
                    };
                    let item = self.stack.iter().find(same).unwrap_or(&s.item);
                    item.steps.iter().map(|s| s.targets.len()).sum()
                };
                count(things.map(targets).sum())
            }
            Rare::EventX => {
                let mut things = cause.into_iter().flat_map(|c| c.under(Key::SpellAbility));
                things.find_map(|t| if let Thing::Spell(s) = t { Some(s.item.ctx.x) } else { None }).unwrap_or(0)
            }
            Rare::TimesTriggered => {
                let source = ctx.source.obj;
                let counted = ctx.source.rules.triggers.iter().find(|t| t.lasts.is_some());
                let ever = self.card(source.id).uses_ever.iter().map(|(_, n)| *n).sum::<u32>();
                // Java resolves what does not use the stack before it counts it
                let now = u32::from(counted.is_some_and(|t| t.immediate));
                i32::try_from(ever.saturating_sub(now)).unwrap_or(0)
            }
            Rare::Spawned(n) => {
                let cause = cause.and_then(|c| c.spawner.clone());
                self.amount(n, &Ctx { cause, ..ctx.clone() }, steps)
            }
        }
    }

    /// The cards that targeted spells and abilities target themselves, although they may have been countered by now.
    pub(crate) fn targets_of_targets(&self, ctx: &Ctx, steps: &[Step]) -> Vec<Arc<Snap>> {
        let mut out: Vec<Arc<Snap>> = Vec::new();
        let targets = self.defined(&Defined::Targets, ctx, steps);
        // while something is paid for there are no parts yet
        for t in if targets.is_empty() { ctx.targets.clone() } else { targets } {
            let same = |i: &crate::state::StackItem| match t {
                Target::Card(o) => i.spell == Some(o.id),
                Target::Ability(a) => i.spell.is_none() && i.ctx.item == a.item,
                Target::Player(_) => false,
            };
            let item = self.stack.iter().chain(self.countered.iter().map(|i| &**i)).find(|i| same(i));
            // Java: `SpellAbility.getSATargetingCard` of the spell itself, not of its other parts
            let first = item.and_then(|i| i.steps.first());
            for t in first.into_iter().flat_map(|s| &s.targets) {
                if let Target::Card(o) = t
                    && let Some(card) = self.known(*o)
                    && !out.iter().any(|s| s.obj == card.obj)
                {
                    out.push(card);
                }
            }
        }
        out
    }

    /// The sum of the numbers that a card has such a keyword with. Java: `Card.getKeywordMagnitude`.
    pub(crate) fn magnitude(&self, card: &Arc<Snap>, keyword: &str) -> i32 {
        let of = |n: &crate::layers::Named| {
            let mut parts = n.name.split([':', ' ']);
            if !parts.next().is_some_and(|k| k.eq_ignore_ascii_case(keyword)) {
                return 0;
            }
            match parts.next() {
                None => 1,
                Some(n_) => n_.parse().unwrap_or_else(|_| {
                    // a number that is worked out: it is what the ability that comes with it uses
                    let amount = n.gain.triggers.iter().find_map(|t| match &t.effect.op {
                        Op::Pump { power, .. } => Some(power),
                        _ => None,
                    });
                    amount.map_or(0, |a| self.amount(a, &self.ctx_of(Arc::clone(card)), &[]))
                }),
            }
        };
        card.rules.named.iter().map(of).sum()
    }
}
