//! Which engine features cards need, and how far the most common ones go.

use std::collections::{BTreeSet, HashMap};

use forge_cards::ability::{Ability, Replacement, SVar, StaticAbility, Trigger};
use forge_cards::compile::{Card, Face};
use forge_cards::db::CardDb;

const KINDS: [&str; 7] = ["effect", "trigger", "static", "replacement", "cost", "keyword", "count"];

/// Building blocks used anywhere on a card, as `kind name`.
pub fn features(card: &Card) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    card.faces.iter().for_each(|(_, f)| face(f, &mut out));
    out
}

fn face(f: &Face, out: &mut BTreeSet<String>) {
    f.abilities.iter().for_each(|a| ability(a, out));
    f.triggers.iter().for_each(|t| trigger(t, out));
    f.statics.iter().for_each(|s| static_ability(s, out));
    f.replacements.iter().for_each(|r| replacement(r, out));
    for k in &f.keywords {
        // lines that are not keywords are told apart by their first field
        let name = k.keyword.map_or_else(|| k.raw.split(':').next().unwrap_or_default(), |k| k.name());
        out.insert(format!("keyword {name}"));
    }
    for (_, svar) in f.svars.iter() {
        match svar {
            SVar::Ability(a) => ability(a, out),
            SVar::Trigger(t) => trigger(t, out),
            SVar::Static(s) => static_ability(s, out),
            SVar::Replacement(r) => replacement(r, out),
            SVar::Expr(e) => drop(out.insert(format!("count {}", e.head()))),
            SVar::Number(_) | SVar::Text(_) => {}
        }
    }
    f.variants.iter().for_each(|(_, v)| face(v, out));
}

fn ability(a: &Ability, out: &mut BTreeSet<String>) {
    out.insert(format!("effect {}", a.api));
    for part in a.cost.iter().flat_map(|c| &c.parts) {
        out.insert(format!("cost {}", part.kind.token()));
    }
}

fn trigger(t: &Trigger, out: &mut BTreeSet<String>) {
    out.insert(format!("trigger {}", t.mode));
}

fn static_ability(s: &StaticAbility, out: &mut BTreeSet<String>) {
    out.extend(s.modes.iter().map(|m| format!("static {m}")));
}

fn replacement(r: &Replacement, out: &mut BTreeSet<String>) {
    out.insert(format!("replacement {}", r.event));
}

pub fn print(db: &CardDb, verbose: bool) {
    let cards: Vec<_> = db.entries.iter().map(|e| features(&e.card)).collect();
    let mut uses: HashMap<&str, usize> = HashMap::new();
    for f in cards.iter().flatten() {
        *uses.entry(f).or_default() += 1;
    }
    let mut ranked: Vec<_> = uses.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let rank: HashMap<_, _> = ranked.iter().enumerate().map(|(i, (f, _))| (*f, i + 1)).collect();

    println!("{} cards use {} building blocks", cards.len(), ranked.len());
    for kind in KINDS {
        let n = ranked.iter().filter(|(f, _)| f.split(' ').next() == Some(kind)).count();
        println!("  {n:>4} {kind}");
    }

    // a card works once its rarest building block does
    let mut needed: Vec<_> = cards.iter().map(|c| c.iter().map(|f| rank[f.as_str()]).max().unwrap_or(0)).collect();
    needed.sort_unstable();
    println!("\nCards complete once the most used building blocks work:");
    for percent in [25, 50, 70, 80, 90, 95, 99, 100] {
        let index = (needed.len() * percent).div_ceil(100).saturating_sub(1);
        println!("  {percent:>3}% of cards: {:>4}", needed.get(index).copied().unwrap_or(0));
    }

    println!("\nMost used:");
    for (feature, n) in ranked.iter().take(if verbose { usize::MAX } else { 40 }) {
        println!("  {n:>6} {feature}");
    }
}
