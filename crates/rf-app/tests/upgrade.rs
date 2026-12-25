//! What the deck builder offers from strictly-better.com, against Forge's own data: the site's answer is cut down by
//! RustyForge's rules. They need Forge's `res` folder (`FORGE_RES`, else the checkout next to this one); without it
//! they pass without checking anything.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use rf_app::builder::Draft;
use rf_app::decks::Line;
use rf_app::upgrade::{ours, pick};
use rf_app::world::World;
use serde_json::json;

fn world() -> Option<Arc<World>> {
    static WORLD: OnceLock<Option<Arc<World>>> = OnceLock::new();
    WORLD
        .get_or_init(|| {
            let res = std::env::var_os("FORGE_RES").map(PathBuf::from).unwrap_or_else(|| {
                let above = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors();
                above.map(|d| d.join("forge/forge-gui/res")).find(|p| p.is_dir()).unwrap_or_default()
            });
            if !res.join("cardsfolder").is_dir() {
                eprintln!("no Forge res at {}: nothing checked", res.display());
                return None;
            }
            Some(Arc::new(World::load(&res).expect("Forge's cards")))
        })
        .clone()
}

fn deck(kind: &str, format: &str, main: &[&str], commander: &[&str]) -> Draft {
    let lines = |names: &[&str]| names.iter().map(|n| Line::new(1, n)).collect();
    Draft {
        name: "t".into(),
        kind: kind.into(),
        format: format.into(),
        main: lines(main),
        commander: lines(commander),
        ..Draft::default()
    }
}

#[test]
fn the_sites_legality_is_not_ours() {
    let Some(w) = world() else { return };
    // Command Tower is legal in Modern and Pioneer, as the site says and as Scryfall's legality says: it was printed in
    // the Brawl decks of Throne of Eldraine, which count as part of that set (checked against Scryfall for all
    // cards of Standard, Pioneer and Modern: Forge's editions agree, the `precon product` printings included)
    let modern = deck("duel", "Modern", &["Monastery Swiftspear"], &[]);
    for name in ["Modern", "Pioneer"] {
        assert!(w.format(name).is_some_and(|f| f.allows(&w.cards, "Command Tower")), "{name}");
    }
    assert_eq!(ours(&w, &modern)("Command Tower").as_deref(), Some("Command Tower"));
    // but in Standard, which has no set that prints it, the site's answer is cut
    let standard = deck("duel", "Standard", &["Monastery Swiftspear"], &[]);
    assert_eq!(ours(&w, &standard)("Command Tower"), None);
    let reply = json!({ "results": [{ "card": { "id": "b", "name": "Monastery Swiftspear" }, "upgrades": [
        { "name": "Command Tower", "tier": "strictly_better" }, { "name": "Rabbit Battery", "tier": "strictly_better" } ] }] });
    let found = pick(&reply, &["Monastery Swiftspear".to_owned()], &ours(&w, &standard));
    assert!(found.iter().all(|f| f.ups.iter().all(|(n, _)| n != "Command Tower")));
    // a card of Modern is let through, by the name RustyForge has for it
    let ok = ours(&w, &modern);
    assert_eq!(ok("rabbit battery").as_deref(), Some("Rabbit Battery"));
    // a card that no set of Modern prints, a banned one, and a card that is not a card
    assert_eq!(ok("Library of Alexandria"), None);
    assert_eq!(ok("Ponder"), None);
    assert_eq!(ok("No Such Card Anywhere"), None);
    // in a Commander deck it is a legal card
    let cmd = deck("commander", "", &["Sol Ring"], &["Edgar Markov"]);
    assert_eq!(ours(&w, &cmd)("Command Tower").as_deref(), Some("Command Tower"));
}

#[test]
fn a_commander_deck_keeps_to_its_colours() {
    let Some(w) = world() else { return };
    let d = deck("commander", "", &["Sol Ring"], &["Edgar Markov"]);
    let ok = ours(&w, &d);
    // Edgar Markov is white, black and red
    assert_eq!(ok("Lightning Helix").as_deref(), Some("Lightning Helix"));
    assert_eq!(ok("Counterspell"), None);
    assert_eq!(ok("Llanowar Elves"), None);
    // a card that Commander bans
    assert_eq!(ok("Black Lotus"), None);
}
