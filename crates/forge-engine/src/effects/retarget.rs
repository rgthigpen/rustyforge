//! Changing what a spell on the stack targets.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Filter, Op};
use crate::state::{CardId, Ctx, Game, PlayerId, Step, Target};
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
                    let allowed = |t: &Target| {
                        self.only.as_ref().is_none_or(|f| match t {
                            Target::Player(p) => g.player_matches(f, *p, ctx),
                            Target::Card(o) => g.matches(f, &g.snap(o.id), ctx),
                        })
                    };
                    targets = g.choose_again(io, ctx.you, &item.ctx, &item.steps, part, spell.id, allowed)?;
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

impl Game {
    /// Chooses other targets for one part of a spell or ability: all of them again, or none. Those that are
    /// kept need not be legal any more.
    ///
    /// Java: `SpellAbility.setupNewTargets`.
    #[expect(clippy::too_many_arguments, reason = "the copy or spell in question is not one thing yet")]
    pub(super) fn choose_again(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        ctx: &Ctx,
        steps: &[Step],
        part: usize,
        spell: CardId,
        allowed: impl Fn(&Target) -> bool,
    ) -> Result<Vec<Target>, Stop> {
        let old = &steps[part].targets;
        let Some(spec) = &steps[part].effect.target else { return Ok(old.clone()) };
        let mut new: Vec<Target> = Vec::new();
        while new.len() < old.len() {
            let mut open = self.legal_targets(spec, ctx, &steps[..part]);
            open.retain(|t| allowed(t) && !new.contains(t) && self.is_legal(*t, spec, ctx, &steps[..part], &new));
            let choices = open.iter().map(|t| match t {
                Target::Card(o) => Choice::Card(o.id),
                Target::Player(p) => Choice::Player(*p),
            });
            let least = usize::from(!new.is_empty() && !open.is_empty());
            let question = Question::NewTarget { old: self.target_name(old[new.len()]), chosen: new.len() };
            let picked = self.ask(io, p, question, Some(spell), choices.collect(), least, 1)?;
            let Some(i) = picked.first() else { return Ok(old.clone()) };
            new.push(open[*i]);
        }
        Ok(new)
    }
}
