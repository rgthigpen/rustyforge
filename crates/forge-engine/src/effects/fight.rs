//! Creatures dealing damage to each other. Also the model for an effect in a file of its own.

use crate::watched::{Key, Thing};
use std::sync::Arc;

use forge_cards::{ApiType, CoreType, TriggerType};

use super::damage::excess;
use super::dying::Dying;
use super::{Act, Io};
use crate::decide::Question;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Filter, Op};
use crate::state::{Cause, Ctx, Game, Obj, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
struct Fight {
    a: Defined,
    /// Without this the first two of the others.
    b: Option<Defined>,
    /// Whoever controls the card is asked first.
    optional: bool,
    dying: Option<Dying>,
    /// Where it writes how much more damage it dealt than was needed, and to which creatures.
    excess: Option<(String, Option<Filter>)>,
}

/// Java: `DamageResolveEffect`.
#[derive(Debug)]
struct Resolve {
    /// Remember what was dealt damage by the source.
    remember: bool,
}

/// Java: `FightEffect`.
pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api == ApiType::DamageResolve {
        return Ok(Some(Op::Act(Arc::new(Resolve { remember: r.get("RememberDamaged").is_some() }))));
    }
    if api != ApiType::Fight {
        return Ok(None);
    }
    let (a, b) = match (r.get("Defined"), aim.targets) {
        (Some(d), true) => (l.defined(d)?, Some(Defined::Targets)),
        (Some(d), false) => (l.defined_list(d)?, None),
        (None, true) => (Defined::Targets, None),
        (None, false) => return Err("param Fight without Defined and target".to_owned()),
    };
    aim.mark();
    Ok(Some(Op::Act(Arc::new(Fight {
        a,
        b,
        optional: r.flag("Optional")?,
        dying: Dying::lower(l, r, aim.targets)?,
        excess: excess(l, r)?,
    }))))
}

impl Act for Fight {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let able = |o: &Obj| g.on_battlefield(*o) && g.card(o.id).rules.is(CoreType::Creature);
        let fighters = |d: &Defined| {
            let list = g.defined_cards(d, ctx, steps).into_iter().filter(able);
            list.map(|o| g.snap(o.id)).collect::<Vec<_>>()
        };
        let a = fighters(&self.a);
        let b = match &self.b {
            Some(b) => fighters(b).into_iter().next(),
            None => a.get(1).cloned(),
        };
        if let (Some(mut a), Some(mut b)) = (a.into_iter().next(), b) {
            let host = g.card(ctx.source.obj.id).controller;
            let text = format!("have {} fight {}", a.rules.name, b.rules.name);
            if self.optional && !g.ask_yes(io, host, Question::May(text), Some(ctx.source.obj.id))? {
                return Ok(());
            }
            // Java: `FightEffect.dealDamage`, before it looks at their power
            for fighter in [&mut a, &mut b] {
                if g.about_to(io, fighter.obj.id, crate::replace::What::AssignDamage)?.is_some() {
                    *fighter = g.snap(fighter.obj.id);
                }
            }
            let hits = vec![
                (Arc::clone(&a), Target::Card(b.obj), a.now.power),
                (Arc::clone(&b), Target::Card(a.obj), b.now.power),
            ];
            g.annals.fought.extend([a.obj, b.obj]);
            g.deal(io, ctx, hits)?;
            if let Some((name, only)) = &self.excess {
                let n = g.excess_of(only.as_ref(), ctx);
                ctx.set(name, n);
            }
            let fighters = [Thing::Card(a), Thing::Card(b)];
            for f in fighters.clone() {
                g.happen_watched(TriggerType::Fight, Cause::default().with(Key::Fighter, [f]));
            }
            g.happen_watched(TriggerType::FightOnce, Cause::default().with(Key::Fighters, fighters));
            if let Some(dying) = &self.dying {
                dying.begin(g, ctx, steps);
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Act for Resolve {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let hits = ctx.gathered.take().unwrap_or_default();
        let dealt = g.deal_damage(io, &hits, false)?;
        if self.remember {
            let source = ctx.source.obj.id;
            let own: Vec<_> = dealt.into_iter().filter(|(by, _)| *by == source).map(|(_, t)| t).collect();
            g.remember(ctx, own);
        }
        Ok(())
    }
}
