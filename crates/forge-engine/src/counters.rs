//! Counters that change the card they are on. Java: `Card.createCounterStatic`.

use std::sync::{Arc, LazyLock};

use forge_cards::CoreType;
use forge_cards::types::{Cleared, TypeChange, TypeLists};

use crate::lower::{activated, simple};
use crate::rules::{
    AbilityChange, Activated, Affected, Amount, Cost, Count, CounterKind, Defined, Gained, Kinds, Like, Losing,
    Modifiers, Op, Produced, Static, Valid, Zone,
};
use crate::state::Card;

const HONE: &str = "HONE";
const MANABOND: &str = "MANABOND";

fn named(kind: &CounterKind, name: &str) -> bool {
    matches!(kind, CounterKind::Named(n) if **n == *name)
}

pub(crate) fn is_manabond(kind: &CounterKind) -> bool {
    named(kind, MANABOND)
}

fn always(affected: Affected, modifiers: Modifiers) -> Arc<Static> {
    Arc::new(Static::Continuous {
        affected,
        modifiers: Box::new(modifiers),
        conditions: Vec::new(),
        zones: vec![Zone::Battlefield],
        affected_zones: vec![Zone::Battlefield],
        cda: false,
    })
}

/// The equipped creature gets +1/+0 for each of them.
static HONED: LazyLock<Arc<Static>> = LazyLock::new(|| {
    let power = Some(Amount::Count(Box::new(Count::SourceCounters(CounterKind::Named(HONE.into())))));
    always(Affected::AttachedTo(None), Modifiers { power, ..Modifiers::default() })
});

/// It is only a land without abilities, which can be tapped for mana of any of its colors.
static BONDED: LazyLock<Arc<Static>> = LazyLock::new(|| {
    let mut types = TypeChange::new(&TypeLists::default());
    types.clear = Cleared { core: true, subtypes: true, ..Cleared::default() };
    types.add.core.push(CoreType::Land);
    let kinds = Kinds::Like(Like::ColorOf(Valid::Defined(Defined::Source)));
    let mana = Op::Mana(Produced { kinds, amount: Amount::Fixed(1), who: Defined::You, spec: None });
    let tap = Activated { is_mana: true, ..activated(Cost::tap(), simple(mana), String::new()) };
    let gain = Gained { activated: vec![Arc::new(tap)], ..Gained::default() };
    let abilities = Some(Arc::new(AbilityChange { lose: Losing::All, gain, ..AbilityChange::default() }));
    always(Affected::Source(None), Modifiers { types: Some(Arc::new(types)), abilities, ..Modifiers::default() })
});

/// What the counters on this card do, and since when.
pub(crate) fn statics(c: &Card) -> impl Iterator<Item = (&Arc<Static>, u64)> {
    c.counters.iter().filter_map(|(kind, _)| match kind {
        k if named(k, HONE) => Some((&*HONED, c.timestamp)),
        k if is_manabond(k) => Some((&*BONDED, c.marks.manabonded)),
        _ => None,
    })
}

/// Whether this comes from counters, so the card cannot lose it with its abilities.
pub(crate) fn is_own(ability: &Arc<Static>) -> bool {
    Arc::ptr_eq(ability, &HONED) || Arc::ptr_eq(ability, &BONDED)
}
