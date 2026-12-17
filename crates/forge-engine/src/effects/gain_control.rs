//! Taking control of permanents.

use std::sync::Arc;

use forge_cards::ApiType;

use super::pump::On;
use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::lasting::Until;
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{AbilityChange, Amount, Cmp, Defined, Duration, Filter, Op, Zone};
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
    /// This is no longer attached to the permanent.
    unattached: Option<Defined>,
    at: Option<Duration>,
    /// Something about the permanent itself, compared with something about the source.
    when: Option<(Amount, Cmp, Amount)>,
}

/// Several players get control of several permanents. Java: `ControlGainVariantEffect`.
#[derive(Debug)]
struct Shuffle {
    these: Filter,
    how: Deal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Deal {
    /// Everybody gets what they own.
    Owners,
    /// Each gets one that the player to their right has. One player chooses them all.
    OneFromRight,
    /// Each gets everything that the next player in the chosen direction has.
    AllFromNext,
    /// Each chooses one that the next player in the chosen direction has.
    OneFromNext,
    Random,
}

/// Java: `ControlGainEffect`.
pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api == ApiType::GainControlVariant {
        let how = match r.need("ChangeController")? {
            "CardOwner" => Deal::Owners,
            "ChooseFromPlayerToTheirRight" => Deal::OneFromRight,
            "NextPlayerInChosenDirection" => Deal::AllFromNext,
            "ChooseNextPlayerInChosenDirection" => Deal::OneFromNext,
            "Random" => Deal::Random,
            how => return Err(r.bad("ChangeController", how)),
        };
        return Ok(Some(Op::Act(Arc::new(Shuffle { these: l.filter(r.need("AllValid")?)?, how }))));
    }
    if api == ApiType::ExchangeControlVariant {
        aim.mark();
        if r.get("Zone").is_some_and(|z| z != "Battlefield") {
            return Err("value ExchangeControlVariant Zone".to_owned());
        }
        let of = l.filter_by_type(r.get("Type").unwrap_or("Card"))?;
        return Ok(Some(Op::Act(Arc::new(Swap { of }))));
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
            "UntilSourceUnattached" => {
                lose.unattached = Some(l.defined("TriggeredSource")?);
                continue;
            }
            "EOT" => Duration::EndOfTurn,
            "EndOfCombat" => Duration::EndOfCombat,
            "UntilTheEndOfYourNextTurn" => Duration::EndOfYourNextTurn,
            "StaticCommandCheck" => {
                let (cmp, to) = l.compare(r.need("StaticCommandSVarCompare")?)?;
                lose.when = Some((l.amount(r.need("StaticCommandCheckSVar")?)?, cmp, to));
                continue;
            }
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

/// Two players get control of as many of each other's permanents, which one player chooses. Java:
/// `ControlExchangeVariantEffect`.
#[derive(Debug)]
struct Swap {
    of: Filter,
}

impl Act for Swap {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        // Java: `SpellAbilityEffect.sortAPNAP`
        let [one, two] = g.in_turn_order(g.defined_players(&Defined::Targets, ctx, steps), None)[..] else {
            return Ok(());
        };
        let all = g.find(Zone::Battlefield, &self.of, ctx);
        let of = |g: &Game, p| all.iter().copied().filter(|id| g.card(*id).controller == p).collect::<Vec<_>>();
        let (first, second) = (of(g, one), of(g, two));
        let most = first.len().min(second.len());
        let question = |p| Question::Find(format!("what {} gives away", g.player(p).name));
        let choices = |ids: Vec<_>| ids.into_iter().map(Choice::Card).collect::<Vec<_>>();
        let source = Some(ctx.source.obj.id);
        let first = g.ask_cards(io, ctx.you, question(one), source, choices(first), 0, most)?;
        let n = first.len();
        // as many or none, and then the first player gets nothing back
        let mut given = g.ask_cards(io, ctx.you, question(two), source, choices(second.clone()), 0, n)?;
        if !given.is_empty() {
            let more: Vec<_> = second.into_iter().filter(|id| !given.contains(id)).collect();
            given.extend(more.into_iter().take(n - given.len()));
        }
        let second = given;
        // all or nothing
        let able = |ids: &[crate::state::CardId], p| ids.iter().all(|id| g.can_be_controlled(*id, p));
        if !able(&first, two) || !able(&second, one) {
            return Ok(());
        }
        let time = g.tick();
        for (ids, to) in [(first, two), (second, one)] {
            for id in ids {
                g.alter_at(time, vec![g.obj(id)], vec![What::Control(to)], Vec::new());
            }
        }
        Ok(())
    }
}

impl Act for Shuffle {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        // they are the source's controller's, whoever uses the ability
        let you = g.known(ctx.source.obj).map_or(ctx.you, |s| s.controller);
        let these = g.find(Zone::Battlefield, &self.these, &Ctx { you, ..ctx.clone() });
        // `ControlGainVariantEffect` rotates the list of players itself, so that this stays
        g.first_seat = ctx.you;
        // Java goes through the cards player by player
        let mut these = these;
        these.sort_by_key(|id| g.place_of(g.card(*id).controller));
        let left = g.chosen(ctx).left;
        let players = g.in_turn_order(g.alive(), Some(ctx.you));
        let source = Some(ctx.source.obj.id);
        let mut gains = Vec::new();
        for p in players.iter().copied() {
            let from = match (self.how, left) {
                (Deal::OneFromRight, _) => Some(g.next_to(p, false)),
                (Deal::AllFromNext | Deal::OneFromNext, Some(left)) => Some(g.next_to(p, left)),
                _ => None,
            };
            let theirs = || these.iter().copied().filter(|id| Some(g.card(*id).controller) == from);
            match self.how {
                Deal::Owners => gains.extend(these.iter().filter(|id| g.card(**id).owner == p).map(|id| (*id, p))),
                Deal::AllFromNext => gains.extend(theirs().map(|id| (id, p))),
                Deal::OneFromRight | Deal::OneFromNext => {
                    let open: Vec<_> = theirs().map(Choice::Card).collect();
                    let chooser = if self.how == Deal::OneFromRight { ctx.you } else { p };
                    let question = Question::Find(format!("a permanent for {}", g.player(p).name));
                    let min = open.len().min(1);
                    let found = g.ask_cards(io, chooser, question, source, open, min, 1)?;
                    gains.extend(found.into_iter().map(|id| (id, p)));
                }
                Deal::Random => {}
            }
        }
        if self.how == Deal::Random {
            for id in these {
                gains.extend(g.random_one("ControlGainVariantEffect", &players).map(|p| (id, p)));
            }
        }
        let time = g.tick();
        gains.retain(|(id, p)| g.can_be_controlled(*id, *p));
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
            if !g.on_battlefield(o) || !g.can_be_controlled(o.id, who) {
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
            for by in self.lose.unattached.iter().flat_map(|d| g.defined_cards(d, ctx, steps)) {
                until.extend([Until::Leaves(by), Until::PhasesOut(by), Until::Unattached(by, o.id)]);
            }
            until.extend(self.lose.at.and_then(|at| g.until(at, ctx)).unwrap_or_default());
            let time = g.tick();
            g.alter_at(time, vec![o], vec![What::Control(who)], until);
            if let Some((value, cmp, to)) = &self.lose.when {
                let (value, cmp, to) = (value.clone(), *cmp, to.clone());
                g.watches.push(crate::layers::Watch { source, card: o, time, value, cmp, to });
            }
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
