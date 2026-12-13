//! Effects that take abilities away or demand a block.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::continuous::lost_keywords;
use crate::decide::{Choice, Question};
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{AbilityChange, Defined, Duration, Filter, Op, Zone};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// Java: `DebuffEffect`.
#[derive(Debug)]
struct Debuff {
    what: Defined,
    change: Arc<AbilityChange>,
    duration: Duration,
}

/// Java: `MustBlockEffect`.
#[derive(Debug)]
struct MustBlock {
    blockers: Defined,
    /// One of these instead, as this player chooses.
    choices: Option<(Filter, Defined)>,
    attacker: Defined,
    /// All of those and not only the first.
    every: bool,
    this_combat: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    Ok(Some(Op::Act(match api {
        ApiType::Debuff => {
            let (lose_kws, mut lose_named) = lost_keywords(r.get("Keywords"))?;
            match r.get("AllSuffixKeywords") {
                None => {}
                Some("walk") => lose_named.push("Landwalk".to_owned()),
                Some(k) => return Err(r.bad("AllSuffixKeywords", k)),
            }
            // Java splits protection from several colours first
            if lose_named.iter().any(|n| n.starts_with("Protection") || n.starts_with("Prevent")) {
                return Err("param Debuff Keywords of protection".to_owned());
            }
            Arc::new(Debuff {
                what: aim.targets_first("Self")?,
                change: Arc::new(AbilityChange { lose_kws, lose_named, ..AbilityChange::default() }),
                duration: l.duration(r)?,
            })
        }
        ApiType::MustBlock => Arc::new(MustBlock {
            attacker: r.get("DefinedAttacker").map_or(Ok(Defined::Source), |d| l.defined_with(d, true))?,
            every: r.get("BlockAllDefined").is_some(),
            choices: match r.get("Choices") {
                None => None,
                Some(f) => Some((l.filter(f)?, l.defined_with(r.get("Chooser").unwrap_or("You"), aim.targets)?)),
            },
            blockers: aim.targets_first("Self")?,
            this_combat: match r.get("Duration") {
                None => false,
                Some("UntilEndOfCombat") => true,
                Some(d) => return Err(r.bad("Duration", d)),
            },
        }),
        _ => return Ok(None),
    })))
}

impl Act for Debuff {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut affected = g.defined_cards(&self.what, ctx, steps);
        affected.retain(|o| g.on_battlefield(*o));
        if let Some(until) = g.until(self.duration, ctx) {
            g.alter(affected, vec![What::Abilities(Arc::clone(&self.change))], until);
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Act for MustBlock {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut attackers = g.defined_cards(&self.attacker, ctx, steps);
        if !self.every {
            attackers.truncate(1);
        }
        if attackers.is_empty() {
            return Ok(());
        }
        let blockers = match &self.choices {
            None => g.defined_cards(&self.blockers, ctx, steps),
            Some((f, chooser)) => {
                let Some(p) = g.defined_players(chooser, ctx, steps).first().copied() else { return Ok(()) };
                let open: Vec<_> = g.find(Zone::Battlefield, f, ctx).into_iter().map(Choice::Card).collect();
                let n = open.len().min(1);
                let question = Question::Find("a creature that has to block".to_owned());
                let chosen = g.ask_cards(io, p, question, Some(ctx.source.obj.id), open, n, n)?;
                chosen.into_iter().map(|id| g.obj(id)).collect()
            }
        };
        for o in blockers {
            if g.card(o.id).zone == Zone::Battlefield {
                let all = attackers.iter().map(|a| (*a, self.this_combat));
                g.card_mut(o.id).marks.must_block.extend(all);
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}
