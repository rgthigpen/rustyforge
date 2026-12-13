//! Effects that only a few cards have.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question, Wanted};
use crate::events::Arrival;
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader, zone};
use crate::rules::{Amount, CounterKind, Defined, Duration, Effect, Filter, Op, Zone};
use crate::state::{CardId, Cause, Ctx, Game, PlayerId, Reign, Step, Target};
use crate::turn::Stop;

/// Java: `BalanceEffect`.
#[derive(Debug)]
struct Balance {
    zone: Zone,
    valid: Filter,
}

/// Java: `PowerExchangeEffect`.
#[derive(Debug)]
struct ExchangePower {
    base: bool,
    duration: Duration,
}

/// Java: `BlightEffect`.
#[derive(Debug)]
struct Blight {
    who: Defined,
    amount: Amount,
}

/// Java: `TimeTravelEffect`.
#[derive(Debug)]
struct TimeTravel(Amount);

/// Java: `BecomesBlockedEffect`.
#[derive(Debug)]
struct BecomesBlocked(Defined);

/// Java: `ChangeCombatantsEffect`.
#[derive(Debug)]
struct ChangeAttack {
    what: Defined,
    /// Whom they can attack now, if not just anyone.
    whom: Option<Defined>,
    optional: bool,
}

/// Java: `ControlPlayerEffect`.
#[derive(Debug)]
struct Reigns {
    who: Defined,
    by: Defined,
    combat: bool,
}

/// Java: `ControlSpellEffect`.
#[derive(Debug)]
struct TakeSpell {
    what: Defined,
    who: Defined,
    /// The player gets the source for it.
    exchange: bool,
    remember: bool,
}

/// Java: `AirbendEffect`.
#[derive(Debug)]
struct Airbend {
    what: Defined,
    /// Lets the owner of a remembered card cast it.
    allow: Arc<Effect>,
}

/// Java: `TapAllEffect` with `RememberTapped$`.
#[derive(Debug)]
struct UntapAndRemember {
    whose: Option<Defined>,
    filter: Filter,
    remember: bool,
}

#[derive(Debug)]
struct TapAndRemember {
    whose: Option<Defined>,
    filter: Filter,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let op: Arc<dyn Act> = match api {
        ApiType::Balance => Arc::new(Balance {
            zone: zone(r.get("Zone").unwrap_or("Battlefield"))?,
            valid: l.filter(r.get("Valid").unwrap_or("Card"))?,
        }),
        ApiType::Blight => {
            Arc::new(Blight { who: aim.targets_first("You")?, amount: l.amount(r.get("Num").unwrap_or("1"))? })
        }
        ApiType::TimeTravel => Arc::new(TimeTravel(l.amount(r.get("Amount").unwrap_or("1"))?)),
        ApiType::ExchangePower => {
            aim.mark();
            // Java always takes the targets, and the source if there is only one
            r.get("Defined");
            if !aim.targets {
                return Err("param ExchangePower without targets".to_owned());
            }
            let duration = match r.get("Duration") {
                None => Duration::EndOfTurn,
                Some("Permanent") => Duration::Permanent,
                Some(_) => l.duration(r)?,
            };
            Arc::new(ExchangePower { base: r.get("BasePower").is_some(), duration })
        }
        ApiType::BecomesBlocked => Arc::new(BecomesBlocked(aim.who("Self")?)),
        ApiType::ControlPlayer => Arc::new(Reigns {
            who: aim.targets_first("You")?,
            by: l.defined(r.get("Controller").unwrap_or("You"))?,
            combat: r.flag("Combat")?,
        }),
        ApiType::ControlSpell => Arc::new(TakeSpell {
            what: aim.who("Self")?,
            who: l.defined(r.get("NewController").unwrap_or("You"))?,
            exchange: match r.need("Mode")? {
                "Gain" => false,
                "Exchange" => true,
                m => return Err(r.bad("Mode", m)),
            },
            remember: r.flag("Remember")?,
        }),
        ApiType::ChangeCombatants => {
            // only Forge's AI looks at that
            r.get("AILogic");
            Arc::new(ChangeAttack {
                what: aim.who("Self")?,
                whom: match r.need("Attacking")? {
                    "True" => None,
                    d => Some(l.defined_list(d)?),
                },
                optional: r.flag("Optional")?,
            })
        }
        ApiType::Airbend => {
            r.get("DefinedDesc");
            Arc::new(Airbend {
                what: aim.who("Self")?,
                allow: l.effect_of_lines(
                    "SVar:KwEffect:DB$ Effect | Name$ Airbend | StaticAbilities$ KwPlay | RememberObjects$ Remembered \
                     | ForgetOnMoved$ Exile | EffectOwner$ RememberedOwner | Duration$ Permanent\n\
                     SVar:KwPlay:Mode$ Continuous | MayPlay$ True | MayPlayAltManaCost$ 2 \
                     | Affected$ Card.IsRemembered+nonLand | AffectedZone$ Exile | Description$ You may cast the card.",
                )?,
            })
        }
        ApiType::UntapAll if r.peek("RememberUntapped").is_some() || aim.targets && r.peek("Defined").is_some() => {
            aim.mark();
            Arc::new(UntapAndRemember {
                // Java asks for `Defined$` first here
                whose: r.get("Defined").map(|d| l.defined_with(d, aim.targets)).transpose()?,
                filter: l.filter_by_type(r.get("ValidCards").unwrap_or_default())?,
                remember: r.get("RememberUntapped").is_some(),
            })
        }
        ApiType::TapAll if r.flag("RememberTapped")? => {
            Arc::new(TapAndRemember { whose: aim.whose()?, filter: l.filter_by_type(r.need("ValidCards")?)? })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Act for Balance {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        // Java: `Game.getPlayersInTurnOrder` does not begin with whose turn it is
        let mut players = g.alive();
        players.sort_by_key(|p| p.0);
        let fits = |g: &Game, p: PlayerId| -> Vec<CardId> {
            let cards = g.cards_of_player(p, self.zone).into_iter();
            cards.filter(|id| g.matches(&self.valid, &g.snap(*id), ctx)).collect()
        };
        let cards: Vec<_> = players.iter().map(|p| fits(g, *p)).collect();
        let least = cards.iter().map(Vec::len).min().unwrap_or(0);
        let source = Some(ctx.source.obj.id);
        let mut discarded = Vec::new();
        for (p, own) in players.into_iter().zip(cards) {
            let n = own.len() - least;
            if n == 0 {
                continue;
            }
            if self.zone == Zone::Hand {
                let choices = own.into_iter().map(Choice::Card).collect();
                discarded.extend(g.ask_cards(io, p, Question::Discard, source, choices, n, n)?);
            } else {
                let own: Vec<_> = own.into_iter().filter(|id| !g.cant_sacrifice(*id)).map(Choice::Card).collect();
                let n = n.min(own.len());
                let gone = g.ask_cards(io, p, Question::Sacrifice, source, own, n, n)?;
                g.sacrifice(io, &gone)?;
            }
        }
        if !discarded.is_empty() {
            g.discard(io, &discarded)?;
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Act for Blight {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.amount, ctx, steps);
        let kind = CounterKind::M1M1;
        let mut puts = Vec::new();
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            let able = |id: &CardId| {
                let c = g.snap(*id);
                c.controller == p && c.rules.is(forge_cards::CoreType::Creature) && !g.cant_put_counter(&c, &kind)
            };
            let own: Vec<_> = g.battlefield.iter().copied().filter(able).map(|id| Target::Card(g.obj(id))).collect();
            let one = g.choose_objects(io, p, ctx.source.obj.id, &own, (1, 1))?;
            puts.extend(one.into_iter().map(|t| (p, t)));
        }
        for (p, t) in puts {
            g.put_counters(io, vec![(t, kind.clone(), n)], p)?;
        }
        Ok(())
    }
}

impl Act for TimeTravel {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let kind = CounterKind::Named("TIME".into());
        for _ in 0..g.amount(&self.0, ctx, steps) {
            let suspended = g.cards_of_player(ctx.you, Zone::Exile).into_iter().filter(|id| g.is_suspended(*id));
            let here = g.battlefield.iter().copied();
            let here = here.filter(|id| g.card(*id).controller == ctx.you && g.snap(*id).counters(&kind) > 0);
            let all: Vec<_> = suspended.chain(here).map(|id| Target::Card(g.obj(id))).collect();
            let source = ctx.source.obj.id;
            let chosen = g.choose_objects(io, ctx.you, source, &all, (0, all.len()))?;
            let mut puts = Vec::new();
            for t in chosen {
                let Target::Card(o) = t else { continue };
                let choices = ["add", "remove"].map(|t| Choice::Text(t.to_owned())).to_vec();
                let question = Question::Choose(Wanted::Either);
                if g.ask(io, ctx.you, question, Some(source), choices, 1, 1)? == [0] {
                    puts.push((t, kind.clone(), 1));
                } else {
                    g.remove_counters(o.id, &kind, 1, Some(ctx.you));
                }
            }
            g.put_counters(io, puts, ctx.you)?;
        }
        Ok(())
    }
}

impl Act for ExchangePower {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let targets = g.defined_cards(&Defined::Targets, ctx, steps);
        let (a, b) = match targets[..] {
            [] => return Ok(()),
            [only] => (ctx.source.obj, only),
            [a, b, ..] => (a, b),
        };
        if !g.on_battlefield(a) || !g.on_battlefield(b) {
            return Ok(());
        }
        let power = |g: &Game, o: crate::state::Obj| {
            let now = &g.card(o.id).now;
            if self.base { now.own_size.0 } else { now.power }
        };
        let (of_a, of_b) = (power(g, a), power(g, b));
        let Some(until) = g.until(self.duration, ctx) else { return Ok(()) };
        let time = g.tick();
        g.alter_at(time, vec![a], vec![What::SetSize(Some(of_b), None)], until.clone());
        g.alter_at(time, vec![b], vec![What::SetSize(Some(of_a), None)], until);
        Ok(())
    }
}

impl Act for BecomesBlocked {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.0, ctx, steps) {
            let Some(combat) = &mut g.combat else { return Ok(()) };
            let Some(a) = combat.attacks.iter_mut().find(|a| a.attacker == o) else { continue };
            let defender = a.defender;
            if !std::mem::replace(&mut a.blocked, true) {
                g.blocked_event(o.id, defender, &[]);
            }
        }
        Ok(())
    }
}

impl Act for ChangeAttack {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.what, ctx, steps) {
            let question = Question::May(format!("change whom {} attacks", g.name(o.id)));
            if self.optional && !g.ask_yes(io, ctx.you, question, Some(o.id))? {
                continue;
            }
            if !g.on_battlefield(o) {
                continue;
            }
            let (rules, controller) = (Arc::clone(&g.card(o.id).rules), g.card(o.id).controller);
            let whom = self.whom.as_ref().map(|d| g.defined(d, ctx, steps));
            let Some(whom) = g.attack_on_arrival(io, ctx, &rules, controller, whom)? else { continue };
            let Some(combat) = &mut g.combat else { return Ok(()) };
            if combat.attacks.iter().any(|a| a.attacker == o && a.defender == whom) {
                continue;
            }
            combat.attacks.retain(|a| a.attacker != o);
            combat.attacks.iter_mut().for_each(|a| a.blockers.retain(|b| *b != o));
            g.add_attacker(o.id, whom);
            // what already triggered because it attacks is about the new player
            let defender = g.defending_player(whom);
            let attacks = |c: &Cause| c.card.as_ref().is_some_and(|s| s.obj == o) && c.defender.is_some();
            for item in g.stack.iter_mut().filter(|i| i.trigger.is_some() && i.ctx.source.obj == o) {
                if let Some(cause) = item.ctx.cause.as_mut().filter(|c| attacks(c)) {
                    Arc::make_mut(cause).defender = defender;
                }
            }
        }
        Ok(())
    }
}

impl Act for Reigns {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(&by) = g.defined_players(&self.by, ctx, steps).first() else { return Ok(()) };
        for p in g.defined_players(&self.who, ctx, steps) {
            g.player_mut(p).reigns.push(Reign { by, combat: self.combat, begun: false });
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Act for TakeSpell {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let who = g.defined_players(&self.who, ctx, steps).first().copied().unwrap_or(ctx.you);
        for o in g.defined_cards(&self.what, ctx, steps) {
            let Some(item) = g.stack.iter().position(|s| s.spell == Some(o.id)) else { continue };
            let (mut who, source) = (who, ctx.source.obj);
            if self.exchange {
                let before = g.stack[item].ctx.you;
                if !g.on_battlefield(source) || g.player(before).lost {
                    continue;
                }
                if self.remember {
                    g.remember(ctx, [Target::Card(source)]);
                }
                who = g.card(source.id).controller;
                let time = g.tick();
                g.alter_at(time, vec![source], vec![What::Control(before)], Vec::new());
                g.refresh();
            }
            if self.remember {
                g.remember(ctx, [Target::Card(o)]);
            }
            g.say(|g| format!("{} gets control of {}", g.player(who).name, g.name(o.id)));
            g.stack[item].ctx.you = who;
            let card = g.card_mut(o.id);
            (card.controller, card.own_controller, card.side) = (who, who, who);
        }
        Ok(())
    }
}

impl Act for Airbend {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        // all of them leave together, although each gets its own effect in between
        g.holding_moves += 1;
        let done = self.airbend(g, io, ctx, steps);
        g.holding_moves -= 1;
        done
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Airbend {
    fn airbend(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.what, ctx, steps) {
            let how = Arrival { exiled_with: g.exiling(ctx, Zone::Exile), ..Arrival::default() };
            g.stack.retain(|s| s.spell != Some(o.id));
            let cards: Vec<_> = std::iter::once(o).chain(g.other_parts(o)).map(|o| o.id).collect();
            g.move_cards_with(io, &[o.id], Zone::Exile, &how)?;
            let exiled = cards.into_iter().filter(|id| g.card(*id).zone == Zone::Exile && !g.card(*id).token);
            let exiled: Vec<_> = exiled.map(|id| Target::Card(g.obj(id))).collect();
            if exiled.is_empty() {
                continue;
            }
            // the effect remembers them, and what the source remembers is none of its business
            let before = g.memory(ctx);
            g.change_memory(ctx, |remembered, _| remembered.clone_from(&exiled));
            g.run_nested(io, &self.allow, ctx, steps)?;
            g.change_memory(ctx, |remembered, _| remembered.clone_from(&before));
        }
        Ok(())
    }
}

impl Act for UntapAndRemember {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for id in g.find_of(Zone::Battlefield, &self.whose, &self.filter, ctx, steps) {
            let tapped = g.card(id).tapped;
            g.untap(id, None);
            if self.remember && tapped && !g.card(id).tapped {
                g.remember(ctx, [Target::Card(g.obj(id))]);
            }
        }
        Ok(())
    }
}

impl Act for TapAndRemember {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        g.forget_all(ctx);
        let mut cards = g.find_of(Zone::Battlefield, &self.whose, &self.filter, ctx, steps);
        // those that were tapped before as well
        let all: Vec<_> = cards.iter().map(|id| Target::Card(g.obj(*id))).collect();
        g.remember(ctx, all);
        cards.retain(|id| g.tap_by(*id, Some(ctx.you)));
        g.tapped_together(&cards);
        Ok(())
    }
}
