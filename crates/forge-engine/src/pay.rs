//! Paying costs. Mana is paid automatically: the player decides what to pay for, not how.

use forge_cards::CoreType;
use forge_cards::mana::{ManaCost, ManaSymbol};

use crate::decide::{Agent, Choice, Question};
use crate::rules::{Cost, Kw, Op, Zone};
use crate::state::{CardId, Ctx, Game, PlayerId, Target};
use crate::turn::Stop;

/// One permanent's mana abilities. It can be used once.
struct Source {
    card: CardId,
    options: Vec<MadeBy>,
    /// Sources with a lower price are used first.
    price: (bool, bool, u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct MadeBy {
    ability: usize,
    kinds: u8,
    amount: i32,
}

/// Which abilities to use, the kind of mana each makes, and what is left in the pool after paying.
pub(crate) struct Plan {
    uses: Vec<(CardId, usize, usize)>,
    pool: [i32; 6],
}

enum Need {
    /// One mana of any of these kinds.
    Kind(u8),
    /// One mana of these kinds, or two of anything.
    KindOrTwo(u8),
}

struct Search<'a> {
    sources: &'a [Source],
    used: Vec<bool>,
    picks: Vec<(usize, MadeBy, usize)>,
}

impl Game {
    fn mana_sources(&self, p: PlayerId, exclude: &[CardId], allow_sacrifice: bool) -> Vec<Source> {
        let mut out = Vec::new();
        for &id in &self.battlefield {
            let c = self.card(id);
            if c.controller != p || c.tapped || exclude.contains(&id) {
                continue;
            }
            let creature = c.rules.is(CoreType::Creature);
            if creature && !c.settled && !self.has(id, Kw::Haste) {
                continue;
            }
            let ctx = self.ctx(id);
            let (mut options, mut sacrifices) = (Vec::new(), false);
            for (ability, a) in c.rules.activated.iter().enumerate() {
                if let Op::Mana(made) = &a.effect.op
                    && a.zone == Zone::Battlefield
                    && (allow_sacrifice || !a.cost.sacrifice_source)
                {
                    let amount = self.amount(&made.amount, &ctx, &[]);
                    if amount > 0 {
                        options.push(MadeBy { ability, kinds: made.kinds, amount });
                        sacrifices |= a.cost.sacrifice_source;
                    }
                }
            }
            if !options.is_empty() {
                let kinds = options.iter().fold(0, |k, o| k | o.kinds);
                out.push(Source { card: id, options, price: (sacrifices, creature, kinds.count_ones()) });
            }
        }
        out.sort_by_key(|s| s.price);
        out
    }

    pub(crate) fn plan(
        &self,
        mana: &ManaCost,
        x: i32,
        p: PlayerId,
        exclude: &[CardId],
        allow_sacrifice: bool,
    ) -> Option<Plan> {
        let (mut generic, mut needs) = (mana.generic.max(0), Vec::new());
        for s in &mana.symbols {
            if *s == ManaSymbol::X {
                generic += x;
            } else if s.mana_value() == 2 {
                needs.push(Need::KindOrTwo(s.kinds()));
            } else {
                needs.push(Need::Kind(s.kinds()));
            }
        }
        let pool = self.player(p).pool;
        if generic == 0 && needs.is_empty() {
            return Some(Plan { uses: Vec::new(), pool });
        }
        let sources = self.mana_sources(p, exclude, allow_sacrifice);
        let most = |s: &Source| s.options.iter().map(|o| o.amount).max().unwrap_or(0);
        let available = pool.iter().sum::<i32>() + sources.iter().map(most).sum::<i32>();
        if available < generic + i32::try_from(needs.len()).unwrap_or(i32::MAX) {
            return None;
        }
        // the pickiest symbols first
        needs.sort_by_key(|n| match n {
            Need::Kind(k) => k.count_ones(),
            Need::KindOrTwo(k) => 10 + k.count_ones(),
        });
        let mut search = Search { sources: &sources, used: vec![false; sources.len()], picks: Vec::new() };
        let pool = search.solve(&needs, generic, pool)?;
        let uses = search.picks.iter().map(|(s, o, kind)| (sources[*s].card, o.ability, *kind)).collect();
        Some(Plan { uses, pool })
    }

    /// Permanents that cannot make mana for a cost because the cost uses them itself.
    fn excluded(cost: &Cost, source: CardId) -> Vec<CardId> {
        if cost.tap || cost.sacrifice_source { vec![source] } else { Vec::new() }
    }

    pub(crate) fn can_pay(&self, cost: &Cost, x: i32, p: PlayerId, ctx: &Ctx) -> bool {
        let id = ctx.source.obj.id;
        let c = self.card(id);
        let on_battlefield = c.zone == Zone::Battlefield;
        if cost.tap {
            let sick = c.rules.is(CoreType::Creature) && !c.settled && !self.has(id, Kw::Haste);
            if !on_battlefield || c.tapped || sick {
                return false;
            }
        }
        if cost.sacrifice_source && !on_battlefield || cost.exile_from_grave && c.zone != Zone::Graveyard {
            return false;
        }
        if let Some(life) = &cost.life
            && self.player(p).life < self.amount(life, ctx, &[])
        {
            return false;
        }
        if cost.sacrifice.as_ref().is_some_and(|(n, _)| self.sacrificable(cost, p, ctx).len() < *n)
            || cost.discard.as_ref().is_some_and(|(n, _)| self.discardable(cost, p, ctx).len() < *n)
        {
            return false;
        }
        if let Some((kind, n)) = &cost.remove_counters
            && self.snap(id).counters(kind) < *n
        {
            return false;
        }
        self.plan(&cost.mana, x, p, &Self::excluded(cost, id), cost.sacrifice.is_none()).is_some()
    }

    fn sacrificable(&self, cost: &Cost, p: PlayerId, ctx: &Ctx) -> Vec<CardId> {
        let Some((_, filter)) = &cost.sacrifice else { return Vec::new() };
        let mut list = self.find(Zone::Battlefield, filter, ctx);
        list.retain(|id| self.card(*id).controller == p && !(cost.sacrifice_source && *id == ctx.source.obj.id));
        list
    }

    fn discardable(&self, cost: &Cost, p: PlayerId, ctx: &Ctx) -> Vec<CardId> {
        let Some((_, filter)) = &cost.discard else { return Vec::new() };
        let hand = self.player(p).hand.iter().copied();
        hand.filter(|id| *id != ctx.source.obj.id && self.matches(filter, &self.snap(*id), ctx)).collect()
    }

    /// Pays a cost that [`Game::can_pay`] allowed. False if it turns out to be impossible.
    pub(crate) fn pay(
        &mut self,
        io: &mut [Box<dyn Agent + '_>],
        cost: &Cost,
        x: i32,
        p: PlayerId,
        ctx: &Ctx,
    ) -> Result<bool, Stop> {
        if !self.can_pay(cost, x, p, ctx) {
            return Ok(false);
        }
        let id = ctx.source.obj.id;
        let choose = |list: Vec<CardId>| list.into_iter().map(Choice::Card).collect::<Vec<_>>();
        let to_sacrifice = match &cost.sacrifice {
            Some((n, _)) => {
                let choices = choose(self.sacrificable(cost, p, ctx));
                self.ask_cards(io, p, Question::Sacrifice, Some(id), choices, *n, *n)?
            }
            None => Vec::new(),
        };
        let to_discard = match &cost.discard {
            Some((n, _)) => {
                let choices = choose(self.discardable(cost, p, ctx));
                self.ask_cards(io, p, Question::Discard, Some(id), choices, *n, *n)?
            }
            None => Vec::new(),
        };
        let Some(plan) = self.plan(&cost.mana, x, p, &Self::excluded(cost, id), cost.sacrifice.is_none()) else {
            return Ok(false);
        };
        for (card, ability, _) in plan.uses {
            self.tap(card);
            if self.card(card).rules.activated[ability].cost.sacrifice_source {
                self.sacrifice(&[card]);
            }
        }
        self.player_mut(p).pool = plan.pool;
        if cost.tap {
            self.tap(id);
        }
        if let Some(life) = &cost.life {
            let n = self.amount(life, ctx, &[]);
            self.lose_life(p, n);
        }
        if let Some((kind, n)) = &cost.remove_counters {
            self.add_counters(id, kind, -n);
        }
        if cost.sacrifice_source {
            self.sacrifice(&[id]);
        }
        self.sacrifice(&to_sacrifice);
        self.discard(&to_discard);
        if cost.exile_from_grave {
            self.move_cards(&[id], Zone::Exile);
        }
        Ok(true)
    }

    pub(crate) fn tap(&mut self, id: CardId) {
        if !self.card(id).tapped {
            self.card_mut(id).tapped = true;
            self.tapped_event(id);
        }
    }

    pub(crate) fn target_card(&self, t: Target) -> Option<CardId> {
        match t {
            Target::Card(o) if self.is_current(o) => Some(o.id),
            _ => None,
        }
    }
}

impl Search<'_> {
    /// Returns the pool that is left once everything is paid.
    fn solve(&mut self, needs: &[Need], generic: i32, pool: [i32; 6]) -> Option<[i32; 6]> {
        let Some((need, rest)) = needs.split_first() else { return self.pay_generic(generic, pool) };
        let (Need::Kind(kinds) | Need::KindOrTwo(kinds)) = need;
        for kind in (0..6).filter(|k| kinds & (1 << k) != 0 && pool[*k] > 0) {
            let mut pool = pool;
            pool[kind] -= 1;
            if let Some(left) = self.solve(rest, generic, pool) {
                return Some(left);
            }
        }
        let mut tried: Vec<&[MadeBy]> = Vec::new();
        let sources = self.sources;
        for (i, source) in sources.iter().enumerate() {
            // identical sources fail identically
            if self.used[i] || tried.contains(&&source.options[..]) {
                continue;
            }
            tried.push(&source.options);
            for option in &source.options {
                for kind in (0..6).filter(|k| kinds & option.kinds & (1 << k) != 0) {
                    let mut pool = pool;
                    pool[kind] += option.amount - 1;
                    self.used[i] = true;
                    self.picks.push((i, *option, kind));
                    if let Some(left) = self.solve(rest, generic, pool) {
                        return Some(left);
                    }
                    self.picks.pop();
                    self.used[i] = false;
                }
            }
        }
        match need {
            Need::KindOrTwo(_) => self.solve(rest, generic + 2, pool),
            Need::Kind(_) => None,
        }
    }

    fn pay_generic(&mut self, generic: i32, mut pool: [i32; 6]) -> Option<[i32; 6]> {
        let picked = self.picks.len();
        for (i, source) in self.sources.iter().enumerate() {
            if pool.iter().sum::<i32>() >= generic {
                break;
            }
            if !self.used[i] {
                let best = source.options.iter().max_by_key(|o| o.amount)?;
                let kind = best.kinds.trailing_zeros() as usize;
                pool[kind] += best.amount;
                self.used[i] = true;
                self.picks.push((i, *best, kind));
            }
        }
        if pool.iter().sum::<i32>() < generic {
            for (i, ..) in self.picks.drain(picked..) {
                self.used[i] = false;
            }
            return None;
        }
        let mut owed = generic;
        // keep colours, spend colourless
        for kind in (0..6).rev() {
            let spent = owed.min(pool[kind]);
            pool[kind] -= spent;
            owed -= spent;
        }
        Some(pool)
    }
}
