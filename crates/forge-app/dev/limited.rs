//! Draft and sealed without a window: opens packs, drafts and builds sealed pools with `forge_app::limited`, and prints
//! them as `tools/limited/Limited.java` prints what Forge does, so that the two can be compared
//! (`tools/limited/compare.sh`). `FORGE_RES` names Forge's res folder.
//!
//!   cargo run --release -p forge-app --example limited -- packs SET [N] [SEED]   packs, a line each
//!   ... draft SET [SEED] [--any]    eight computer drafters: each seat's colours and deck
//!   ... sealed SET [SEED] [--any]   a pool for each of eight players and the deck each builds
//!   ... check [N]                   N drafts and N pools of several sets: are the decks sensible?
//!
//! `--any` lets decks have cards that the engine cannot play. `sheet` and `make` print what a slot can hold.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use forge_app::limited::Limited;
use forge_app::limited::build::Built;
use forge_app::limited::packs::Card;
use forge_app::world::World;
use forge_engine::rng::JavaRandom;

fn main() -> io::Result<ExitCode> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let res = std::env::var_os("FORGE_RES").map_or_else(|| PathBuf::from("../forge/forge-gui/res"), PathBuf::from);
    run(&res, &args)
}

fn run(res: &Path, args: &[&str]) -> io::Result<ExitCode> {
    let any = args.contains(&"--any");
    let args: Vec<&str> = args.iter().copied().filter(|a| *a != "--any").collect();
    let world = World::load(res).map_err(io::Error::other)?;
    let limited = Limited::load(Arc::new(world), res);
    let number = |i: usize, default: i64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(default);
    let each = |sets: &str, f: &dyn Fn(&str) -> Result<(), String>| {
        for set in sets.split(',') {
            if let Err(e) = f(set) {
                println!("[S] error {set}: {e}");
            }
        }
    };
    match args[..] {
        ["packs", sets, ..] => {
            let (n, seed) = (number(2, 1), number(3, 1));
            each(sets, &|set| packs(&limited, set, n, seed));
        }
        ["draft", sets, ..] => each(sets, &|set| draft(&limited, set, number(2, 1), !any)),
        ["sealed", sets, ..] => each(sets, &|set| sealed(&limited, set, number(2, 1), !any)),
        ["check", ..] => {
            if let Err(e) = check(&limited, number(1, 100), !any) {
                eprintln!("{e}");
                return Ok(ExitCode::FAILURE);
            }
        }
        ["sheet", key] | ["make", key] => {
            let sheet = if args[0] == "sheet" { limited.static_sheet(key) } else { limited.print_sheet(key).ok() };
            let cards: Vec<String> = sheet.map(|s| limited.debug_sheet(&s)).unwrap_or_default();
            println!("[S] sheet {}: {}", key.replace(' ', "_"), cards.join(" "));
        }
        _ => {
            eprintln!("usage: limited packs SET [N] [SEED] | draft SET [SEED] [--any] | sealed SET [SEED] [--any]");
            return Ok(ExitCode::from(2));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// A card as Java's harness writes it, with underscores for spaces.
fn written(card: &Card) -> String {
    format!("{}|{}|{}|{}", card.name, card.set, card.number, if card.foil { "foil" } else { "" }).replace(' ', "_")
}

/// Cards sorted with how many of each, as the harness writes a pool.
fn counted(cards: &[Card]) -> String {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for c in cards {
        *counts.entry(written(c)).or_default() += 1;
    }
    counts.iter().map(|(k, n)| format!(" {k}x{n};")).collect()
}

fn packs(limited: &Limited, set: &str, n: i64, seed: i64) -> Result<(), String> {
    let tpl = limited.template(set).ok_or_else(|| format!("{set} has no booster"))?;
    let rng = JavaRandom::new(seed);
    for i in 0..n {
        let pack = limited.open(&tpl, &rng)?;
        let cards: Vec<String> = pack.iter().map(|c| format!("{};", written(c))).collect();
        println!("[S] pack {set} {seed} {i}: {}", cards.join(" "));
    }
    Ok(())
}

fn show(tag: &str, set: &str, seed: i64, seat: usize, colors: &str, deck: &Built) {
    println!("[S] seat {tag} {set} {seed} {seat} colors={colors}");
    println!("[S] main {tag} {set} {seed} {seat}:{}", counted(&deck.main));
    println!("[S] side {tag} {set} {seed} {seat}:{}", counted(&deck.sideboard));
}

/// A draft of eight computers, the first in the person's seat.
fn draft(limited: &Limited, set: &str, seed: i64, only_playable: bool) -> Result<(), String> {
    let product = limited.product(&format!("set:{set}")).ok_or_else(|| format!("{set} cannot be drafted"))?;
    let plan = product.plans(true).into_iter().next().ok_or("this cannot be drafted")?;
    let mut draft = limited.start_draft(&product, &plan, 8, None, seed)?;
    while !draft.is_over() {
        draft.auto_pick(limited)?;
    }
    let decks = draft.decks(limited, only_playable, true)?;
    // the decks of the others come first, then the person's, as Forge builds them
    let order: Vec<usize> = (1..8).chain([0]).collect();
    for (deck, seat) in decks.iter().zip(order) {
        let (picks, _) = draft.seat(seat).ok_or("no seat")?;
        let order: Vec<String> = picks.iter().map(|c| format!("{};", written(c))).collect();
        println!("[S] picks draft {set} {seed} {seat}: {}", order.join(" "));
        println!("[S] pool draft {set} {seed} {seat}:{}", counted(&pool_of(picks)));
        show("draft", set, seed, seat, &deck.colors, deck);
    }
    Ok(())
}

/// The picks as they are, which the deck order does not depend on here.
fn pool_of(picks: &[Card]) -> Vec<Card> {
    picks.to_vec()
}

/// Sealed pools for seven opponents, and what they build.
fn sealed(limited: &Limited, set: &str, seed: i64, only_playable: bool) -> Result<(), String> {
    let product = limited.product(&format!("set:{set}")).ok_or_else(|| format!("{set} cannot be played"))?;
    let plan = product.plans(false).into_iter().next().ok_or("no packs")?;
    let sealed = limited.start_sealed(&product, &plan, 7, only_playable, seed)?;
    println!("[S] pool sealed {set} {seed} 0:{}", counted(&sealed.pool()));
    for (i, o) in sealed.opponents.iter().enumerate() {
        println!("[S] pool sealed {set} {seed} {}:{}", i + 1, counted(&o.pool));
        show("sealed", set, seed, i + 1, "", &o.deck);
    }
    Ok(())
}

/// Drafts and sealed pools of different products, and what the decks of the computers look like: a table to read, and
/// the decks that are plainly bad.
fn check(limited: &Limited, n: i64, only_playable: bool) -> Result<(), String> {
    let ids = ["set:BLB", "set:DMU", "set:M10", "set:ISD", "set:KHM", "set:ICE", "set:MH3", "cube:LSVCube"];
    let (mut total, mut bad) = (0usize, 0usize);
    let mut sums = [0.0f64; 8];
    for kind in ["draft", "sealed"] {
        for i in 0..n {
            let id = ids[usize::try_from(i).unwrap_or(0) % ids.len()];
            let product = limited.product(id).ok_or_else(|| format!("no {id}"))?;
            let plan = product.plans(kind == "draft").into_iter().next().ok_or("no packs")?;
            let seed = 1000 + i;
            let decks: Vec<(String, Built)> = if kind == "draft" {
                let mut d = limited.start_draft(&product, &plan, 8, None, seed)?;
                while !d.is_over() {
                    d.auto_pick(limited)?;
                }
                d.decks(limited, only_playable, true)?.into_iter().map(|b| (b.colors.clone(), b)).collect()
            } else {
                let s = limited.start_sealed(&product, &plan, 7, only_playable, seed)?;
                s.opponents.into_iter().map(|o| (o.deck.colors.clone(), o.deck)).collect()
            };
            for (_, deck) in decks {
                let st = limited.deck_stats(&deck.main);
                let mut why = Vec::new();
                if st.cards != 40 {
                    why.push(format!("{} cards", st.cards));
                }
                if st.lands < 16 || (st.lands > 18 && st.cards - st.lands >= 22) {
                    why.push(format!("{} lands", st.lands));
                }
                if st.creatures < 13 && st.creatures + limited.spare_creatures(&deck) >= 13 {
                    why.push(format!("{} creatures", st.creatures));
                }
                if !(2.2..=3.7).contains(&st.average_mana_value) {
                    why.push(format!("mana value {:.2}", st.average_mana_value));
                }
                if st.unplayable > 0 && only_playable {
                    why.push(format!("{} unplayable", st.unplayable));
                }
                let main_colors = st.colored_cards.iter().filter(|c| **c >= 5).count();
                let any_colors = st.colored_cards.iter().filter(|c| **c >= 1).count();
                if main_colors > 2 || any_colors > 3 {
                    why.push(format!("colours {:?}", st.colored_cards));
                }
                // basics follow the symbols: the colour with more symbols has at least as many lands
                for a in 0..5 {
                    for b in 0..5 {
                        if st.symbols[a] >= 2 * st.symbols[b] + 4 && st.basics[a] + 1 < st.basics[b] {
                            why.push(format!("lands {:?} for symbols {:?}", st.basics, st.symbols));
                        }
                    }
                }
                total += 1;
                sums[0] += st.cards as f64;
                sums[1] += st.lands as f64;
                sums[2] += st.creatures as f64;
                sums[3] += st.average_mana_value;
                sums[4] += main_colors as f64;
                sums[5] += f64::from(u8::from(any_colors > main_colors));
                sums[6] += st.unplayable as f64;
                if !why.is_empty() {
                    bad += 1;
                    println!("{kind} {id} seed {seed}: {}", why.join(", "));
                }
            }
        }
    }
    let t = total.max(1) as f64;
    println!("decks {total}, bad {bad}");
    println!(
        "average: {:.1} cards, {:.1} lands, {:.1} creatures, mana value {:.2}, {:.2} main colours, splash in {:.0}% of the decks, {:.2} unplayable",
        sums[0] / t,
        sums[1] / t,
        sums[2] / t,
        sums[3] / t,
        sums[4] / t,
        sums[5] / t * 100.0,
        sums[6] / t
    );
    Ok(())
}
