//! Putting counters on things, taking them off, and passing them around.

use std::sync::Arc;

use forge_cards::{ApiType, TriggerType};

use super::{Act, Io};
use crate::counters::Puts;
use crate::decide::{Choice, Question, Wanted};
use crate::lower::{Aim, Lower, Lowered, Reader, counter_kind, zone};
use crate::quirks::Quirk;
use crate::replace::Doing;
use crate::rules::{Amount, CounterKind, Defined, Filter, Op, Zone};
use crate::state::{Cause, Ctx, Game, Obj, PlayerId, Step, Target};
use crate::turn::Stop;
use crate::watched::{Key, Thing};

/// Java: `CountersPutEffect`, for everything but the plainest cases.
#[derive(Debug)]
struct Put {
    /// Makes them renowned.
    renown: bool,
    /// Each counter goes on one of them at random.
    at_random: bool,
    /// What happens because this is the ability of a keyword.
    keyword: Option<TriggerType>,
    to: To,
    kinds: Kinds,
    amount: Amount,
    /// As many as each of them says about itself.
    own_amount: Option<Amount>,
    divided: bool,
    up_to: Option<Amount>,
    /// Asks whether to do it at all.
    optional: bool,
    by: Defined,
    once: Option<Once>,
    remember: Remember,
    /// How many of a kind something can have because of this.
    most: Option<i32>,
}

/// What the source keeps in mind of counters that an effect puts on things.
#[derive(Clone, Copy, Debug)]
pub(super) struct Remember {
    /// Everything that can have them, whatever comes of it.
    cards: bool,
    /// What got some in the end.
    put: bool,
    /// How many there were to be in all.
    amount: bool,
}

impl Remember {
    pub(super) fn read(r: &Reader<'_>) -> Self {
        let has = |key| r.get(key).is_some();
        Self { cards: has("RememberCards"), put: has("RememberPut"), amount: has("RememberAmount") }
    }

    /// Puts them there. Java: `GameEntityCounterTable.replaceCounterEffect`.
    pub(super) fn put(
        self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &mut Ctx,
        mut puts: Puts,
        by: PlayerId,
        most: Option<i32>,
    ) -> Result<Puts, Stop> {
        puts.retain(|(t, kind, n)| *n > 0 && g.can_have_counters(*t, kind));
        let all: i32 = puts.iter().map(|(.., n)| n).sum();
        let wanted: Vec<_> = puts.iter().map(|(t, ..)| *t).collect();
        let done = g.put_counters_up_to(io, puts, (by, true), most)?;
        if self.put {
            g.remember(ctx, done.iter().map(|(t, ..)| *t).collect::<Vec<_>>());
        }
        if self.amount && all > 0 {
            g.chosen_mut(ctx).numbers.push(all);
        }
        if self.cards {
            g.remember(ctx, wanted);
        }
        Ok(done)
    }
}

#[derive(Debug)]
pub(super) enum To {
    Defined(Defined),
    Choose { from: Zone, filter: Filter, chooser: Defined, min: Amount, max: Amount, optional: bool },
}

#[derive(Debug)]
enum Kinds {
    /// One of these, picked once for everything.
    OneOf(Vec<CounterKind>),
    /// One of each.
    All(Vec<CounterKind>),
    /// One of each kind it has already.
    Existing,
    /// One more of a kind it has already.
    OneExisting,
    /// As many as these have of each.
    LikeThese(Defined),
    /// Those that were put on something in the event, as many or this many of each.
    LikeEvent(Option<i32>),
}

/// Things a permanent only does if it has not yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Once {
    Adapt,
    Monstrosity,
}

/// Java: `CountersRemoveEffect`.
#[derive(Debug)]
struct Remove {
    from: To,
    kind: Which,
    amount: Option<Amount>,
    up_to: bool,
    /// No more than that from all of them together.
    shared: bool,
    optional: bool,
    /// Remembers how many it took, as one number or one for each.
    remember: Option<bool>,
}

/// Java: `CountersRemoveAllEffect`.
#[derive(Debug)]
struct RemoveAll {
    whose: Option<Defined>,
    from: Zone,
    filter: Filter,
    /// Every kind, if there is none here.
    kind: Option<CounterKind>,
    amount: Option<Amount>,
}

#[derive(Debug)]
enum Which {
    Kind(CounterKind),
    Any,
    All,
    /// Every kind that the other one does not have. Only for moving them.
    NotThere,
}

/// Java: `CountersMoveEffect` from one permanent to others.
#[derive(Debug)]
struct Move {
    from: Defined,
    /// From all of these, chosen by the player if any number goes.
    several: bool,
    to: Defined,
    kind: Which,
    amount: MoveAmount,
    remember: Remember,
}

/// The same from one permanent to any of these.
#[derive(Debug)]
struct Spread {
    from: Defined,
    to: Filter,
    kind: CounterKind,
}

#[derive(Debug)]
enum MoveAmount {
    All,
    Any { at_least_one: bool },
    Fixed(Amount),
}

/// Java: `CountersPutAllEffect`.
#[derive(Debug)]
struct PutAll {
    whose: Option<Defined>,
    from: Zone,
    parts: Vec<(Filter, CounterKind, Amount)>,
    /// Who puts them there, or each controller on their own.
    by: Option<Defined>,
    /// Each owner on their own.
    by_owner: bool,
    /// As many as the amount says of the card that the player who puts them there has chosen at this place
    /// (`ChooseCard` with `ChosenMap$`), worked out for that card.
    by_map: Option<(Amount, usize)>,
    remember: Remember,
}

/// Java: `CountersPutOrRemoveEffect`.
#[derive(Debug)]
struct Either {
    what: Defined,
    by: Defined,
    kind: Option<CounterKind>,
    amount: Amount,
    each: bool,
    optional: bool,
    remember: bool,
    /// Whether one is taken off, if that is not up to the player.
    remove: Option<crate::rules::Condition>,
}

/// Java: `CountersMultiplyEffect`.
#[derive(Debug)]
struct Multiply {
    what: Defined,
    kind: Option<CounterKind>,
    times: i32,
}

/// Java: `CountersProliferateEffect`.
#[derive(Debug)]
struct Proliferate {
    times: Amount,
    /// Remember what got counters.
    remember: bool,
}

/// Parameters of PutCounter that the plain effect does not know.
const MORE: &[&str] = &[
    "TriggeredCounterMap",
    "Choices",
    "CounterNumPerDefined",
    "CounterTypes",
    "EachExistingCounter",
    "EachFromSource",
    "DividedAsYouChoose",
    "UpTo",
    "Optional",
    "DividedRandomly",
    "Placer",
    "Adapt",
    "Monstrosity",
    "Renown",
    "Training",
    "Evolve",
    "Mentor",
    "Bolster",
    "Support",
    "RememberCards",
    "RememberPut",
    "RememberAmount",
    "MaxFromEffect",
];

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let op: Arc<dyn Act> = match api {
        ApiType::PutCounter => {
            // without targets Java does not look at the first, and at the second never
            if !aim.targets {
                r.get("TgtZone");
            }
            r.get("ValidCards");
            if let Some(op) = super::put_kinds::lower(l, r, aim)? {
                return Ok(Some(op));
            }
            let several = r.peek("CounterType").is_some_and(|t| t.contains(','));
            let kind = r.peek("CounterType").unwrap_or_default().to_uppercase();
            let player =
                matches!(kind.as_str(), "ENERGY" | "EXPERIENCE" | "POISON" | "RAD" | "TICKET" | "EXISTINGCOUNTER");
            if !several && !player && !MORE.iter().any(|key| r.peek(key).is_some()) {
                return Ok(None);
            }
            Arc::new(put(l, r, aim)?)
        }
        ApiType::RemoveCounter => {
            let from = match r.get("Choices") {
                Some(f) => {
                    let (min, max) = match (r.get("ChoiceNum"), r.get("ChoiceOptional").is_some()) {
                        (Some(n), _) => (l.amount(n)?, l.amount(n)?),
                        (None, true) => (Amount::Fixed(0), Amount::Fixed(i32::MAX)),
                        (None, false) => (Amount::Fixed(1), Amount::Fixed(1)),
                    };
                    To::Choose {
                        from: zone(r.get("ChoiceZone").unwrap_or("Battlefield"))?,
                        filter: l.filter(f)?,
                        chooser: Defined::You,
                        optional: min == Amount::Fixed(0),
                        min,
                        max,
                    }
                }
                None => To::Defined(aim.who("Self")?),
            };
            let kind = which(r.need("CounterType")?)?;
            let amount = match r.get("CounterNum").unwrap_or("1") {
                "All" => None,
                // all that the player likes
                "Any" => None,
                n => Some(l.amount(n)?),
            };
            let up_to = r.get("UpTo").is_some() || r.get("CounterNum") == Some("Any");
            let remember = match (r.get("RememberAmount").is_some(), r.get("RememberRemoved").is_some()) {
                (false, false) => None,
                (whole, _) => Some(whole),
            };
            let shared = r.get("CounterNumShared").is_some();
            Arc::new(Remove { from, kind, amount, up_to, shared, optional: r.get("Optional").is_some(), remember })
        }
        ApiType::RemoveCounterAll => {
            let every = r.get("AllCounterTypes").is_some();
            let all = r.get("AllCounters").is_some();
            let (kind, n) = (r.get("CounterType"), r.get("CounterNum"));
            Arc::new(RemoveAll {
                whose: aim.whose()?,
                from: zone(r.get("ValidZone").unwrap_or("Battlefield"))?,
                filter: l.filter(r.need("ValidCards")?)?,
                kind: if every {
                    None
                } else {
                    Some(counter_kind(kind.ok_or("param RemoveCounterAll without CounterType")?)?)
                },
                amount: if every || all { None } else { Some(l.amount(n.unwrap_or("1"))?) },
            })
        }
        ApiType::MoveCounter => {
            if let Some(f) = r.get("ValidDefined") {
                let from = l.defined_with(r.need("Source")?, aim.targets)?;
                let kind = counter_kind(r.need("CounterType")?)?;
                if r.need("CounterNum")? != "Any" {
                    return Err("value MoveCounter to several".to_owned());
                }
                return Ok(Some(Op::Act(Arc::new(Spread { from, to: l.filter(f)?, kind }))));
            }
            let several = r.get("ValidSource").map(|f| l.filter(f)).transpose()?;
            let two_targets = r.peek("TargetMin") == Some("2");
            let amount = match r.get("CounterNum").unwrap_or("1") {
                "All" => MoveAmount::All,
                "Any" => MoveAmount::Any { at_least_one: r.get("NonZero").is_some() },
                n => MoveAmount::Fixed(l.amount(n)?),
            };
            let all = several.is_some();
            let from = if let Some(f) = several {
                Defined::Valid(Zone::Battlefield, f)
            } else if two_targets {
                aim.mark();
                Defined::First(Box::new(Defined::Targets))
            } else {
                match r.get("Source") {
                    Some(d) => {
                        aim.mark();
                        l.defined_with(d, aim.targets)?
                    }
                    // Java: `getDefinedCardsOrTargeted`
                    None => {
                        aim.mark();
                        if aim.targets { Defined::Targets } else { Defined::Source }
                    }
                }
            };
            let to = match r.get("Defined") {
                Some(d) => {
                    aim.mark();
                    l.defined_with(d, aim.targets)?
                }
                None => aim.who("Self")?,
            };
            let kind = match r.need("CounterType")? {
                "EachNotOn" => Which::NotThere,
                kind => which(kind)?,
            };
            Arc::new(Move { from, several: all, to, kind, amount, remember: Remember::read(r) })
        }
        ApiType::PutCounterAll => {
            let from = zone(r.get("ValidZone").unwrap_or("Battlefield"))?;
            let whose = aim.whose()?;
            let (filter, kind) = (l.filter(r.need("ValidCards")?)?, counter_kind(r.need("CounterType")?)?);
            let amount = l.amount(r.get("CounterNum").unwrap_or("1"))?;
            let (filter2, kind2, amount2) = (r.get("ValidCards2"), r.get("CounterType2"), r.get("CounterNum2"));
            let mut parts = vec![(filter.clone(), kind.clone(), amount.clone())];
            if filter2.is_some() || kind2.is_some() || amount2.is_some() {
                parts.push((
                    filter2.map_or(Ok(filter), |f| l.filter(f))?,
                    kind2.map_or(Ok(kind), counter_kind)?,
                    amount2.map_or(Ok(amount), |n| l.amount(n))?,
                ));
            }
            let (by, by_owner) = match r.get("Placer") {
                None => (Some(Defined::You), false),
                Some("Controller") => (None, false),
                Some("Owner") => (None, true),
                Some(p) => (Some(l.defined_with(p, aim.targets)?), false),
            };
            let by_map = match r.get("AmountByChosenMap") {
                None => None,
                Some(_) if parts.len() > 1 => return Err(r.bad("AmountByChosenMap", "with a second part")),
                Some(text) => {
                    // Java: `split(" INDEX ")`
                    let (what, index) = text.split_once(" INDEX ").unwrap_or((text, "0"));
                    let index = index.parse().map_err(|_| r.bad("AmountByChosenMap", text))?;
                    Some((l.amount(what)?, index))
                }
            };
            Arc::new(PutAll { whose, from, parts, by, by_owner, by_map, remember: Remember::read(r) })
        }
        ApiType::AddOrRemoveCounter => Arc::new(Either {
            what: aim.who("Self")?,
            by: r.get("DefinedPlayer").map_or(Ok(Defined::You), |d| l.defined_with(d, aim.targets))?,
            kind: r.get("CounterType").map(counter_kind).transpose()?,
            amount: l.amount(r.get("CounterNum").unwrap_or("1"))?,
            each: r.flag("EachExistingCounter")?,
            optional: r.flag("Optional")?,
            remember: r.flag("RememberRemovedCards")?,
            remove: match r.get("RemoveConditionSVar") {
                Some(value) => {
                    let (cmp, to) = l.compare(r.get("RemoveConditionSVarCompare").unwrap_or("GE1"))?;
                    Some(crate::rules::Condition { value: l.amount(value)?, cmp, to })
                }
                None => None,
            },
        }),
        ApiType::MultiplyCounter => {
            let times = r.get("Multiplier").unwrap_or("2");
            let times = times.parse().map_err(|_| r.bad("Multiplier", times))?;
            let kind = r.get("CounterType").map(counter_kind).transpose()?;
            Arc::new(Multiply { what: aim.who("Self")?, kind, times })
        }
        ApiType::Proliferate => Arc::new(Proliferate {
            times: l.amount(r.get("Amount").unwrap_or("1"))?,
            remember: r.get("RememberPut").is_some(),
        }),
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

fn which(name: &str) -> Lowered<Which> {
    Ok(match name {
        "Any" => Which::Any,
        "All" => Which::All,
        kind => Which::Kind(player_or_card(kind)?),
    })
}

/// Counters that only players get have no rules here beyond being counted.
pub(crate) fn player_or_card(name: &str) -> Lowered<CounterKind> {
    match name.to_uppercase().as_str() {
        known @ ("ENERGY" | "EXPERIENCE" | "POISON" | "RAD" | "TICKET") => Ok(CounterKind::Named(known.into())),
        _ => counter_kind(name),
    }
}

fn put(l: Lower<'_>, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Put> {
    let one = vec![CounterKind::P1P1];
    let once = [("Adapt", Once::Adapt), ("Monstrosity", Once::Monstrosity)];
    let once = once.into_iter().find_map(|(key, once)| r.get(key).map(|n| (n, once)));
    let bolster = r.get("Bolster");
    let support = r.get("Support");
    let amount = match (&once, bolster, support) {
        (Some((n, _)), ..) => n,
        (None, Some(n), _) => n,
        (None, None, Some(_)) => "1",
        _ => r.get("CounterNum").unwrap_or("1"),
    };
    let to = match (bolster, r.get("Choices")) {
        (Some(_), _) => To::Choose {
            from: Zone::Battlefield,
            filter: l.filter("Creature.leastToughnessControlledByYou")?,
            chooser: Defined::You,
            min: Amount::Fixed(1),
            max: Amount::Fixed(1),
            optional: false,
        },
        (None, Some(f)) => {
            aim.mark();
            // Java does not look at that then
            r.get("Defined");
            let most = r.get("ChoiceAmount").unwrap_or("1");
            To::Choose {
                from: zone(r.get("ChoiceZone").unwrap_or("Battlefield"))?,
                filter: l.filter(f)?,
                chooser: l.defined_with(r.get("Chooser").unwrap_or("You"), aim.targets)?,
                min: l.amount(r.get("MinChoiceAmount").unwrap_or(most))?,
                max: l.amount(most)?,
                optional: r.get("ChoiceOptional").is_some(),
            }
        }
        (None, None) => match r.get("Defined") {
            Some(d) => {
                aim.mark();
                To::Defined(l.defined_with(d, aim.targets)?)
            }
            None => To::Defined(aim.who("Self")?),
        },
    };
    let kinds = if once.is_some() || bolster.is_some() || support.is_some() {
        Kinds::OneOf(one)
    } else if r.get("TriggeredCounterMap").is_some() {
        let each = r.get("CounterMapValues").map(|n| n.parse().map_err(|_| r.bad("CounterMapValues", n)));
        Kinds::LikeEvent(each.transpose()?)
    } else if r.get("EachExistingCounter").is_some() {
        r.get("CounterType");
        Kinds::Existing
    } else if r.peek("CounterType") == Some("ExistingCounter") {
        r.get("CounterType");
        Kinds::OneExisting
    } else if let Some(d) = r.get("EachFromSource") {
        if r.peek("CounterNum").is_some() {
            return Err("param PutCounter EachFromSource with CounterNum".to_owned());
        }
        r.get("CounterType");
        Kinds::LikeThese(l.defined_with(d, aim.targets)?)
    } else if let Some(list) = r.get("CounterTypes") {
        Kinds::All(list.split(',').map(player_or_card).collect::<Lowered<_>>()?)
    } else {
        Kinds::OneOf(r.need("CounterType")?.split(',').map(player_or_card).collect::<Lowered<_>>()?)
    };
    let divided = r.get("DividedAsYouChoose").is_some();
    let least = r.get("UpToMin").unwrap_or("0");
    // the keyword says so in what the engine makes of it
    let renown = r.flag("Renown")?;
    let keyword =
        [("Training", TriggerType::Trains), ("Evolve", TriggerType::Evolved), ("Mentor", TriggerType::Mentored)];
    let keyword = keyword.into_iter().find(|(key, _)| r.get(key).is_some()).map(|(_, mode)| mode);
    Ok(Put {
        to,
        renown,
        keyword,
        kinds,
        amount: l.amount(amount)?,
        own_amount: r.get("CounterNumPerDefined").map(|n| l.amount(n)).transpose()?,
        divided,
        up_to: r.get("UpTo").map(|_| l.amount(least)).transpose()?,
        optional: r.get("Optional").is_some(),
        at_random: r.get("DividedRandomly").is_some(),
        by: l.defined(r.get("Placer").unwrap_or("You"))?,
        once: once.map(|(_, once)| once),
        remember: Remember::read(r),
        most: match r.get("MaxFromEffect") {
            None => None,
            Some(n) => Some(n.parse().map_err(|_| r.bad("MaxFromEffect", n))?),
        },
    })
}

impl Game {
    pub(super) fn choose_counter(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        ctx: &Ctx,
        kinds: &[CounterKind],
    ) -> Result<Option<CounterKind>, Stop> {
        let choices = kinds.iter().map(|k| Choice::Text(k.name().to_owned())).collect();
        let question = Question::Choose(Wanted::Counter);
        let picked = self.ask(io, p, question, Some(ctx.source.obj.id), choices, 1, 1)?;
        Ok(picked.first().map(|i| kinds[*i].clone()))
    }

    /// Players and cards in any zone, but not cards that have become something else. A source that
    /// has left is one, even where other effects would still find it, and so is what it was attached to.
    pub(super) fn with_counters(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<Target> {
        let mut all: Vec<Target> = Vec::new();
        for t in self.defined(d, ctx, steps) {
            let gone = match t {
                // Java keeps the same object when a card moves to the battlefield
                Target::Card(o) => {
                    let another = *d == Defined::Source && o != ctx.source.obj;
                    let left = !matches!(self.card(o.id).zone, Zone::Battlefield | Zone::PhasedOut);
                    !self.is_current(o)
                        || another && self.card(o.id).zone != Zone::Battlefield
                        || *d == Defined::AttachedTo && left
                }
                Target::Player(p) => self.player(p).lost,
                Target::Ability(_) => true,
            };
            if !gone && !all.contains(&t) {
                all.push(t);
            }
        }
        all
    }

    /// What an effect about counters is about.
    pub(super) fn counter_objects(
        &self,
        io: Io<'_, '_>,
        to: &To,
        ctx: &Ctx,
        steps: &[Step],
        fits: impl Fn(&Obj) -> bool,
    ) -> Result<Vec<Target>, Stop> {
        match to {
            To::Defined(d) => Ok(self.with_counters(d, ctx, steps)),
            To::Choose { from, filter, chooser, min, max, optional } => {
                let Some(&p) = self.defined_players(chooser, ctx, steps).first() else { return Ok(Vec::new()) };
                let open: Vec<_> = self.find(*from, filter, ctx).into_iter().map(|id| self.obj(id)).collect();
                let open: Vec<_> = open.into_iter().filter(|o| fits(o)).map(Target::Card).collect();
                let size = |a| usize::try_from(self.amount(a, ctx, steps)).unwrap_or(0);
                let (min, max) = (size(min), size(max));
                if max == 0 {
                    return Ok(Vec::new());
                }
                let min = if *optional { 0 } else { min };
                self.choose_objects(io, p, ctx.source.obj.id, &open, (min, max))
            }
        }
    }
}

/// Whether it adapts although it has counters.
fn adapts(g: &Game, t: Target) -> bool {
    matches!(t, Target::Card(o) if g.is_odd(Quirk::Adapts, Some(&g.snap(o.id)), None))
}

impl Act for Put {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj.id;
        let Some(&by) = g.defined_players(&self.by, ctx, steps).first() else { return Ok(()) };
        let n = g.amount(&self.amount, ctx, steps);
        let one = match &self.kinds {
            Kinds::OneOf(kinds) => g.choose_counter(io, by, ctx, kinds)?,
            _ => None,
        };
        if self.optional && !g.ask_yes(io, ctx.you, Question::May("Put counters".to_owned()), Some(source))? {
            return Ok(());
        }
        let objects = g.counter_objects(io, &self.to, ctx, steps, |_| true)?;
        if let (true, Kinds::All(kinds)) = (self.at_random, &self.kinds) {
            let cards: Vec<_> = objects.iter().copied().filter(|t| matches!(t, Target::Card(_))).collect();
            let on = (0..n).filter_map(|_| g.random_one("CountersPutEffect", &cards));
            let puts: Puts = on.flat_map(|t| kinds.iter().map(move |k| (t, k.clone(), 1))).collect();
            g.put_counters(io, puts, by)?;
            return Ok(());
        }
        let mut puts: Puts = Vec::new();
        let mut monstrous = Vec::new();
        let mut adapted = Vec::new();
        // without targets they are divided now
        let on_targets = steps.last().is_some_and(|s| s.effect.target.is_some());
        let mut left = n;
        for (i, t) in objects.iter().enumerate() {
            let mut n = n;
            if self.divided && !on_targets {
                if i + 1 == objects.len() || left == 1 {
                    n = left;
                } else {
                    n = g.choose_number(io, ctx.you, source, (1..=left).collect())?;
                }
                left -= n;
            } else if self.divided {
                let step = &steps[steps.len() - 1];
                let at = step.targets.iter().position(|u| g.follow(*u) == *t);
                let Some(share) = at.and_then(|i| step.shares.get(i)) else { continue };
                n = *share;
            }
            if let (Some(own), Target::Card(o)) = (&self.own_amount, t) {
                // Java: `AbilityUtils.calculateAmount` with that card as the source
                let of = Ctx { you: ctx.you, ..g.ctx(o.id) };
                n = g.amount(own, &of, steps);
            }
            if let (Some(least), Target::Card(_)) = (&self.up_to, t) {
                let least = g.amount(least, ctx, steps);
                n = g.choose_number(io, ctx.you, source, (least..=n).collect())?;
            }
            match (self.once, t) {
                (Some(Once::Adapt), t) if g.count_on(*t, &CounterKind::P1P1) > 0 && !adapts(g, *t) => continue,
                (Some(Once::Adapt), Target::Card(o)) => adapted.push(*o),
                (Some(Once::Monstrosity), Target::Card(o)) => {
                    if g.card(o.id).monstrous {
                        continue;
                    }
                    monstrous.push(*o);
                }
                _ => {}
            }
            match &self.kinds {
                Kinds::OneOf(_) => puts.extend(one.clone().map(|k| (*t, k, n))),
                Kinds::All(kinds) => puts.extend(kinds.iter().map(|k| (*t, k.clone(), n))),
                Kinds::Existing => puts.extend(g.counters_on(*t).iter().map(|(k, _)| (*t, k.clone(), n))),
                Kinds::OneExisting => {
                    let has: Vec<_> = g.counters_on(*t).iter().map(|(k, _)| k.clone()).collect();
                    if !has.is_empty() {
                        puts.extend(g.choose_counter(io, by, ctx, &has)?.map(|k| (*t, k, n)));
                    }
                }
                Kinds::LikeEvent(each) => {
                    let put = ctx.cause.iter().flat_map(|c| &c.counters);
                    puts.extend(put.map(|(_, k, n)| (*t, k.clone(), each.unwrap_or(*n))));
                }
                Kinds::LikeThese(d) => {
                    let like = g.as_they_were(d, ctx, steps).into_iter();
                    puts.extend(like.flat_map(|s| s.counters.clone()).map(|(k, n)| (*t, k, n)));
                }
            }
        }
        // the same for adapt
        for o in adapted {
            let card = g.snap(o.id);
            g.card_event(TriggerType::Adapt, card, None);
        }
        for o in monstrous {
            g.card_mut(o.id).monstrous = true;
            let card = g.snap(o.id);
            let cause = Cause { amount: n, player: Some(ctx.you), ..Cause::default() };
            g.happen_watched(TriggerType::BecomeMonstrous, cause.with(Key::Card, [Thing::Card(card)]));
        }
        let renowned: Vec<_> = objects.iter().filter(|_| self.renown).copied().collect();
        for t in renowned {
            if let Target::Card(o) = t {
                g.card_mut(o.id).renowned = true;
                let card = g.snap(o.id);
                g.card_event(TriggerType::BecomeRenowned, card, Some(ctx.you));
            }
        }
        let had: Vec<_> = objects.iter().map(|t| g.count_on(*t, &CounterKind::P1P1)).collect();
        if self.keyword == Some(TriggerType::Mentored) {
            let source = g.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
            for card in objects
                .iter()
                .filter_map(|t| if let Target::Card(o) = t { Some(g.snap(o.id)) } else { None })
                .collect::<Vec<_>>()
            {
                let cause = Cause::default().with(Key::Card, [Thing::Card(card)]);
                g.happen_watched(TriggerType::Mentored, cause.with(Key::Source, [Thing::Card(Arc::clone(&source))]));
            }
        }
        self.remember.put(g, io, ctx, puts, by, self.most)?;
        if let Some(mode @ (TriggerType::Trains | TriggerType::Evolved)) = self.keyword {
            for (t, had) in objects.iter().zip(had) {
                if let Target::Card(o) = t
                    && g.count_on(*t, &CounterKind::P1P1) > had
                {
                    let card = g.snap(o.id);
                    g.card_event(mode, card, None);
                }
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        let bad = |k: &CounterKind| matches!(k, CounterKind::M1M1 | CounterKind::Stun);
        matches!(&self.kinds, Kinds::OneOf(k) | Kinds::All(k) if k.iter().any(bad))
    }
}

impl Act for Remove {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj.id;
        if self.optional && !g.ask_yes(io, ctx.you, Question::May("Remove counters".to_owned()), Some(source))? {
            return Ok(());
        }
        let n = self.amount.as_ref().map(|n| g.amount(n, ctx, steps));
        let (mut taken, you) = (0, ctx.you);
        // Java: `CountersRemoveEffect`. If there are too few to choose from, nothing is chosen
        if let To::Choose { from, filter, min, optional: false, .. } = &self.from
            && (g.find(*from, filter, ctx).len() as i32) < g.amount(min, ctx, steps)
        {
            return Ok(());
        }
        for t in g.counter_objects(io, &self.from, ctx, steps, |_| true)? {
            let take = |g: &mut Game, kind: &CounterKind, n: i32| match t {
                Target::Card(o) => g.remove_counters(o.id, kind, n, Some(you)),
                Target::Player(p) => g.remove_player_counters(p, kind, n),
                Target::Ability(_) => Default::default(),
            };
            let has = g.counters_on(t).to_vec();
            match &self.kind {
                Which::All => has.iter().for_each(|(k, n)| taken += take(g, k, *n)),
                Which::NotThere => {}
                Which::Kind(kind) => {
                    let left = n.map_or(i32::MAX, |n| if self.shared { n - taken } else { n });
                    if self.shared && left < 1 {
                        break;
                    }
                    let mut n = left.min(g.count_on(t, kind));
                    if self.up_to && matches!(t, Target::Card(_)) {
                        n = g.choose_number(io, ctx.you, source, (0..=n).collect())?;
                    }
                    taken += take(g, kind, n);
                }
                Which::Any => {
                    // Java: "All" of any kind is none
                    let mut left = n.unwrap_or(if self.up_to { i32::MAX } else { 0 });
                    let mut has = has;
                    while left > 0 && !has.is_empty() {
                        let kinds: Vec<_> = has.iter().map(|(k, _)| k.clone()).collect();
                        let Some(kind) = g.choose_counter(io, ctx.you, ctx, &kinds)? else { break };
                        let most = has.iter().find(|(k, _)| *k == kind).map_or(0, |(_, n)| left.min(*n));
                        // Rule 122.1 and the card text: a counter is removed once. Java's `tgtCounters.remove(chosenType)`
                        // only takes one of the kind away from what can be chosen, so that the kind can be chosen again
                        // and whatever is chosen then counts as removed, although there were no more of them
                        let of_kind = has.iter().find(|(k, _)| *k == kind).map_or(0, |(_, n)| *n);
                        has.retain(|(k, _)| *k != kind);
                        let others: i32 = has.iter().map(|(_, n)| n).sum();
                        let least = if self.up_to { 0 } else { (most - others).max(1) };
                        // Java counts the rest of the kind as other counters that can still be chosen
                        let javas_least = if self.up_to { 0 } else { (most - others - (of_kind - 1)).max(1) };
                        if of_kind >= 2 && javas_least != least {
                            g.java_mistake("a kind of counter that was chosen is offered again and counts again");
                        }
                        let n = g.choose_number(io, ctx.you, source, (least..=most).collect())?;
                        if n == 0 && self.up_to {
                            break;
                        }
                        take(g, &kind, n);
                        taken += n;
                        left -= n;
                        // Java asks again for the kind (and for how many) and counts what is said as removed
                        if of_kind >= 2 && left > 0 {
                            g.java_mistake("a kind of counter that was chosen is offered again and counts again");
                        }
                    }
                }
            }
        }
        match self.remember {
            Some(true) if taken > 0 => g.chosen_mut(ctx).numbers.push(taken),
            // Java remembers a pair for each, which counts but is no number
            Some(false) => g.chosen_mut(ctx).numbers.extend((0..taken).map(|_| 0)),
            _ => {}
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        !matches!(&self.kind, Which::Kind(CounterKind::M1M1 | CounterKind::Stun))
    }
}

impl Act for RemoveAll {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = self.amount.as_ref().map(|n| g.amount(n, ctx, steps));
        for id in g.find_of(self.from, &self.whose, &self.filter, ctx, steps) {
            for (kind, has) in g.card(id).counters.clone() {
                if self.kind.as_ref().is_none_or(|k| *k == kind) {
                    g.remove_counters(id, &kind, n.unwrap_or(has), Some(ctx.you));
                }
            }
        }
        Ok(())
    }
}

impl Act for Move {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut sources = g.defined_cards(&self.from, ctx, steps);
        if super::change_zone::lost_itself(g, ctx, &self.from) {
            // Java still has the card that the ability is of, with the counters that it had
            sources = vec![ctx.source.obj];
        }
        if self.several {
            // Java only goes on with one card to put them on
            let Some(&to) = g.defined_cards(&self.to, ctx, steps).first() else { return Ok(()) };
            if !g.is_current(to) {
                return Ok(());
            }
            sources.retain(|o| match &self.kind {
                Which::Kind(k) => g.count_on(Target::Card(*o), k) > 0,
                _ => !g.card(o.id).counters.is_empty(),
            });
            if matches!(self.amount, MoveAmount::Any { .. }) {
                let open: Vec<_> = sources.iter().map(|o| Target::Card(*o)).collect();
                let chosen = g.choose_objects(io, ctx.you, ctx.source.obj.id, &open, (0, open.len()))?;
                sources.retain(|o| chosen.contains(&Target::Card(*o)));
            }
        } else {
            sources.truncate(1);
        }
        let mut puts: Puts = Vec::new();
        for from in sources {
            self.take(g, io, ctx, steps, from, &mut puts)?;
        }
        // what comes from several goes on as one lot of each kind
        let mut lots: Puts = Vec::new();
        for (t, k, n) in puts {
            match lots.iter_mut().find(|(t2, k2, _)| *t2 == t && *k2 == k) {
                Some(lot) if self.several => lot.2 += n,
                _ => lots.push((t, k, n)),
            }
        }
        self.remember.put(g, io, ctx, lots, ctx.you, None)?;
        Ok(())
    }
}

impl Move {
    /// Takes counters off one card and notes where they go.
    fn take(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &mut Ctx,
        steps: &[Step],
        from: Obj,
        puts: &mut Puts,
    ) -> Result<(), Stop> {
        for to in g.defined_cards(&self.to, ctx, steps).into_iter().filter(|o| *o != from) {
            // of what is gone, those that it had
            let has = g.known(from).map_or_else(Vec::new, |s| s.counters.clone());
            let kinds = match &self.kind {
                Which::Kind(k) => vec![k.clone()],
                Which::All => has.iter().map(|(k, _)| k.clone()).collect(),
                Which::NotThere => {
                    let there = |k: &CounterKind| g.count_on(Target::Card(to), k) > 0;
                    has.iter().map(|(k, _)| k.clone()).filter(|k| !there(k)).collect()
                }
                Which::Any => {
                    let kinds: Vec<_> = has.iter().map(|(k, _)| k.clone()).collect();
                    if matches!(self.amount, MoveAmount::Any { .. }) && kinds.len() > 1 {
                        // Java goes on until every kind had its turn
                        let mut order = Vec::new();
                        let mut left = kinds;
                        while !left.is_empty() {
                            let Some(k) = g.choose_counter(io, ctx.you, ctx, &left)? else { break };
                            left.retain(|l| *l != k);
                            order.push(k);
                        }
                        order
                    } else {
                        g.choose_counter(io, ctx.you, ctx, &kinds)?.into_iter().collect()
                    }
                }
            };
            for kind in kinds {
                let most = has.iter().find(|(k, _)| *k == kind).map_or(0, |(_, n)| *n);
                if most <= 0 {
                    continue;
                }
                let n = match &self.amount {
                    MoveAmount::All => most,
                    MoveAmount::Any { at_least_one } => {
                        let least = i32::from(*at_least_one && puts.is_empty());
                        g.choose_number(io, ctx.you, ctx.source.obj.id, (least..=most).collect())?
                    }
                    MoveAmount::Fixed(n) => g.amount(n, ctx, steps).min(most),
                };
                if g.is_current(from) {
                    g.remove_counters(from.id, &kind, n, Some(ctx.you));
                } else if let Some(last) = g.card_mut(from.id).last.as_mut().filter(|s| s.obj == from) {
                    // it can still give away what it had, but only once
                    let there = &mut Arc::make_mut(last).counters;
                    there.iter_mut().filter(|(k, _)| *k == kind).for_each(|(_, have)| *have -= n);
                    there.retain(|(_, have)| *have > 0);
                }
                puts.push((Target::Card(to), kind, n));
            }
        }
        Ok(())
    }
}

impl Act for Spread {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(&from) = g.defined_cards(&self.from, ctx, steps).first() else { return Ok(()) };
        let source = ctx.source.obj.id;
        let left = |g: &Game| if g.is_current(from) { g.count_on(Target::Card(from), &self.kind) } else { 0 };
        if left(g) <= 0 {
            return Ok(());
        }
        let open: Vec<_> =
            g.find(Zone::Battlefield, &self.to, ctx).into_iter().map(|id| Target::Card(g.obj(id))).collect();
        let to = g.choose_objects(io, ctx.you, source, &open, (0, open.len()))?;
        let mut puts = Puts::new();
        for t in to.into_iter().filter(|t| *t != Target::Card(from)) {
            if g.can_have_counters(t, &self.kind) {
                let n = g.choose_number(io, ctx.you, source, (0..=left(g)).collect())?;
                g.remove_counters(from.id, &self.kind, n, Some(ctx.you));
                puts.push((t, self.kind.clone(), n));
            }
        }
        g.put_counters(io, puts, ctx.you)
    }
}

impl Act for PutAll {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let by = match &self.by {
            None => None,
            Some(d) => match g.defined_players(d, ctx, steps).first() {
                Some(p) => Some(*p),
                None => return Ok(()),
            },
        };
        let mut puts: Vec<(PlayerId, (Target, CounterKind, i32))> = Vec::new();
        for (i, (filter, kind, n)) in self.parts.iter().enumerate() {
            let n = g.amount(n, ctx, steps);
            if n <= 0 {
                if i == 0 {
                    return Ok(());
                }
                continue;
            }
            for id in g.find_of(self.from, &self.whose, filter, ctx, steps) {
                let placer = if self.by_owner { Some(g.card(id).owner) } else { by };
                let placer = placer.unwrap_or(g.card(id).controller);
                let mut n = n;
                if let (0, Some((amount, index))) = (i, &self.by_map) {
                    // Java: no card at that place for the player, no counters; the player has to have chosen
                    let chosen = g.chosen(ctx).by_player.iter().find(|(q, _)| *q == placer);
                    let Some(chosen) = chosen.and_then(|(_, cards)| cards.get(*index)).copied() else { continue };
                    n = g.amount(amount, &Ctx { source: g.snap(chosen.id), ..ctx.clone() }, steps);
                }
                puts.push((placer, (Target::Card(g.obj(id)), kind.clone(), n)));
            }
        }
        for p in g.in_turn_order(g.alive(), None) {
            let own: Puts = puts.iter().filter(|(by, _)| *by == p).map(|(_, put)| put.clone()).collect();
            if !own.is_empty() {
                self.remember.put(g, io, ctx, own, p, None)?;
            }
        }
        Ok(())
    }
}

impl Act for Either {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.amount, ctx, steps);
        let Some(&p) = g.defined_players(&self.by, ctx, steps).first() else { return Ok(()) };
        if n <= 0 {
            return Ok(());
        }
        let source = Some(ctx.source.obj.id);
        let mut puts: Puts = Vec::new();
        for t in g.with_counters(&self.what, ctx, steps) {
            let Target::Card(o) = t else { continue };
            if self.optional && !g.ask_yes(io, p, Question::May("Change its counters".to_owned()), source)? {
                continue;
            }
            let has: Vec<_> = g.card(o.id).counters.iter().map(|(k, _)| k.clone()).collect();
            if has.is_empty() {
                puts.extend(self.kind.clone().filter(|_| !self.each).map(|k| (t, k, n)));
                continue;
            }
            let turns: Vec<Option<CounterKind>> =
                if self.each { has.into_iter().map(Some).collect() } else { vec![self.kind.clone()] };
            for kind in turns {
                let open = match kind {
                    Some(k) => vec![k],
                    None => g.card(o.id).counters.iter().map(|(k, _)| k.clone()).collect(),
                };
                let Some(chosen) = g.choose_counter(io, p, ctx, &open)? else { continue };
                let put = if let Some(c) = &self.remove {
                    !g.all_hold_in(std::slice::from_ref(c), ctx, steps)
                } else {
                    let choices = vec![Choice::Text("put".to_owned()), Choice::Text("remove".to_owned())];
                    g.ask(io, p, Question::Choose(Wanted::Either), source, choices, 1, 1)? == [0]
                };
                if put {
                    puts.push((t, chosen, n));
                } else {
                    g.remove_counters(o.id, &chosen, n, Some(p));
                    if self.remember {
                        g.remember(ctx, [t]);
                    }
                }
            }
        }
        g.put_counters(io, puts, p)?;
        Ok(())
    }
}

impl Act for Multiply {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut puts: Puts = Vec::new();
        for t in g.defined(&self.what, ctx, steps) {
            if matches!(t, Target::Card(o) if !g.is_current(o)) {
                continue;
            }
            let fits = |k: &CounterKind| self.kind.as_ref().is_none_or(|only| only == k);
            let has = g.counters_on(t).iter().filter(|(k, _)| fits(k));
            puts.extend(has.map(|(k, n)| (t, k.clone(), n * (self.times - 1))));
        }
        g.put_counters(io, puts, ctx.you)?;
        Ok(())
    }
}

impl Act for Proliferate {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let times = g.amount(&self.times, ctx, steps);
        let you = Target::Player(ctx.you);
        let times = if times > 0 { g.does(io, you, Doing::Proliferate, times)?.unwrap_or(0) } else { 0 };
        for _ in 0..times {
            let players = g.player_ids().filter(|p| !g.player(*p).lost).map(Target::Player);
            let cards = g.battlefield.iter().map(|id| Target::Card(g.obj(*id)));
            let open: Vec<_> = players.chain(cards).filter(|t| !g.counters_on(*t).is_empty()).collect();
            let chosen = g.choose_objects(io, ctx.you, ctx.source.obj.id, &open, (0, open.len()))?;
            let puts = chosen.iter().flat_map(|t| g.counters_on(*t).iter().map(|(k, _)| (*t, k.clone(), 1)));
            let total = |g: &Game, t: Target| g.counters_on(t).iter().map(|(_, n)| n).sum::<i32>();
            let before: Vec<_> = chosen.iter().map(|t| (*t, total(g, *t))).collect();
            g.put_counters(io, puts.collect(), ctx.you)?;
            if self.remember {
                let more: Vec<_> = before.into_iter().filter(|(t, n)| total(g, *t) > *n).map(|(t, _)| t).collect();
                g.remember(ctx, more);
            }
            g.player_event(TriggerType::Proliferate, ctx.you, 0, None);
        }
        Ok(())
    }
}
