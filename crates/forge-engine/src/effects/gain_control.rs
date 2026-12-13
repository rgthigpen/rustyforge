//! Taking control of permanents.

use std::sync::Arc;

use forge_cards::ApiType;

use super::pump::On;
use super::{Act, Io};
use crate::decide::Question;
use crate::lasting::Until;
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{AbilityChange, Defined, Duration, Op, Zone};
use crate::state::{Ctx, Game, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
struct GainControl {
    on: On,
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

/// Java: `ControlGainEffect`.
pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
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
        who,
        untap: r.flag("Untap")?,
        gain: Arc::new(AbilityChange { gain: granted.gain, ..AbilityChange::default() }),
        optional: r.flag("Optional")?,
        remember: r.flag("RememberControlled")?,
        lose,
    }))))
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
        for o in self.on.cards(&[Zone::Battlefield], g, ctx, steps) {
            if !g.on_battlefield(o) || g.player(who).lost {
                continue;
            }
            let question = || Question::May(format!("get control of {}", g.name(o.id)));
            if self.optional && !g.ask_yes(io, ctx.you, question(), Some(source.id))? {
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
