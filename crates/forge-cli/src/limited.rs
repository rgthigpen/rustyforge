//! `forge limited`: opens packs, drafts and builds sealed pools with the code of `forge_app::limited`, and prints them
//! as `tools/limited/Limited.java` prints what Forge does, so that the two can be compared.

use std::io;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use forge_app::limited::Limited;
use forge_app::limited::packs::Card;
use forge_app::world::World;
use forge_engine::rng::JavaRandom;

pub fn run(res: &Path, args: &[&str]) -> io::Result<ExitCode> {
    let world = World::load(res).map_err(io::Error::other)?;
    let limited = Limited::load(Arc::new(world), res);
    let number = |i: usize, default: i64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(default);
    match args {
        ["packs", sets, ..] => {
            let (n, seed) = (number(2, 1), number(3, 1));
            for set in sets.split(',') {
                if let Err(e) = packs(&limited, set, n, seed) {
                    println!("[S] error {set}: {e}");
                }
            }
        }
        ["sheet", key] | ["make", key] => {
            let sheet = if args[0] == "sheet" { limited.static_sheet(key) } else { limited.print_sheet(key).ok() };
            let cards: Vec<String> = sheet.map(|s| limited.debug_sheet(&s)).unwrap_or_default();
            println!("[S] sheet {}: {}", key.replace(' ', "_"), cards.join(" "));
        }
        _ => {
            eprintln!("usage: forge limited packs SET [N] [SEED] | draft SET [SEED] | sealed SET [SEED]");
            return Ok(ExitCode::from(2));
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// A card as Java's harness writes it, with underscores for spaces.
fn written(card: &Card) -> String {
    format!("{}|{}|{}|{};", card.name, card.set, card.number, if card.foil { "foil" } else { "" }).replace(' ', "_")
}

fn packs(limited: &Limited, set: &str, n: i64, seed: i64) -> io::Result<()> {
    let tpl = limited.template(set).ok_or_else(|| io::Error::other(format!("{set} has no booster")))?;
    let rng = JavaRandom::new(seed);
    for i in 0..n {
        let pack = limited.open(&tpl, &rng).map_err(io::Error::other)?;
        let cards: Vec<String> = pack.iter().map(written).collect();
        println!("[S] pack {set} {seed} {i}: {}", cards.join(" "));
    }
    Ok(())
}
