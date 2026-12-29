//! Dice and coins.

use std::sync::Arc;

use rf_cards::ability::Ability;
use rf_cards::{ApiType, TriggerType};

use super::{Act, Io};
use crate::cost::{Bill, Of};
use crate::decide::{CHANGE_DICE, Choice, Question, Wanted};
use crate::log::{Kind, said_rolls};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::planechase::PlanarDie;
use crate::quirks::Quirk;
use crate::replace::{Attempt, Rolling, What};
use crate::rules::{Amount, Defined, Effect, Op};
use crate::state::{CardId, Cause, Ctx, Game, PlayerId, Step, Target};
use crate::statics::{RollMod, Rule};
use crate::turn::Stop;
use crate::watched::{Die, Flag, Key, Spell, Thing};

/// Java: `RollDiceEffect`.
#[derive(Debug)]
struct Roll {
    who: Defined,
    amount: Amount,
    sides: Amount,
    modifier: Amount,
    /// What happens for results from one number to another.
    results: Vec<(i32, i32, Arc<Effect>)>,
    otherwise: Option<Arc<Effect>>,
    /// Names other effects know the total by, one result its roller picks, and one of the others.
    total: Option<String>,
    chosen: Option<String>,
    other: Option<String>,
    difference: bool,
    each: bool,
    highest_only: bool,
    /// Which numbers other effects can ask for: how many results are even and odd, or different, and
    /// whether some are the same.
    parity: bool,
    different: bool,
    /// Counts the rolls that were as high as they can be.
    count_highest: bool,
    doubles: bool,
    remember_highest: bool,
    /// How many of the lowest do not count.
    ignored: Amount,
    /// Its roller visits Attractions with the result.
    visits: bool,
    /// The results are stored on the source.
    stores: bool,
    /// Stored results are rolled again, those that the player wants.
    again: bool,
}

/// Java: `FlipCoinEffect`.
#[derive(Debug)]
struct Flip {
    who: Defined,
    amount: Amount,
    /// Nobody calls it: heads is as good as winning.
    no_call: bool,
    won: Option<Arc<Effect>>,
    lost: Option<Arc<Effect>>,
    until_lost: bool,
    remember_winner: bool,
    remember_loser: bool,
    /// Remembers how many were won, or lost.
    remember_number: Option<bool>,
    /// The source remembers how it came up.
    remember_result: bool,
    /// The name of the number of heads or tails.
    named: Option<String>,
    /// One flip for each of these players, who are remembered while the effects happen.
    each: Option<Defined>,
}

/// A die as it was rolled and what it counts as. Java: `DieRollResult`.
#[derive(Clone, Copy)]
pub(crate) struct Rolled {
    natural: i32,
    value: i32,
}

/// What can be changed once it has been rolled.
pub(crate) enum Faces<'a> {
    /// So many sides.
    Numbers(i32, &'a mut Vec<Rolled>),
    Planar(&'a mut PlanarDie),
}

impl Faces<'_> {
    fn choices(&self) -> Vec<Choice> {
        match self {
            Self::Numbers(_, dice) => dice.iter().map(|d| Choice::Number(d.value)).collect(),
            Self::Planar(side) => vec![Choice::Text(side.name().to_owned())],
        }
    }
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let named = |key: &str| r.get(key).map(str::to_owned);
    let op: Arc<dyn Act> = match api {
        ApiType::RollDice => {
            let (mut results, mut otherwise) = (Vec::new(), None);
            for pair in r.get("ResultSubAbilities").iter().flat_map(|t| t.split(',')) {
                let (key, name) = pair.trim().split_once(':').ok_or_else(|| r.bad("ResultSubAbilities", pair))?;
                let effect = l.nested(name)?;
                if key == "Else" {
                    otherwise = Some(effect);
                    continue;
                }
                let (from, to) = key.split_once('-').unwrap_or((key, key));
                match (from.parse(), to.parse()) {
                    (Ok(from), Ok(to)) => results.push((from, to, effect)),
                    _ => return Err(r.bad("ResultSubAbilities", key)),
                }
            }
            Arc::new(Roll {
                who: aim.who("You")?,
                amount: l.amount(r.get("Amount").unwrap_or("1"))?,
                sides: l.amount(r.get("Sides").unwrap_or("6"))?,
                modifier: l.amount(r.get("Modifier").unwrap_or("0"))?,
                results,
                otherwise,
                total: named("ResultSVar"),
                chosen: named("ChosenSVar"),
                other: named("OtherSVar"),
                difference: r.get("UseDifferenceBetweenRolls").is_some(),
                each: r.get("SubsForEach").is_some(),
                highest_only: r.get("UseHighestRoll").is_some(),
                parity: r.get("EvenOddResults").is_some(),
                different: r.get("DifferentResults").is_some(),
                count_highest: r.get("MaxRollsResults").is_some(),
                doubles: r.get("NoteDoubles").is_some(),
                remember_highest: {
                    // Java never asks whether it is about something that enters
                    r.get("ETB");
                    r.get("RememberHighestPlayer").is_some()
                },
                ignored: l.amount(r.get("IgnoreLower").unwrap_or("0"))?,
                visits: r.get("ToVisitYourAttractions").is_some(),
                stores: r.get("StoreResults").is_some(),
                again: r.get("RerollResults").is_some(),
            })
        }
        ApiType::FlipCoin => {
            aim.mark();
            let no_call = r.get("NoCall").is_some();
            // Java only looks at who flips
            r.get("Defined");
            let (won, lost) =
                if no_call { ("HeadsSubAbility", "TailsSubAbility") } else { ("WinSubAbility", "LoseSubAbility") };
            let amount = r.get("Amount");
            Arc::new(Flip {
                who: l.defined_with(r.get("Flipper").unwrap_or("You"), aim.targets)?,
                amount: l.amount(amount.unwrap_or("1"))?,
                no_call,
                won: r.get(won).map(|name| l.nested_untargeted(name)).transpose()?,
                lost: r.get(lost).map(|name| l.nested_untargeted(name)).transpose()?,
                until_lost: r.get("FlipUntilYouLose").is_some(),
                remember_winner: r.get("RememberWinner").is_some(),
                remember_loser: r.get("RememberLoser").is_some(),
                remember_number: match r.get("RememberNumber") {
                    None => None,
                    Some("Wins") => Some(true),
                    Some("Losses") => Some(false),
                    Some(what) => return Err(r.bad("RememberNumber", what)),
                },
                named: (no_call && amount.is_some()).then(|| r.get("SaveNumFlipsToSVar").unwrap_or("X").to_owned()),
                remember_result: no_call && r.get("RememberResult").is_some(),
                each: r.get("ForEachPlayer").map(|d| l.defined(d)).transpose()?,
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

/// Whether an effect leaves a number under the name `X`. Java: `SaveNumFlipsToSVar`.
pub(crate) fn counts_flips(a: &Ability) -> bool {
    let has = |key| a.params.get(key).is_some();
    a.api == ApiType::FlipCoin && has("NoCall") && has("Amount") && !has("SaveNumFlipsToSVar")
}

impl Game {
    fn roll_die(&mut self, io: Io<'_, '_>, p: PlayerId, sides: i32) -> i32 {
        let given = io[self.who_decides(p)].die(self, sides);
        self.past_mut(p).dice += 1;
        given.unwrap_or_else(|| self.rng.below(sides.max(1) as usize) as i32 + 1)
    }

    /// Rolls so many dice with so many sides and adds something to each result. Returns the results
    /// without that, lowest first. Java: `RollDiceEffect.rollDiceForPlayer`.
    pub(crate) fn roll_for(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        sizes: (i32, i32, i32),
        ignored: i32,
        highest_only: bool,
        visits: bool,
    ) -> Result<Vec<i32>, Stop> {
        Ok(self.roll_dice(io, p, sizes, ignored, highest_only, visits)?.0)
    }

    /// Like [`Game::roll_for`], and also what came up before anything changed it.
    pub(crate) fn roll_dice(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        (n, sides, modifier): (i32, i32, i32),
        ignored: i32,
        highest_only: bool,
        visits: bool,
    ) -> Result<(Vec<i32>, Vec<i32>), Stop> {
        if n == 0 {
            return Ok((Vec::new(), Vec::new()));
        }
        let mut event = Attempt::about_player(
            p,
            What::Roll(Rolling { sides, dice: n, ignored, chosen: Vec::new(), swaps: Vec::new() }),
        );
        self.replace(io, &mut event)?;
        let What::Roll(rolling) = event.what else { return Ok((Vec::new(), Vec::new())) };
        let mut rolls: Vec<i32> = (0..rolling.dice).map(|_| self.roll_die(io, p, sides)).collect();
        rolls.sort_unstable();
        self.note(Kind::Other, |s| s.player(p).verb("rolls").text(format!(" {}", said_rolls(&rolls))));
        rolls.drain(..rolls.len().min(rolling.ignored.max(0) as usize));
        for (chooser, n) in rolling.chosen {
            for _ in 0..n {
                let mut results = rolls.clone();
                results.dedup();
                let choices = results.iter().copied().map(Choice::Number).collect();
                let picked = self.ask(io, chooser, Question::Choose(Wanted::Number), None, choices, 1, 1)?;
                let place = picked.first().and_then(|i| rolls.iter().position(|r| *r == results[*i]));
                place.map(|i| rolls.remove(i));
            }
        }
        if highest_only && rolls.len() > 1 {
            rolls.drain(..rolls.len() - 1);
        }
        let mut dice: Vec<Rolled> = rolls.into_iter().map(|r| Rolled { natural: r, value: r }).collect();
        // Java counts from how many there were to be at first, and each die that is rolled again counts too
        self.player_mut(p).rolls += rolling.dice.max(0);
        let order = self.turn_order_from(p);
        for by in &order {
            self.modify_dice(io, *by, p, true, &mut Faces::Numbers(sides, &mut dice))?;
        }
        for by in &order {
            self.modify_dice(io, *by, p, false, &mut Faces::Numbers(sides, &mut dice))?;
        }
        let naturals: Vec<i32> = dice.iter().map(|d| d.natural).collect();
        let mut rolls: Vec<i32> = dice.iter().map(|d| d.value).collect();
        self.swap_rolls(io, p, rolling.swaps, &mut rolls)?;
        self.past_mut(p).rolls.extend(&rolls);
        let before = self.player(p).rolls - n;
        // Java knows the ability without what its trigger asks, pays and checks, so a copy of it does none of that
        let by = self.resolving_item.as_ref().map(|i| crate::state::StackItem { bare: true, ..(**i).clone() });
        let by = by.map(|i| Arc::new(Spell::of(&i, Arc::clone(&i.ctx.source))));
        let mut happen = |mode, amount, die| {
            let flags = visits.then_some(Flag::Visiting).into_iter().collect();
            let cause = Cause { player: Some(p), amount, flags, die: Some(die), ..Cause::default() };
            let by = by.iter().cloned().map(Thing::Spell);
            self.happen_watched(mode, cause.with(Key::Player, [Thing::Player(p)]).with(Key::SourceSA, by));
        };
        for ((natural, result), number) in naturals.iter().copied().zip(&rolls).zip(before + 1..) {
            let die = Die { sides, natural, number, ..Die::default() };
            happen(TriggerType::RolledDie, result + modifier, die);
        }
        if let Some(highest) = rolls.iter().max() {
            let die = Die { sides, highest: highest + modifier, ..Die::default() };
            happen(TriggerType::RolledDieOnce, rolls.iter().map(|r| r + modifier).sum(), die);
        }
        Ok((rolls, naturals))
    }

    /// The players still in the game, beginning with this one. Java: `Game.getPlayersInTurnOrder`.
    pub(crate) fn turn_order_from(&self, p: PlayerId) -> Vec<PlayerId> {
        let mut order = self.alive();
        let at = order.iter().position(|q| *q == p).unwrap_or(0);
        order.rotate_left(at);
        order
    }

    /// The abilities of `by` that change what `roller` rolled, and that can be used. Java:
    /// `StaticAbilityRollDiceMod.isValid`.
    fn roll_mods(&self, by: PlayerId, roller: PlayerId, reroll: bool) -> Vec<(CardId, RollMod)> {
        let mut able = Vec::new();
        self.each_law(
            |rule| matches!(rule, Rule::RollMod(m) if m.reroll == reroll),
            |rule, ctx| {
                let Rule::RollMod(m) = rule else { return };
                if ctx.you == by && self.fits_player(&m.players, roller, ctx) {
                    able.push((ctx.source.obj.id, RollMod::clone(m)));
                }
            },
        );
        able.retain(|(id, m)| {
            let ctx = self.ctx(*id);
            let bill = Bill { ctx: &ctx, payer: by, of: Of::Effect, steps: None };
            let (turn, times) = self.card(*id).marks.changed_roll;
            let used = if turn == self.turn { times } else { 0 };
            m.limit.is_none_or(|n| used < n) && m.cost.as_ref().is_none_or(|c| self.can_pay(c, &bill))
        });
        able
    }

    /// `by` uses what changes dice for as long as they want to. Java: `RollDiceEffect.doModifications`, which asks
    /// again without end if somebody does not pay after all. Here that card is left out from then on.
    pub(crate) fn modify_dice(
        &mut self,
        io: Io<'_, '_>,
        by: PlayerId,
        roller: PlayerId,
        reroll: bool,
        faces: &mut Faces<'_>,
    ) -> Result<(), Stop> {
        let mut unpaid = Vec::new();
        loop {
            let mut able = self.roll_mods(by, roller, reroll);
            able.retain(|(id, _)| !unpaid.contains(id));
            if able.is_empty() {
                return Ok(());
            }
            let mut at = 0;
            if able.len() > 1 {
                let choices = able.iter().map(|(id, _)| Choice::Card(*id)).collect();
                let (question, words) = (Question::Choose(Wanted::Objects), Some(CHANGE_DICE.to_owned()));
                let picked = self.ask_about(io, by, question, None, choices, 0, 1, words)?;
                let Some(&i) = picked.first() else { return Ok(()) };
                at = i;
            }
            let (id, m) = able.swap_remove(at);
            let choices = faces.choices();
            let most = if m.many { choices.len() } else { 1 };
            let question = if reroll { Question::RollAgain } else { Question::ChangeRoll };
            let picked = self.ask(io, by, question, Some(id), choices, 0, most)?;
            if picked.is_empty() {
                return Ok(());
            }
            if let Some(cost) = &m.cost {
                let ctx = self.ctx(id);
                let bill = Bill { ctx: &ctx, payer: by, of: Of::Effect, steps: None };
                if self.pay(io, cost, &bill, None)?.is_none() {
                    unpaid.push(id);
                    continue;
                }
            }
            if m.limit.is_some() {
                let turn = self.turn;
                let marks = &mut self.card_mut(id).marks;
                let times = if marks.changed_roll.0 == turn { marks.changed_roll.1 } else { 0 };
                marks.changed_roll = (turn, times + 1);
            }
            match faces {
                Faces::Numbers(sides, dice) if reroll => {
                    for i in picked {
                        let new = self.roll_die(io, roller, *sides);
                        self.player_mut(roller).rolls += 1;
                        dice[i] = Rolled { natural: new, value: new };
                    }
                    let now: Vec<i32> = dice.iter().map(|d| d.value).collect();
                    self.note(Kind::Other, |s| {
                        s.card(id).t(": ").player(roller).verb("has").text(format!(" {} now", said_rolls(&now)))
                    });
                }
                Faces::Numbers(_, dice) => {
                    for i in picked {
                        let choices = vec![Choice::Text("increase".to_owned()), Choice::Text("decrease".to_owned())];
                        let either = Question::Choose(Wanted::Either);
                        let up = self.ask(io, roller, either, Some(id), choices, 1, 1)? == [0];
                        let old = dice[i].value;
                        dice[i].value += if up { 1 } else { -1 };
                        let new = dice[i].value;
                        self.note(Kind::Other, |s| s.card(id).text(format!(": {old} is now {new}")));
                    }
                }
                // only rolled again, nothing changes it by a number
                Faces::Planar(side) => {
                    **side = self.planar_side(io, roller);
                }
            }
        }
    }

    /// Exchanges results with the base power or toughness of cards. Java: the "Vedalken Exchange" of
    /// `RollDiceEffect.rollDiceForPlayer`.
    fn swap_rolls(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        mut cards: Vec<CardId>,
        rolls: &mut [i32],
    ) -> Result<(), Stop> {
        while !cards.is_empty() {
            let choices = rolls.iter().copied().map(Choice::Number).collect();
            let Some(&die) = self.ask(io, p, Question::Choose(Wanted::Number), None, choices, 0, 1)?.first() else {
                break;
            };
            let choices = cards.iter().map(|id| Choice::Card(*id)).collect();
            let picked = self.ask(io, p, Question::Choose(Wanted::Objects), None, choices, 1, 1)?;
            let Some(&at) = picked.first() else { break };
            let id = cards[at];
            let (power, toughness) = self.card(id).now.own_size;
            let choices = vec![Choice::Text("power".to_owned()), Choice::Text("toughness".to_owned())];
            let Some(&side) = self.ask(io, p, Question::Choose(Wanted::Either), None, choices, 0, 1)?.first() else {
                continue;
            };
            let result = rolls[die];
            let size = if side == 0 {
                rolls[die] = power;
                (Some(result), Some(toughness))
            } else {
                rolls[die] = toughness;
                (Some(power), Some(result))
            };
            let o = self.obj(id);
            self.alter(vec![o], vec![crate::layers::What::SetSize(size.0, size.1)], Vec::new());
            self.refresh();
            self.note(Kind::Other, |s| {
                s.card(id).t(": ").text(format!("{result} is exchanged with its base {}", ["power", "toughness"][side]))
            });
            cards.remove(at);
        }
        Ok(())
    }

    /// Whether `p` wins a flip, or gets heads if nobody calls it. Java: `FlipCoinEffect.flipCoin`.
    pub(crate) fn flips(&mut self, io: Io<'_, '_>, p: PlayerId, by: CardId, no_call: bool) -> Result<bool, Stop> {
        let fixed = self.is_odd(Quirk::WinsFlips, None, Some(p));
        let either = || Question::Choose(Wanted::Either);
        let mut call = true;
        if !no_call && !fixed {
            let choices = vec![Choice::Text("heads".to_owned()), Choice::Text("tails".to_owned())];
            call = self.ask(io, p, either(), Some(by), choices, 1, 1)? == [0];
        }
        let given = io[self.who_decides(p)].coin(self, p);
        let heads = if fixed {
            true
        } else if let Some(heads) = given {
            heads
        } else {
            let coins = 1 << self.odd_sum(Quirk::MoreCoins, p).1;
            let first = self.rng.below(2) == 1;
            let mut other = false;
            for _ in 1..coins {
                other |= (self.rng.below(2) == 1) != first;
            }
            // one of them counts
            let wants_heads = other && {
                let choices = vec![Choice::Text("heads".to_owned()), Choice::Text("tails".to_owned())];
                self.ask(io, p, either(), Some(by), choices, 1, 1)? == [0]
            };
            if other { wants_heads } else { first }
        };
        let won = heads == call;
        self.past_mut(p).flips += 1;
        self.note(Kind::Other, |s| s.player(p).verb(if won { "wins" } else { "loses" }).t(" a coin flip"));
        if !no_call || fixed {
            self.player_event(TriggerType::FlippedCoin, p, 0, won.then_some(Flag::Won));
        }
        Ok(won)
    }
}

impl Ctx {
    /// Sets a number the script gives a name.
    pub(crate) fn set(&mut self, name: &str, n: i32) {
        self.vars.retain(|(k, _)| k != name);
        self.vars.push((name.to_owned(), n));
    }
}

impl Act for Roll {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let (n, sides) = (g.amount(&self.amount, ctx, steps), g.amount(&self.sides, ctx, steps));
        let mut totals = Vec::new();
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            if self.again {
                self.roll_again(g, io, ctx, p, sides)?;
                continue;
            }
            let modifier = g.amount(&self.modifier, ctx, steps);
            let ignored = g.amount(&self.ignored, ctx, steps);
            let (finals, naturals) =
                g.roll_dice(io, p, (n, sides, modifier), ignored, self.highest_only, self.visits)?;
            // everything the effect asks about is what the dice count as, with what is added to each
            let modified: Vec<i32> = finals.iter().map(|r| r + modifier).collect();
            let rolls = &modified;
            if self.stores && g.is_current(ctx.source.obj) {
                let stored = &mut g.card_mut(ctx.source.obj.id).marks.rolls;
                stored.extend(rolls);
                stored.sort_unstable();
            }
            let count = |odd: bool| modified.iter().filter(|r| (*r % 2 != 0) == odd).count() as i32;
            if self.parity {
                ctx.set("EvenResults", count(false));
                ctx.set("OddResults", count(true));
            }
            if self.count_highest {
                ctx.set("MaxRolls", naturals.iter().filter(|r| **r == sides).count() as i32);
            }
            if self.different {
                let different: std::collections::BTreeSet<_> = modified.iter().collect();
                ctx.set("DifferentResults", different.len() as i32);
            }
            let mut total: i32 = modified.iter().sum();
            if self.difference {
                total = rolls.iter().max().unwrap_or(&0) - rolls.iter().min().unwrap_or(&0);
            }
            totals.push((p, total));
            if let Some(name) = &self.total {
                ctx.set(name, total);
            }
            if let Some(name) = &self.chosen {
                let mut different = rolls.clone();
                different.sort_unstable();
                different.dedup();
                let chosen = g.choose_number(io, p, ctx.source.obj.id, different)?;
                ctx.set(name, chosen);
                if let Some(name) = &self.other {
                    let first = rolls.first().copied().unwrap_or(0);
                    ctx.set(name, rolls.iter().skip(1).copied().find(|r| *r != chosen).unwrap_or(first));
                }
            }
            if self.doubles {
                let mut shown = rolls.clone();
                shown.sort_unstable();
                shown.dedup();
                // only noted once the effects of the results have happened
                if shown.len() < rolls.len() {
                    self.resolve(g, io, ctx, steps, rolls, total)?;
                    ctx.set("Doubles", 1);
                    continue;
                }
            }
            self.resolve(g, io, ctx, steps, rolls, total)?;
            if self.visits {
                g.visit_attractions(p, total);
            }
        }
        if self.remember_highest {
            let highest = totals.iter().map(|(_, n)| *n).max().unwrap_or(0);
            let best: Vec<_> = totals.iter().filter(|(_, n)| *n == highest).map(|(p, _)| Target::Player(*p)).collect();
            g.remember(ctx, best);
        }
        Ok(())
    }
}

impl Roll {
    /// Java: `RollDiceEffect.rerollDice`. Those picked are rolled together, without the effects of the results.
    fn roll_again(&self, g: &mut Game, io: Io<'_, '_>, ctx: &Ctx, p: PlayerId, sides: i32) -> Result<(), Stop> {
        let source = ctx.source.obj;
        if !g.is_current(source) {
            return Ok(());
        }
        let mut stored = g.card(source.id).marks.rolls.clone();
        let choices: Vec<_> = stored.iter().copied().map(Choice::Number).collect();
        let picked = g.ask(io, p, Question::RollAgain, Some(source.id), choices, 0, stored.len())?;
        let n = i32::try_from(picked.len()).unwrap_or(0);
        let new = g.roll_for(io, p, (n, sides, 0), 0, false, false)?;
        let mut i = 0;
        stored.retain(|_| {
            i += 1;
            !picked.contains(&(i - 1))
        });
        stored.extend(new);
        stored.sort_unstable();
        g.card_mut(source.id).marks.rolls = stored;
        Ok(())
    }

    /// What the script wants to happen for these results.
    fn resolve(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &mut Ctx,
        steps: &[Step],
        rolls: &[i32],
        total: i32,
    ) -> Result<(), Stop> {
        for result in if self.each { rolls.to_vec() } else { vec![total] } {
            let effect = self.results.iter().find(|(from, to, _)| (*from..=*to).contains(&result));
            if let Some(effect) = effect.map(|(.., e)| e).or(self.otherwise.as_ref()) {
                g.run_nested(io, effect, ctx, steps)?;
            }
        }
        Ok(())
    }
}

impl Act for Flip {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.amount, ctx, steps);
        let source = ctx.source.obj.id;
        for p in g.defined_players(&self.who, ctx, steps) {
            if let Some(each) = &self.each {
                let mut players = [Vec::new(), Vec::new()];
                for q in g.defined_players(each, ctx, steps) {
                    let won = g.flips(io, p, source, false)?;
                    players[usize::from(!won)].push(Target::Player(q));
                }
                for (players, (name, effect)) in players.into_iter().zip([("Wins", &self.won), ("Losses", &self.lost)])
                {
                    if let Some(effect) = effect.as_ref().filter(|_| !players.is_empty()) {
                        ctx.set(name, players.len() as i32);
                        let before = g.memory(ctx);
                        g.forget_all(ctx);
                        g.remember(ctx, players);
                        g.run_nested(io, effect, ctx, steps)?;
                        g.forget_all(ctx);
                        g.remember(ctx, before);
                    }
                }
                if n > 0 {
                    g.player_event(TriggerType::FlippedCoinOnce, p, 0, None);
                }
                continue;
            }
            let (mut wins, mut flips) = (0, 0);
            loop {
                let mut won = false;
                for _ in 0..n {
                    won = g.flips(io, p, source, self.no_call)?;
                    wins += i32::from(won);
                    flips += 1;
                }
                if !(self.until_lost && won && flips < 1000) {
                    break;
                }
            }
            // Java counts what was lost against how many flips there were to be at first
            let losses = (wins - n).abs();
            for (count, name, remember, effect) in
                [(wins, "Wins", self.remember_winner, &self.won), (losses, "Losses", self.remember_loser, &self.lost)]
            {
                if count <= 0 {
                    continue;
                }
                if remember {
                    g.remember(ctx, [Target::Player(p)]);
                }
                if self.remember_result {
                    g.chosen_mut(ctx).flips.push((p, name == "Wins"));
                }
                if let Some(effect) = effect {
                    ctx.set(name, count);
                    if let Some(name) = &self.named {
                        ctx.set(name, count);
                    }
                    g.run_nested(io, effect, ctx, steps)?;
                }
            }
            if let Some(won) = self.remember_number {
                g.chosen_mut(ctx).numbers.push(if won { wins } else { losses });
            }
            if n > 0 {
                g.player_event(TriggerType::FlippedCoinOnce, p, 0, None);
            }
        }
        Ok(())
    }
}
