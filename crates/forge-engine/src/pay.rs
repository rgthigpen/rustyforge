//! Paying costs. Mana is paid automatically: the player decides what to pay for, not how.

use forge_cards::CoreType;
use forge_cards::mana::{ManaCost, ManaSymbol};

use crate::decide::{Agent, Choice, ManaSource, Question};
use crate::replace::{Attempt, What};
use crate::rules::{Cost, CounterKind, Filter, Kw, Op, Zone};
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
    /// The pool just before paying.
    made: [i32; 6],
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

impl Cost {
    /// This and whatever has to be paid after it.
    fn parts(&self) -> impl Iterator<Item = &Self> {
        std::iter::successors(Some(self), |c| c.also.as_deref())
    }
}

/// So many out of these cards.
type Wanted = (usize, Vec<CardId>);

/// Whether so many different cards can be taken out of each list. Any of the lists together need as
/// many cards as they want together (Hall's theorem).
fn enough(wants: impl Iterator<Item = Wanted>) -> bool {
    let wants: Vec<_> = wants.collect();
    (1..1usize << wants.len()).all(|some| {
        let some = wants.iter().enumerate().filter(|(i, _)| some & (1 << i) != 0).map(|(_, w)| w);
        let (mut n, mut cards) = (0, Vec::<CardId>::new());
        for (wanted, list) in some {
            n += wanted;
            cards.extend(list);
        }
        cards.sort_unstable();
        cards.dedup();
        cards.len() >= n
    })
}

impl Game {
    fn mana_sources(&self, p: PlayerId, exclude: &[CardId], allow_sacrifice: bool) -> Vec<Source> {
        let mut out = Vec::new();
        for &id in &self.battlefield {
            let c = self.card(id);
            if c.controller != p || c.tapped || !c.detained.is_empty() || exclude.contains(&id) {
                continue;
            }
            let creature = c.rules.is(CoreType::Creature);
            if creature && !c.settled && !self.has(id, Kw::Haste) || self.cant_activate(p, id, true) {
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
        self.plan_with(mana, x, p, exclude, allow_sacrifice, None)
    }

    /// Like [`Game::plan`], but using exactly the permanents in `only` if that is given.
    fn plan_with(
        &self,
        mana: &ManaCost,
        x: i32,
        p: PlayerId,
        exclude: &[CardId],
        allow_sacrifice: bool,
        only: Option<&[ManaSource]>,
    ) -> Option<Plan> {
        let (generic, mut needs) = needs(mana, x);
        let pool = self.player(p).pool;
        if generic == 0 && needs.is_empty() && only.is_none_or(<[_]>::is_empty) {
            return Some(Plan { uses: Vec::new(), pool, made: pool });
        }
        let mut sources = self.mana_sources(p, exclude, allow_sacrifice);
        if let Some(only) = only {
            sources.retain_mut(|s| {
                let Some(wanted) = only.iter().find(|o| o.card == s.card) else { return false };
                let abilities = &self.card(s.card).rules.activated;
                s.options.retain(|o| {
                    o.kinds & (1 << wanted.kind) != 0 && abilities[o.ability].cost.sacrifice_source == wanted.sacrificed
                });
                s.options.iter_mut().for_each(|o| o.kinds = 1 << wanted.kind);
                let most = s.options.iter().map(|o| o.amount).max();
                s.options.retain(|o| !wanted.most || Some(o.amount) == most);
                !s.options.is_empty()
            });
        }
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
        let mut pool = search.solve(&needs, generic, pool)?;
        if only.is_some() {
            for (i, source) in sources.iter().enumerate().filter(|(i, _)| !search.used[*i]) {
                let option = source.options[0];
                let kind = option.kinds.trailing_zeros() as usize;
                pool[kind] += option.amount;
                search.picks.push((i, option, kind));
            }
        }
        let uses = search.picks.iter().map(|(s, o, kind)| (sources[*s].card, o.ability, *kind)).collect();
        let mut made = self.player(p).pool;
        for (_, option, kind) in &search.picks {
            made[*kind] += option.amount;
        }
        Some(Plan { uses, pool, made })
    }

    /// The plan that uses exactly these permanents and leaves `wanted`, if there is one. A permanent can
    /// have several abilities that make the same mana, and then only what is left tells which was used.
    fn plan_like(
        &self,
        mana: &ManaCost,
        x: i32,
        p: PlayerId,
        exclude: &[CardId],
        only: &[ManaSource],
        wanted: Option<[i32; 6]>,
    ) -> Option<Plan> {
        let plan = |only: &[ManaSource]| self.plan_with(mana, x, p, exclude, true, Some(only));
        let first = plan(only)?;
        let Some(wanted) = wanted.filter(|w| !first.can_leave(*w, mana, x)) else { return Some(first) };
        let mut only = only.to_vec();
        for i in 0..only.len() {
            only[i].most = true;
            if let Some(found) = plan(&only).filter(|found| found.can_leave(wanted, mana, x)) {
                return Some(found);
            }
        }
        Some(first)
    }

    /// Permanents that cannot make mana for a cost because the cost uses them itself.
    fn excluded(cost: &Cost, source: CardId) -> Vec<CardId> {
        if cost.tap || cost.sacrifice_source || cost.exile_source { vec![source] } else { Vec::new() }
    }

    pub(crate) fn can_pay(&self, cost: &Cost, x: i32, p: PlayerId, ctx: &Ctx) -> bool {
        let id = ctx.source.obj.id;
        let c = self.card(id);
        let on_battlefield = c.zone == Zone::Battlefield;
        // what a triggered ability comes from can be gone by the time it is paid for
        let uses_source = cost.tap || cost.sacrifice_source || cost.exile_from_grave || cost.remove_counters.is_some();
        if uses_source && !self.is_current(ctx.source.obj) {
            return false;
        }
        if cost.tap {
            let sick = c.rules.is(CoreType::Creature) && !c.settled && !self.has(id, Kw::Haste);
            if !on_battlefield || c.tapped || sick {
                return false;
            }
        }
        if cost.sacrifice_source && (!on_battlefield || self.cant_sacrifice(id))
            || (cost.exile_source || cost.add_counters.is_some()) && !on_battlefield
            || cost.exile_from_grave && c.zone != Zone::Graveyard
        {
            return false;
        }
        let life: i32 = cost.parts().filter_map(|c| c.life.as_ref()).map(|life| self.amount(life, ctx, &[])).sum();
        if life > 0 && (self.player(p).life < life || self.cant_pay_life(p)) {
            return false;
        }
        let wants = |list: &dyn Fn(&Cost) -> Option<Wanted>| enough(cost.parts().filter_map(list));
        if !(self.can_sacrifice(cost, p, ctx, &[])
            && wants(&|c| c.discard.as_ref().map(|(n, _)| (*n, self.discardable(c, p, ctx))))
            && wants(&|c| c.exile_graves.as_ref().map(|(n, _)| (*n, self.exilable(c, p, ctx))))
            && wants(&|c| c.exile_hand.as_ref().map(|(n, f)| (*n, self.others_in_hand(f, p, ctx))))
            && wants(&|c| c.exile_either.as_ref().map(|(n, f)| (*n, self.either(f, p, ctx))))
            && wants(&|c| c.returns.as_ref().map(|(n, f)| (*n, self.returnable(f, p, ctx)))))
        {
            return false;
        }
        let energy_paid: i32 = cost.parts().filter_map(|c| c.energy.as_ref()).map(|n| self.amount(n, ctx, &[])).sum();
        if energy_paid > 0 && self.count_on(Target::Player(p), &energy()) < energy_paid {
            return false;
        }
        let counters = |(kind, _): &(CounterKind, i32)| {
            let same = cost.parts().filter_map(|c| c.remove_counters.as_ref()).filter(|(k, _)| k == kind);
            self.snap(id).counters(kind) < same.map(|(_, n)| n).sum()
        };
        if cost.parts().filter_map(|c| c.remove_counters.as_ref()).any(counters) {
            return false;
        }
        self.plan_cost(cost, x, p, ctx).is_some()
    }

    /// Mana for a whole cost. Something sacrificed for mana cannot also be the sacrifice.
    fn plan_cost(&self, cost: &Cost, x: i32, p: PlayerId, ctx: &Ctx) -> Option<Plan> {
        let excluded = Self::excluded(cost, ctx.source.obj.id);
        if cost.parts().all(|c| c.sacrifice.is_none()) {
            return self.plan(&cost.mana, x, p, &excluded, true);
        }
        self.plan(&cost.mana, x, p, &excluded, false).or_else(|| {
            let plan = self.plan(&cost.mana, x, p, &excluded, true)?;
            let used: Vec<_> = plan.uses.iter().map(|(card, ..)| *card).collect();
            self.can_sacrifice(cost, p, ctx, &used).then_some(plan)
        })
    }

    /// Whether there is enough to sacrifice besides what is `used` for something else.
    fn can_sacrifice(&self, cost: &Cost, p: PlayerId, ctx: &Ctx, used: &[CardId]) -> bool {
        enough(cost.parts().filter_map(|c| {
            let (n, _) = c.sacrifice.as_ref()?;
            let mut list = self.sacrificable(c, p, ctx);
            list.retain(|id| !used.contains(id) && !(cost.sacrifice_source && *id == ctx.source.obj.id));
            Some((*n, list))
        }))
    }

    fn sacrificable(&self, cost: &Cost, p: PlayerId, ctx: &Ctx) -> Vec<CardId> {
        let Some((_, filter)) = &cost.sacrifice else { return Vec::new() };
        let mut list = self.find(Zone::Battlefield, filter, ctx);
        list.retain(|id| self.card(*id).controller == p && !(cost.sacrifice_source && *id == ctx.source.obj.id));
        list.retain(|id| !self.cant_sacrifice(*id));
        list
    }

    fn discardable(&self, cost: &Cost, p: PlayerId, ctx: &Ctx) -> Vec<CardId> {
        let Some((_, filter)) = &cost.discard else { return Vec::new() };
        let hand = self.player(p).hand.iter().copied();
        hand.filter(|id| *id != ctx.source.obj.id && self.matches(filter, &self.snap(*id), ctx)).collect()
    }

    fn others_in_hand(&self, filter: &Filter, p: PlayerId, ctx: &Ctx) -> Vec<CardId> {
        let hand = self.player(p).hand.iter().copied();
        hand.filter(|id| *id != ctx.source.obj.id && self.matches(filter, &self.snap(*id), ctx)).collect()
    }

    fn either(&self, filter: &Filter, p: PlayerId, ctx: &Ctx) -> Vec<CardId> {
        let own = self.battlefield.iter().copied().filter(|id| self.card(*id).controller == p);
        let all = own.chain(self.player(p).graveyard.iter().copied());
        all.filter(|id| *id != ctx.source.obj.id && self.matches(filter, &self.snap(*id), ctx)).collect()
    }

    fn returnable(&self, filter: &Filter, p: PlayerId, ctx: &Ctx) -> Vec<CardId> {
        let mut list = self.find(Zone::Battlefield, filter, ctx);
        list.retain(|id| self.card(*id).controller == p);
        list
    }

    fn exilable(&self, cost: &Cost, p: PlayerId, ctx: &Ctx) -> Vec<CardId> {
        let Some((_, filter)) = &cost.exile_graves else { return Vec::new() };
        // the source can be one of them, unless it has to be exiled besides them
        let besides = cost.exile_from_grave.then_some(ctx.source.obj.id);
        let cards = self.player(p).graveyard.iter().copied();
        cards.filter(|id| Some(*id) != besides && self.matches(filter, &self.snap(*id), ctx)).collect()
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
        // in the order Forge pays: tapping, mana, life, counters, discarding, sacrificing
        let id = ctx.source.obj.id;
        let chosen = io[usize::from(p.0)].mana_sources(self, p);
        let excluded = Self::excluded(cost, id);
        let wanted = io[usize::from(p.0)].mana_left(self, p);
        let plan = match &chosen {
            Some(only) => self.plan_like(&cost.mana, x, p, &excluded, only, wanted),
            None => self.plan_cost(cost, x, p, ctx),
        };
        let Some(plan) = plan else { return Ok(false) };
        if cost.tap {
            self.tap(id);
        }
        // looked up first, as one that is sacrificed can be what gave another its ability
        let spent = |g: &Self, card, ability: usize| g.card(card).rules.activated[ability].cost.sacrifice_source;
        let uses: Vec<_> = plan.uses.iter().map(|(card, ability, _)| (*card, spent(self, *card, *ability))).collect();
        for (card, sacrificed) in uses {
            self.tap(card);
            if sacrificed {
                // Java: `CostPartWithList.executePayment`. Each mana ability is paid for on its own.
                self.collect_triggers(false);
                self.sacrifice(io, &[card])?;
                self.moves_event();
            }
        }
        self.player_mut(p).pool = wanted.filter(|w| plan.can_leave(*w, &cost.mana, x)).unwrap_or(plan.pool);
        for part in cost.parts() {
            if !self.pay_part(io, part, p, ctx)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Everything but the mana and tapping.
    fn pay_part(&mut self, io: &mut [Box<dyn Agent + '_>], cost: &Cost, p: PlayerId, ctx: &Ctx) -> Result<bool, Stop> {
        let id = ctx.source.obj.id;
        let choose = |list: Vec<CardId>| list.into_iter().map(Choice::Card).collect::<Vec<_>>();
        if let Some(life) = &cost.life {
            let n = self.amount(life, ctx, &[]);
            self.lose_life(io, p, n)?;
        }
        if let Some(n) = &cost.energy {
            let n = self.amount(n, ctx, &[]);
            self.remove_player_counters(p, &energy(), n);
        }
        if let Some((kind, n)) = &cost.remove_counters {
            self.remove_counters(id, kind, *n);
        }
        if let Some((kind, n)) = &cost.add_counters {
            self.add_counters(io, p, id, kind, *n)?;
        }
        // costs are paid one after the other, so each sees what the one before left
        self.reset_triggers();
        if let Some((n, _)) = &cost.discard {
            let choices = choose(self.discardable(cost, p, ctx));
            let cards = self.ask_cards(io, p, Question::Discard, Some(id), choices, *n, *n)?;
            self.discard(io, &cards)?;
            self.moves_event();
        }
        if let Some((n, filter)) = &cost.returns {
            let choices = choose(self.returnable(filter, p, ctx));
            if choices.len() < *n {
                return Ok(false);
            }
            let cards = self.ask_cards(io, p, Question::Return, Some(id), choices, *n, *n)?;
            if let Some(combat) = &mut self.combat {
                let returned = combat.attacks.iter().filter(|a| cards.contains(&a.attacker.id));
                let returned: Vec<_> = returned.map(|a| (ctx.source.obj, a.defender)).collect();
                combat.stand_ins.extend(returned);
            }
            self.move_cards(io, &cards, Zone::Hand)?;
        }
        self.reset_triggers();
        if cost.sacrifice_source {
            self.sacrifice(io, &[id])?;
            self.moves_event();
        }
        self.reset_triggers();
        if let Some((n, _)) = &cost.sacrifice {
            let choices = choose(self.sacrificable(cost, p, ctx));
            if choices.len() < *n {
                return Ok(false);
            }
            let cards = self.ask_cards(io, p, Question::Sacrifice, Some(id), choices, *n, *n)?;
            self.sacrifice(io, &cards)?;
            self.moves_event();
        }
        if cost.exile_source {
            self.move_cards(io, &[id], Zone::Exile)?;
        }
        if let Some((n, filter)) = &cost.exile_either {
            let choices = choose(self.either(filter, p, ctx));
            if choices.len() < *n {
                return Ok(false);
            }
            let cards = self.ask_cards(io, p, Question::Exile, Some(id), choices, *n, *n)?;
            self.move_cards(io, &cards, Zone::Exile)?;
        }
        if let Some((n, filter)) = &cost.exile_hand {
            let choices = choose(self.others_in_hand(filter, p, ctx));
            let cards = self.ask_cards(io, p, Question::Exile, Some(id), choices, *n, *n)?;
            self.move_cards(io, &cards, Zone::Exile)?;
        }
        if let Some((n, _)) = &cost.exile_graves {
            let choices = choose(self.exilable(cost, p, ctx));
            if choices.len() < *n {
                return Ok(false);
            }
            let cards = self.ask_cards(io, p, Question::Exile, Some(id), choices, *n, *n)?;
            self.move_cards(io, &cards, Zone::Exile)?;
        }
        if cost.exile_from_grave {
            self.move_cards(io, &[id], Zone::Exile)?;
        }
        Ok(true)
    }

    /// True if it was not tapped already.
    pub(crate) fn tap(&mut self, id: CardId) -> bool {
        let taps = !self.card(id).tapped;
        if taps {
            self.card_mut(id).tapped = true;
            self.tapped_event(id);
        }
        taps
    }

    /// Whether a tapped permanent would untap, in the untap step of `step` if that is why.
    pub(crate) fn can_untap(&self, id: CardId, step: Option<PlayerId>) -> bool {
        let card = self.card(id);
        if !card.tapped || step.is_some() && self.has(id, Kw::StaysTapped) {
            return false;
        }
        let event = Attempt {
            what: What::Untap(step),
            affected: Target::Card(self.obj(id)),
            card: Some(self.snap(id)),
            outcome: None,
            counting: None,
        };
        !self.cant_happen(&event)
    }

    pub(crate) fn target_card(&self, t: Target) -> Option<CardId> {
        match t {
            Target::Card(o) if self.is_current(o) => Some(o.id),
            _ => None,
        }
    }
}

fn energy() -> CounterKind {
    CounterKind::Named("ENERGY".into())
}

/// Generic mana and everything else a cost needs.
fn needs(mana: &ManaCost, x: i32) -> (i32, Vec<Need>) {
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
    (generic, needs)
}

fn spends_all(needs: &[Need], generic: i32, pool: [i32; 6]) -> bool {
    let Some((need, rest)) = needs.split_first() else { return pool.iter().sum::<i32>() == generic };
    let (Need::Kind(kinds) | Need::KindOrTwo(kinds)) = need;
    let one = (0..6).filter(|k| kinds & (1 << k) != 0 && pool[*k] > 0).any(|k| {
        let mut pool = pool;
        pool[k] -= 1;
        spends_all(rest, generic, pool)
    });
    one || matches!(need, Need::KindOrTwo(_)) && spends_all(rest, generic + 2, pool)
}

impl Plan {
    /// Whether this much mana can be left after paying with everything the plan makes.
    fn can_leave(&self, wanted: [i32; 6], mana: &ManaCost, x: i32) -> bool {
        let spent: [i32; 6] = std::array::from_fn(|k| self.made[k] - wanted[k]);
        spent.iter().all(|n| *n >= 0) && spend_exactly(mana, x, spent)
    }
}

/// Whether exactly this mana pays for the cost.
fn spend_exactly(mana: &ManaCost, x: i32, pool: [i32; 6]) -> bool {
    let (generic, needs) = needs(mana, x);
    spends_all(&needs, generic, pool)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_card_does_not_pay_twice() {
        let list = |ids: &[u32]| ids.iter().map(|id| CardId(*id)).collect::<Vec<_>>();
        assert!(enough([(1, list(&[1])), (1, list(&[1, 2]))].into_iter()));
        assert!(!enough([(1, list(&[1])), (1, list(&[1]))].into_iter()));
        assert!(!enough([(2, list(&[1, 2])), (1, list(&[2]))].into_iter()));
        assert!(enough(std::iter::empty()));
    }
}
