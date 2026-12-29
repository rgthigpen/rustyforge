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
use crate::rules::{Amount, Defined, Effect, Op, Stored};
use crate::state::{CardId, Cause, Ctx, Game, Obj, PlayerId, Step, Target};
use crate::statics::{Altered, RollMod, Rule};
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

/// A die as it was rolled, what it counts as, and who has rolled it. Java: `DieRollResult`.
#[derive(Clone, Copy)]
pub(crate) struct Rolled {
    natural: i32,
    value: i32,
    by: PlayerId,
}

impl Rolled {
    pub(crate) fn new(n: i32, by: PlayerId) -> Self {
        Self { natural: n, value: n, by }
    }
}

/// What can be changed once it has been rolled.
pub(crate) enum Faces<'a> {
    /// So many sides.
    Numbers(i32, &'a mut Vec<Rolled>),
    /// And who has rolled it.
    Planar(&'a mut PlanarDie, &'a mut PlayerId),
}

/// What changes dice, with the ones it can be used for.
type Usable = (CardId, RollMod, Vec<usize>);

/// In the order in which they are used.
fn kinds_of_change() -> [Altered; 3] {
    [Altered::Again, Altered::By { amount: Amount::Fixed(0), only_up: false }, Altered::Becomes(String::new())]
}

impl Faces<'_> {
    /// These of them.
    fn choices(&self, which: &[usize]) -> Vec<Choice> {
        match self {
            Self::Numbers(_, dice) => which.iter().map(|i| Choice::Number(dice[*i].value)).collect(),
            Self::Planar(side, _) => vec![Choice::Text(side.name().to_owned())],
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
        let mut dice: Vec<Rolled> = rolls.into_iter().map(|r| Rolled::new(r, p)).collect();
        // Java counts from how many there were to be at first, and each die that is rolled again counts too
        self.player_mut(p).rolls += rolling.dice.max(0);
        let order = self.turn_order_from(p);
        self.modify_dice(io, &order, &mut Faces::Numbers(sides, &mut dice))?;
        let naturals: Vec<i32> = dice.iter().map(|d| d.natural).collect();
        let mut rolls: Vec<i32> = dice.iter().map(|d| d.value).collect();
        self.swap_rolls(io, p, rolling.swaps, &mut rolls)?;
        for (die, result) in dice.iter().zip(&rolls) {
            self.past_mut(die.by).rolls.push(*result);
        }
        // Java knows the ability without what its trigger asks, pays and checks, so a copy of it does none of that
        let by = self.resolving_item.as_ref().map(|i| crate::state::StackItem { bare: true, ..(**i).clone() });
        let by = by.map(|i| Arc::new(Spell::of(&i, Arc::clone(&i.ctx.source))));
        let happen = |g: &mut Self, p: PlayerId, mode, amount, die| {
            let flags = visits.then_some(Flag::Visiting).into_iter().collect();
            let cause = Cause { player: Some(p), amount, flags, die: Some(die), ..Cause::default() };
            let by = by.iter().cloned().map(Thing::Spell);
            g.happen_watched(mode, cause.with(Key::Player, [Thing::Player(p)]).with(Key::SourceSA, by));
        };
        for (i, (die, result)) in dice.iter().zip(&rolls).enumerate() {
            // which roll of the turn it is for that player
            let number = if die.by == p {
                self.player(p).rolls - n + i as i32 + 1
            } else {
                self.player(die.by).rolls - dice[i + 1..].iter().filter(|d| d.by == die.by).count() as i32
            };
            let what = Die { sides, natural: die.natural, number, ..Die::default() };
            happen(self, die.by, TriggerType::RolledDie, result + modifier, what);
        }
        for who in order {
            let own = || dice.iter().zip(&rolls).filter(|(die, _)| die.by == who).map(|(_, r)| r + modifier);
            if let Some(highest) = own().max() {
                let die = Die { sides, highest, ..Die::default() };
                happen(self, who, TriggerType::RolledDieOnce, own().sum(), die);
            }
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

    /// The abilities of `by` that do this to dice like these, and that can be used now. Java:
    /// `StaticAbilityRollDiceMod.isValid`. `used` has those that were used for the same roll.
    fn roll_mods(&self, by: PlayerId, like: &Altered, faces: &Faces<'_>, used: &[CardId]) -> Vec<Usable> {
        let mut able = Vec::new();
        self.each_law(
            |rule| matches!(rule, Rule::RollMod(m) if m.how.is_like(like)),
            |rule, ctx| {
                let Rule::RollMod(m) = rule else { return };
                let id = ctx.source.obj.id;
                if ctx.you != by || m.per_roll.is_some_and(|n| used.iter().filter(|u| **u == id).count() >= n) {
                    return;
                }
                let has = |sides: i32| m.sides.as_ref().is_none_or(|n| self.amount(n, ctx, &[]) == sides);
                let fits = |die: &Rolled| {
                    let result = m.result.as_ref();
                    self.fits_player(&m.players, die.by, ctx)
                        && result.is_none_or(|(cmp, n)| cmp.test(die.value, self.amount(n, ctx, &[])))
                };
                let which: Vec<usize> = match faces {
                    Faces::Numbers(sides, dice) if has(*sides) => (0..dice.len()).filter(|i| fits(&dice[*i])).collect(),
                    // it has no result that is a number
                    Faces::Planar(_, roller) if has(6) && m.result.is_none() => {
                        self.fits_player(&m.players, **roller, ctx).then_some(0).into_iter().collect()
                    }
                    _ => Vec::new(),
                };
                if !which.is_empty() {
                    able.push((id, RollMod::clone(m), which));
                }
            },
        );
        able.retain(|(id, m, _)| {
            let ctx = self.ctx(*id);
            let bill = Bill { ctx: &ctx, payer: by, of: Of::Effect, steps: None };
            let (turn, times) = self.card(*id).marks.changed_roll;
            let used = if turn == self.turn { times } else { 0 };
            m.limit.is_none_or(|n| used < n) && m.cost.as_ref().is_none_or(|c| self.can_pay(c, &bill))
        });
        able
    }

    /// Everybody uses what changes dice: first what rolls them again, then what changes a result, then what exchanges
    /// it for another one. Java: `RollDiceEffect.rollDiceForPlayer`. The planar die is only rolled again.
    pub(crate) fn modify_dice(
        &mut self,
        io: Io<'_, '_>,
        order: &[PlayerId],
        faces: &mut Faces<'_>,
    ) -> Result<(), Stop> {
        let mut used = Vec::new();
        for how in kinds_of_change() {
            for by in order {
                self.modify_dice_by(io, *by, &how, faces, &mut used, false)?;
            }
            if matches!(faces, Faces::Planar(..)) {
                break;
            }
        }
        Ok(())
    }

    /// `by` does this to dice for as long as they want to. Java: `RollDiceEffect.doModifications`, which asks again
    /// without end if somebody does not pay after all. Here that card is left out from then on.
    fn modify_dice_by(
        &mut self,
        io: Io<'_, '_>,
        by: PlayerId,
        like: &Altered,
        faces: &mut Faces<'_>,
        used: &mut Vec<CardId>,
        // only what has a cost, for dice that are not being rolled
        paid_only: bool,
    ) -> Result<(), Stop> {
        let mut unpaid = Vec::new();
        loop {
            let mut able = self.roll_mods(by, like, faces, used);
            able.retain(|(id, m, _)| !unpaid.contains(id) && (!paid_only || m.cost.is_some()));
            if able.is_empty() {
                return Ok(());
            }
            // what leaves no choice comes first, so that everything else is chosen for what the dice show then
            let forced = able.iter().position(|(_, m, _)| m.every);
            let mut at = forced.unwrap_or(0);
            if forced.is_none() && able.len() > 1 {
                let choices = able.iter().map(|(id, ..)| Choice::Card(*id)).collect();
                let (question, words) = (Question::Choose(Wanted::Objects), Some(CHANGE_DICE.to_owned()));
                let picked = self.ask_about(io, by, question, None, choices, 0, 1, words)?;
                let Some(&i) = picked.first() else { return Ok(()) };
                at = i;
            }
            let (id, m, which) = able.swap_remove(at);
            let by_how_much = match &m.how {
                Altered::By { amount, .. } => self.amount(amount, &self.ctx(id), &[]),
                _ => 0,
            };
            let picked: Vec<usize> = if m.every {
                which
            } else {
                let choices = faces.choices(&which);
                let most = if m.many { choices.len() } else { 1 };
                let (question, words) = match &m.how {
                    Altered::Again => (Question::RollAgain, None),
                    Altered::By { only_up: true, .. } => {
                        (Question::ChangeRoll, Some(format!("Increase a result by {by_how_much}:")))
                    }
                    Altered::By { .. } => (Question::ChangeRoll, None),
                    Altered::Becomes(_) => {
                        (Question::ChangeRoll, Some("Use an installed result instead of:".to_owned()))
                    }
                };
                let picked = self.ask_about(io, by, question, Some(id), choices, 0, most, words)?;
                picked.into_iter().map(|i| which[i]).collect()
            };
            if picked.is_empty() {
                return Ok(());
            }
            let mut written = Vec::new();
            if let Some(cost) = &m.cost {
                let ctx = self.ctx(id);
                let bill = Bill { ctx: &ctx, payer: by, of: Of::Effect, steps: None };
                let Some(receipt) = self.pay(io, cost, &bill, None)? else {
                    unpaid.push(id);
                    continue;
                };
                written = receipt.rolled;
            }
            used.push(id);
            if m.limit.is_some() {
                let turn = self.turn;
                let marks = &mut self.card_mut(id).marks;
                let times = if marks.changed_roll.0 == turn { marks.changed_roll.1 } else { 0 };
                marks.changed_roll = (turn, times + 1);
            }
            let roller =
                m.new_roller.as_ref().and_then(|d| self.defined_players(d, &self.ctx(id), &[]).first().copied());
            match faces {
                Faces::Planar(side, own) => {
                    **own = roller.unwrap_or(**own);
                    **side = self.planar_side(io, **own);
                }
                Faces::Numbers(sides, dice) if m.how == Altered::Again => {
                    for i in picked {
                        let own = roller.unwrap_or(dice[i].by);
                        let new = self.roll_die(io, own, *sides);
                        self.player_mut(own).rolls += 1;
                        dice[i] = Rolled::new(new, own);
                    }
                    let own = roller.or_else(|| dice.first().map(|d| d.by)).unwrap_or(by);
                    let now: Vec<i32> = dice.iter().map(|d| d.value).collect();
                    self.note(Kind::Other, |s| {
                        s.card(id).t(": ").player(own).verb("has").text(format!(" {} now", said_rolls(&now)))
                    });
                }
                Faces::Numbers(_, dice) => {
                    for i in picked {
                        let old = dice[i].value;
                        let new = match &m.how {
                            Altered::Becomes(name) => {
                                written.iter().find(|(n, _)| n == name).map_or(old, |(_, result)| *result)
                            }
                            Altered::By { only_up: true, .. } => old + by_how_much,
                            _ => {
                                let choices = ["increase", "decrease"].map(|w| Choice::Text(w.to_owned())).to_vec();
                                let either = Question::Choose(Wanted::Either);
                                let up = self.ask(io, dice[i].by, either, Some(id), choices, 1, 1)? == [0];
                                if up { old + by_how_much } else { old - by_how_much }
                            }
                        };
                        dice[i].value = new;
                        self.note(Kind::Other, |s| s.card(id).text(format!(": {old} is now {new}")));
                    }
                }
            }
        }
    }

    // --- results that are stored on a card ---

    /// Java: `Card.addStoredRolls`.
    pub(crate) fn store_rolls(&mut self, on: Obj, results: &[i32]) {
        if self.is_current(on) {
            let stored = &mut self.card_mut(on.id).marks.rolls;
            stored.extend(results);
            stored.sort_unstable();
        }
    }

    /// Whether `p` can roll a die again or change it, when it only lies there.
    pub(crate) fn can_change_die(&self, p: PlayerId, sides: i32, die: Rolled) -> bool {
        let mut dice = vec![die];
        let faces = Faces::Numbers(sides, &mut dice);
        kinds_of_change().iter().any(|how| self.roll_mods(p, how, &faces, &[]).iter().any(|(_, m, _)| m.cost.is_some()))
    }

    /// Does this to results that are stored on a card, and returns the one that it is about. `None` if nothing was
    /// done after all. Java: `CostRemoveStoredRoll.payAsDecided`, which loses all of them whichever is removed.
    pub(crate) fn pay_with_rolls(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        on: CardId,
        which: Stored,
    ) -> Result<Option<i32>, Stop> {
        let mut stored = self.card(on).marks.rolls.clone();
        if which == Stored::All {
            self.card_mut(on).marks.rolls.clear();
            return Ok(Some(0));
        }
        let at = match which {
            Stored::One(Some(n)) => stored.iter().position(|r| *r == n),
            _ if stored.len() > 1 => {
                let choices = stored.iter().copied().map(Choice::Number).collect();
                self.ask(io, p, Question::Choose(Wanted::Number), Some(on), choices, 1, 1)?.first().copied()
            }
            _ => (!stored.is_empty()).then_some(0),
        };
        let Some(at) = at else { return Ok(None) };
        let mut result = stored.remove(at);
        if let Stored::Changed(sides) = which {
            let mut dice = vec![Rolled::new(result, self.card(on).controller)];
            let (mut used, mut again) = (Vec::new(), false);
            for how in kinds_of_change() {
                // once it is rolled, it is like any other die
                self.modify_dice_by(io, p, &how, &mut Faces::Numbers(sides, &mut dice), &mut used, !again)?;
                again |= !used.is_empty();
            }
            if used.is_empty() {
                return Ok(None);
            }
            result = dice[0].value;
        }
        self.card_mut(on).marks.rolls = stored;
        Ok(Some(result))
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
            if self.stores {
                g.store_rolls(ctx.source.obj, rolls);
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
