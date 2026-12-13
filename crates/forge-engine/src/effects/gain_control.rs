//! Taking control of permanents.

use std::sync::Arc;

use forge_cards::ApiType;

use super::pump::On;
use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::lasting::Until;
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{AbilityChange, Defined, Duration, Filter, Op, Zone};
use crate::state::{Ctx, Game, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
struct GainControl {
    on: On,
    /// One of these is chosen instead, and by whom.
    choices: Option<(Filter, Option<Defined>)>,
    /// Who gets control; the controller of the effect if this is nobody.
    who: Option<Defined>,
    untap: bool,
    gain: Arc<AbilityChange>,
    optional: bool,
    remember: bool,
    lose: Lose,
}

/// What ends it, whatever comes first. Forever if nothing.
#[derive(Debug, Default)]
struct Lose {
    /// The source leaves.
    leaves: bool,
    untaps: bool,
    /// Its controller loses control of the source.
    lost: bool,
    at: Option<Duration>,
}

/// Several players get control of several permanents. Java: `ControlGainVariantEffect`.
#[derive(Debug)]
struct Shuffle {
    these: Filter,
    /// Each gets one that the next player has, or else everybody what they own.
    one_each: bool,
}

/// Java: `ControlGainEffect`.
pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api == ApiType::GainControlVariant {
        let one_each = match r.need("ChangeController")? {
            "CardOwner" => false,
            "ChooseFromPlayerToTheirRight" => true,
            how => return Err(r.bad("ChangeController", how)),
        };
        return Ok(Some(Op::Act(Arc::new(Shuffle { these: l.filter(r.need("AllValid")?)?, one_each }))));
    }
    if api != ApiType::GainControl {
        return Ok(None);
    }
    let on = match r.get("AllValid") {
        Some(f) => On::All(None, l.filter(f)?),
        None => On::These(aim.defined_or_targets("Self")?),
    };
    let who = match r.get("NewController") {
        None | Some("Targeted") if aim.targets => Some(Defined::Targets),
        None => None,
        Some(d) => Some(l.defined_with(d, aim.targets)?),
    };
    if aim.targets {
        // used for one or the other
        aim.mark();
    }
    let choices = match r.get("Choices") {
        None => None,
        Some(f) => {
            r.get("ChoiceTitle");
            let chooser = r.get("Chooser").map(|d| l.defined_with(d, aim.targets)).transpose()?;
            Some((l.filter(f)?, chooser))
        }
    };
    let mut lose = Lose::default();
    for how in r.get("LoseControl").into_iter().flat_map(|v| v.split(',')) {
        let at = match how.trim() {
            "LeavesPlay" => {
                lose.leaves = true;
                continue;
            }
            "Untap" => {
                lose.untaps = true;
                continue;
            }
            "LoseControl" => {
                lose.lost = true;
                continue;
            }
            "EOT" => Duration::EndOfTurn,
            "EndOfCombat" => Duration::EndOfCombat,
            "UntilTheEndOfYourNextTurn" => Duration::EndOfYourNextTurn,
            other => return Err(r.bad("LoseControl", other)),
        };
        if lose.at.replace(at).is_some() {
            return Err(r.bad("LoseControl", how));
        }
    }
    let granted = l.granted(r.get("AddKWs").unwrap_or_default())?;
    Ok(Some(Op::Act(Arc::new(GainControl {
        on,
        choices,
        who,
        untap: r.flag("Untap")?,
        gain: Arc::new(AbilityChange { gain: granted.gain, ..AbilityChange::default() }),
        optional: r.flag("Optional")?,
        remember: r.flag("RememberControlled")?,
        lose,
    }))))
}

impl Act for Shuffle {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        // they are the source's controller's, whoever uses the ability
        let you = g.known(ctx.source.obj).map_or(ctx.you, |s| s.controller);
        let these = g.find(Zone::Battlefield, &self.these, &Ctx { you, ..ctx.clone() });
        let mut gains = Vec::new();
        for p in g.player_ids().filter(|p| !g.player(*p).lost).collect::<Vec<_>>() {
            if self.one_each {
                // to the right is against the order of turns
                let alive: Vec<_> = g.player_ids().filter(|p| !g.player(*p).lost).collect();
                let at = alive.iter().position(|a| *a == p).unwrap_or(0);
                let right = alive[(at + alive.len() - 1) % alive.len()];
                let open = these.iter().copied().filter(|id| g.card(*id).controller == right).map(Choice::Card);
                let question = Question::Find(format!("a permanent for {}", g.player(p).name));
                let source = Some(ctx.source.obj.id);
                let open: Vec<_> = open.collect();
                let min = open.len().min(1);
                gains.extend(g.ask_cards(io, ctx.you, question, source, open, min, 1)?.into_iter().map(|id| (id, p)));
            } else {
                gains.extend(these.iter().filter(|id| g.card(**id).owner == p).map(|id| (*id, p)));
            }
        }
        let time = g.tick();
        for (id, p) in gains {
            g.alter_at(time, vec![g.obj(id)], vec![What::Control(p)], Vec::new());
        }
        Ok(())
    }
}

impl Act for GainControl {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj;
        let there = g.on_battlefield(source);
        let host = g.card(source.id);
        if self.lose.leaves && !there
            || self.lose.lost && (!there || host.controller != ctx.you)
            || self.lose.untaps && !host.tapped
        {
            return Ok(());
        }
        let given = self.who.as_ref().map_or_else(Vec::new, |d| g.defined_players(d, ctx, steps));
        let who = given.first().copied().unwrap_or(ctx.you);
        let cards = match &self.choices {
            None => self.on.cards(&[Zone::Battlefield], g, ctx, steps),
            Some((f, chooser)) => {
                let chooser = chooser.as_ref().and_then(|d| g.defined_players(d, ctx, steps).first().copied());
                let open = g.find_of(Zone::Battlefield, &None, f, ctx, steps);
                let open: Vec<_> = open.into_iter().map(|id| Target::Card(g.obj(id))).collect();
                let min = usize::from(!self.optional);
                let chosen = g.choose_objects(io, chooser.unwrap_or(ctx.you), source.id, &open, (min, 1))?;
                chosen.into_iter().filter_map(|t| if let Target::Card(o) = t { Some(o) } else { None }).collect()
            }
        };
        for o in cards {
            if !g.on_battlefield(o) || g.player(who).lost {
                continue;
            }
            let question = || Question::May(format!("get control of {}", g.name(o.id)));
            if self.optional && self.choices.is_none() && !g.ask_yes(io, ctx.you, question(), Some(source.id))? {
                continue;
            }
            let mut until = Vec::new();
            if self.lose.leaves && source != o {
                until.push(Until::Leaves(source));
            }
            if self.lose.untaps {
                until.push(Until::Untaps(source));
            }
            if self.lose.lost {
                until.push(Until::ControlOf(source));
            }
            until.extend(self.lose.at.and_then(|at| g.until(at, ctx)).unwrap_or_default());
            let time = g.tick();
            g.alter_at(time, vec![o], vec![What::Control(who)], until);
            if self.untap {
                g.untap(o.id, None);
            }
            if *self.gain != AbilityChange::default() {
                let what = vec![What::Abilities(Arc::clone(&self.gain))];
                g.alter_at(time, vec![o], what, vec![Until::EndOfTurn]);
            }
            if self.remember {
                g.remember(ctx, [Target::Card(o)]);
            }
            g.refresh();
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        self.who.is_none() || matches!(self.who, Some(Defined::Targets | Defined::You))
    }
}
