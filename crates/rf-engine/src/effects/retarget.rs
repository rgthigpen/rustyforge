//! Changing what a spell on the stack targets.

use std::sync::Arc;

use rf_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Filter, Op, TargetSpec, Zone};
use crate::state::{Ctx, Game, PlayerId, StackItem, Step, Target};
use crate::turn::Stop;
use crate::watched::SpellFilter;

/// Java: `ChangeTargetsEffect`.
#[derive(Debug)]
struct ChangeTargets {
    what: Defined,
    optional: bool,
    /// Whoever chooses; the controller of the effect if this is nobody.
    chooser: Option<Defined>,
    to: To,
    /// Everything like this on the stack instead.
    valid: Option<SpellFilter>,
}

#[derive(Debug)]
enum To {
    /// Every part is pointed at this, if it can be, or only one target of all.
    Magnet { what: Defined, single: bool },
    /// Any that match, seen from an old target. With `different`, another one than there was, and that there has to
    /// be one if it can.
    Chosen { only: Option<Filter>, different: bool },
    /// Any that match, for every part or for none.
    Random(Option<Filter>),
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::ChangeTargets {
        return Ok(None);
    }
    let filter = |key: &str| r.get(key).map(|f| l.filter(f)).transpose();
    let single = r.flag("ChangeSingleTarget")?;
    let to = match r.get("DefinedMagnet") {
        Some(d) => To::Magnet { what: l.defined(d)?, single },
        None if single => return Err("param ChangeTargets ChangeSingleTarget".to_owned()),
        None if r.flag("RandomTarget")? => To::Random(filter("RandomTargetRestriction")?),
        None => To::Chosen { only: filter("TargetRestriction")?, different: r.flag("Different")? },
    };
    if !aim.targets {
        // the target says what it is
        r.get("TargetType");
    }
    Ok(Some(Op::Act(Arc::new(ChangeTargets {
        valid: match r.get("Defined").and_then(|d| d.strip_prefix("ValidStack ")).filter(|_| !aim.targets) {
            Some(f) => Some(l.spell_filter(f)?),
            None => None,
        },
        what: match r.get("Defined").filter(|d| !aim.targets && !d.starts_with("ValidStack ")) {
            // Java: `MagicStack.getSpellMatchingHost`
            Some("SourceFirstSpell") => {
                aim.mark();
                Defined::Source
            }
            Some(d) => {
                aim.mark();
                l.defined(d)?
            }
            None if aim.targets => aim.targets_first("Self")?,
            None => {
                aim.mark();
                Defined::Source
            }
        },
        optional: r.flag("Optional")?,
        chooser: r.get("Chooser").map(|d| l.defined_with(d, aim.targets)).transpose()?,
        to,
    }))))
}

impl Act for ChangeTargets {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let chooser = match &self.chooser {
            None => ctx.you,
            Some(d) => match g.defined_players(d, ctx, steps).first() {
                Some(p) => *p,
                None => return Ok(()),
            },
        };
        // Java also asks about the ability itself, which is still on the stack there and has no targets
        if let (Some(f), Some(own), true) = (&self.valid, g.resolving_item.clone(), self.optional)
            && g.is_spell_like(f, &own, ctx)
        {
            let question = Question::May(format!("change the targets of {}", own.ctx.source.rules.name));
            g.ask_yes(io, chooser, question, source)?;
        }
        let places = match &self.valid {
            Some(f) => g.places_like(f, ctx),
            None => g.places_of(&self.what, ctx, steps),
        };
        for at in places {
            let name = g.target_name(g.stack[at].as_target(g));
            let question = Question::May(format!("change the targets of {name}"));
            if self.optional && !g.ask_yes(io, chooser, question, source)? {
                continue;
            }
            let parts = 0..g.stack[at].steps.len();
            let parts: Vec<_> = parts.filter(|i| g.stack[at].steps[*i].effect.target.is_some()).collect();
            let mut new_ones = Vec::new();
            match &self.to {
                To::Magnet { what, single: true } => {
                    let item = g.stack[at].clone();
                    let all = parts.iter().flat_map(|i| item.steps[*i].targets.iter().map(move |t| (*i, *t)));
                    let all: Vec<_> = all.collect();
                    if all.is_empty() {
                        return Ok(());
                    }
                    let choices = all.iter().map(|(_, t)| g.as_choice(*t)).collect();
                    let picked = g.ask(io, chooser, Question::OldTarget, source, choices, 1, 1)?;
                    let (part, old) = all[picked.first().copied().unwrap_or(0)];
                    let mut targets = item.steps[part].targets.clone();
                    let new = g.defined(what, ctx, steps).first().copied();
                    let place = targets.iter().position(|t| *t == old);
                    if let (Some(new), Some(place)) = (new, place)
                        && !targets.contains(&new)
                        && can_target(g, &item, part, new, &[])
                    {
                        // Java: the new one comes last, with what the old one got
                        targets.remove(place);
                        targets.push(new);
                        let shares = &mut g.stack[at].steps[part].shares;
                        if place < shares.len() {
                            let share = shares.remove(place);
                            shares.push(share);
                        }
                        aim(g, at, part, targets, &mut new_ones);
                    }
                }
                To::Magnet { what, single: false } => {
                    for part in parts {
                        let item = g.stack[at].clone();
                        let new = g.defined(what, ctx, steps).first().copied();
                        if let Some(new) = new.filter(|t| can_target(g, &item, part, *t, &[])) {
                            aim(g, at, part, vec![new], &mut new_ones);
                        }
                    }
                }
                To::Random(only) => {
                    // CR 115.7a: all of them change, or none
                    let item = g.stack[at].clone();
                    let mut picks = Vec::new();
                    for &part in &parts {
                        let Some(spec) = &item.steps[part].effect.target else { continue };
                        let mut open = open_targets(g, spec, &item, part);
                        open.retain(|t| only.as_ref().is_none_or(|f| g.target_matches(f, *t, ctx)));
                        picks.push(g.random_one("ChangeTargetsEffect", &open).map(|t| (part, t)));
                    }
                    for (part, new) in picks.into_iter().collect::<Option<Vec<_>>>().unwrap_or_default() {
                        aim(g, at, part, vec![new], &mut new_ones);
                    }
                }
                To::Chosen { only, different } => {
                    for part in parts {
                        if let Some(new) = choose_new(g, io, chooser, at, part, (only.as_ref(), *different), ctx)? {
                            aim(g, at, part, new, &mut new_ones);
                        }
                    }
                }
            }
            let now: Vec<Target> = g.stack[at].steps.iter().flat_map(|s| &s.targets).copied().collect();
            g.note(Kind::Other, |s| s.text(name.to_string()).t(" now targets ").list(&now));
            let (by, number) = (g.stack[at].ctx.you, g.stack[at].ctx.item);
            let cards = new_ones.iter().filter_map(|t| if let Target::Card(o) = t { Some(*o) } else { None });
            g.notice_targets(by, number, cards.collect());
            g.became_targets(at, &new_ones, &ctx.source.clone());
        }
        Ok(())
    }
}

/// Puts what is resolving on top of the stack, where it still is. Who does that takes it off again.
fn put_back(g: &mut Game) -> bool {
    let resolving = g.resolving_item.as_deref().cloned();
    let there = resolving.is_some();
    g.stack.extend(resolving);
    there
}

fn can_target(g: &Game, item: &StackItem, part: usize, t: Target, others: &[Target]) -> bool {
    let spec = item.steps[part].effect.target.as_ref();
    spec.is_some_and(|spec| g.is_legal(t, spec, &item.ctx, &item.steps[..part], others))
}

/// What a part could target, in the order of Java's `TargetRestrictions.getAllCandidates` and then of
/// `ChangeTargetsEffect`: the players as they sit and not the active one first, then cards, then the stack from the
/// top. What is resolving is one of them, as it is still there (CR 608.2n). A spell comes with the stack,
/// but its card can be among the cards as well, which makes it twice as likely.
fn open_targets(g: &mut Game, spec: &TargetSpec, item: &StackItem, part: usize) -> Vec<Target> {
    let there = put_back(g);
    let legal = g.legal_targets(spec, &item.ctx, &item.steps[..part]);
    let stacked: Vec<_> = g.stack.iter().rev().map(|i| i.as_target(g)).filter(|t| legal.contains(t)).collect();
    if there {
        g.stack.pop();
    }
    let mut open: Vec<_> = legal.iter().copied().filter(|t| matches!(t, Target::Player(_))).collect();
    open.sort_unstable_by_key(|t| if let Target::Player(p) = t { g.place_of(*p) } else { usize::MAX });
    open.extend(legal.into_iter().filter(|t| match t {
        Target::Card(o) => {
            let spell = g.card(o.id).zone == Zone::Stack;
            !spell || spec.spells.as_ref().is_none_or(|f| f.takes_card(&g.snap(o.id)))
        }
        Target::Player(_) | Target::Ability(_) => false,
    }));
    open.extend(stacked);
    open
}

/// All targets of a part are chosen again, or none.
fn choose_new(
    g: &mut Game,
    io: Io<'_, '_>,
    chooser: PlayerId,
    at: usize,
    part: usize,
    (only, different): (Option<&Filter>, bool),
    ctx: &Ctx,
) -> Result<Option<Vec<Target>>, Stop> {
    let item = g.stack[at].clone();
    let Some(spec) = &item.steps[part].effect.target else { return Ok(None) };
    let targets = &item.steps[part].targets;
    // Java: "try to use old target so \"Other\" restriction of Meddle works"
    let old = targets.iter().find_map(|t| if let Target::Card(o) = t { g.known(*o) } else { None });
    let seen = old.map_or_else(|| ctx.clone(), |card| Ctx { you: ctx.you, ..g.ctx_of(card) });
    // the question is about the spell or the ability, not about what changes its targets
    let about = item.ctx.source.obj.id;
    let mut new: Vec<Target> = Vec::new();
    while new.len() < targets.len() {
        let mut open = open_targets(g, spec, &item, part);
        let mut listed = Vec::new();
        let there = put_back(g);
        open.retain(|t| {
            // only chance makes a difference between a spell and its card
            if listed.contains(t) {
                return false;
            }
            listed.push(*t);
            let mut allowed = only.is_none_or(|f| g.target_matches(f, *t, &seen));
            if different {
                allowed &= !targets.contains(t) && g.would_hold(&item, *t);
            }
            allowed && !new.contains(t) && can_target(g, &item, part, *t, &new)
        });
        if there {
            g.stack.pop();
        }
        let choices = open.iter().map(|t| g.as_choice(*t)).collect();
        let least = usize::from((different || !new.is_empty()) && !open.is_empty());
        let question = Question::NewTarget { old: g.target_name(targets[new.len()]), chosen: new.len() };
        let picked = g.ask(io, chooser, question, Some(about), choices, least, 1)?;
        let Some(i) = picked.first() else { return Ok(None) };
        new.push(open[*i]);
    }
    Ok(Some(new))
}

/// Points a part of what is there on the stack at these.
fn aim(g: &mut Game, at: usize, part: usize, targets: Vec<Target>, new_ones: &mut Vec<Target>) {
    let cards = targets.iter().filter_map(|t| match t {
        Target::Card(o) => Some((o.id, g.card(o.id).controller)),
        Target::Player(_) | Target::Ability(_) => None,
    });
    let controllers = cards.collect();
    let step = &mut g.stack[at].steps[part];
    for t in targets.iter().filter(|t| !step.targets.contains(t)) {
        if !new_ones.contains(t) {
            new_ones.push(*t);
        }
    }
    if targets.len() < step.shares.len() {
        // what one target gets of a divided effect is all of it then
        step.shares = vec![step.shares.iter().sum()];
    }
    (step.targets, step.controllers) = (targets, controllers);
}

impl Game {
    /// Whether an Aura spell that targeted this could be attached to it. True for everything else. Java:
    /// `GameEntity.canBeAttached`, asked by `ChangeTargetsEffect`.
    fn would_hold(&self, item: &StackItem, t: Target) -> bool {
        let Some(id) = item.spell.filter(|id| self.card(*id).rules.types.has_subtype("Aura")) else { return true };
        match t {
            Target::Card(o) => self.can_attach_for(item.ctx.you, id, None, o.id, false),
            Target::Player(p) => self.can_enchant(item.ctx.you, id, None, p),
            Target::Ability(_) => true,
        }
    }

    fn as_choice(&self, t: Target) -> Choice {
        match t {
            Target::Card(o) => Choice::Card(o.id),
            Target::Player(p) => Choice::Player(p),
            Target::Ability(a) => self.ability_choice(a),
        }
    }
}
