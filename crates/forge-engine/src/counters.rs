//! Counters on permanents and players, what they do by themselves, and who notices them.

use std::sync::Arc;

use forge_cards::{CoreType, TriggerType};

use crate::events::Happened;
use crate::lower::activated;
use crate::rules::{Amount, CardRules, Cost, CounterKind, Effect, KwSet, Op, Produced};
use crate::state::{Batch, CardId, Cause, Game, Lasting, PlayerId, Snap, Target};
use crate::triggers::{Flag, Key, Thing};

/// Counters to be put on something, as one effect hands them out.
pub(crate) type Puts = Vec<(Target, CounterKind, i32)>;

/// Abilities that counters give what they are on.
pub(crate) fn counter_keywords(counters: &[(CounterKind, i32)]) -> KwSet {
    counters.iter().fold(KwSet::EMPTY, |set, (k, _)| if let CounterKind::Keyword(k) = k { set.with(*k) } else { set })
}

/// Makes a land without abilities of what it is on.
pub(crate) fn manabond() -> CounterKind {
    CounterKind::Named("MANABOND".into())
}

/// Java: `Card.createCounterStatic`.
pub(crate) fn bonded(printed: &CardRules) -> CardRules {
    let mut rules = printed.clone();
    let types = Arc::make_mut(&mut rules.types);
    types.core = vec![CoreType::Land];
    types.subtypes.clear();
    rules.kws = KwSet::EMPTY;
    rules.triggers.clear();
    rules.statics.clear();
    rules.activated.clear();
    if rules.colors.0 != 0 {
        let mana = Op::Mana(Produced { kinds: rules.colors.0, amount: Amount::Fixed(1) });
        let cost = Cost { tap: true, ..Cost::default() };
        let text = "Add one mana of any of this card's colors.".to_owned();
        rules.activated.push(Arc::new(activated(cost, Arc::new(Effect::new(mana)), text)));
    }
    rules
}

fn change(counters: &mut Vec<(CounterKind, i32)>, kind: &CounterKind, n: i32) {
    match counters.iter_mut().find(|(k, _)| k == kind) {
        Some((_, have)) => *have += n,
        None => counters.push((kind.clone(), n)),
    }
    counters.retain(|(_, n)| *n > 0);
}

impl Game {
    /// It loses the abilities it has been given so far. Those it gets from now on are its own.
    pub(crate) fn bond(&mut self, id: CardId) {
        let (o, time) = (self.obj(id), self.tick());
        self.card_mut(id).bonded = Some(time);
        let mut apart = Vec::new();
        for l in &mut self.lasting {
            if l.kws != KwSet::EMPTY && l.affected.contains(&o) {
                l.affected.retain(|a| *a != o);
                apart.push(Lasting { affected: vec![o], kws: KwSet::EMPTY, ..l.clone() });
            }
        }
        self.lasting.extend(apart);
    }

    /// Puts counters on a card without anything noticing.
    pub(crate) fn raise_counters(&mut self, id: CardId, kind: &CounterKind, n: i32) {
        change(&mut self.card_mut(id).counters, kind, n);
    }

    pub(crate) fn counters_on(&self, t: Target) -> &[(CounterKind, i32)] {
        match t {
            Target::Card(o) => &self.card(o.id).counters,
            Target::Player(p) => &self.player(p).counters,
        }
    }

    pub(crate) fn count_on(&self, t: Target, kind: &CounterKind) -> i32 {
        self.counters_on(t).iter().find(|(k, _)| k == kind).map_or(0, |(_, n)| *n)
    }

    /// Puts counters on one permanent.
    pub(crate) fn add_counters(&mut self, id: CardId, kind: &CounterKind, n: i32, by: PlayerId) {
        self.put_counters(vec![(Target::Card(self.obj(id)), kind.clone(), n)], by);
    }

    /// Puts all counters of one effect, which some abilities look at together. Java:
    /// `GameEntityCounterTable.replaceCounterEffect`.
    pub(crate) fn put_counters(&mut self, puts: Puts, by: PlayerId) {
        let mut together: Puts = Vec::new();
        for (t, kind, n) in puts.into_iter().filter(|(t, _, n)| *n > 0 && self.can_have_counters(*t)) {
            match together.iter_mut().find(|(u, k, _)| *u == t && *k == kind) {
                Some((.., total)) => *total += n,
                None => together.push((t, kind, n)),
            }
        }
        let mut seen: Vec<Target> = Vec::new();
        for (t, kind, n) in &together {
            seen.push(*t);
            match t {
                Target::Card(o) => self.raise_counters(o.id, kind, *n),
                Target::Player(p) => change(&mut self.player_mut(*p).counters, kind, *n),
            }
            self.say(|g| format!("{n} {} on {}", kind.name(), g.target_name(*t)));
            self.counters_added(*t, kind, *n, by);
        }
        if together.is_empty() {
            return;
        }
        self.refresh();
        let mut each: Vec<Target> = Vec::new();
        seen.into_iter().for_each(|t| {
            if !each.contains(&t) {
                each.push(t);
            }
        });
        for t in &each {
            let cause = Cause::default().with(Key::Object, self.as_thing(*t));
            self.happen_watched(TriggerType::CounterTypeAddedAll, &cause);
            let amount = together.iter().filter(|(u, ..)| u == t).map(|(.., n)| n).sum();
            let cause = Cause { amount, ..Cause::default() }
                .with(Key::Source, [Thing::Player(by)])
                .with(Key::Object, self.as_thing(*t));
            self.happen_watched(TriggerType::CounterPlayerAddedAll, &cause);
        }
        let all = each.iter().filter_map(|t| {
            let n = together.iter().filter(|(u, ..)| u == t).map(|(.., n)| n).sum();
            Some((self.as_thing(*t)?, n))
        });
        let cause = Cause::default().with(Key::Source, [Thing::Player(by)]).weighted(Key::Objects, all.collect());
        let cause = Cause { counters: together, ..cause };
        self.happen_watched(TriggerType::CounterAddedAll, &cause);
    }

    fn can_have_counters(&self, t: Target) -> bool {
        match t {
            Target::Card(o) => self.is_current(o),
            Target::Player(p) => !self.player(p).lost,
        }
    }

    /// What triggers when these counters have just been put on something.
    pub(crate) fn counters_added(&mut self, t: Target, kind: &CounterKind, n: i32, by: PlayerId) {
        let now = self.count_on(t, kind);
        let key = if matches!(t, Target::Card(_)) { Key::Card } else { Key::Player };
        let cause = |g: &Self, amount: i32| {
            Cause { amount, counter: Some(kind.clone()), ..Cause::default() }
                .with(key, g.as_thing(t))
                .with(Key::Source, [Thing::Player(by)])
        };
        for i in 1..=n {
            let one = cause(self, now - n + i);
            self.happen_watched(TriggerType::CounterAdded, &one);
        }
        let first = match t {
            Target::Card(o) => {
                let snap = self.snap(o.id);
                self.counters_this_turn.push((by, snap, kind.clone(), n));
                let card = self.card_mut(o.id);
                let first = !card.got_counters.contains(kind);
                card.got_counters.push(kind.clone());
                first
            }
            Target::Player(_) => false,
        };
        let once = cause(self, n).flag(Flag::FirstTime, first);
        self.happen_watched(TriggerType::CounterAddedOnce, &once);
    }

    /// Takes off as many as there are and says how many that were.
    pub(crate) fn remove_counters(&mut self, id: CardId, kind: &CounterKind, n: i32) -> i32 {
        let t = Target::Card(self.obj(id));
        let had = self.count_on(t, kind);
        let n = n.min(had);
        if n <= 0 {
            return 0;
        }
        self.raise_counters(id, kind, -n);
        let cause = |g: &Self, amount: i32| {
            Cause { amount, counter: Some(kind.clone()), ..Cause::default() }.with(Key::Card, g.as_thing(t))
        };
        for left in (had - n..had).rev() {
            let one = cause(self, left);
            self.happen_watched(TriggerType::CounterRemoved, &one);
        }
        let once = cause(self, n);
        self.happen_watched(TriggerType::CounterRemovedOnce, &once);
        n
    }

    pub(crate) fn remove_player_counters(&mut self, p: PlayerId, kind: &CounterKind, n: i32) -> i32 {
        let n = n.min(self.count_on(Target::Player(p), kind)).max(0);
        change(&mut self.player_mut(p).counters, kind, -n);
        n
    }

    /// Untaps a permanent, or takes off a stun counter instead. True if it untapped.
    pub(crate) fn untap(&mut self, id: CardId) -> bool {
        if !self.card(id).tapped {
            return false;
        }
        if self.remove_counters(id, &CounterKind::Stun, 1) > 0 {
            return false;
        }
        self.card_mut(id).tapped = false;
        let card = self.snap(id);
        let player = card.controller;
        self.card_event(TriggerType::Untaps, card, Some(player));
        true
    }

    /// Forgets what moved since `what` began: nothing looks at it as a whole.
    pub(crate) fn not_batched<T>(&mut self, what: impl FnOnce(&mut Self) -> T) -> T {
        let before: Batch = std::mem::take(&mut self.batch);
        let out = what(self);
        self.batch = before;
        out
    }

    pub(crate) fn tapped_together(&mut self, cards: &[CardId]) {
        if !cards.is_empty() {
            let cards: Vec<Arc<Snap>> = cards.iter().map(|id| self.snap(*id)).collect();
            let cause = Cause::default().with(Key::Cards, cards.into_iter().map(Thing::Card));
            self.happen(&Happened::Watched(TriggerType::TapAll), &cause);
        }
    }
}
