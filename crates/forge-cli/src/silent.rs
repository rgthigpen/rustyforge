//! Looks for abilities that never did anything in recorded games, although their card was there.
//!
//! A game that matches Java shows nothing wrong, but it also shows nothing about an ability that had no effect in
//! it. Some of these are simply rare. Others never happen, here and in Java or only here, because nothing asks for
//! them. So this is a list to go through, and what is at the top had the most turns to do something.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use forge_engine::Library;
use forge_engine::rules::{CardRules, Event, Static, Zone};
use forge_engine::seen;

use crate::lockstep;

/// Fewer turns on the battlefield than that say nothing.
const TURNS: u32 = 30;

struct Ability {
    card: String,
    turns: u32,
    text: String,
    worked: bool,
}

/// The variant of an enum, or the two outer ones.
fn variant(debug: &str) -> String {
    debug.chars().take_while(|c| c.is_alphanumeric()).collect()
}

fn abilities(rules: &CardRules, turns: u32, out: &mut BTreeMap<String, Vec<Ability>>) {
    let here = |zones: &Option<Vec<Zone>>| zones.as_ref().is_none_or(|z| z.contains(&Zone::Battlefield));
    let mut add = |kind: String, text: &str, worked: bool| {
        let ability = Ability { card: rules.name.clone(), turns, text: text.to_owned(), worked };
        let of_kind = out.entry(kind).or_default();
        // a second one for the same text, such as for another zone, is enough
        match of_kind.iter_mut().find(|a| a.card == ability.card && a.text == ability.text) {
            Some(same) => same.worked |= ability.worked,
            None => of_kind.push(ability),
        }
    };
    for t in rules.triggers.iter().filter(|t| here(&t.zones) && t.event != Event::Reflexive) {
        add(format!("trigger {}", t.event.mode()), &t.text, seen::has_fired(&rules.name, t));
    }
    for s in &rules.statics {
        let (kind, worked) = match &**s {
            Static::Law(law) => {
                // what counts on the stack or anywhere is not about the battlefield
                if !law.zones.as_ref().is_none_or(|z| z.contains(&Zone::Battlefield)) {
                    continue;
                }
                (format!("static {}", variant(&format!("{:?}", law.rule))), seen::has_worked(law))
            }
            Static::Price(p) => ("static Price".to_owned(), seen::has_worked(p)),
            s @ Static::Continuous { zones, .. } if zones.contains(&Zone::Battlefield) => {
                ("static Continuous".to_owned(), seen::has_worked(s))
            }
            s @ (Static::AttackCost { .. }
            | Static::BlockCost { .. }
            | Static::ActivateAsIfHaste(..)
            | Static::KeepMana { .. }
            | Static::ExertToAttack { .. }) => (format!("static {}", variant(&format!("{s:?}"))), seen::has_worked(s)),
            // nothing says when these work
            _ => continue,
        };
        add(kind, &format!("{s:?}").chars().take(160).collect::<String>(), worked);
    }
    for r in rules.replacements.iter().filter(|r| here(&r.zones)) {
        add(format!("replacement {}", variant(&format!("{:?}", r.on))), &r.text, seen::has_worked(&**r));
    }
}

pub fn run(res: &Path, folders: &[&str], verbose: bool) -> std::io::Result<ExitCode> {
    seen::start();
    for folder in folders {
        // how far the games agree is said there; what worked up to a difference counts
        let _ = lockstep::run(res, folder, None, false)?;
    }
    let turns = seen::turns_there();
    let library = Library::load(res)?;
    let mut all: BTreeMap<String, Vec<Ability>> = BTreeMap::new();
    for rules in library.cards.entries.iter().filter_map(|e| library.rules(e).ok()) {
        let faces: Vec<&CardRules> = std::iter::once(&rules).chain(rules.faces.iter().map(Arc::as_ref)).collect();
        for face in faces {
            if let Some(turns) = turns.get(&face.name).filter(|n| **n >= TURNS) {
                abilities(face, *turns, &mut all);
            }
        }
    }
    let count = |worked: bool| all.values().flatten().filter(|a| a.worked == worked).count();
    println!(
        "\n{} abilities of cards that were there for {TURNS} turns or more did something, {} did not",
        count(true),
        count(false)
    );
    let sum = |list: &[Ability]| list.iter().map(|a| a.turns).sum::<u32>();
    let (never, mut some): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, list)| list.iter().all(|a| !a.worked));
    println!("\nKinds of which none ever did, with how many there are and their turns:");
    let mut never: Vec<_> = never.iter().map(|(kind, list)| (sum(list), kind, list)).collect();
    never.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (turns, kind, list) in never {
        let names: Vec<_> = list.iter().take(4).map(|a| a.card.as_str()).collect();
        println!("{turns:>7}  {kind}, {}: {}", list.len(), names.join("; "));
    }
    println!("\nThe others, with their turns:");
    for (kind, list) in &mut some {
        let working = list.iter().filter(|a| a.worked).count();
        list.retain(|a| !a.worked);
        list.sort_by(|a, b| b.turns.cmp(&a.turns).then(a.card.cmp(&b.card)));
        if list.is_empty() {
            continue;
        }
        println!("{kind}: {working} did something, {} did not", list.len());
        for a in list.iter().take(if verbose { usize::MAX } else { 8 }) {
            println!("{:>7}  {}: {}", a.turns, a.card, a.text.chars().take(200).collect::<String>());
        }
    }
    Ok(ExitCode::SUCCESS)
}
