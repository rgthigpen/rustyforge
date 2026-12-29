//! Counters on permanents and players, what they do by themselves, and who notices them.

use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock};

use rf_cards::compile::compile;
use rf_cards::script::RawCard;
use rf_cards::types::{TypeChange, TypeLists};
use rf_cards::{CoreType, TriggerType};

use crate::effects::{Act, Io};
use crate::events::Happened;
use crate::lasting::Until;
use crate::layers::What;
use crate::log::Kind;
use crate::lower::{activated, simple};
use crate::replace::{self, Attempt, Occasion, Outcome, Replacement};
use crate::rules::{
    AbilityChange, Activated, Alternative, Amount, Base, CardRules, Cmp, Cost, CounterKind, Defined, Event, Filter,
    Gained, Kinds, KwSet, Like, Losing, Op, Produced, Prop, Valid, Zone,
};
use crate::state::{CardId, Cause, Ctx, Game, PlayerId, Snap, Step, Target};
use crate::turn::Stop;
use crate::watched::{Flag, Key, Test, Thing};

/// Counters to be put on something, as one effect hands them out.
pub(crate) type Puts = Vec<(Target, CounterKind, i32)>;

/// As many counters of a kind as anything can have. Whoever doubles them every turn gets there, and what is worked out
/// from them still has to fit in a number.
const MOST: i32 = 1_000_000_000;

/// What a kind of counter makes of what it is on, apart from its size. Java: `Card.createCounterStatic`.
fn effects_of(kind: &CounterKind, n: i32) -> Vec<What> {
    match kind {
        // unlike the other keywords that counters give, this one counts each time
        CounterKind::Named(name) if &**name == "Exalted" => {
            let gain =
                Gained { named: vec![EXALTED.named[0].clone(); usize::try_from(n).unwrap_or(0)], ..Gained::default() };
            vec![What::Abilities(Arc::new(AbilityChange { gain, ..AbilityChange::default() }))]
        }
        CounterKind::Keyword(k) => {
            vec![What::Abilities(Arc::new(AbilityChange::keywords(KwSet::EMPTY.with(*k))))]
        }
        CounterKind::Named(name) if &**name == "Decayed" => vec![What::Abilities(Arc::clone(&DECAYED))],
        // a land with no abilities but mana of its colours
        CounterKind::Named(name) if &**name == "MANABOND" => {
            let mut types = TypeChange::new(&TypeLists::default());
            (types.clear.core, types.clear.subtypes) = (true, true);
            types.add.core.push(CoreType::Land);
            let gain = Gained { activated: vec![Arc::clone(&BONDED)], ..Gained::default() };
            let abilities = AbilityChange { lose: Losing::All, gain, ..AbilityChange::default() };
            vec![What::Types(Arc::new(types)), What::Abilities(Arc::new(abilities))]
        }
        _ => Vec::new(),
    }
}

/// The keyword, which is more than a yes or no.
static DECAYED: LazyLock<Arc<AbilityChange>> = LazyLock::new(|| {
    let types = TypeLists::default();
    let (raw, _) = rf_cards::script::RawCard::parse("Name:Decayed\nTypes:Creature\nK:Decayed\n");
    let (card, _) = rf_cards::compile::compile(&raw, &types, |_| None);
    let rules =
        crate::lower::lower(&card, &types, &|name| Err(format!("token {name}"))).expect("it is a known keyword");
    let gain = Gained { named: rules.named.clone(), ..Gained::default() };
    Arc::new(AbilityChange { gain, ..AbilityChange::default() })
});

static EXALTED: LazyLock<CardRules> = LazyLock::new(|| {
    let types = TypeLists::default();
    let (raw, _) = RawCard::parse("Name:Exalted\nTypes:Creature\nPT:0/0\nK:Exalted\n");
    let (card, _) = compile(&raw, &types, |_| None);
    crate::lower::lower(&card, &types, &|name: &str| Err(format!("token {name}"))).expect("a keyword of Forge's")
});

/// Mana of any color that the card has by then.
static BONDED: LazyLock<Arc<Activated>> = LazyLock::new(|| {
    let kinds = Kinds::Like(Like::ColorOf(Valid::Defined(Defined::Source)));
    let mana = Op::Mana(Produced {
        kinds,
        amount: Amount::Fixed(1),
        each: None,
        who: Defined::You,
        chooser: None,
        firebends: false,
        spec: None,
    });
    let text = "Add one mana of any of this card's colors.".to_owned();
    Arc::new(Activated { is_mana: true, ..activated(Cost::tap(), simple(mana), text) })
});

/// What a shield counter does about damage and about being destroyed by an effect. Java:
/// `Card.updateReplacementEffects`.
pub(crate) static SHIELD: LazyLock<[Arc<Replacement>; 2]> = LazyLock::new(|| {
    let lose = simple(Op::Act(Arc::new(LoseShield)));
    let itself =
        || Some(Filter(vec![Alternative { negated: false, base: Base::Card, props: vec![(false, Prop::SelfCard)] }]));
    let damaged = Occasion::Damaged {
        source: None,
        target: itself(),
        combat: None,
        amount: None,
        to: None,
        cause: None,
        like_source: None,
    };
    let text = "If damage would be dealt to this permanent, prevent that damage and remove a shield counter from it.";
    let damage = Replacement {
        after: Some(Arc::clone(&lose)),
        prevents: true,
        always: true,
        ..Replacement::new(damaged, text.to_owned())
    };
    let text = "If this permanent would be destroyed as the result of an effect, instead remove a shield counter \
                from it.";
    let destroyed = Occasion::Destroyed { card: itself(), shield: false };
    let destroy = Replacement { effect: Some(lose), ..Replacement::new(destroyed, text.to_owned()) };
    [Arc::new(damage), Arc::new(destroy)]
});

pub(crate) fn shield() -> CounterKind {
    CounterKind::Named("SHIELD".into())
}

#[derive(Debug)]
struct LoseShield;

impl Act for LoseShield {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        if g.is_current(o) {
            g.remove_counters(o.id, &shield(), 1, None);
        }
        Ok(())
    }
}

fn change(counters: &mut Vec<(CounterKind, i32)>, kind: &CounterKind, n: i32) {
    match counters.iter_mut().find(|(k, _)| k == kind) {
        Some((_, have)) => *have = have.saturating_add(n),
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
            let times = self.card(id).counter_times.clone();
            for (kind, n) in self.card(id).counters.clone() {
                let since = times.iter().find(|(k, _)| *k == kind).map_or(0, |(_, t)| *t);
                for what in effects_of(&kind, n) {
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
        // this also takes them away
        let room = self.most_counters(id, kind).map_or(MOST, |most| most.min(MOST)) - self.card(id).counters(kind);
        let n = if n > 0 { n.min(room.max(0)) } else { n };
        if n == 0 {
            return;
        }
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
            Target::Ability(_) => &[],
        }
    }

    pub(crate) fn count_on(&self, t: Target, kind: &CounterKind) -> i32 {
        self.counters_on(t).iter().find(|(k, _)| k == kind).map_or(0, |(_, n)| *n)
    }

    /// `by` puts counters on one permanent.
    pub(crate) fn add_counters(
        &mut self,
        io: Io<'_, '_>,
        by: PlayerId,
        id: CardId,
        kind: &CounterKind,
        n: i32,
    ) -> Result<(), Stop> {
        self.put_counters(io, vec![(Target::Card(self.obj(id)), kind.clone(), n)], by)
    }

    /// Puts all counters of one effect, which some abilities look at together. Java:
    /// `GameEntityCounterTable.replaceCounterEffect`.
    pub(crate) fn put_counters(&mut self, io: Io<'_, '_>, puts: Puts, by: PlayerId) -> Result<(), Stop> {
        self.put_counters_by(io, puts, (by, true))
    }

    /// The same, where `by` also says whether that is an effect, and not a cost, a special action or a rule.
    pub(crate) fn put_counters_by(&mut self, io: Io<'_, '_>, puts: Puts, by: (PlayerId, bool)) -> Result<(), Stop> {
        self.put_counters_up_to(io, puts, by, None).map(|_| ())
    }

    /// The same, but nothing ends up with more than `most` counters of a kind because of it. Returns what came of it.
    pub(crate) fn put_counters_up_to(
        &mut self,
        io: Io<'_, '_>,
        puts: Puts,
        (by, effect): (PlayerId, bool),
        most: Option<i32>,
    ) -> Result<Puts, Stop> {
        let mut wanted: Vec<(Target, Vec<(CounterKind, i32)>)> = Vec::new();
        for (t, kind, n) in puts.into_iter().filter(|(t, kind, n)| *n > 0 && self.can_have_counters(*t, kind)) {
            let i = wanted.iter().position(|(u, _)| *u == t).unwrap_or_else(|| {
                wanted.push((t, Vec::new()));
                wanted.len() - 1
            });
            change(&mut wanted[i].1, &kind, n);
        }
        let mut together: Puts = Vec::new();
        for (t, list) in wanted {
            let card = if let Target::Card(o) = t { Some(self.snap(o.id)) } else { None };
            let what = replace::What::Counters { by, effect, list };
            let mut event = Attempt { what, affected: t, card, outcome: None, counting: None };
            if self.replace(io, &mut event)?.is_none_or(|o| o == Outcome::Updated)
                && let replace::What::Counters { list, .. } = event.what
            {
                let capped = list.into_iter().map(|(kind, n)| {
                    let has = self.count_on(t, &kind);
                    if n > MOST - has {
                        self.java_mistake("so many counters that their number becomes negative");
                    }
                    (t, kind, n.min(most.map_or(MOST, |most| most.min(MOST)) - has))
                });
                together.extend(capped.filter(|(.., n)| *n > 0).collect::<Vec<_>>());
            }
        }
        for (t, kind, n) in &together {
            match t {
                Target::Card(o) => self.raise_counters(o.id, kind, *n),
                Target::Player(p) => change(&mut self.player_mut(*p).counters, kind, *n),
                Target::Ability(_) => {}
            }
            self.note(Kind::Other, |s| s.target(*t).verb("gets").text(counters_said(*n, kind)));
            self.counters_added(*t, kind, *n, by);
        }
        if together.is_empty() {
            return Ok(together);
        }
        for (t, ..) in &together {
            if let Target::Player(p) = t {
                self.update_radiation(*p);
            }
        }
        self.refresh_with_old_triggers(|g| g.counters_together(together.clone(), by));
        Ok(together)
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
            // what was put there just now is in that list already
            let now = together.iter().filter(|(u, ..)| u == t).count();
            let ever = |g: &Self, id| g.counters_this_turn.iter().filter(|(_, card, ..)| card.obj.id == id).count();
            let first = matches!(t, Target::Card(o) if ever(self, o.id) <= now);
            let cause = Cause::default().with(Key::Object, self.as_thing(*t)).flag(Flag::FirstTime, first);
            self.happen_watched(TriggerType::CounterTypeAddedAll, cause);
            let amount = together.iter().filter(|(u, ..)| u == t).map(|(.., n)| n).sum();
            let counters = together.iter().filter(|(u, ..)| u == t).cloned().collect();
            let cause = Cause { amount, counters, ..Cause::default() }
                .with(Key::Source, [Thing::Player(by)])
                .with(Key::Object, self.as_thing(*t));
            self.happen_watched(TriggerType::CounterPlayerAddedAll, cause);
        }
        let all = each.iter().filter_map(|t| {
            let n = together.iter().filter(|(u, ..)| u == t).map(|(.., n)| n).sum();
            Some((self.as_thing(*t)?, n))
        });
        let cause = Cause::default().with(Key::Source, [Thing::Player(by)]).weighted(Key::Objects, all.collect());
        let cause = Cause { counters: together, ..cause };
        self.happen_watched(TriggerType::CounterAddedAll, cause);
    }

    pub(crate) fn can_have_counters(&self, t: Target, kind: &CounterKind) -> bool {
        match t {
            Target::Card(o) => {
                self.is_current(o)
                    && self.card(o.id).zone != Zone::PhasedOut
                    && !self.cant_put_counter(&self.snap(o.id), kind)
            }
            Target::Player(p) => !self.player(p).lost && !self.cant_give_counter(p, kind),
            Target::Ability(_) => false,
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
        self.each_counter(TriggerType::CounterAdded, kind, n, |i| now - n + 1 + i, cause);
        let first = match t {
            Target::Card(o) => {
                let snap = self.snap(o.id);
                self.counters_this_turn.push((by, snap, kind.clone(), n));
                let card = self.card_mut(o.id);
                let first = !card.got_counters.contains(kind);
                card.got_counters.push(kind.clone());
                first
            }
            Target::Player(_) | Target::Ability(_) => false,
        };
        let once = cause(self, n).flag(Flag::FirstTime, first);
        self.happen_watched(TriggerType::CounterAddedOnce, once);
    }

    /// Says for each of `n` counters that it was put on or taken off, one after the other. `amount` is how many there
    /// are after each.
    ///
    /// Java does so for every one (`Card.addCounterInternal`). But there can be millions, and nearly all abilities that
    /// look for this want another kind (a Saga its lore counters), or one number, or trigger only once each turn. So
    /// only those counters are told of that some ability could care about.
    fn each_counter(
        &mut self,
        mode: TriggerType,
        kind: &CounterKind,
        n: i32,
        amount: impl Fn(i32) -> i32,
        cause: impl Fn(&Self, i32) -> Cause,
    ) {
        let event = Event::Watched(mode);
        if !self.anything_triggers(|e| *e == event) {
            return;
        }
        let there = self.cards.iter().flat_map(|c| &c.rules.triggers).chain(self.delayed.iter().map(|d| &d.trigger));
        let gone = self.departed.iter().flat_map(|s| &s.rules.triggers);
        let gone = gone.chain(self.lost_triggers.iter().map(|(_, t)| t));
        let (mut every, mut heard) = (false, BTreeSet::new());
        for t in there.chain(gone).filter(|t| t.event == event) {
            if t.tests.iter().any(|test| matches!(test, Test::Counter(k) if k != kind)) {
                continue;
            }
            let exact = t.tests.iter().find_map(|test| match test {
                Test::Amount(Cmp::Eq, n) => Some(*n),
                _ => None,
            });
            match (exact, t.per_turn) {
                // the numbers go up or down by one
                (Some(m), _) => {
                    heard.extend(Some((m - amount(0)) * (amount(1) - amount(0))).filter(|i| (0..n).contains(i)))
                }
                (None, Some(most)) => heard.extend(0..n.min(i32::try_from(most).unwrap_or(n))),
                (None, None) => every = true,
            }
        }
        let which: Box<dyn Iterator<Item = i32>> = if every { Box::new(0..n) } else { Box::new(heard.into_iter()) };
        for i in which {
            let one = cause(self, amount(i));
            self.happen(Happened::Watched(mode), one);
        }
    }

    /// Takes off as many as there are and says how many that were.
    pub(crate) fn remove_counters(&mut self, id: CardId, kind: &CounterKind, n: i32, by: Option<PlayerId>) -> i32 {
        let t = Target::Card(self.obj(id));
        let had = self.count_on(t, kind);
        let n = n.min(had);
        if n <= 0 || self.card(id).zone == Zone::PhasedOut || self.keeps_counters(id, kind, had - n) {
            return 0;
        }
        let suspended = self.is_suspended(id);
        self.raise_counters(id, kind, -n);
        self.note(Kind::Other, |s| s.card(id).verb("loses").text(counters_said(n, kind)));
        let after = self.snap(id);
        self.annals.removed.push((kind.clone(), t, Some(after), n));
        let cause = |g: &Self, amount: i32| {
            Cause { amount, counter: Some(kind.clone()), ..Cause::default() }
                .with(Key::Card, g.as_thing(t))
                .with(Key::Player, by.map(Thing::Player))
        };
        self.each_counter(TriggerType::CounterRemoved, kind, n, |i| had - 1 - i, cause);
        // whatever took the last one
        if suspended && !self.is_suspended(id) {
            self.play_suspended(id);
        }
        let once = cause(self, n);
        self.happen_watched(TriggerType::CounterRemovedOnce, once);
        n
    }

    /// Whether something says that these can't be removed. Java: `Card.canRemoveCounters`.
    fn keeps_counters(&self, id: CardId, kind: &CounterKind, left: i32) -> bool {
        let what = crate::replace::What::LoseCounters { kind: kind.clone(), damage: false, left };
        self.could_be_replaced(&what) && self.cant_happen(&self.about_card(id, what))
    }

    /// Damage takes counters away. Java: `Card.subtractCounter` with `isDamage`.
    pub(crate) fn damage_counters(
        &mut self,
        io: crate::effects::Io<'_, '_>,
        id: CardId,
        kind: &CounterKind,
        n: i32,
    ) -> Result<(), crate::turn::Stop> {
        let had = self.count_on(Target::Card(self.obj(id)), kind);
        let what = crate::replace::What::LoseCounters { kind: kind.clone(), damage: true, left: had - n.min(had) };
        let mut left = had - n.min(had);
        if had > 0 && self.could_be_replaced(&what) {
            let mut event = self.about_card(id, what);
            match self.replace(io, &mut event)? {
                None | Some(crate::replace::Outcome::Updated) => left = event.amount(),
                _ => return Ok(()),
            }
        }
        self.remove_counters(id, kind, had - left, None);
        Ok(())
    }

    pub(crate) fn about_card(&self, id: CardId, what: crate::replace::What) -> crate::replace::Attempt {
        crate::replace::Attempt {
            what,
            affected: Target::Card(self.obj(id)),
            card: Some(self.snap(id)),
            outcome: None,
            counting: None,
        }
    }

    pub(crate) fn remove_player_counters(&mut self, p: PlayerId, kind: &CounterKind, n: i32) -> i32 {
        let n = n.min(self.count_on(Target::Player(p), kind)).max(0);
        change(&mut self.player_mut(p).counters, kind, -n);
        self.update_radiation(p);
        if n > 0 {
            self.annals.removed.push((kind.clone(), Target::Player(p), None, n));
        }
        n
    }

    /// Untaps a permanent, or takes off a stun counter instead. True if it untapped.
    pub(crate) fn untap(&mut self, id: CardId, step: Option<PlayerId>) -> bool {
        if !self.can_untap(id, step) {
            return false;
        }
        // Java: `stunCounterReplaceUntap` in `Card.updateReplacementEffects`. It stays tapped even if the counter does
        if self.card(id).counters(&CounterKind::Stun) > 0 {
            self.remove_counters(id, &CounterKind::Stun, 1, None);
            return false;
        }
        // changes can last as long as it stays tapped
        let o = self.obj(id);
        self.card_mut(id).tapped = false;
        let card = self.snap(id);
        let player = card.controller;
        self.card_event(TriggerType::Untaps, card, Some(player));
        // Java: `Card.untap` runs the triggers first, so what an effect says about it untapping still happens
        self.end(|u| *u == Until::Untaps(o));
        true
    }

    pub(crate) fn tapped_together(&mut self, cards: &[CardId]) {
        if !cards.is_empty() {
            let cards: Vec<Arc<Snap>> = cards.iter().map(|id| self.snap(*id)).collect();
            let cause = Cause::default().with(Key::Cards, cards.into_iter().map(Thing::Card));
            self.happen_watched(TriggerType::TapAll, cause);
        }
    }
}

/// " two +1/+1 counters", " an age counter".
pub(crate) fn counters_said(n: i32, kind: &crate::rules::CounterKind) -> String {
    let words = ["no", "", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
    let name = kind.said();
    if n == 1 {
        return format!(" {} counter", crate::log::with_article(&name));
    }
    let count = usize::try_from(n).ok().and_then(|n| words.get(n)).map_or_else(|| n.to_string(), |w| (*w).to_owned());
    format!(" {count} {name} counters")
}
