//! Finding a way to pay for mana costs: what to tap, in which order, and what to spend.
//!
//! Players decide what to pay for, not how. Forge's AI has its own preferences; when a game of it is
//! replayed, the recording says what it used and nothing here is asked.

use std::sync::Arc;

use rf_cards::{CoreType, Supertype};

use crate::cost::{Bill, Of, Owed};
use crate::decide::{Agent, Choice, Question};
use crate::events::Happened;
use crate::rules::{
    ANY_COLOR, Activated, Alt, Amount, COLORLESS_MANA, Cost, Defined, Effect, Event, Extras, Kinds, Kw, Like, ManaSpec,
    Op, Part, Pay, Produced, SaFilter, Static, Valid, What, Zone,
};
use crate::state::{AbilityKind, AbilityRef, CardId, Ctx, Game, Mana, PlayerId, Root, Snap, Step};
use crate::statics::{Law, Rule};
use crate::turn::Stop;
use rf_cards::mana::{Colors, ManaSymbol};

/// Kinds of mana, and a seventh that only pays for generic costs: tapped or exiled helpers.
const KINDS: usize = 7;
const GENERIC_ONLY: u8 = 1 << 6;
/// A kind may be snow, and it may be good only for what is being paid for in the end.
const SNOW: usize = 1;
const LAST_ONLY: usize = 2;
/// It may not pay for generic mana.
const COLORED_ONLY: usize = 4;
const SLOTS: usize = KINDS * 8;
/// All the flags: mana that can only be spent here first, snow last.
const FLAGS: [usize; 8] = {
    let (c, l, s) = (COLORED_ONLY, LAST_ONLY, SNOW);
    [c | l, c, l, 0, c | l | s, c | s, l | s, s]
};
type Slots = [i16; SLOTS];

/// Filters whose own cost is paid on the way.
const MOST_STAGES: usize = 3;

/// How long to look for a way to pay before saying there is none. Real costs need far less.
const SIMPLE_STEPS: u32 = 5_000;
const FILTER_STEPS: u32 = 5_000;

/// One use of a mana ability.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManaUse {
    pub card: CardId,
    /// Which of the card's activated abilities.
    pub ability: usize,
    /// The kinds of mana to choose where there is a choice, in order. Empty to be asked.
    pub made: Vec<usize>,
    pub x: i32,
}

/// Mana to spend, by [`Slots`].
#[derive(Clone, Debug)]
pub(crate) struct Spend(Slots);

#[derive(Clone, Debug, Default)]
pub(crate) struct Plan {
    /// Tapped or exiled, and the symbol that pays for, if it is not a generic one.
    pub helpers: Vec<(CardId, Option<usize>)>,
    /// What to use, and what each pays for its own mana cost.
    pub uses: Vec<(ManaUse, Option<Spend>)>,
    pub spend: Option<Spend>,
    /// Phyrexian symbols paid with life.
    pub life: i32,
}

/// Mana made by one way of using an ability. Each entry is the kinds it can be.
type Output = Vec<u8>;

#[derive(Clone, Debug, PartialEq)]
struct Way {
    ability: usize,
    x: i32,
    outputs: Vec<Output>,
    /// How many entries of the output are chosen rather than fixed, for `ManaUse::made`.
    different: bool,
    flags: usize,
    /// What has to be paid first.
    owed: Option<Owed>,
    price: u8,
}

/// Which source, which way of using it and which output of that.
type Filter = (usize, usize, usize);

/// Something that can be used once for mana.
struct Source {
    card: CardId,
    ways: Vec<Way>,
    helper: bool,
    price: (u8, bool, u32),
}

#[derive(Clone, Copy)]
struct Need {
    stage: usize,
    /// The kinds of mana that pay for it, and those that the symbol itself names.
    kinds: u8,
    named: u8,
    /// The kinds of snow mana that do.
    snow_kinds: u8,
    snow: bool,
    /// No two of these are paid for with the same color.
    unlike: bool,
    or: Or,
}

impl Need {
    /// Which of these kinds pay for it. What helps without being mana cannot be spent as another kind.
    fn paid_by(&self, kinds: u8, flags: usize) -> u8 {
        kinds & if kinds & GENERIC_ONLY != 0 { self.named } else { self.kinds_with(flags) }
    }

    fn kinds_with(&self, flags: usize) -> u8 {
        if flags & SNOW != 0 { self.snow_kinds } else { self.kinds }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Or {
    Nothing,
    TwoGeneric,
    Life,
}

#[derive(Clone)]
struct State {
    /// What there is. Mana made by a filter is only there for later stages.
    pools: [Slots; MOST_STAGES + 1],
    /// Mana whose kind is still open: the kinds, the flags, since which stage, and which pick and
    /// which of its mana it is.
    open: Vec<(u8, usize, usize, usize, usize)>,
    spent: [Slots; MOST_STAGES + 1],
    generic: [i32; MOST_STAGES + 1],
    life: i32,
    /// The colors that were spent on an X that takes each only once.
    on_x: u8,
}

impl State {
    /// Whether this kind of mana can still pay for that.
    fn is_new(&self, need: &Need, kind: usize) -> bool {
        !need.unlike || self.on_x & (1 << kind) == 0
    }

    fn pay(&mut self, need: &Need, kind: usize, flags: usize) {
        self.spent[need.stage][kind + KINDS * flags] += 1;
        if need.unlike {
            self.on_x |= 1 << kind;
        }
    }
}

struct Pick {
    source: usize,
    way: usize,
    made: Vec<u8>,
}

struct Search<'a> {
    sources: &'a [Source],
    used: Vec<bool>,
    picks: Vec<Pick>,
    /// The stage of what is being paid for in the end.
    last: usize,
    /// Whether special mana can also pay for the mana abilities before that.
    early: bool,
    most_life: i32,
    /// Gives up after this many steps.
    left: &'a mut u32,
}

impl Mana {
    fn slot(&self, last_only: bool) -> usize {
        let colored_only = self.spec.as_ref().is_some_and(|s| s.colored_only);
        let flags = usize::from(self.snow) * SNOW + usize::from(last_only) * LAST_ONLY;
        self.kind + KINDS * (flags + usize::from(colored_only) * COLORED_ONLY)
    }
}

impl Game {
    /// Whether `p` may tap this land, which somebody else controls, for mana. Java: `GameActionUtil.getAlternativeCosts`.
    pub(crate) fn tappable_with_piracy(&self, p: PlayerId, id: CardId) -> bool {
        let c = self.card(id);
        c.zone == Zone::Battlefield
            && c.controller != p
            && self.player(p).kws.has(Kw::Piracy)
            && c.rules.is(CoreType::Land)
    }

    /// Whether this mana may be spent on that (Java: `meetsManaRestrictions`).
    pub(crate) fn may_spend(&self, mana: &Mana, bill: &Bill<'_>) -> bool {
        mana.spec.as_ref().is_none_or(|spec| self.spec_allows(spec, &mana.source, bill))
            && (mana.spec.as_ref().is_some_and(|spec| spec.from_anything) || self.takes_mana_from(&mana.source, bill))
    }

    /// Java: `SpellAbility.allowsPayingWithShard`.
    fn takes_mana_from(&self, source: &Arc<Snap>, bill: &Bill<'_>) -> bool {
        let card = &bill.ctx.source;
        !bill.is_spell()
            || card.rules.statics.iter().all(|s| match &**s {
                Static::Law(Law { rule: Rule::ManaFrom { source: f, others, other_cost }, .. }) => {
                    // `GameActionUtil.addOptionalCosts` copies the spell without what it was told about mana
                    let lost = || {
                        card.cast.is_none_or(|c| c.alt != Some(Alt::AltCost)) || bill.ctx.extras != Extras::default()
                    };
                    *other_cost && lost() || self.matches(f, source, bill.ctx) != *others
                }
                _ => true,
            })
    }

    fn spec_allows(&self, spec: &ManaSpec, source: &Arc<Snap>, bill: &Bill<'_>) -> bool {
        spec.only.is_empty() || {
            let ctx = self.ctx_of(Arc::clone(source));
            spec.only.iter().any(|f| self.sa_matches(f, bill, &ctx))
        }
    }

    /// The pool as far as it can pay for this.
    fn usable_pool(&self, bill: &Bill<'_>) -> Slots {
        let mut out = [0; SLOTS];
        for m in self.player(bill.payer).pool.iter().filter(|m| self.may_spend(m, bill)) {
            out[m.slot(m.spec.is_some())] += 1;
        }
        out
    }

    /// Takes what was planned out of the pool.
    pub(crate) fn spend(&mut self, bill: &Bill<'_>, spend: &Spend) -> Option<Vec<Mana>> {
        let mut out = Vec::new();
        for (slot, n) in spend.0.iter().enumerate() {
            for _ in 0..*n {
                let fits = |m: &&Mana| m.slot(m.spec.is_some()) == slot && self.may_spend(m, bill);
                let mana = self.player(bill.payer).pool.iter().find(fits)?.clone();
                let pool = &mut self.player_mut(bill.payer).pool;
                let at = pool.iter().position(|m| *m == mana)?;
                out.push(pool.remove(at));
            }
        }
        Some(out)
    }

    /// What in the pool pays for all of this, or `None` if it does not. Helps when a recording says
    /// what was made but not what was spent.
    pub(crate) fn spend_from_pool(&self, owed: &Owed, bill: &Bill<'_>, life: i32) -> Option<(Spend, i32)> {
        let plan = search(self.usable_pool(bill), &[], &[], false, owed, life, &mut { SIMPLE_STEPS })?;
        Some((plan.spend?, plan.life))
    }

    /// Finds out which abilities were used when a recording only says what was tapped and which kind
    /// of mana that made: together they have to make what is owed and what was left.
    pub(crate) fn settle_uses(&self, uses: &mut [ManaUse], owed: &Owed, left: [i32; 6], bill: &Bill<'_>) {
        let before = self.player(bill.payer).pool.len() as i32;
        let wanted = owed.mana_value() + left.iter().sum::<i32>() - before;
        let mut open: Vec<Vec<(usize, i32)>> = Vec::new();
        for u in uses.iter() {
            let rules = &self.card(u.card).rules;
            let Some(first) = rules.activated.get(u.ability) else { return };
            let kind = u.made.first().copied();
            let mut list = Vec::new();
            for (i, a) in rules.activated.iter().enumerate() {
                let alike = a.is_mana
                    && a.zone == first.zone
                    && a.cost.has(&Pay::Tap) == first.cost.has(&Pay::Tap)
                    && a.cost.uses_up_source() == first.cost.uses_up_source();
                if !alike || !self.usable_now(bill.payer, u.card, i, a) {
                    continue;
                }
                for w in self.mana_ways(u.card, i, a, bill) {
                    let own = w.owed.as_ref().map_or(0, Owed::mana_value);
                    let fits = |o: &&Output| kind.is_none_or(|k| o.first().is_some_and(|set| set & (1 << k) != 0));
                    list.extend(w.outputs.iter().find(fits).map(|o| (i, o.len() as i32 - own)));
                }
            }
            // what the recording suggests comes first
            list.sort_by_key(|(i, _)| *i != u.ability);
            open.push(list);
        }
        fn add_up(open: &[Vec<(usize, i32)>], wanted: i32, dead: &mut Vec<(usize, i32)>) -> Option<Vec<usize>> {
            let Some((first, rest)) = open.split_first() else { return (wanted == 0).then(Vec::new) };
            if dead.contains(&(open.len(), wanted)) {
                return None;
            }
            for (ability, n) in first {
                if let Some(mut found) = add_up(rest, wanted - n, dead) {
                    found.insert(0, *ability);
                    return Some(found);
                }
            }
            dead.push((open.len(), wanted));
            None
        }
        if let Some(found) = add_up(&open, wanted, &mut Vec::new()) {
            uses.iter_mut().zip(found).for_each(|(u, ability)| u.ability = ability);
        }
    }

    /// Whether exactly this mana pays, and how many Phyrexian symbols are then paid with life.
    pub(crate) fn pays_exactly(&self, owed: &Owed, mana: &[Mana], life: i32) -> Option<i32> {
        let mut pool = [0; SLOTS];
        mana.iter().for_each(|m| pool[m.slot(false)] += 1);
        let mut needs = Vec::new();
        add_needs(owed, 0, &mut needs);
        spends_all(&needs, owed.generic, &pool, life / 2, 0)
    }

    /// A way to pay. Cards in `avoid` are not used up, nor tapped if that is said.
    pub(crate) fn plan(&self, cost: &Cost, owed: &Owed, bill: &Bill<'_>, avoid: &[(CardId, bool)]) -> Option<Plan> {
        let pool = self.usable_pool(bill);
        if owed.is_nothing() {
            return Some(Plan { spend: Some(Spend([0; SLOTS])), ..Plan::default() });
        }
        let life = self.player(bill.payer).life;
        let sources = self.sources(cost, bill, avoid);
        let mut budget = SIMPLE_STEPS;
        if could_pay(&pool, &sources, owed, false)
            && let Some(plan) = search(pool, &sources, &[], false, owed, life, &mut budget)
        {
            return Some(plan);
        }
        if !could_pay(&pool, &sources, owed, true) {
            return None;
        }
        let mut filters: Vec<Filter> = Vec::new();
        for (i, s) in sources.iter().enumerate() {
            for (j, w) in s.ways.iter().enumerate().filter(|(_, w)| w.owed.is_some()) {
                // of several sizes only the largest
                if s.ways.iter().all(|o| o.ability != w.ability || o.x <= w.x) {
                    filters.extend((0..w.outputs.len()).map(|o| (i, j, o)));
                }
            }
        }
        let early = self.special_pays_early(&sources, &filters, bill);
        // as few filters as possible
        budget = FILTER_STEPS;
        for n in 1..=MOST_STAGES.min(filters.len()) {
            let mut chain = Vec::new();
            let mut attempt = |c: &[Filter]| search(pool, &sources, c, early, owed, life, &mut budget);
            if let Some(plan) = chains(&filters, n, &mut chain, &mut attempt) {
                return Some(plan);
            }
        }
        None
    }

    /// Whether all mana with restrictions that could be used here may be spent on all of these mana
    /// abilities as well. What helps to pay without being mana never can.
    fn special_pays_early(&self, sources: &[Source], filters: &[Filter], bill: &Bill<'_>) -> bool {
        if sources.iter().any(|s| s.helper) {
            return false;
        }
        let ability = |s: &Source, w: &Way| Arc::clone(&self.card(s.card).rules.activated[w.ability]);
        let mut specs: Vec<(Arc<ManaSpec>, Arc<Snap>)> = Vec::new();
        for m in self.player(bill.payer).pool.iter().filter(|m| self.may_spend(m, bill)) {
            specs.extend(m.spec.iter().map(|spec| (Arc::clone(spec), Arc::clone(&m.source))));
        }
        for s in sources {
            for w in s.ways.iter().filter(|w| w.flags & LAST_ONLY != 0) {
                specs.extend(ability(s, w).effect.chain().filter_map(|e| match &e.op {
                    Op::Mana(m) => Some((Arc::clone(m.spec.as_ref()?), self.snap(s.card))),
                    _ => None,
                }));
            }
        }
        !specs.is_empty()
            && filters.iter().all(|(i, j, _)| {
                let a = ability(&sources[*i], &sources[*i].ways[*j]);
                let ctx = Ctx { you: bill.payer, ..self.ctx(sources[*i].card) };
                let own = Bill { ctx: &ctx, payer: bill.payer, of: Of::Ability(&a), steps: Some(&[]) };
                specs.iter().all(|(spec, source)| self.spec_allows(spec, source, &own))
            })
    }

    fn sources(&self, cost: &Cost, bill: &Bill<'_>, avoid: &[(CardId, bool)]) -> Vec<Source> {
        let p = bill.payer;
        let mut out = Vec::new();
        let player = self.player(p);
        // a plane is kept by its owner and controlled by whoever has the turn (The Food Court, rec-p6200, game 68)
        let command: Vec<CardId> = self.players.iter().flat_map(|q| q.command.iter().copied()).collect();
        for (zone, cards) in [
            (Zone::Battlefield, &self.battlefield),
            (Zone::Hand, &player.hand),
            (Zone::Graveyard, &player.graveyard),
            (Zone::Command, &command),
        ] {
            for &id in cards {
                let c = self.card(id);
                let mine = c.controller == p || zone == Zone::Battlefield && self.tappable_with_piracy(p, id);
                if mine && c.rules.activated.iter().any(|a| a.is_mana && a.zone == zone) {
                    self.card_sources(id, zone, bill, avoid, &mut out);
                }
            }
        }
        let help = self.helpers(cost, bill);
        let free = |id: &CardId| avoid.iter().all(|(a, _)| a != id);
        let mut helper = |id: CardId, kinds: u8, price| {
            let way = Way {
                ability: 0,
                x: 0,
                outputs: vec![vec![kinds | GENERIC_ONLY]],
                different: false,
                flags: LAST_ONLY,
                owed: None,
                price: 0,
            };
            out.push(Source { card: id, ways: vec![way], helper: true, price: (price, false, 0) });
        };
        for id in help.exile.into_iter().filter(free) {
            helper(id, 0, 0);
        }
        for id in help.convoke.into_iter().filter(free) {
            helper(id, self.card(id).rules.colors.0, 2);
        }
        for id in help.improvise.into_iter().filter(free) {
            helper(id, 0, 2);
        }
        for id in help.water.into_iter().filter(free) {
            helper(id, 0, 2);
        }
        out.sort_by_key(|s| s.price);
        out
    }

    fn card_sources(&self, id: CardId, zone: Zone, bill: &Bill<'_>, avoid: &[(CardId, bool)], out: &mut Vec<Source>) {
        let c = self.card(id);
        let avoided = avoid.iter().find(|(a, _)| *a == id).map(|(_, tap)| *tap);
        let creature = c.rules.is(CoreType::Creature);
        let mut once: Vec<Way> = Vec::new();
        for (i, a) in c.rules.activated.iter().enumerate() {
            if !a.is_mana || a.zone != zone {
                continue;
            }
            let taps = a.cost.has(&Pay::Tap);
            let uses_up = a.cost.uses_up_source();
            // only what taps the land works for somebody else
            if c.controller != bill.payer && !taps {
                continue;
            }
            // paying with itself, or with what the cost needs for something else
            let own = matches!(bill.of, Of::Ability(b) if bill.source() == id && std::ptr::eq(b, &raw const **a));
            if own
                || a.not_while_paying
                || uses_up && avoided.is_some()
                || taps && avoided == Some(true)
                || !self.usable_now(bill.payer, id, i, a)
            {
                continue;
            }
            let ways = self.mana_ways(id, i, a, bill);
            if ways.is_empty() {
                continue;
            }
            if taps || uses_up || a.per_turn.is_some() {
                once.extend(ways);
                continue;
            }
            for _ in 0..self.times_usable(id, a, bill.payer) {
                let price = (ways[0].price, creature, kinds_of(&ways));
                out.push(Source { card: id, ways: ways.clone(), helper: false, price });
            }
        }
        if !once.is_empty() {
            once.sort_by_key(|w| w.price);
            let price = (once[0].price, creature, kinds_of(&once));
            out.push(Source { card: id, ways: once, helper: false, price });
        }
    }

    /// How often an ability that does not tap or use up its source could be used.
    fn times_usable(&self, id: CardId, a: &Activated, p: PlayerId) -> usize {
        let ctx = Ctx { you: p, ..self.ctx(id) };
        let bill = Bill { ctx: &ctx, payer: p, of: Of::Ability(a), steps: Some(&[]) };
        let times = a.cost.parts.iter().map(|part| {
            let n = usize::try_from(self.amount(&part.amount, &ctx, &[])).unwrap_or(0).max(1);
            match &part.pay {
                Pay::Life => usize::try_from(self.player(p).life).unwrap_or(0) / n,
                Pay::Counters(kind, What::Source) => {
                    let snap = self.snap(id);
                    let have =
                        kind.as_ref().map_or_else(|| snap.counters.iter().map(|(_, n)| n).sum(), |k| snap.counters(k));
                    usize::try_from(have).unwrap_or(0) / n
                }
                _ => self.payable_with(part, &bill).len() / n,
            }
        });
        times.min().unwrap_or(3).min(40)
    }

    /// Everything but the cost (Java: `SpellAbilityRestriction`).
    pub fn usable_now(&self, p: PlayerId, id: CardId, index: usize, a: &Activated) -> bool {
        let this = AbilityRef::activated(&self.card(id).rules, index);
        let used = self.uses(id, this);
        let ever = self.card(id).uses_ever.iter().find(|(r, _)| *r == this);
        let used_ever = ever.map_or(0, |(_, n)| *n);
        let limit = |n| self.activation_limit(p, &self.snap(id), a, n);
        if a.sorcery_speed && !self.sorcery_time(p) && !self.used_as_instant(p, id, a)
            || a.your_turn && self.active != p
            || a.opponents_turn && self.active == p
            || a.first_combat && self.combats_over > 0
            || a.per_turn.is_some_and(|n| used >= n)
            || self.card(id).rules.borrowed.iter().any(|b| b.is(a) && b.limit.is_some_and(|n| used >= n))
            || a.per_turn_counted
                .as_ref()
                .is_some_and(|n| i64::from(used) >= i64::from(self.amount(n, &self.ctx(id), &[])))
            || a.boast && used >= self.activation_limit(p, &self.snap(id), a, 1)
            || a.per_game.is_some_and(|n| used_ever >= if a.exhaust || a.power_up { limit(n) } else { n })
            || a.loyalty && !self.loyal_enough(id, a, self.used_loyalty(id))
            || !self.card(id).detained.is_empty()
        {
            return false;
        }
        if let Some(f) = &a.activator
            && !self.player_matches(f, p, &self.ctx(id))
        {
            return false;
        }
        if self.cant_activate(p, id, a) {
            return false;
        }
        a.conditions.is_empty() || {
            let root = self.card(id).rules.activated.get(index).cloned().map(Root::Activated);
            self.all_hold(&a.conditions, &Ctx { you: p, kind: AbilityKind::Activated, root, ..self.ctx(id) })
        }
    }

    /// How often its loyalty abilities were activated this turn.
    pub(crate) fn used_loyalty(&self, id: CardId) -> i32 {
        let c = self.card(id);
        let loyal = |i: &usize| c.rules.activated[*i].loyalty;
        let own: Vec<_> =
            (0..c.rules.activated.len()).filter(loyal).map(|i| AbilityRef::activated(&c.rules, i)).collect();
        c.uses.iter().filter(|(used, _)| own.contains(used)).map(|(_, n)| *n as i32).sum()
    }

    fn mana_ways(&self, id: CardId, index: usize, a: &Activated, bill: &Bill<'_>) -> Vec<Way> {
        let mut out = Vec::new();
        let most = if a.cost.asks_x() { 12 } else { 0 };
        for x in 0..=most {
            let mut ctx = Ctx { you: bill.payer, x, ..self.ctx(id) };
            let own = Bill { ctx: &ctx, payer: bill.payer, of: Of::Ability(a), steps: Some(&[]) };
            if !a.cost.parts.iter().all(|p| self.can_pay_part(p, &own)) {
                break;
            }
            let mana = &a.cost.mana;
            let owed = (mana.generic > 0 || !mana.symbols.is_empty()).then(|| self.owed(&a.cost, x, &own));
            let owed = owed.filter(|o| !o.is_nothing());
            // an ability that begins with choosing a color can make something else for each
            let picks = a.effect.chain().find_map(|e| if let Op::Act(act) = &e.op { act.colors() } else { None });
            let taps = a.cost.has(&Pay::Tap);
            let replaced = self.mana_is_replaced(id, taps);
            let made = a.effect.chain().filter(|e| self.all_hold(&e.conditions, &ctx)).filter_map(|e| match &e.op {
                Op::Mana(m) => Some(m),
                _ => None,
            });
            let made: Vec<_> = made.collect();
            let (mut different, mut flags) = (false, if is_snow(self, id) { SNOW } else { 0 });
            let mut usable = self.takes_mana_from(&ctx.source, bill);
            // the mana of a land that somebody else controls is for spells only. Java: `GameActionUtil.getAlternativeCosts`
            if self.card(id).controller != bill.payer {
                usable &= bill.is_spell();
                flags |= LAST_ONLY;
            }
            for m in &made {
                if let Some(spec) = &m.spec {
                    usable &= self.spec_allows(spec, &ctx.source, bill);
                    flags |= LAST_ONLY;
                    flags |= if spec.colored_only { COLORED_ONLY } else { 0 };
                }
                different |= matches!(m.kinds, Kinds::Different(_)) && m.each.is_none();
            }
            let mut outputs: Vec<Output> = Vec::new();
            let colors: Vec<_> = match picks {
                None => vec![None],
                Some(set) => (0..5).filter(|k| set & (1 << k) != 0).map(|k| Some(Colors(1 << k))).collect(),
            };
            for color in colors {
                ctx.if_chosen = color;
                let mut these: Vec<Output> = vec![Vec::new()];
                for m in &made {
                    let mut more = self.outputs(m, &ctx);
                    if replaced {
                        let players = (bill.payer, bill.payer);
                        more = more.iter().flat_map(|o| self.replaced_mana(id, o, players, taps)).collect();
                        different = false;
                    }
                    if more.is_empty() {
                        more.push(Vec::new());
                    }
                    these = these.iter().flat_map(|o| more.iter().map(move |m| [&o[..], &m[..]].concat())).collect();
                }
                outputs.extend(these);
            }
            outputs.retain(|o| !o.is_empty());
            if taps {
                for o in &mut outputs {
                    o.extend(self.bonus_mana(id, bill.payer, o));
                }
            }
            if !usable || outputs.is_empty() {
                continue;
            }
            out.push(Way { ability: index, x, outputs, different, flags, owed, price: price(a) });
        }
        out
    }

    /// What an effect could make right now.
    fn outputs(&self, m: &Produced, ctx: &Ctx) -> Vec<Output> {
        let n = usize::try_from(self.amount(&m.amount, ctx, &[])).unwrap_or(0);
        if n == 0 {
            return Vec::new();
        }
        let one = |set: u8| {
            if set == 0 {
                Vec::new()
            } else if n == 1 {
                vec![vec![set]]
            } else {
                (0..6).filter(|k| set & (1 << k) != 0).map(|k| vec![1 << k; n]).collect()
            }
        };
        match &m.kinds {
            Kinds::One(set) => one(*set),
            Kinds::Each(set) | Kinds::Different(set) if m.each.is_some() => {
                let each = m.each.as_ref().map_or(0, |n| self.amount(n, ctx, &[]));
                let each = usize::try_from(each).unwrap_or(0);
                let mut out: Vec<Output> = vec![Vec::new()];
                for _ in 0..n {
                    let kinds = (0..6).map(|k| 1 << k).filter(|k| set & k != 0);
                    out = kinds
                        .flat_map(|k| out.iter().map(move |o| (k, o)))
                        .filter(|(k, o)| !matches!(m.kinds, Kinds::Different(_)) || !o.contains(k))
                        .map(|(k, o)| [&o[..], &vec![k; each]].concat())
                        .collect();
                }
                out
            }
            Kinds::Each(0) => Vec::new(),
            Kinds::Each(set) | Kinds::Different(set) => vec![vec![*set; n]],
            Kinds::Marked => vec![vec![self.marked_mana(ctx); n]],
            Kinds::Identity => vec![vec![self.identity_mana(ctx.you); n]].into_iter().filter(|o| o[0] != 0).collect(),
            Kinds::Fixed(kinds) => vec![kinds.iter().cycle().take(n * kinds.len()).map(|k| 1 << k).collect()],
            Kinds::Like(like) => one(self.like(like, ctx)),
            Kinds::LikeEach(like) => vec![vec![self.like(like, ctx); n]].into_iter().filter(|o| o[..] != [0]).collect(),
            Kinds::Chosen { or, each } => {
                let set = or | self.chosen_colors(ctx).0;
                if !*each || set.count_ones() < 2 { one(set) } else { vec![vec![set; n]] }
            }
            Kinds::ColorsOf(cards) => {
                let colors = self.colors_among(cards, ctx);
                vec![(0..5).map(|k| 1 << k).filter(|k| colors & k != 0).collect()]
            }
            Kinds::Noted => {
                let noted: Vec<_> = self.chosen(ctx).mana.iter().map(|k| 1 << k).collect();
                if noted.is_empty() { Vec::new() } else { vec![noted] }
            }
            // how much there will be by then is not known
            Kinds::Again => Vec::new(),
            Kinds::Symbols { of, generic } => {
                let (symbols, more) = self.symbols_of(of, ctx);
                let more = if *generic { more } else { 0 };
                let sets = symbols.iter().map(|s| s.kinds() & ANY_COLOR);
                vec![sets.chain(std::iter::repeat_n(COLORLESS_MANA, more)).collect()]
            }
        }
    }

    /// The colours of a player's commanders. Java: `AbilityManaPart.getComboColors`.
    fn identity_mana(&self, p: PlayerId) -> u8 {
        self.commander_identity(p).map_or(0, |c| c.0)
    }

    /// Java: `Card.getMarkedColors`, which is `ColorSet.C` if there are none.
    fn marked_mana(&self, ctx: &Ctx) -> u8 {
        let marked = self.card(ctx.source.obj.id).marked.0;
        if marked == 0 { COLORLESS_MANA } else { marked }
    }

    fn colors_among(&self, cards: &Valid, ctx: &Ctx) -> u8 {
        self.valid_cards(cards, ctx).iter().fold(0, |set, id| set | self.card(*id).rules.colors.0)
    }

    fn valid_cards(&self, v: &Valid, ctx: &Ctx) -> Vec<CardId> {
        match v {
            Valid::Cards(zone, f) => self.find(*zone, f, ctx),
            Valid::Defined(d) => self.defined_cards(d, ctx, &[]).iter().map(|o| o.id).collect(),
        }
    }

    /// The colored symbols in the mana costs of these cards, and how much generic mana there is.
    fn symbols_of(&self, of: &Defined, ctx: &Ctx) -> (Vec<ManaSymbol>, usize) {
        let (mut symbols, mut generic) = (Vec::new(), 0);
        // what was milled for it, for example, can have gone somewhere else since
        for card in self.as_they_were(of, ctx, &[]) {
            let Some(cost) = &card.rules.mana_cost else { continue };
            symbols.extend(cost.symbols.iter().filter(|s| s.kinds() & ANY_COLOR != 0));
            generic += usize::try_from(cost.generic).unwrap_or(0);
        }
        (symbols, generic)
    }

    /// Whether something is being paid for and this ability cannot make mana for any part of its mana cost. Java:
    /// `ManaAbilityCantPaidFor` in `SpellAbilityProperty`, where the cost is the whole one that `PlayEffect` notes
    /// for its AI, which pays the cost without changing that.
    pub(crate) fn cant_pay_for(&self, bill: &Bill<'_>) -> bool {
        let Some(item) = &self.paying_item else { return false };
        let Some(cost) = item.spell.and_then(|id| self.card(id).rules.mana_cost.clone()) else { return false };
        let Of::Ability(a) = bill.of else { return true };
        // any mana pays for generic mana
        // X, {2/W} and snow mana can be paid with mana of any kind as well
        let any = |s: &ManaSymbol| s.mana_value() != 1 || s.kinds() == 0;
        let wanted = if cost.generic > 0 || cost.symbols.iter().any(any) {
            u8::MAX
        } else {
            cost.symbols.iter().fold(0, |all, s| all | s.kinds())
        };
        let id = bill.ctx.source.obj.id;
        let ctx = self.ctx(id);
        let mut makes = 0;
        for e in a.effect.chain() {
            let Op::Mana(m) = &e.op else { continue };
            let one = Produced { amount: Amount::Fixed(1), ..m.clone() };
            makes |= self.outputs(&one, &ctx).iter().flatten().fold(0, |s, k| s | k);
        }
        makes & wanted == 0
    }

    /// For a window: what using a mana ability is sure to ask first, if that is which kind of mana to make. The kinds
    /// that are offered, as in [`Produced`], and how much of the one that is picked it makes. `None` if nothing is
    /// asked, if something else is asked first, or if that cannot be told before doing it.
    pub fn mana_asked_first(&self, p: PlayerId, id: CardId, index: usize) -> Option<(u8, usize)> {
        let a = self.card(id).rules.activated.get(index).filter(|a| a.is_mana)?;
        let mana = &a.cost.mana;
        let owes = mana.generic > 0 || !mana.symbols.is_empty() || a.cost.own_mana || a.cost.waterbend.is_some();
        // what is chosen for a cost is asked before the mana
        let quiet = |part: &Part| match &part.pay {
            Pay::Tap | Pay::Untap | Pay::Life | Pay::Damage | Pay::SacrificeThis(_) | Pay::TapThis(_) => true,
            Pay::Sacrifice(what) | Pay::Return(what) | Pay::Exert(what) | Pay::PutCounters(_, what) => {
                *what == What::Source
            }
            Pay::Exile { what, .. } => *what == What::Source,
            Pay::Counters(kind, what) => kind.is_some() && *what == What::Source,
            _ => false,
        };
        if owes || a.cost.asks_x() || !a.cost.parts.iter().all(quiet) {
            return None;
        }
        // targets and modes are chosen before anything is paid
        if a.effect.chain().any(|e| e.target.is_some() || matches!(e.op, Op::Charm { .. })) {
            return None;
        }
        let root = Some(Root::Activated(Arc::clone(a)));
        let ctx = Ctx { you: p, kind: AbilityKind::Activated, root, ..self.ctx(id) };
        let first = a.effect.chain().find(|e| self.all_hold(&e.conditions, &ctx))?;
        let Op::Mana(m) = &first.op else { return None };
        let mine = |d: &Defined| self.defined_players(d, &ctx, &[]) == [p];
        if !mine(&m.who) || m.chooser.as_ref().is_some_and(|d| !mine(d)) {
            return None;
        }
        let n = usize::try_from(self.amount(&m.amount, &ctx, &[])).unwrap_or(0);
        if n == 0 {
            return None;
        }
        // several mana that are each chosen are asked about one after the other: only one can be told
        let each = |set: u8| {
            let amount = m.each.as_ref().map_or(1, |n| usize::try_from(self.amount(n, &ctx, &[])).unwrap_or(0));
            (n == 1 && amount > 0).then_some((set, amount))
        };
        let (set, amount) = match &m.kinds {
            Kinds::One(set) => (*set, n),
            Kinds::Like(like) => (self.like(like, &ctx), n),
            Kinds::Chosen { or, each: false } => (or | self.chosen_colors(&ctx).0, n),
            Kinds::Chosen { or, each: true } => each(or | self.chosen_colors(&ctx).0)?,
            Kinds::Each(set) | Kinds::Different(set) => each(*set)?,
            Kinds::Identity => each(self.identity_mana(p))?,
            Kinds::LikeEach(like) => each(self.like(like, &ctx))?,
            Kinds::Marked => each(self.marked_mana(&ctx))?,
            Kinds::Fixed(_) | Kinds::ColorsOf(_) | Kinds::Again | Kinds::Noted | Kinds::Symbols { .. } => return None,
        };
        (set != 0).then_some((set, amount))
    }

    /// The kinds of mana a card could make (Java: `Card.canProduceColorMana`).
    pub(crate) fn mana_made_by(&self, id: CardId) -> u8 {
        let itself = Like::MadeBy { cards: Valid::Defined(Defined::Source), colorless: true };
        self.like(&itself, &self.ctx(id))
    }

    /// The kinds of mana to choose from (Java: `CardUtil.getReflectableManaColors`).
    pub(crate) fn like(&self, like: &Like, ctx: &Ctx) -> u8 {
        match like {
            Like::ColorOf(v) => self.colors_among(v, ctx),
            Like::MadeBy { cards: v, colorless } => {
                let mut set = 0;
                for id in self.valid_cards(v, ctx) {
                    for a in self.card(id).rules.activated.iter().filter(|a| a.is_mana) {
                        let ctx = self.ctx(id);
                        let color = |e: &Effect| if let Op::Act(act) = &e.op { act.colors() } else { None };
                        let picks = a.effect.chain().find_map(color);
                        for e in a.effect.chain() {
                            let Op::Mana(m) = &e.op else { continue };
                            // two such lands would ask each other forever
                            if matches!(&m.kinds, Kinds::Like(Like::MadeBy { .. })) {
                                continue;
                            }
                            let n = usize::try_from(self.amount(&m.amount, &ctx, &[])).unwrap_or(0).max(1);
                            let one = Produced { amount: Amount::Fixed(1), ..m.clone() };
                            let kinds = match &m.kinds {
                                Kinds::Chosen { or: 0, .. } if picks.is_some() => picks.unwrap_or(0),
                                _ => self.outputs(&one, &ctx).iter().flatten().fold(0, |s, k| s | k),
                            };
                            let taps = a.cost.has(&Pay::Tap);
                            if !self.mana_is_replaced(id, taps) {
                                set |= kinds;
                                continue;
                            }
                            let p = self.card(id).controller;
                            for kind in (0..6).map(|k| 1 << k).filter(|k| kinds & k != 0) {
                                let made = self.replaced_mana(id, &vec![kind; n], (p, p), taps);
                                set |= made.iter().flatten().fold(0, |s, k| s | k);
                            }
                        }
                    }
                }
                if *colorless { set } else { set & !COLORLESS_MANA }
            }
            Like::Made { colorless } => {
                let made = ctx.cause.as_ref().map_or(0, |c| c.made);
                if *colorless { made } else { made & !COLORLESS_MANA }
            }
        }
    }

    /// Mana from abilities that trigger when this is tapped for mana.
    fn bonus_mana(&self, tapped: CardId, p: PlayerId, output: &Output) -> Output {
        let made = output.iter().fold(0, |set, k| set | k);
        let mut out = Vec::new();
        let card = self.snap(tapped);
        // in the order in which they happen later
        let made_at_all =
            |e: &Event| matches!(e, Event::ManaAdded { by_mana_ability, .. } if *by_mana_ability != Some(false));
        let tapped_for_it = |e: &Event| matches!(e, Event::TappedForMana { .. });
        let sources: Vec<_> = self.static_sources().collect();
        let both = sources.iter().map(|id| (*id, true)).chain(sources.iter().map(|id| (*id, false)));
        for (id, at_all) in both {
            let zone = self.card(id).zone;
            for t in self.card(id).rules.triggers.iter().filter(|t| t.immediate && t.works_in(zone)) {
                if !(if at_all { made_at_all(&t.event) } else { tapped_for_it(&t.event) }) {
                    continue;
                }
                let mut ctx = self.ctx(id);
                if self.mana_event_matches(&t.event, &card, p, made, &ctx) && self.all_hold(&t.conditions, &ctx) {
                    let cause = Arc::new(self.tapped_for_mana_cause(&card, p, made));
                    ctx.cause = Some(Arc::clone(&cause));
                    let card = Arc::clone(&card);
                    let event = if at_all {
                        Happened::ManaAdded { card, player: p, made, by_mana_ability: true }
                    } else {
                        Happened::TappedForMana { card, player: p, made, attached: Vec::new() }
                    };
                    let times = 1 + self.trigger_counts(t, &ctx, (&event, &cause), &[], &mut None).1;
                    for e in (0..times).flat_map(|_| t.effect.chain()) {
                        if let Op::Mana(m) = &e.op
                            && self.defined_players(&m.who, &ctx, &[]).contains(&p)
                        {
                            let outputs = self.outputs(m, &ctx);
                            // several possible kinds are chosen later
                            let n = outputs.first().map_or(0, Vec::len);
                            out.extend((0..n).map(|i| outputs.iter().fold(0, |set, o| set | o[i])));
                        }
                    }
                }
            }
        }
        out
    }
}

impl Game {
    /// Puts mana into a pool and says which kinds it was (Java: `ManaEffect`, `ManaReflectedEffect`).
    pub(crate) fn add_mana(
        &mut self,
        io: &mut [Box<dyn Agent + '_>],
        made: &Produced,
        p: PlayerId,
        ctx: &mut Ctx,
        steps: &[Step],
    ) -> Result<u8, Stop> {
        let n = usize::try_from(self.amount(&made.amount, ctx, steps)).unwrap_or(0);
        if n == 0 {
            return Ok(0);
        }
        let id = ctx.source.obj.id;
        let chooser =
            made.chooser.as_ref().and_then(|d| self.defined_players(d, ctx, steps).first().copied()).unwrap_or(p);
        let planned = ctx.choose.clone();
        let mut kinds = Vec::new();
        match &made.kinds {
            Kinds::Fixed(list) => {
                kinds.extend(list.iter().cycle().take(n * list.len()).map(|k| usize::from(*k)));
                ctx.choose.drain(..kinds.len().min(ctx.choose.len()));
            }
            Kinds::Noted => {
                kinds.extend(self.chosen(ctx).mana.iter().map(|k| usize::from(*k)));
                ctx.choose.drain(..kinds.len().min(ctx.choose.len()));
            }
            Kinds::ColorsOf(_) | Kinds::Again => {
                if let Kinds::ColorsOf(cards) = &made.kinds {
                    let colors = self.colors_among(cards, ctx);
                    kinds.extend((0..5).filter(|k| colors & (1 << k) != 0));
                } else {
                    kinds.extend(self.player(p).pool.iter().map(|m| m.kind));
                    kinds.sort_unstable();
                }
                ctx.choose.drain(..kinds.len().min(ctx.choose.len()));
            }
            Kinds::Symbols { of, generic } => {
                let (symbols, mut more) = self.symbols_of(of, ctx);
                for s in symbols {
                    // CR 106.8: one that is also two generic mana can be that
                    let two = if *generic && s.mana_value() == 2 { COLORLESS_MANA } else { 0 };
                    match self.choose_kind(io, chooser, s.kinds() & ANY_COLOR | two, id, ctx)? {
                        Some(5) => more += 2,
                        kind => kinds.extend(kind),
                    }
                }
                kinds.extend(std::iter::repeat_n(5, if *generic { more } else { 0 }));
            }
            Kinds::One(_) | Kinds::Like(_) | Kinds::Chosen { each: false, .. } => {
                let set = match &made.kinds {
                    Kinds::Like(like) => self.like(like, ctx),
                    Kinds::One(set) => *set,
                    Kinds::Chosen { or, .. } => or | self.chosen_colors(ctx).0,
                    _ => 0,
                };
                let chosen = self.choose_kind(io, chooser, set, id, ctx)?;
                ctx.choose.drain(..(n - 1).min(ctx.choose.len()));
                kinds.extend(chosen.iter().cycle().take(if chosen.is_some() { n } else { 0 }));
            }
            Kinds::Identity
            | Kinds::Marked
            | Kinds::Each(_)
            | Kinds::Different(_)
            | Kinds::Chosen { .. }
            | Kinds::LikeEach(_) => {
                let mut set = match &made.kinds {
                    Kinds::Each(set) | Kinds::Different(set) => *set,
                    Kinds::Chosen { or, .. } => or | self.chosen_colors(ctx).0,
                    Kinds::Identity => self.identity_mana(ctx.you),
                    Kinds::LikeEach(like) => self.like(like, ctx),
                    Kinds::Marked => self.marked_mana(ctx),
                    _ => 0,
                };
                for _ in 0..n {
                    let Some(kind) = self.choose_kind(io, chooser, set, id, ctx)? else { break };
                    let each = made.each.as_ref().map_or(1, |n| self.amount(n, ctx, steps));
                    let each = usize::try_from(each).unwrap_or(0);
                    ctx.choose.drain(..each.saturating_sub(1).min(ctx.choose.len()));
                    kinds.extend(std::iter::repeat_n(kind, each));
                    if matches!(made.kinds, Kinds::Different(_)) {
                        set &= !(1 << kind);
                    }
                }
            }
        }
        if self.mana_is_replaced(id, ctx.tapped_for_mana) {
            // what was planned is what there is in the end
            let how = (planned.first().copied(), ctx.tapped_for_mana);
            kinds = self.replace_mana(io, id, kinds, (p, ctx.you), how)?;
            ctx.choose = planned.get(kinds.len()..).unwrap_or_default().to_vec();
        }
        let source = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let snow = source.types().supertypes.contains(&Supertype::Snow);
        // the mana of a land that somebody else controls is for spells only
        let borrowed = ctx.tapped_for_mana && source.controller != p && self.tappable_with_piracy(p, source.obj.id);
        let spec = match &made.spec {
            None if borrowed => Some(Arc::new(ManaSpec { only: vec![SaFilter::spell()], ..ManaSpec::default() })),
            spec => spec.clone(),
        };
        let one = |kind: &usize| Mana { kind: *kind, snow, source: Arc::clone(&source), spec: spec.clone(), by: p };
        let mana = kinds.iter().map(one);
        ctx.mana_made += i32::try_from(mana.len()).unwrap_or(0);
        self.player_mut(p).pool.extend(mana);
        Ok(kinds.iter().fold(0, |set, k| set | 1 << k))
    }

    /// The next kind that was decided on in advance, or else the player's choice.
    fn choose_kind(
        &self,
        io: &mut [Box<dyn Agent + '_>],
        p: PlayerId,
        set: u8,
        source: CardId,
        ctx: &mut Ctx,
    ) -> Result<Option<usize>, Stop> {
        if !ctx.choose.is_empty() {
            let kind = ctx.choose.remove(0);
            if set & (1 << kind) != 0 {
                return Ok(Some(kind));
            }
            // it will become that
            if set != 0 && self.mana_is_replaced(source, ctx.tapped_for_mana) {
                return Ok(Some(set.trailing_zeros() as usize));
            }
        }
        self.ask_kind(io, p, set, source)
    }

    pub(crate) fn ask_kind(
        &self,
        io: &mut [Box<dyn Agent + '_>],
        p: PlayerId,
        set: u8,
        source: CardId,
    ) -> Result<Option<usize>, Stop> {
        let kinds: Vec<_> = (0..6).filter(|k| set & (1 << k) != 0).collect();
        let names = ["white", "blue", "black", "red", "green", "colorless"];
        let choices = kinds.iter().map(|k| Choice::Text(names[*k].to_owned())).collect();
        let picked = self.ask(io, p, Question::ManaColor, Some(source), choices, 1, 1)?;
        Ok(picked.first().map(|i| kinds[*i]))
    }
}

fn is_snow(g: &Game, id: CardId) -> bool {
    g.card(id).rules.types.supertypes.contains(&Supertype::Snow)
}

/// How much using an ability hurts, apart from tapping. Cheap ones are used first.
fn price(a: &Activated) -> u8 {
    let part = |p: &Part| match p.pay {
        Pay::Tap => 0,
        Pay::Life | Pay::Damage => 1,
        Pay::TapOthers { .. } => 2,
        _ => 3,
    };
    let hurts = |e: &Effect| match e.op {
        Op::Mana(_) | Op::GainLife { .. } => 0,
        _ => 1,
    };
    a.cost.parts.iter().map(part).chain(a.effect.chain().map(hurts)).max().unwrap_or(0)
}

/// The price of a way that gives something up for its mana, which cannot be used again.
const COSTLY: u8 = 3;

fn most(w: &Way) -> i32 {
    w.outputs.iter().map(|o| o.len() as i32).max().unwrap_or(0)
}

/// Whether there is enough mana if every source could be used in all its ways at once. Says no
/// quickly to most of what cannot be paid for.
fn could_pay(pool: &Slots, sources: &[Source], owed: &Owed, filters: bool) -> bool {
    // how many of each set of kinds there are
    let mut units: Vec<(u8, i32)> = Vec::new();
    // snow mana can count as any color
    let also = |flags: usize| if flags & SNOW != 0 && owed.spend_as.paying_snow(1) == 63 { 63 } else { 0 };
    for (at, n) in pool.iter().enumerate().filter(|(_, n)| **n > 0) {
        units.push((1 << (at % KINDS) | also(at / KINDS), i32::from(*n)));
    }
    let mut total = units.iter().map(|(_, n)| n).sum::<i32>();
    for s in sources {
        let ways = || s.ways.iter().filter(|w| filters || w.owed.is_none());
        let net = |w: &Way| most(w) - w.owed.as_ref().map_or(0, |o| o.mana_value());
        total += ways().map(net).max().unwrap_or(0).max(0);
        let kinds =
            ways().flat_map(|w| w.outputs.iter().flatten().map(|k| *k | also(w.flags))).fold(0, |set, k| set | k);
        units.push((kinds, ways().map(most).max().unwrap_or(0)));
    }
    let needs: Vec<u8> = owed
        .symbols
        .iter()
        .filter(|s| !owed.takes_life(**s) && s.mana_value() == 1 && !s.is_snow())
        .map(|s| owed.spend_as.paying(s.kinds()))
        .chain((0..owed.unlike).map(|_| owed.spend_as.paying(ANY_COLOR)))
        .collect();
    let fewest = owed.generic + owed.unlike + owed.symbols.iter().filter(|s| !owed.takes_life(**s)).count() as i32;
    if total < fewest {
        return false;
    }
    // gives each symbol a unit, moving earlier ones to others where necessary
    fn give(need: usize, needs: &[u8], units: &[(u8, i32)], taken: &mut Vec<Vec<usize>>, seen: &mut Vec<bool>) -> bool {
        for (u, (kinds, n)) in units.iter().enumerate() {
            if kinds & needs[need] == 0 || seen[u] {
                continue;
            }
            seen[u] = true;
            if (taken[u].len() as i32) < *n {
                taken[u].push(need);
                return true;
            }
            for i in 0..taken[u].len() {
                if give(taken[u][i], needs, units, taken, seen) {
                    taken[u][i] = need;
                    return true;
                }
            }
        }
        false
    }
    let mut taken = vec![Vec::new(); units.len()];
    (0..needs.len()).all(|i| give(i, &needs, &units, &mut taken, &mut vec![false; units.len()]))
}

fn kinds_of(ways: &[Way]) -> u32 {
    ways.iter().flat_map(|w| &w.outputs).flatten().fold(0, |set, k| set | k).count_ones()
}

/// Tries every ordered choice of `n` filters on different permanents.
fn chains(
    filters: &[Filter],
    n: usize,
    chain: &mut Vec<Filter>,
    attempt: &mut impl FnMut(&[Filter]) -> Option<Plan>,
) -> Option<Plan> {
    if chain.len() == n {
        return attempt(chain);
    }
    for f in filters {
        if chain.iter().all(|c| c.0 != f.0) {
            chain.push(*f);
            let found = chains(filters, n, chain, attempt);
            if found.is_some() {
                return found;
            }
            chain.pop();
        }
    }
    None
}

fn add_needs(owed: &Owed, stage: usize, needs: &mut Vec<Need>) {
    for s in &owed.symbols {
        let or = match s.mana_value() {
            _ if owed.takes_life(*s) => Or::Life,
            2 => Or::TwoGeneric,
            _ => Or::Nothing,
        };
        let named = if s.is_snow() { 63 } else { s.kinds() };
        needs.push(Need {
            stage,
            kinds: owed.spend_as.paying(named),
            named,
            snow_kinds: owed.spend_as.paying_snow(named),
            snow: s.is_snow(),
            unlike: false,
            or,
        });
    }
    for _ in 0..owed.unlike {
        needs.push(Need {
            stage,
            kinds: owed.spend_as.paying(ANY_COLOR),
            named: ANY_COLOR,
            snow_kinds: owed.spend_as.paying_snow(ANY_COLOR),
            snow: false,
            unlike: true,
            or: Or::Nothing,
        });
    }
}

/// Looks for a way to pay `owed`, using these filters in this order on the way.
fn search(
    pool: Slots,
    sources: &[Source],
    chain: &[Filter],
    early: bool,
    owed: &Owed,
    life: i32,
    left: &mut u32,
) -> Option<Plan> {
    let last = chain.len();
    let mut state = State {
        pools: [[0; SLOTS]; MOST_STAGES + 1],
        open: Vec::new(),
        spent: [[0; SLOTS]; MOST_STAGES + 1],
        generic: [0; MOST_STAGES + 1],
        life: 0,
        on_x: 0,
    };
    state.pools[0] = pool;
    let mut search =
        Search { sources, used: vec![false; sources.len()], picks: Vec::new(), last, early, most_life: life, left };
    let mut needs = Vec::new();
    for (stage, (i, j, o)) in chain.iter().enumerate() {
        let way = &sources[*i].ways[*j];
        let first = way.owed.as_ref()?;
        state.generic[stage] = first.generic;
        add_needs(first, stage, &mut needs);
        search.used[*i] = true;
        search.add(&mut state, *i, *j, *o, stage + 1);
    }
    state.generic[last] = owed.generic;
    add_needs(owed, last, &mut needs);
    // the pickiest symbols first
    needs.sort_by_key(|n| (n.or != Or::Nothing, n.kinds.count_ones(), n.stage));
    let end = search.solve(&needs, state)?;

    let mut plan = Plan { life: end.life, ..Plan::default() };
    let mut filters = Vec::new();
    for (n, pick) in search.picks.iter().enumerate() {
        let source = &sources[pick.source];
        let made: Vec<_> = pick.made.iter().map(|k| k.trailing_zeros() as usize).collect();
        if source.helper {
            let kind = made[0];
            plan.helpers.push((source.card, (kind < 6).then_some(kind)));
            continue;
        }
        let way = &source.ways[pick.way];
        let one = ManaUse { card: source.card, ability: way.ability, made, x: way.x };
        if n < last {
            filters.push((one, Some(Spend(end.spent[n]))));
        } else {
            plan.uses.push((one, None));
        }
    }
    plan.uses.extend(filters);
    let mut spend = end.spent[last];
    // what helps is not mana
    for flags in FLAGS {
        spend[6 + KINDS * flags] = 0;
    }
    for (_, kind) in &plan.helpers {
        if let Some(k) = kind {
            spend[k + KINDS * LAST_ONLY] -= 1;
        }
    }
    plan.spend = Some(Spend(spend));
    Some(plan)
}

fn spends_all(needs: &[Need], generic: i32, pool: &Slots, most_life: i32, on_x: u8) -> Option<i32> {
    let left = || pool.iter().map(|n| i32::from(*n)).sum::<i32>();
    let colored = || (0..SLOTS).any(|at| pool[at] > 0 && (at / KINDS) & COLORED_ONLY != 0);
    let Some((need, rest)) = needs.split_first() else { return (left() == generic && !colored()).then_some(0) };
    let fits = |at: &usize| {
        let (kind, flags) = (at % KINDS, at / KINDS);
        pool[*at] > 0
            && kind < 6
            && need.kinds_with(flags) & (1 << kind) != 0
            && (!need.snow || flags & SNOW != 0)
            && !(need.unlike && on_x & (1 << kind) != 0)
    };
    let one = (0..SLOTS).filter(fits).find_map(|at| {
        let mut pool = *pool;
        pool[at] -= 1;
        let on_x = if need.unlike { on_x | 1 << (at % KINDS) } else { on_x };
        spends_all(rest, generic, &pool, most_life, on_x)
    });
    one.or_else(|| match need.or {
        Or::Nothing => None,
        Or::TwoGeneric => spends_all(rest, generic + 2, pool, most_life, on_x),
        Or::Life if most_life > 0 => spends_all(rest, generic, pool, most_life - 1, on_x).map(|n| n + 1),
        Or::Life => None,
    })
}

impl Search<'_> {
    /// Uses a source: its mana is there from this stage on.
    fn add(&mut self, state: &mut State, source: usize, way: usize, output: usize, stage: usize) {
        let w = &self.sources[source].ways[way];
        let pick = self.picks.len();
        for (i, kinds) in w.outputs[output].iter().enumerate() {
            if kinds.count_ones() == 1 {
                state.pools[stage][slot(*kinds, w.flags)] += 1;
            } else {
                state.open.push((*kinds, w.flags, stage, pick, i));
            }
        }
        let made = w.outputs[output].iter().map(|k| if k.count_ones() == 1 { *k } else { 1 << k.trailing_zeros() });
        self.picks.push(Pick { source, way, made: made.collect() });
    }

    fn usable(&self, flags: usize, stage: usize) -> bool {
        flags & LAST_ONLY == 0 || stage == self.last || self.early
    }

    fn solve(&mut self, needs: &[Need], state: State) -> Option<State> {
        *self.left = self.left.checked_sub(1)?;
        let Some((need, rest)) = needs.split_first() else { return self.pay_generic(state) };
        for flags in FLAGS {
            if !self.usable(flags, need.stage) || need.snow && flags & SNOW == 0 {
                continue;
            }
            for kind in (0..6).filter(|k| need.kinds_with(flags) & (1 << k) != 0 && state.is_new(need, *k)) {
                let at = kind + KINDS * flags;
                let Some(from) = (0..=need.stage).find(|s| state.pools[*s][at] > 0) else { continue };
                let mut next = state.clone();
                next.pools[from][at] -= 1;
                next.pay(need, kind, flags);
                if let Some(done) = self.solve(rest, next) {
                    return Some(done);
                }
            }
        }
        let mut seen: Vec<(u8, usize, usize, usize)> = Vec::new();
        for i in 0..state.open.len() {
            let (kinds, flags, stage, pick, nth) = state.open[i];
            let both = need.paid_by(kinds, flags);
            if both == 0
                || stage > need.stage
                || !self.usable(flags, need.stage)
                || need.snow && flags & SNOW == 0
                || seen.contains(&(kinds, flags, stage, pick))
            {
                continue;
            }
            seen.push((kinds, flags, stage, pick));
            for kind in (0..6).filter(|k| both & (1 << k) != 0 && state.is_new(need, *k)) {
                if !self.may_make(pick, nth, kind, &state) {
                    continue;
                }
                let mut next = state.clone();
                next.open.remove(i);
                next.pay(need, kind, flags);
                let before = std::mem::replace(&mut self.picks[pick].made[nth], 1 << kind);
                if let Some(done) = self.solve(rest, next) {
                    return Some(done);
                }
                self.picks[pick].made[nth] = before;
            }
        }
        let sources = self.sources;
        // what gives something up for its mana (a sacrifice) comes last, as in Java's `sortManaAbilities`
        for costly in [false, true] {
            let mut tried: Vec<&[Way]> = Vec::new();
            for (i, source) in sources.iter().enumerate() {
                // identical sources fail identically
                if self.used[i] || tried.contains(&&source.ways[..]) {
                    continue;
                }
                tried.push(&source.ways);
                for (j, way) in source.ways.iter().enumerate() {
                    if way.owed.is_some()
                        || (way.price >= COSTLY) != costly
                        || !self.usable(way.flags, need.stage)
                        || need.snow && way.flags & SNOW == 0
                    {
                        continue;
                    }
                    for (o, output) in way.outputs.iter().enumerate() {
                        if !output.iter().any(|k| need.paid_by(*k, way.flags) != 0) {
                            continue;
                        }
                        let mut seen = 0;
                        for (nth, kinds) in output.iter().enumerate() {
                            let pays =
                                |k: &usize| need.paid_by(*kinds, way.flags) & (1 << k) != 0 && state.is_new(need, *k);
                            for kind in (0..6).filter(pays) {
                                if seen & (1 << kind) != 0 {
                                    continue;
                                }
                                seen |= 1 << kind;
                                let mut next = state.clone();
                                self.used[i] = true;
                                self.add(&mut next, i, j, o, 0);
                                let at = kind + KINDS * way.flags;
                                if kinds.count_ones() == 1 {
                                    next.pools[0][at] -= 1;
                                } else {
                                    let pick = self.picks.len() - 1;
                                    next.open.retain(|o| (o.3, o.4) != (pick, nth));
                                    self.picks[pick].made[nth] = 1 << kind;
                                }
                                next.pay(need, kind, way.flags);
                                if let Some(done) = self.solve(rest, next) {
                                    return Some(done);
                                }
                                self.picks.pop();
                                self.used[i] = false;
                            }
                        }
                    }
                }
            }
        }
        match need.or {
            Or::Nothing => None,
            Or::TwoGeneric => {
                let mut next = state;
                next.generic[need.stage] += 2;
                self.solve(rest, next)
            }
            Or::Life => {
                let mut next = state;
                next.life += 1;
                (2 * next.life <= self.most_life).then(|| self.solve(rest, next))?
            }
        }
    }

    /// Whether mana with an open kind can still be this one; some abilities make each kind once.
    fn may_make(&self, pick: usize, nth: usize, kind: usize, state: &State) -> bool {
        let p = &self.picks[pick];
        let way = &self.sources[p.source].ways[p.way];
        let settled = |i: usize| state.open.iter().all(|o| (o.3, o.4) != (pick, i));
        !way.different || (0..p.made.len()).all(|i| i == nth || !settled(i) || p.made[i] != 1 << kind)
    }

    fn pay_generic(&mut self, mut state: State) -> Option<State> {
        let before = self.picks.len();
        for stage in 0..=self.last {
            while state.generic[stage] > 0 {
                if self.one_generic(&mut state, stage) {
                    state.generic[stage] -= 1;
                } else if !self.one_more(&mut state, stage) {
                    for p in self.picks.drain(before..) {
                        self.used[p.source] = false;
                    }
                    return None;
                }
            }
        }
        self.settle_open(&state);
        Some(state)
    }

    /// Spends one mana that is there: helpers and colorless before colors, snow last.
    fn one_generic(&mut self, state: &mut State, stage: usize) -> bool {
        for flags in FLAGS {
            if !self.usable(flags, stage) || flags & COLORED_ONLY != 0 {
                continue;
            }
            for kind in (0..KINDS).rev() {
                let at = kind + KINDS * flags;
                if let Some(from) = (0..=stage).find(|s| state.pools[*s][at] > 0) {
                    state.pools[from][at] -= 1;
                    state.spent[stage][at] += 1;
                    return true;
                }
            }
        }
        for i in 0..state.open.len() {
            let (kinds, flags, since, pick, nth) = state.open[i];
            if since > stage || !self.usable(flags, stage) || flags & COLORED_ONLY != 0 {
                continue;
            }
            // a helper rather pays as just generic
            let kind =
                (0..KINDS).rev().find(|k| kinds & (1 << k) != 0 && (*k == 6 || self.may_make(pick, nth, *k, state)));
            if let Some(kind) = kind {
                state.open.remove(i);
                state.spent[stage][kind + KINDS * flags] += 1;
                self.picks[pick].made[nth] = 1 << kind;
                return true;
            }
        }
        false
    }

    /// Uses one more source: the first in order, in the way that makes the most but not too much.
    fn one_more(&mut self, state: &mut State, stage: usize) -> bool {
        // what is left over here can still pay later
        let wanted = state.generic[stage..].iter().sum::<i32>();
        let pays = |w: &Way| w.owed.is_none() && w.flags & COLORED_ONLY == 0 && self.usable(w.flags, stage);
        // Java sorts a mana ability that gives something up (a sacrifice, a discard) behind the ones that can be used
        // again (`ComputerUtilMana.sortManaAbilities`): while what can be used again is enough, what costs a permanent
        // is left alone. Otherwise it is the way to the mana that is missing, as it always was
        let free = |w: &&Way| pays(w) && w.price < COSTLY;
        let most_free = |s: &Source| s.ways.iter().filter(free).map(most).max().unwrap_or(0);
        let enough =
            self.sources.iter().enumerate().filter(|(i, _)| !self.used[*i]).map(|(_, s)| most_free(s)).sum::<i32>()
                >= wanted;
        for (i, source) in self.sources.iter().enumerate() {
            if self.used[i] {
                continue;
            }
            let ways = source.ways.iter().enumerate().filter(|(_, w)| if enough { free(w) } else { pays(w) });
            let best = ways.min_by_key(|(_, w)| {
                let n = most(w);
                (if n >= wanted { n - wanted } else { 100 + wanted - n }, w.price)
            });
            if let Some((j, _)) = best {
                self.used[i] = true;
                self.add(state, i, j, 0, 0);
                return true;
            }
        }
        false
    }

    /// Mana nobody needs still has a kind.
    fn settle_open(&mut self, state: &State) {
        let mut left = state.clone();
        while let Some((kinds, _, _, pick, nth)) = left.open.pop() {
            if let Some(kind) = (0..6).find(|k| kinds & (1 << k) != 0 && self.may_make(pick, nth, *k, &left)) {
                self.picks[pick].made[nth] = 1 << kind;
            }
        }
    }
}

fn slot(kind: u8, flags: usize) -> usize {
    kind.trailing_zeros() as usize + KINDS * flags
}
