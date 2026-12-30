//! What the cards of a deck make, for the deck builder's stats: the colours of mana a permanent can produce by
//! itself, worked out from the engine's own lowered rules (`CardRules`), not from the card's text.
//!
//! A card counts if it is a permanent with a mana ability on the battlefield, or a trigger that adds mana when a
//! land is tapped (Wild Growth), or a land that is a basic land type itself (Urborg, which makes every land a
//! Swamp, is one). Fetch lands make no mana themselves, instants and sorceries never count (Dark Ritual), and
//! Treasure makers only make tokens. Whatever the card cannot be lowered to, makes nothing.

use rf_cards::CoreType;
use rf_engine::layers::Modifiers;
use rf_engine::rules::{CardRules, Event, Kinds, Like, Op, Static, Zone};

use crate::world::World;

/// The basic land types and the kind of mana each gives, in WUBRG order.
const BASIC: [(&str, u8); 5] = [("Plains", 1), ("Island", 2), ("Swamp", 4), ("Mountain", 8), ("Forest", 16)];
const COLORLESS: u8 = 1 << 5;
const ANY: u8 = 0x1f;

/// The kinds of mana a `Kinds` can give: a bit each for white to green, then colorless. What depends on the game
/// (a chosen colour, what other lands make) is the best guess for a deck: the colours the card has, or any.
fn kinds(k: &Kinds, own: u8) -> u8 {
    match k {
        Kinds::One(s) | Kinds::Each(s) | Kinds::Different(s) => *s,
        Kinds::Fixed(list) => list.iter().fold(0, |s, k| s | 1u8 << k),
        Kinds::Identity => ANY,
        Kinds::Chosen { or, .. } => *or,
        Kinds::Like(Like::MadeBy { .. }) | Kinds::LikeEach(Like::MadeBy { .. }) => ANY,
        Kinds::ColorsOf(_) => own,
        _ => 0,
    }
}

fn made(rules: &CardRules) -> u8 {
    let own = rules.colors.0;
    let mut set = 0;
    for a in rules.activated.iter().filter(|a| a.is_mana && a.zone == Zone::Battlefield) {
        for e in a.effect.chain() {
            if let Op::Mana(p) = &e.op {
                set |= kinds(&p.kinds, own);
            }
        }
    }
    // mana added whenever a land is tapped for mana
    for t in &rules.triggers {
        if matches!(t.event, Event::TappedForMana { .. } | Event::ManaAdded { .. }) {
            for e in t.effect.chain() {
                if let Op::Mana(p) = &e.op {
                    set |= kinds(&p.kinds, own);
                }
            }
        }
    }
    // a land that makes itself a basic land type
    if rules.is(CoreType::Land) {
        for s in &rules.statics {
            if let Static::Continuous { modifiers, .. } = &**s {
                let Modifiers { types: Some(t), .. } = &**modifiers else { continue };
                for (name, bit) in BASIC {
                    if t.add.subtypes.iter().any(|x| x == name) {
                        set |= bit;
                    }
                }
            }
        }
    }
    set
}

/// What a permanent makes, as letters: `WUBRG` for each colour and `C` for colorless, or `*` for every colour
/// (before `C`). Empty if it makes none, or is not a permanent.
pub fn makes_of(rules: &CardRules) -> String {
    let mut set = 0;
    for face in std::iter::once(rules).chain(rules.faces.iter().map(|f| &**f)) {
        if face.is_permanent() {
            set |= made(face);
        }
    }
    let mut out = String::new();
    if set & ANY == ANY {
        out.push('*');
    } else {
        out.extend("WUBRG".chars().enumerate().filter(|(i, _)| set & (1 << i) != 0).map(|(_, c)| c));
    }
    if set & COLORLESS != 0 {
        out.push('C');
    }
    out
}

/// What the card of a deck line makes: see [`makes_of`].
pub fn makes(world: &World, name: &str) -> String {
    let rules = world.library.find(name).or_else(|_| world.library.find(name.split(" // ").next().unwrap_or(name)));
    rules.map_or_else(|_| String::new(), |r| makes_of(&r))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, OnceLock};

    use super::*;

    /// Forge's `res` folder (`FORGE_RES`, else the checkout next to this one); without it the tests check nothing.
    pub(crate) fn world() -> Option<Arc<World>> {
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

    #[test]
    fn what_cards_make() {
        let Some(w) = world() else { return };
        for (name, want) in [
            ("Mountain", "R"),
            ("Sacred Foundry", "WR"),
            ("Inspiring Vantage", "WR"),
            ("Bloodstained Mire", ""),
            ("Birds of Paradise", "*"),
            ("Command Tower", "*"),
            ("Sol Ring", "C"),
            ("Golgari Signet", "BG"),
            ("Llanowar Wastes", "BGC"),
            ("Lotus Petal", "*"),
            ("Dark Ritual", ""),
            ("Dockside Extortionist", ""),
            ("Cabal Coffers", "B"),
            ("Urborg, Tomb of Yawgmoth", "B"),
            ("Wild Growth", "G"),
            ("Lightning Bolt", ""),
        ] {
            assert_eq!(makes(&w, name), want, "{name}");
        }
    }
}
