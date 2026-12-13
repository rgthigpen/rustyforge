//! Changing what a spell on the stack targets.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Filter, Op};
use crate::state::{Ctx, Game, Step, Target};
use crate::turn::Stop;

/// Java: `ChangeTargetsEffect`.
#[derive(Debug)]
struct ChangeTargets {
    what: Defined,
    optional: bool,
    /// What every part is pointed at instead, if it can be.
    magnet: Option<Defined>,
    /// Only these can be new targets.
    only: Option<Filter>,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::ChangeTargets {
        return Ok(None);
    }
    let only = r.get("TargetRestriction").map(|f| l.filter(f)).transpose()?;
    // such a filter would be seen from an old target
    if r.get("TargetRestriction").is_some_and(|f| f.contains("Other")) {
        return Err("value ChangeTargets TargetRestriction".to_owned());
    }
    let what = aim.targets_first("Self")?;
    if what != Defined::Targets && what != Defined::AllTargets {
        return Err("value ChangeTargets Defined".to_owned());
    }
    Ok(Some(Op::Act(Arc::new(ChangeTargets {
        what,
        optional: r.flag("Optional")?,
        magnet: r.get("DefinedMagnet").map(|d| l.defined(d)).transpose()?,
        only,
    }))))
}

impl Act for ChangeTargets {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        for spell in g.defined_cards(&self.what, ctx, steps) {
            let Some(at) = g.stack.iter().position(|s| s.spell == Some(spell.id)) else { continue };
            let question = Question::May(format!("change the targets of {}", g.name(spell.id)));
            if self.optional && !g.ask_yes(io, ctx.you, question, source)? {
                continue;
            }
            let mut new_ones = Vec::new();
            for part in 0..g.stack[at].steps.len() {
                let Some(spec) = g.stack[at].steps[part].effect.target.clone() else { continue };
                let item = g.stack[at].clone();
                let legal = |g: &Game, t: Target, others: &[Target]| {
                    g.is_legal(t, &spec, &item.ctx, &item.steps[..part], others)
                };
                let mut targets = item.steps[part].targets.clone();
                if let Some(magnet) = &self.magnet {
                    let new = g.defined(magnet, ctx, steps).first().copied();
                    if let Some(new) = new.filter(|t| legal(g, *t, &[])) {
                        targets = vec![new];
                    }
                } else {
                    // all of them are chosen again, or none
                    let mut new: Vec<Target> = Vec::new();
                    while new.len() < targets.len() {
                        let mut open = g.legal_targets(&spec, &item.ctx, &item.steps[..part]);
                        open.retain(|t| {
                            let allowed = self.only.as_ref().is_none_or(|f| match t {
                                Target::Player(p) => g.player_matches(f, *p, ctx),
                                Target::Card(o) => g.matches(f, &g.snap(o.id), ctx),
                            });
                            allowed && !new.contains(t) && legal(g, *t, &new)
                        });
                        let choices = open.iter().map(|t| match t {
                            Target::Card(o) => Choice::Card(o.id),
                            Target::Player(p) => Choice::Player(*p),
                        });
                        let least = usize::from(!new.is_empty() && !open.is_empty());
                        let question =
                            Question::NewTarget { old: g.target_name(targets[new.len()]), chosen: new.len() };
                        let picked = g.ask(io, ctx.you, question, Some(spell.id), choices.collect(), least, 1)?;
                        let Some(i) = picked.first() else { break };
                        new.push(open[*i]);
                    }
                    if new.len() == targets.len() {
                        targets = new;
                    }
                }
                let cards = targets.iter().filter_map(|t| match t {
                    Target::Card(o) => Some((o.id, g.card(o.id).controller)),
                    Target::Player(_) => None,
                });
                let controllers = cards.collect();
                for t in targets.iter().filter(|t| !item.steps[part].targets.contains(t)) {
                    if !new_ones.contains(t) {
                        new_ones.push(*t);
                    }
                }
                let step = &mut g.stack[at].steps[part];
                if targets.len() < step.shares.len() {
                    // what one target gets of a divided effect is all of it then
                    step.shares = vec![step.shares.iter().sum()];
                }
                (step.targets, step.controllers) = (targets, controllers);
            }
            let names: Vec<_> = g.stack[at].steps.iter().flat_map(|s| &s.targets).map(|t| g.target_name(*t)).collect();
            g.say(|g| format!("{} now targets {}", g.name(spell.id), names.join(", ")));
            let (by, number) = (g.stack[at].ctx.you, g.stack[at].ctx.item);
            let cards = new_ones.iter().filter_map(|t| if let Target::Card(o) = t { Some(*o) } else { None });
            g.notice_targets(by, number, cards.collect());
            g.became_targets(at, &new_ones);
        }
        Ok(())
    }
}
