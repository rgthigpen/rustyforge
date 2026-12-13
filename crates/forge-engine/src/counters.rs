//! Counters on permanents and players, what they do by themselves, and who notices them.

use std::sync::{Arc, LazyLock};

use forge_cards::mana::Colors;
use forge_cards::types::{TypeChange, TypeLists};
use forge_cards::{CoreType, TriggerType};

use crate::events::Happened;
use crate::layers::{Until, What};
use crate::lower::{activated, simple};
use crate::rules::{AbilityChange, Activated, Amount, Cost, CounterKind, Gained, KwSet, Losing, Op, Produced};
use crate::state::{Batch, CardId, Cause, Game, PlayerId, Snap, Target};
use crate::triggers::{Flag, Key, Thing};

/// Counters to be put on something, as one effect hands them out.
pub(crate) type Puts = Vec<(Target, CounterKind, i32)>;

/// What a kind of counter makes of what it is on, apart from its size. Java: `Card.createCounterStatic`.
fn effects_of(kind: &CounterKind, colors: Colors) -> Vec<What> {
    match kind {
        CounterKind::Keyword(k) => {
            vec![What::Abilities(Arc::new(AbilityChange::keywords(KwSet::EMPTY.with(*k))))]
        }
        // a land with no abilities but mana of its colours
        CounterKind::Named(name) if &**name == "MANABOND" => {
            let mut types = TypeChange::new(&TypeLists::default());
            (types.clear.core, types.clear.subtypes) = (true, true);
            types.add.core.push(CoreType::Land);
            let gain = Gained {
                activated: (colors.0 != 0).then(|| Arc::clone(&BONDED[usize::from(colors.0)])).into_iter().collect(),
                ..Gained::default()
            };
            let abilities = AbilityChange { lose: Losing::All, gain, ..AbilityChange::default() };
            vec![What::Types(Arc::new(types)), What::Abilities(Arc::new(abilities))]
        }
        _ => Vec::new(),
    }
}

/// Mana abilities for every combination of colours.
static BONDED: LazyLock<Vec<Arc<Activated>>> = LazyLock::new(|| {
    let ability = |kinds| {
        let mana = Op::Mana(Produced { kinds, amount: Amount::Fixed(1) });
        let text = "Add one mana of any of this card's colors.".to_owned();
        Arc::new(activated(Cost { tap: true, ..Cost::default() }, simple(mana), text))
    };
    (0..32).map(ability).collect()
});

fn change(counters: &mut Vec<(CounterKind, i32)>, kind: &CounterKind, n: i32) {
    match counters.iter_mut().find(|(k, _)| k == kind) {
        Some((_, have)) => *have += n,
        None => counters.push((kind.clone(), n)),
    }
    counters.retain(|(_, n)| *n > 0);
}

impl Game {
    /// What counters do by themselves, as changes from when the last of their kind was added.
    pub(crate) fn apply_counters(&mut self) {
        for id in self.battlefield.clone() {
            if self.card(id).counters.is_empty() {
                continue;
            }
            let (times, colors) = (self.card(id).counter_times.clone(), self.card(id).base().colors);
            for (kind, n) in self.card(id).counters.clone() {
                let since = times.iter().find(|(k, _)| *k == kind).map_or(0, |(_, t)| *t);
                for what in effects_of(&kind, colors) {
                    self.card_mut(id).change(since, what);
                }
                let equipment = self.card(id).base().types.has_subtype("Equipment");
                if let CounterKind::Named(name) = &kind
                    && &**name == "HONE"
                    && equipment
                    && let Some(host) = self.card(id).attached_to
                {
                    self.card_mut(host).change(since, What::Size(n, 0));
                }
            }
        }
    }

    /// Puts counters on a card without anything noticing.
    pub(crate) fn raise_counters(&mut self, id: CardId, kind: &CounterKind, n: i32) {
        let time = self.tick();
        let card = self.card_mut(id);
        change(&mut card.counters, kind, n);
        match card.counter_times.iter_mut().find(|(k, _)| k == kind) {
            Some((_, since)) => *since = time,
            None => card.counter_times.push((kind.clone(), time)),
        }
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
        for (t, kind, n) in &together {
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
        for (t, ..) in &together {
            if let Target::Player(p) = t {
                self.update_radiation(*p);
            }
        }
        self.refresh();
        self.counters_together(together, by);
    }

    /// All counters of one effect, or those that something enters with. Java:
    /// `GameEntityCounterTable.triggerCountersPutAll`.
    pub(crate) fn counters_together(&mut self, together: Puts, by: PlayerId) {
        let mut each: Vec<Target> = Vec::new();
        together.iter().for_each(|(t, ..)| {
            if !each.contains(t) {
                each.push(*t);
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
        self.update_radiation(p);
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
        // changes can last as long as it stays tapped
        let o = self.obj(id);
        self.end(|u| *u == Until::Untaps(o));
        self.card_mut(id).tapped = false;
        let card = self.snap(id);
        let player = card.controller;
        self.card_event(TriggerType::Untaps, card, Some(player));
        true
    }

    /// What moved because of `what`, which is not part of what moved before.
    pub(crate) fn moved_apart(&mut self, what: impl FnOnce(&mut Self)) -> Batch {
        let before = std::mem::take(&mut self.batch);
        what(self);
        std::mem::replace(&mut self.batch, before)
    }

    pub(crate) fn tapped_together(&mut self, cards: &[CardId]) {
        if !cards.is_empty() {
            let cards: Vec<Arc<Snap>> = cards.iter().map(|id| self.snap(*id)).collect();
            let cause = Cause::default().with(Key::Cards, cards.into_iter().map(Thing::Card));
            self.happen(&Happened::Watched(TriggerType::TapAll), &cause);
        }
    }
}
