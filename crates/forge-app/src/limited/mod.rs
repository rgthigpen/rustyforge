//! Booster draft and sealed, without a screen: what a pack holds and how it is opened, what can be opened (a set, a
//! block, a cube), a sealed pool, a draft with seven computer drafters, the decks they build, and saving all that.
//! The screens call the functions of [`Limited`]. Java: `forge.item.generation`, `forge.gamemodes.limited`,
//! `forge.model.CardBlock`.
//!
//! The same seed opens the same packs here as in Forge (`tools/limited`), since the random numbers are drawn in the
//! order Java draws them and the cards of a sheet are put in the order Java's hash maps have them.

pub mod data;
pub mod java;
pub mod packs;
pub mod rules;
pub mod sheets;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use self::data::Data;
use self::rules::Rules;
use self::sheets::Sheet;
use crate::world::World;

pub struct Limited {
    pub world: Arc<World>,
    pub(crate) data: Data,
    pub(crate) rules: Rules,
    /// The sheets of `printsheets.txt`, by lower-case name.
    file_sheets: HashMap<String, Vec<String>>,
    /// `boosters-special.txt` and `starters.txt`: a name, and what is in the pack.
    specials: Vec<(String, String)>,
    /// Java's `cachedSheets`, by lower-case key, and the sheets that editions and the file have (`None` if there is not
    /// one of that name).
    cache: Mutex<HashMap<String, Arc<Sheet>>>,
    statics: Mutex<HashMap<String, Option<Arc<Sheet>>>>,
}

impl Limited {
    /// Reads what boosters need from Forge's `res` folder. The cards come from `world`.
    pub fn load(world: Arc<World>, res: &Path) -> Self {
        let rules = Rules::new(&world.library.cards, &world.cards);
        let data = Data::load(res, &|name| {
            rules.get(name).map(|r| data::Known {
                name: r.name.clone(),
                variant: r.variant,
                variants: r.variants.clone(),
            })
        });
        let file_sheets = read_sheets(&res.join("blockdata/printsheets.txt"));
        let mut specials = Vec::new();
        for file in ["boosters-special.txt", "starters.txt"] {
            let text = std::fs::read_to_string(res.join("blockdata").join(file)).unwrap_or_default();
            for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                if let Some((name, slots)) = line.split_once(':') {
                    specials.push((name.trim().to_owned(), slots.to_owned()));
                }
            }
        }
        Self {
            world,
            data,
            rules,
            file_sheets,
            specials,
            cache: Mutex::new(HashMap::new()),
            statics: Mutex::new(HashMap::new()),
        }
    }
}

/// `[name]` sections of `printsheets.txt`, by lower-case name, with their lines.
fn read_sheets(path: &Path) -> HashMap<String, Vec<String>> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let mut at: Option<String> = None;
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let name = line[1..line.len() - 1].to_lowercase();
            out.entry(name.clone()).or_default();
            at = Some(name);
        } else if let Some(name) = &at
            && !line.is_empty()
        {
            out.entry(name.clone()).or_default().push(line.to_owned());
        }
    }
    out
}
