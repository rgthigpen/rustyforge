//! Damage from something other than the source, or from several things at once.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question, Wanted};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Defined, Filter, Kw, Op, Zone};
use crate::state::{Ctx, Game, Snap, Step, Target};
use crate::turn::Stop;

/// Java: `DamageDealEffect` and `DamageAllEffect`, for what the plain ones do not know.
#[derive(Debug)]
struct Deal {
    /// What deals the damage.
    from: Defined,
    to: To,
    amount: Amount,
    optional: Option<Defined>,
    hold: bool,
    remember: bool,
    /// The name the damage beyond what was needed is stored under, and whose counts.
    excess: Option<(String, Option<Filter>)>,
    /// Who gets that damage instead, if the source is like this.
    redirect: Option<(Defined, Option<Filter>)>,
    /// The numbers that were dealt, and what was too much and went elsewhere, are remembered.
    note: bool,
    note_excess: bool,
    /// Every target gets the same, rounded down.
    evenly: bool,
    /// `to` is about each card that deals damage.
    relative: bool,
    /// The damage cannot be dealt to something else instead.
    stays: bool,
    /// Who divides it among the cards, when it resolves.
    divider: Option<Defined>,
}

#[derive(Debug)]
enum To {
    /// `true` if the targets share it.
    Defined(Defined, bool),
    Choose {
        cards: Option<Filter>,
        players: Option<Defined>,
        amount: Amount,
        /// Nobody chooses them, and they are remembered.
        at_random: bool,
    },
    All {
        whose: Option<Defined>,
        cards: Option<Filter>,
        players: Option<Defined>,
    },
}

/// Java: `DamageEachEffect`.
#[derive(Debug)]
struct Each {
    from: Dealers,
    to: Option<Defined>,
    /// Each of these deals damage to the others instead.
    mutual: Option<Defined>,
    amount: Amount,
}

#[derive(Debug)]
enum Dealers {
    Defined(Defined),
    Matching(Filter),
}

const MORE: &[&str] = &[
    "DamageSource",
    "DamageMap",
    "CardChoices",
    "PlayerChoices",
    "OptionalDecider",
    "RememberDamaged",
    "ExcessSVar",
    "ExcessDamage",
    "RememberAmount",
    "DivideEvenly",
    "RelativeTarget",
    "NoRedirection",
    "DividerOnResolution",
];

/// `ExcessSVar$`
pub(super) fn excess(l: Lower<'_>, r: &Reader<'_>) -> Lowered<Option<(String, Option<Filter>)>> {
    let Some(name) = r.get("ExcessSVar") else { return Ok(None) };
    let only = r.get("ExcessSVarCondition").map(|f| l.filter(f)).transpose()?;
    Ok(Some((name.to_owned(), only)))
}

impl Game {
    /// How much more damage than needed was dealt just now. Java: `CardDamageTable.triggerExcessDamage`.
    pub(super) fn excess_of(&self, only: Option<&Filter>, ctx: &Ctx) -> i32 {
        let fits = |o: crate::state::Obj| only.is_none_or(|f| self.known(o).is_some_and(|s| self.matches(f, &s, ctx)));
        self.last_excess.iter().filter(|(o, n)| *n > 0 && fits(*o)).map(|(_, n)| n).sum()
    }
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let with = |key: &str| r.get(key).map(|d| l.defined_with(d, aim.targets)).transpose();
    let op: Arc<dyn Act> = match api {
        ApiType::DealDamage | ApiType::DamageAll if MORE.iter().any(|key| r.peek(key).is_some()) => {
            let cards = r.get("CardChoices").map(|f| l.filter(f)).transpose()?;
            let players = with("PlayerChoices")?;
            let to = if api == ApiType::DamageAll {
                To::All {
                    whose: aim.whose()?,
                    cards: r.get("ValidCards").map(|f| l.filter(f)).transpose()?,
                    players: with("ValidPlayers")?,
                }
            } else if cards.is_some() || players.is_some() {
                To::Choose {
                    cards,
                    players,
                    amount: l.amount(r.get("ChoiceAmount").unwrap_or("1"))?,
                    at_random: r.get("Random").is_some(),
                }
            } else {
                // Java: `getTargetEntities`, which only looks at `Defined$` if there are no targets
                To::Defined(aim.targets_first("Self")?, r.get("DividedAsYouChoose").is_some())
            };
            let hold = r.get("DamageMap").is_some();
            let remember = r.get("RememberDamaged").is_some();
            let note = r.flag("RememberAmount")?;
            if hold && (remember || note) {
                return Err("param DealDamage RememberDamaged with DamageMap".to_owned());
            }
            let evenly = match r.get("DivideEvenly") {
                None => false,
                Some("RoundedDown") => true,
                Some(how) => return Err(r.bad("DivideEvenly", how)),
            };
            let relative = r.flag("RelativeTarget")?;
            if relative && aim.targets {
                return Err("param DealDamage RelativeTarget with targets".to_owned());
            }
            let condition = |key: &str| r.get(key).map(|f| l.filter(f)).transpose();
            let excess = excess(l, r)?;
            let redirect = match with("ExcessDamage")? {
                Some(d) => Some((d, condition("ExcessDamageCondition")?)),
                None => None,
            };
            if hold && excess.is_some() {
                return Err("param DealDamage ExcessSVar with DamageMap".to_owned());
            }
            Arc::new(Deal {
                from: with("DamageSource")?.unwrap_or(Defined::Source),
                to,
                amount: l.amount(r.need("NumDmg")?)?,
                optional: with("OptionalDecider")?,
                hold,
                remember,
                excess,
                redirect,
                note,
                note_excess: r.flag("RememberRedirectedExcess")?,
                evenly,
                relative,
                stays: r.flag("NoRedirection")?,
                divider: with("DividerOnResolution")?,
            })
        }
        ApiType::EachDamage => {
            let mutual = with("ToEachOther")?;
            let from = match r.get("DefinedDamagers") {
                Some(d) => Dealers::Defined(l.defined_with(d, aim.targets)?),
                None if mutual.is_some() => Dealers::Defined(Defined::All(Vec::new())),
                None => Dealers::Matching(l.filter(r.need("ValidCards")?)?),
            };
            let itself = r.get("EachToItself").is_some();
            if itself || mutual.is_some() {
                aim.mark();
            }
            Arc::new(Each {
                from,
                to: if itself || mutual.is_some() { None } else { Some(aim.who("Self")?) },
                mutual,
                amount: each_amount(l, r.get("NumDmg").unwrap_or("X"))?,
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

/// The amount is worked out for each creature that deals it, so only what it asks of that one fits.
fn each_amount(l: Lower<'_>, text: &str) -> Lowered<Amount> {
    let amount = l.amount(text)?;
    let own = matches!(&amount, Amount::Fixed(_))
        || matches!(&amount, Amount::Count(c) if matches!(**c,
            crate::rules::Count::SourcePower | crate::rules::Count::SourceToughness));
    if own { Ok(amount) } else { Err(format!("value EachDamage NumDmg$ {text}")) }
}

impl Game {
    fn dealers(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<Arc<Snap>> {
        if *d == Defined::Source {
            return vec![self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source))];
        }
        self.defined(d, ctx, steps)
            .into_iter()
            .filter_map(|t| if let Target::Card(o) = t { self.known(o) } else { None })
            .collect()
    }

    /// Lets replacement effects turn the sources of damage face up before they deal it. True if one did.
    /// Java: `DamageDealEffect`, `ReplacementType.AssignDealDamage`.
    pub(crate) fn about_to_deal(&mut self, io: Io<'_, '_>, dealers: &[Arc<Snap>]) -> Result<bool, Stop> {
        let mut any = false;
        for d in dealers {
            if self.is_current(d.obj) {
                any |= self.about_to(io, d.obj.id, crate::replace::What::AssignDamage)?.is_some();
            }
        }
        Ok(any)
    }
}

impl Act for Deal {
    fn divided(&self) -> Option<&Amount> {
        matches!(self.to, To::Defined(_, true)).then_some(&self.amount)
    }

    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut dealers = g.dealers(&self.from, ctx, steps);
        if dealers.is_empty() {
            return Ok(());
        }
        if g.about_to_deal(io, &dealers)? {
            dealers = g.dealers(&self.from, ctx, steps);
        }
        let n = g.amount(&self.amount, ctx, steps).max(0);
        let source = ctx.source.obj.id;
        let mut shares = None;
        let targets = match &self.to {
            To::Defined(_, true) => {
                let step = &steps[steps.len() - 1];
                shares = Some(step.shares.clone());
                step.targets.clone()
            }
            To::Defined(d, false) => g.defined(d, ctx, steps),
            To::Choose { cards, players, amount, at_random } => {
                let mut open: Vec<Target> = Vec::new();
                if let Some(f) = cards {
                    open.extend(g.find(Zone::Battlefield, f, ctx).into_iter().map(|id| Target::Card(g.obj(id))));
                }
                if let Some(d) = players {
                    // Java: `Game.getPlayersInTurnOrder` does not begin with whose turn it is
                    let mut players = g.defined_players(d, ctx, steps);
                    players.sort_unstable_by_key(|p| p.0);
                    open.extend(players.into_iter().map(Target::Player));
                }
                let n = usize::try_from(g.amount(amount, ctx, steps)).unwrap_or(0);
                if *at_random {
                    let mut chosen = Vec::new();
                    for _ in 0..n.min(open.len()) {
                        let all: Vec<_> = (0..open.len()).collect();
                        chosen.extend(g.random_one("DamageDealEffect", &all).map(|i| open.remove(i)));
                    }
                    g.remember(ctx, chosen.clone());
                    chosen
                } else {
                    g.choose_objects(io, ctx.you, source, &open, (n, n))?
                }
            }
            To::All { whose, cards, players } => {
                let mut all = Vec::new();
                if let Some(f) = cards {
                    let found = g.find_of_any(Zone::Battlefield, whose, f, ctx, steps);
                    all.extend(found.into_iter().map(|id| Target::Card(g.obj(id))));
                }
                if let Some(d) = players {
                    all.extend(g.defined_players(d, ctx, steps).into_iter().map(Target::Player));
                }
                all
            }
        };
        if let Some(decider) = &self.optional
            && let Some(&p) = g.defined_players(decider, ctx, steps).first()
            && !g.ask_yes(io, p, Question::May(format!("Deal {n} damage")), Some(source))?
        {
            return Ok(());
        }
        if let Some(divider) = &self.divider {
            // Java: the first of what deals it divides the damage, and nothing else is done
            let Some(&assigner) = g.defined_players(divider, ctx, steps).first() else { return Ok(()) };
            let cards: Vec<_> =
                targets.iter().filter_map(|t| if let Target::Card(o) = t { Some(*o) } else { None }).collect();
            let hits = g.divide_damage_as(io, &dealers[0], &cards, None, &[], (n, Some(assigner)))?;
            g.deal(io, ctx, hits)?;
            return Ok(());
        }
        if self.hold && ctx.gathered.is_none() {
            ctx.gathered = Some(Vec::new());
        }
        let n = if self.evenly { n / (targets.len().max(1) as i32) } else { n };
        let share = |i: usize| shares.as_ref().and_then(|s| s.get(i)).copied().unwrap_or(n);
        let mut hits: Vec<_> = Vec::new();
        let mut redirected = Vec::new();
        for d in &dealers {
            // what is dealt to can depend on the card that deals it
            let targets = match &self.to {
                To::Defined(to, false) if self.relative => {
                    g.defined(to, &Ctx { source: Arc::clone(d), ..ctx.clone() }, steps)
                }
                _ => targets.clone(),
            };
            for (i, t) in targets.iter().enumerate() {
                let n = share(i);
                let redirect = self.redirect.as_ref().filter(|(_, f)| f.as_ref().is_none_or(|f| g.matches(f, d, ctx)));
                match (t, redirect) {
                    (Target::Card(o), Some((who, _))) if n > 0 && g.on_battlefield(*o) => {
                        let mut takes = g.takes(o.id);
                        if d.now.kws.has(Kw::Deathtouch) && takes > 0 {
                            takes = 1;
                        }
                        hits.push((Arc::clone(d), *t, n.min(takes)));
                        let other = g.defined(who, ctx, steps).first().copied();
                        hits.extend(other.map(|t| (Arc::clone(d), t, n - n.min(takes))));
                        if self.note_excess {
                            redirected.push(n - n.min(takes));
                        }
                    }
                    _ => hits.push((Arc::clone(d), *t, n)),
                }
            }
        }
        g.chosen_mut(ctx).numbers.extend(redirected);
        // nothing can deal it to somebody else instead
        g.no_redirection = self.stays;
        let dealt = g.deal(io, ctx, hits)?;
        g.no_redirection = false;
        if self.note {
            let total = g.last_damage;
            g.chosen_mut(ctx).numbers.push(total);
        }
        if let Some((name, only)) = &self.excess {
            let total = g.excess_of(only.as_ref(), ctx);
            ctx.set(name, total);
        }
        if self.remember {
            // Java only looks at what this card itself dealt
            let own = dealt.into_iter().filter(|(by, _)| *by == source).map(|(_, t)| t);
            g.remember(ctx, own.collect::<Vec<_>>());
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Act for Each {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let dealers = match &self.from {
            Dealers::Defined(d) => g.dealers(d, ctx, steps),
            Dealers::Matching(f) => g.find(Zone::Battlefield, f, ctx).into_iter().map(|id| g.snap(id)).collect(),
        };
        let amount = |g: &Game, d: &Arc<Snap>| g.amount(&self.amount, &g.ctx_of(Arc::clone(d)), &[]).max(0);
        if let Some(d) = &self.mutual {
            let all = g.dealers(d, ctx, steps);
            let mut hits = Vec::new();
            for by in &all {
                let others = all.iter().filter(|o| o.obj != by.obj);
                hits.extend(others.map(|o| (Arc::clone(by), Target::Card(o.obj), amount(g, by))));
            }
            g.deal(io, ctx, hits)?;
            return Ok(());
        }
        let hits: Vec<_> = match &self.to {
            None => dealers.iter().map(|d| (Arc::clone(d), Target::Card(d.obj), amount(g, d))).collect(),
            Some(to) => {
                let targets = g.defined(to, ctx, steps);
                let each = |t: &Target| {
                    let t = *t;
                    dealers.iter().map(|d| (Arc::clone(d), t, amount(g, d))).collect::<Vec<_>>()
                };
                targets.iter().flat_map(each).collect()
            }
        };
        g.deal(io, ctx, hits)?;
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

/// Java: `TapEffect` with a choice or a memory, and `TapOrUntapEffect`.
#[derive(Debug)]
struct Tap {
    what: TapWhat,
    /// The controller decides between tapping and untapping each.
    either: bool,
    remember: bool,
    /// Who taps them, and who decides between the two. Java still asks the controller which ones to tap.
    tapper: Option<Defined>,
}

#[derive(Debug)]
enum TapWhat {
    Defined(Defined),
    Choose { filter: Filter, amount: Amount, any_number: bool },
}

/// Java: `UntapEffect.untapChoose`.
#[derive(Debug)]
struct UntapSome {
    who: Defined,
    filter: Filter,
    amount: Amount,
    exactly: bool,
}

impl Act for UntapSome {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = usize::try_from(g.amount(&self.amount, ctx, steps)).unwrap_or(0);
        for p in g.defined_players(&self.who, ctx, steps) {
            let mut open = g.find(Zone::Battlefield, &self.filter, ctx);
            open.retain(|id| g.can_untap(*id, None));
            let n = n.min(open.len());
            let choices = open.into_iter().map(Choice::Card).collect();
            let (min, source) = (if self.exactly { n } else { 0 }, Some(ctx.source.obj.id));
            for id in g.ask_cards(io, p, Question::UntapSome, source, choices, min, n)? {
                g.untap(id, None);
            }
        }
        Ok(())
    }
}

pub(super) fn lower_tap(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let exactly = r.peek("UntapExactly").is_some();
    if api == ApiType::Untap && (exactly || r.peek("UntapUpTo").is_some()) {
        r.get("UntapExactly").or(r.get("UntapUpTo"));
        if aim.targets {
            aim.mark();
        }
        return Ok(Some(Op::Act(Arc::new(UntapSome {
            who: l.defined_with(r.get("Defined").unwrap_or("You"), aim.targets)?,
            filter: l.filter(r.need("UntapType")?)?,
            amount: l.amount(r.need("Amount")?)?,
            exactly,
        }))));
    }
    let more = ["CardChoices", "RememberTapped", "Tapper"].iter().any(|key| r.peek(key).is_some());
    if api != ApiType::TapOrUntap && !(api == ApiType::Tap && more) {
        return Ok(None);
    }
    let what = match r.get("CardChoices") {
        Some(f) => TapWhat::Choose {
            filter: l.filter(f)?,
            amount: l.amount(r.get("ChoiceAmount").unwrap_or("1"))?,
            any_number: r.get("AnyNumber").is_some(),
        },
        None => TapWhat::Defined(aim.who("Self")?),
    };
    Ok(Some(Op::Act(Arc::new(Tap {
        what,
        either: api == ApiType::TapOrUntap,
        remember: r.get("RememberTapped").is_some(),
        tapper: r.get("Tapper").map(|d| l.defined_with(d, aim.targets)).transpose()?,
    }))))
}

impl Act for Tap {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let what = match &self.what {
            TapWhat::Defined(d) => g.defined_cards(d, ctx, steps),
            TapWhat::Choose { filter, amount, any_number } => {
                let open: Vec<_> =
                    g.find(Zone::Battlefield, filter, ctx).into_iter().map(|id| Target::Card(g.obj(id))).collect();
                let n = usize::try_from(g.amount(amount, ctx, steps)).unwrap_or(0);
                let min = if *any_number { 0 } else { n };
                let chosen = g.choose_objects(io, ctx.you, ctx.source.obj.id, &open, (min, n))?;
                chosen.into_iter().filter_map(|t| if let Target::Card(o) = t { Some(o) } else { None }).collect()
            }
        };
        let tapper = match &self.tapper {
            None => ctx.you,
            Some(d) => g.defined_players(d, ctx, steps).first().copied().unwrap_or(ctx.you),
        };
        let mut tapped = Vec::new();
        for o in what {
            if !g.on_battlefield(o) {
                continue;
            }
            let tap = !self.either || {
                let choices = vec![Choice::Text("tap".to_owned()), Choice::Text("untap".to_owned())];
                g.ask(io, tapper, Question::Choose(Wanted::Either), source, choices, 1, 1)? == [0]
            };
            if !tap {
                g.untap(o.id, None);
            } else {
                if self.remember && !g.card(o.id).tapped {
                    g.remember(ctx, [Target::Card(o)]);
                }
                if g.tap_by(io, o.id, Some(tapper))? {
                    tapped.push(o.id);
                }
            }
        }
        g.tapped_together(&tapped);
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        !self.either
    }
}
