//! Putting counters on things where which kinds, or on what, is more than a choice from one list.

use std::sync::Arc;

use forge_cards::mana::Colors;

use super::Io;
use super::counters::{Remember, To, player_or_card};
use crate::counters::Puts;
use crate::decide::Question;
use crate::layers::SharedKeywords;
use crate::lower::{Aim, Lower, Lowered, Reader, evergreen};
use crate::replace::{Attempt, What};
use crate::rules::{Amount, CounterKind, Defined, Effect, Filter, Kw, Op, Zone};
use crate::state::{Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;

/// Java: `CountersPutEffect`, the rest of it.
#[derive(Debug)]
struct PutKinds {
    to: To,
    kinds: Kinds,
    amount: Amount,
    by: Defined,
    optional: bool,
    /// Divided among targets as they were chosen.
    divided: bool,
    /// Each counter goes on one of them at random.
    scattered: bool,
    /// Once for each color, as if that was the chosen one.
    colors: bool,
    remember: Remember,
    /// What takes off each of the counters later.
    taken_off: Option<Arc<Effect>>,
    /// They are what something enters with.
    entering: bool,
}

#[derive(Debug)]
enum Kinds {
    /// One of these, for everything.
    OneOf(Vec<CounterKind>),
    /// One of these for each, perhaps at random, and perhaps of a kind that it does not have.
    Each {
        list: Vec<CounterKind>,
        new: bool,
        random: bool,
    },
    All(Vec<Part>),
    /// Those among the keywords that one of these has.
    Shared(Vec<Kw>, Having),
    /// A kind that is on what was chosen, on other things: these, or only those that have none of it.
    Passed {
        to: Passed,
        new: bool,
    },
    /// The kinds that these have, as many as they have or this many.
    LikeThese(Defined, bool),
}

#[derive(Debug)]
enum Part {
    Kind(CounterKind),
    OneOf(Vec<CounterKind>),
    /// One of every kind among these, or of this one instead.
    EveryOn(Filter, Option<CounterKind>),
}

#[derive(Debug)]
enum Having {
    These(Defined),
    InZones(SharedKeywords),
}

#[derive(Debug)]
enum Passed {
    Others(Filter),
    These(Defined),
}

/// Parameters that only this knows.
const THESE: &[&str] = &[
    "RemovePhase",
    "PutOnEachOther",
    "PutOnDefined",
    "UniqueType",
    "CounterTypePerDefined",
    "SharedKeywords",
    "ForColor",
    "DividedRandomly",
];

fn is_it(r: &Reader<'_>) -> bool {
    THESE.iter().any(|key| r.peek(key).is_some())
        || r.peek("CounterTypes").is_some_and(|t| t.contains("EachType") || t.contains("ChosenFromList"))
        || r.peek("EachFromSource").is_some() && (r.peek("CounterNum").is_some() || r.peek("ETB").is_some())
}

pub(super) fn lower(l: Lower<'_>, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if !is_it(r) {
        return Ok(None);
    }
    let chosen = match r.get("Choices") {
        None => None,
        Some(f) => {
            let most = r.get("ChoiceAmount").unwrap_or("1");
            Some(To::Choose {
                from: crate::lower::zone(r.get("ChoiceZone").unwrap_or("Battlefield"))?,
                filter: l.filter(f)?,
                chooser: l.defined_with(r.get("Chooser").unwrap_or("You"), aim.targets)?,
                min: l.amount(r.get("MinChoiceAmount").unwrap_or(most))?,
                max: l.amount(most)?,
                optional: r.get("ChoiceOptional").is_some(),
            })
        }
    };
    let to = match (chosen, r.get("Defined")) {
        (Some(to), _) => {
            aim.mark();
            to
        }
        (None, Some(d)) => {
            aim.mark();
            To::Defined(l.defined_with(d, aim.targets)?)
        }
        (None, None) => To::Defined(aim.who("Self")?),
    };
    Ok(Some(Op::Act(Arc::new(read(l, r, to, false)?))))
}

/// The same for counters that something enters with, which is the only thing that can have them.
pub(super) fn lower_entering(l: Lower<'_>, r: &Reader<'_>) -> Lowered<Option<Op>> {
    if !is_it(r) {
        return Ok(None);
    }
    Ok(Some(Op::Act(Arc::new(read(l, r, To::Defined(Defined::Replaced), true)?))))
}

fn read(l: Lower<'_>, r: &Reader<'_>, to: To, entering: bool) -> Lowered<PutKinds> {
    let list = |text: &str| text.split(',').map(player_or_card).collect::<Lowered<Vec<_>>>();
    let only_new = r.flag("OnlyNewKind")?;
    let kinds = if let Some(f) = r.get("PutOnEachOther") {
        r.get("CounterType");
        Kinds::Passed { to: Passed::Others(l.filter(f)?), new: false }
    } else if let Some(d) = r.get("PutOnDefined") {
        r.get("CounterType");
        Kinds::Passed { to: Passed::These(l.defined_with(d, true)?), new: only_new }
    } else if let Some(names) = r.get("SharedKeywords") {
        let flags = names.split(" & ").map(|n| evergreen(n).ok_or_else(|| format!("counter {n}")));
        let having = match r.get("SharedKeywordsDefined") {
            Some(d) => Having::These(l.defined(d)?),
            None => Having::InZones(
                l.shared_keywords(r, "SharedKeywords")?.ok_or("param PutCounter SharedKeywords without zones")?,
            ),
        };
        Kinds::Shared(flags.collect::<Lowered<_>>()?, having)
    } else if let Some(text) = r.get("CounterTypes") {
        let mut parts = Vec::new();
        // Java asks for that one first
        if text.contains("ChosenFromList") {
            parts.push(Part::OneOf(list(r.need("TypeList")?)?));
        }
        for one in text.split(',').filter(|t| *t != "ChosenFromList") {
            parts.push(match one.strip_prefix("EachType_") {
                Some(f) => Part::EveryOn(l.filter(f)?, r.get("AltChoiceForEach").map(player_or_card).transpose()?),
                None => Part::Kind(player_or_card(one)?),
            });
        }
        Kinds::All(parts)
    } else if let Some(d) = r.get("EachFromSource") {
        r.get("CounterType");
        Kinds::LikeThese(l.defined(d)?, r.peek("CounterNum").is_none())
    } else if r.peek("UniqueType").is_some() || r.peek("CounterTypePerDefined").is_some() {
        Kinds::Each {
            list: list(r.need("CounterType")?)?,
            new: r.flag("UniqueType")?,
            random: {
                r.flag("CounterTypePerDefined")?;
                r.flag("RandomType")?
            },
        }
    } else {
        Kinds::OneOf(list(r.need("CounterType")?)?)
    };
    // only for what people are asked or shown
    for key in ["SpecifyCounter", "ChoiceTitle", "ChoicesDesc"] {
        r.get(key);
    }
    let taken_off = match r.get("RemovePhase") {
        None => None,
        // Java: `addRemovePhaseTrigger`
        Some(phase) => {
            let Kinds::OneOf(list) = &kinds else { return Err(r.bad("RemovePhase", phase)) };
            let [kind] = &list[..] else { return Err(r.bad("RemovePhase", phase)) };
            let name = kind.name();
            Some(l.recalling().effect_of_lines(&format!(
                "SVar:KwEffect:DB$ DelayedTrigger | Mode$ Phase | Phase$ {phase} | Execute$ KwTake \
                 | RememberObjects$ DelayTriggerRememberedLKI | TriggerDescription$ Remove a {name} counter.\n\
                 SVar:KwTake:DB$ RemoveCounter | Defined$ DelayTriggerRemembered | CounterNum$ 1 | CounterType$ {name}"
            ))?)
        }
    };
    Ok(PutKinds {
        to,
        kinds,
        amount: l.amount(r.get("CounterNum").unwrap_or("1"))?,
        by: l.defined(r.get("Placer").unwrap_or("You"))?,
        optional: r.get("Optional").is_some(),
        divided: r.get("DividedAsYouChoose").is_some(),
        scattered: r.get("DividedRandomly").is_some(),
        colors: r.get("ForColor").is_some(),
        remember: Remember::read(r),
        taken_off,
        entering,
    })
}

impl super::Act for PutKinds {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(&by) = g.defined_players(&self.by, ctx, steps).first() else { return Ok(()) };
        let mut puts = Puts::new();
        match &self.kinds {
            Kinds::Shared(flags, having) => {
                let has = match having {
                    Having::These(d) => {
                        let cards = g.defined_cards(d, ctx, steps).into_iter().map(|o| g.snap(o.id));
                        cards.fold(crate::rules::KwSet::EMPTY, |all, s| all.union(s.now.kws))
                    }
                    Having::InZones(shared) => g.shared_keywords(shared, ctx).kws,
                };
                for k in flags.iter().filter(|k| has.has(**k)) {
                    self.one_type(g, io, ctx, steps, by, Some(CounterKind::Keyword(*k)), &mut puts)?;
                }
            }
            kinds => {
                let first = match kinds {
                    Kinds::OneOf(list) => {
                        let Some(kind) = g.choose_counter(io, by, ctx, list)? else { return Ok(()) };
                        Some(kind)
                    }
                    _ => None,
                };
                if self.colors {
                    let before = g.chosen(ctx).colors;
                    for i in 0..5 {
                        g.chosen_mut(ctx).colors = Some(Colors(1 << i));
                        self.one_type(g, io, ctx, steps, by, first.clone(), &mut puts)?;
                    }
                    g.chosen_mut(ctx).colors = before;
                } else {
                    self.one_type(g, io, ctx, steps, by, first, &mut puts)?;
                }
            }
        }
        if self.entering {
            if let Some(Attempt { what: What::Move { how, .. }, .. }) = ctx.attempt.as_deref_mut() {
                for (_, kind, n) in puts.into_iter().filter(|(.., n)| *n > 0) {
                    match how.counters.iter_mut().find(|(k, _)| *k == kind) {
                        Some((_, have)) => *have += n,
                        None => how.counters.push((kind, n)),
                    }
                }
            }
            return Ok(());
        }
        let done = self.remember.put(g, io, ctx, puts, by, None)?;
        if let Some(effect) = &self.taken_off {
            for (t, _, n) in done {
                for _ in 0..n {
                    g.run_nested(io, effect, &mut Ctx { recalled: vec![t], ..ctx.clone() }, &[])?;
                }
            }
        }
        Ok(())
    }
}

impl PutKinds {
    /// Java: `CountersPutEffect.resolvePerType`.
    #[expect(clippy::too_many_arguments, reason = "as in Java")]
    fn one_type(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &mut Ctx,
        steps: &[Step],
        by: PlayerId,
        kind: Option<CounterKind>,
        puts: &mut Puts,
    ) -> Result<(), Stop> {
        let source = ctx.source.obj.id;
        if self.optional && !g.ask_yes(io, ctx.you, Question::May("Put counters".to_owned()), Some(source))? {
            return Ok(());
        }
        let n = g.amount(&self.amount, ctx, steps);
        let objects = match &self.to {
            // before the kind is known it is about the source
            To::Choose { .. } if kind.is_none() && !matches!(self.kinds, Kinds::Passed { .. }) => {
                vec![Target::Card(ctx.source.obj)]
            }
            To::Choose { from, filter, .. } if self.scattered => {
                g.find(*from, filter, ctx).into_iter().map(|id| Target::Card(g.obj(id))).collect()
            }
            to => g.counter_objects(io, to, ctx, steps, |o| {
                kind.as_ref().is_none_or(|k| g.can_have_counters(Target::Card(*o), k))
            })?,
        };
        if self.entering {
            let Some(t) = objects.first() else { return Ok(()) };
            return self.on(g, io, ctx, steps, by, *t, (kind, n), puts);
        }
        if self.scattered {
            let cards: Vec<_> = objects.into_iter().filter(|t| matches!(t, Target::Card(_))).collect();
            for _ in 0..n {
                if let (Some(t), Some(kind)) = (g.random_one("CountersPutEffect", &cards), &kind) {
                    puts.push((t, kind.clone(), 1));
                }
            }
            return Ok(());
        }
        for t in objects {
            let mut n = n;
            if self.divided {
                let step = &steps[steps.len() - 1];
                let at = step.targets.iter().position(|u| g.follow(*u) == t);
                let Some(share) = at.and_then(|i| step.shares.get(i)) else { continue };
                n = *share;
            }
            self.on(g, io, ctx, steps, by, t, (kind.clone(), n), puts)?;
        }
        Ok(())
    }

    #[expect(clippy::too_many_arguments, reason = "as in Java")]
    fn on(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &mut Ctx,
        steps: &[Step],
        by: PlayerId,
        t: Target,
        (kind, n): (Option<CounterKind>, i32),
        puts: &mut Puts,
    ) -> Result<(), Stop> {
        // a kind that is known by now is all there is to do
        if let Some(kind) = kind {
            puts.push((t, kind, n));
            return Ok(());
        }
        match &self.kinds {
            Kinds::OneOf(_) | Kinds::Shared(..) => {}
            Kinds::Each { list, new, random } => {
                let mut open = list.clone();
                open.retain(|k| !new || g.count_on(t, k) == 0);
                let picked = if *random {
                    let at: Vec<_> = (0..open.len()).collect();
                    g.random_one("CountersPutEffect", &at).map(|i| open[i].clone())
                } else if open.is_empty() {
                    None
                } else {
                    g.choose_counter(io, ctx.you, ctx, &open)?
                };
                puts.extend(picked.map(|k| (t, k, n)));
            }
            Kinds::All(parts) => {
                let mut later = Vec::new();
                for part in parts {
                    match part {
                        Part::Kind(k) => later.push(k.clone()),
                        Part::OneOf(list) => later.extend(g.choose_counter(io, ctx.you, ctx, list)?),
                        Part::EveryOn(f, instead) => {
                            let mut kinds: Vec<CounterKind> = Vec::new();
                            for id in g.find(Zone::Battlefield, f, ctx) {
                                for (k, _) in &g.card(id).counters {
                                    if !kinds.contains(k) {
                                        kinds.push(k.clone());
                                    }
                                }
                            }
                            for k in kinds {
                                let k = match instead {
                                    Some(other) if *other != k => {
                                        g.choose_counter(io, ctx.you, ctx, &[other.clone(), k])?
                                    }
                                    _ => Some(k),
                                };
                                self.one_type(g, io, ctx, steps, by, k, puts)?;
                            }
                        }
                    }
                }
                puts.extend(later.into_iter().map(|k| (t, k, n)));
            }
            Kinds::Passed { to, new } => {
                let mut open: Vec<_> = g.counters_on(t).iter().map(|(k, _)| k.clone()).collect();
                open.retain(|k| matches!(to, Passed::Others(_)) || g.can_have_counters(t, k));
                let picked = match &open[..] {
                    [] => None,
                    [one] => Some(one.clone()),
                    _ => g.choose_counter(io, ctx.you, ctx, &open)?,
                };
                let Some(kind) = picked else { return Ok(()) };
                let others: Vec<_> = match to {
                    Passed::Others(f) => {
                        let all = g.find(Zone::Battlefield, f, ctx).into_iter().map(|id| Target::Card(g.obj(id)));
                        all.filter(|u| *u != t).collect()
                    }
                    Passed::These(d) => g.defined_cards(d, ctx, steps).into_iter().map(Target::Card).collect(),
                };
                let fits = |u: &Target| !new || g.count_on(*u, &kind) == 0;
                puts.extend(others.into_iter().filter(fits).map(|u| (u, kind.clone(), n)));
            }
            Kinds::LikeThese(d, as_many) => {
                let like = g.as_they_were(d, ctx, steps);
                let all = like.iter().flat_map(|s| s.counters.iter());
                puts.extend(all.map(|(k, has)| (t, k.clone(), if *as_many { *has } else { n })));
            }
        }
        Ok(())
    }
}
