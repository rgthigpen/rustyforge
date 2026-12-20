//! Permanents that are the same for a decision, so that it is made once for all of them. The AI groups its plans by
//! these kinds, and the rules judge a crowd of tokens once per kind where nothing on the table can tell them apart.
//!
//! "Our 4/4 blocking one of the attacker's 1/1 Elves is no different from blocking another of them; blocking the 15/15
//! commander is." A *kind* is a set of permanents that nothing in the rules, and nothing the player weighs, can tell
//! apart: the same card or token, with the same current size and keywords, counters, damage, tapped state,
//! controller and rules, and nothing attached to it or marked on it. Anything unusual (an Aura, a mark, a lasting
//! effect that only some of them have, a detained creature) makes a permanent a kind of its own, so that a wrong
//! grouping can only come from what the engine keeps outside of these.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use crate::state::{Card, CardId, Game};

/// What makes a permanent unlike others of its card. Equal keys, equal kinds.
struct Key<'a> {
    id: CardId,
    card: &'a Card,
    /// A permanent that cannot be grouped is its own kind.
    alone: bool,
    changes: String,
}

impl<'a> Key<'a> {
    fn of(g: &'a Game, id: CardId, hosts: &HashSet<CardId>) -> Self {
        let card = g.card(id);
        let alone = hosts.contains(&id)
            || card.attached_to.is_some()
            || !card.detained.is_empty()
            || !card.stickers.is_empty()
            || card.must_attack.is_some()
            || !card.exerted_by.is_empty()
            || card.commander;
        let changes = if card.changes.is_empty() { String::new() } else { format!("{:?}", card.changes) };
        Key { id, card, alone, changes }
    }

    fn hash(&self) -> u64 {
        let c = self.card;
        let mut h = DefaultHasher::new();
        if self.alone {
            self.id.0.hash(&mut h);
        }
        (c.whole.name.as_str(), c.token, c.controller.0, c.tapped, c.damage, c.now.power, c.now.toughness).hash(&mut h);
        h.finish()
    }

    fn same(&self, o: &Key<'_>) -> bool {
        let (a, b) = (self.card, o.card);
        if self.alone || o.alone {
            return self.id == o.id;
        }
        let rules = |x: &Arc<_>, y: &Arc<_>| Arc::ptr_eq(x, y) || **x == **y;
        a.face == b.face
            && a.token == b.token
            && a.controller == b.controller
            && a.tapped == b.tapped
            && a.settled == b.settled
            && a.damage == b.damage
            && a.deathtouched == b.deathtouched
            && a.now == b.now
            && a.counters == b.counters
            && a.marks == b.marks
            && a.owner == b.owner
            && self.changes == o.changes
            && rules(&a.whole, &b.whole)
            && rules(&a.rules, &b.rules)
    }
}

/// The kinds among these permanents, each as its members in the order they were given; the kinds are in the order
/// that their first members come in. `extra` tells things about the permanent that the key does not know (what it
/// attacks, for example): different answers, different kinds.
pub fn kinds<X: Eq + Hash + Clone>(g: &Game, ids: &[CardId], extra: impl Fn(CardId) -> X) -> Vec<Vec<CardId>> {
    // permanents that something is attached to
    let hosts: HashSet<CardId> = g.battlefield.iter().filter_map(|id| g.card(*id).attached_to).collect();
    let mut groups: Vec<(Key<'_>, X, Vec<CardId>)> = Vec::new();
    let mut by_hash: HashMap<u64, Vec<usize>> = HashMap::new();
    for id in ids {
        let key = Key::of(g, *id, &hosts);
        let x = extra(*id);
        let mut h = DefaultHasher::new();
        key.hash().hash(&mut h);
        x.hash(&mut h);
        let bucket = by_hash.entry(h.finish()).or_default();
        if let Some(k) = bucket.iter().copied().find(|k| groups[*k].1 == x && groups[*k].0.same(&key)) {
            groups[k].2.push(*id);
        } else {
            bucket.push(groups.len());
            groups.push((key, x, vec![*id]));
        }
    }
    groups.into_iter().map(|(_, _, members)| members).collect()
}
