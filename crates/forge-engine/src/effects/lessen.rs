//! Effects that take abilities away or demand a block.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::continuous::lost_keywords;
use crate::decide::{Choice, Question};
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{AbilityChange, Defined, Duration, Filter, Gained, Op, Zone};
use crate::state::{Ctx, Game, Obj, Step};
use crate::turn::Stop;

/// Java: `DebuffEffect`.
#[derive(Debug)]
struct Debuff {
    what: Defined,
    change: Arc<AbilityChange>,
    duration: Duration,
    /// For protection from a color: what takes the place of protection from each color.
    others: Option<Gained>,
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
            let mut others = None;
            for name in lose_named.clone() {
                let color = name.strip_prefix("Protection from ");
                let known = ["white", "blue", "black", "red", "green"];
                match color {
                    Some(color) if known.contains(&color) => {
                        let capital = format!("{}{}", color[..1].to_uppercase(), &color[1..]);
                        lose_named.push(format!("Protection:Card.{capital}:{color}"));
                        others = Some(Gained::default());
                    }
                    _ if name.starts_with("Protection") || name.starts_with("Prevent") => {
                        return Err("param Debuff Keywords of protection".to_owned());
                    }
                    _ => {}
                }
            }
            if let Some(gain) = &mut others {
                for color in ["white", "blue", "black", "red", "green"] {
                    let name = format!("Protection from {color}");
                    if !lose_named.contains(&name) {
                        gain.add(l.granted(&name)?.gain);
                    }
                }
            }
            Arc::new(Debuff {
                what: aim.targets_first("Self")?,
                change: Arc::new(AbilityChange { lose_kws, lose_named, ..AbilityChange::default() }),
                duration: l.duration(r)?,
                others,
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
        if let Some(gain) = &self.others {
            let each =
                |n: &str| n == "Protection from each color" || n == "Protection:Card.nonColorless:each color:Aura";
            let has = |o: &Obj| g.card(o.id).rules.named.iter().any(|n| each(&n.name));
            let (split, rest): (Vec<_>, Vec<_>) = affected.into_iter().partition(has);
            if !split.is_empty()
                && let Some(until) = g.until(self.duration, ctx)
            {
                let mut change = AbilityChange::clone(&self.change);
                change.gain.add(gain.clone());
                change.lose_named.push("Protection from each color".to_owned());
                change.lose_named.push("Protection:Card.nonColorless:each color:Aura".to_owned());
                g.alter(split, vec![What::Abilities(Arc::new(change))], until);
            }
            affected = rest;
        }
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
