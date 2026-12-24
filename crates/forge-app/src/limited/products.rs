//! What can be drafted or played as sealed, and where its packs come from: a set with boosters, a block of sets, a
//! cube, every card there is, or a pack of a different set each time. Java: `LimitedPoolType`, `CardBlock`,
//! `CustomLimited`, `BoosterDraft.generateProduct`, `SealedCardPoolGenerator`, `UnOpenedProduct`,
//! `ChaosBoosterSupplier`.
//!
//! Left out: fantasy blocks, blocks with a choice of premade packs (`Meta-`, the guild and Jumpstart events), the
//! prerelease and import of a cube by address, and the themed chaos drafts other than all sets. A card whose effect is
//! about the draft (Cogwork Librarian and the like) is a card like any other here: it can be picked and played, and does
//! nothing more.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use forge_engine::rng::JavaRandom;
use serde::{Deserialize, Serialize};

use super::Limited;
use super::data::Pc;
use super::java::{Chm, split_paren};
use super::packs::{Card, Template};
use super::sheets::Sheet;

/// What kind of thing is drafted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Set,
    Block,
    Cube,
    /// Every card there is, in packs of the same shape as a draft booster.
    Full,
    /// A pack of a different set each time.
    Chaos,
    /// A set for each pack, chosen by hand.
    Mix,
}

/// Whether and when a drafter gets a second card from a pack. Java: `DraftOptions.DoublePick`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DoublePick {
    #[default]
    Never,
    /// Two cards from the first pack of a round.
    FirstPick,
    WhenPodSizeIs4,
    /// Two cards each time a pack comes.
    Always,
}

impl DoublePick {
    fn parse(text: &str) -> Self {
        match text.to_lowercase().as_str() {
            "firstpick" => Self::FirstPick,
            "always" => Self::Always,
            "whenpodsizeis4" => Self::WhenPodSizeIs4,
            _ => Self::Never,
        }
    }

    /// Java: `DoublePick.resolve`.
    pub fn resolve(self, pod: usize) -> Self {
        match self {
            Self::WhenPodSizeIs4 if pod == 4 => Self::Always,
            Self::WhenPodSizeIs4 => Self::Never,
            other => other,
        }
    }
}

/// Where one pack comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackSource {
    /// The booster of a set (its code).
    Set(String),
    /// The pack of a cube (its id, which is the file's name without `.draft`).
    Cube(String),
    Full,
    Chaos,
}

fn eight() -> usize {
    8
}

/// Something to draft or to play sealed. Java: a `CardBlock`, a `CustomLimited`, or a `LimitedPoolType`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Product {
    /// `set:BLB`, `block:Mirrodin`, `cube:LSVCube`, `full` or `chaos`: stays the same, for saving.
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// A set's code.
    pub code: Option<String>,
    /// A set's release date, `yyyy-mm-dd`.
    pub date: Option<String>,
    /// The sets of a block, the oldest first.
    pub sets: Vec<String>,
    /// How many packs a draft has, and a sealed pool; 0 if it cannot be played so.
    pub draft_packs: usize,
    pub sealed_packs: usize,
    /// Where the basic lands come from; if there is none, from a set that is in the pool.
    pub land_set: Option<String>,
    pub recommended_pod: usize,
    pub max_pod: usize,
    /// The most players of sealed: a cube can run out of cards.
    #[serde(default = "eight")]
    pub max_sealed: usize,
    pub double_pick: DoublePick,
    /// A draft of Commander sets, where each drafter picks the commander of a deck (`DraftType=Commander`).
    #[serde(default)]
    pub commander: bool,
    /// How many play a game after a draft: 4 for Commander drafts (`MaxMatchPlayers`).
    #[serde(default = "two")]
    pub match_players: usize,
}

fn two() -> usize {
    2
}

impl Product {
    /// The packs of a draft or a sealed pool that Forge offers as ways to mix the sets of a block, in its order; the
    /// first is the default. For one set, all packs from it.
    pub fn plans(&self, draft: bool) -> Vec<Vec<PackSource>> {
        let n = if draft { self.draft_packs } else { self.sealed_packs };
        let set = |c: &str| PackSource::Set(c.to_owned());
        match self.kind {
            Kind::Set => self.code.iter().map(|c| vec![set(c); n]).collect(),
            Kind::Block if self.sets.len() == 1 => vec![vec![set(&self.sets[0]); n]],
            Kind::Block if draft && n == 3 && self.sets.len() < 4 => {
                // the sets are listed newest first
                let sets: Vec<&String> = self.sets.iter().rev().collect();
                DRAFT_COMBOS
                    .iter()
                    .filter(|(min, _)| sets.len() >= *min)
                    .map(|(_, ix)| ix.iter().map(|i| set(sets[*i])).collect())
                    .collect()
            }
            Kind::Block if draft => self.sets.iter().rev().map(|c| vec![set(c); n]).collect(),
            Kind::Block => {
                sealed_combos(&self.sets, n).into_iter().map(|p| p.iter().map(|c| set(c)).collect()).collect()
            }
            Kind::Cube => vec![vec![PackSource::Cube(self.id.trim_start_matches("cube:").to_owned()); n]],
            Kind::Full => vec![vec![PackSource::Full; n]],
            Kind::Chaos => vec![vec![PackSource::Chaos; n]],
            // its packs were chosen by hand (`Limited::mix`)
            Kind::Mix => Vec::new(),
        }
    }
}

/// `BoosterDraft.getSetCombos`, for three packs from up to three sets: the sets that have to be there, and which of
/// them each pack has (0 is the newest).
const DRAFT_COMBOS: [(usize, [usize; 3]); 22] = [
    (2, [0, 0, 0]),
    (2, [0, 0, 1]),
    (2, [0, 1, 1]),
    (3, [0, 1, 2]),
    (3, [0, 2, 2]),
    (2, [1, 0, 0]),
    (2, [1, 1, 0]),
    (2, [1, 1, 1]),
    (3, [1, 1, 2]),
    (3, [1, 2, 2]),
    (3, [2, 1, 0]),
    (3, [2, 2, 0]),
    (3, [2, 2, 1]),
    (3, [2, 2, 2]),
    (4, [3, 1, 0]),
    (4, [3, 2, 1]),
    (5, [4, 1, 0]),
    (5, [4, 3, 2]),
    (5, [4, 2, 0]),
    (6, [5, 1, 0]),
    (6, [5, 3, 2]),
    (6, [5, 4, 3]),
];

/// `SealedCardPoolGenerator.getSetCombos`, for the numbers of packs that blocks have.
fn sealed_combos(sets: &[String], packs: usize) -> Vec<Vec<String>> {
    let s = |i: usize| sets[i].clone();
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut add = |ix: &[usize]| out.push(ix.iter().map(|i| s(*i)).collect());
    let n = sets.len();
    match packs {
        3 => {
            if n >= 2 {
                add(&[0, 0, 0]);
                add(&[1, 0, 0]);
                add(&[1, 1, 0]);
                add(&[1, 1, 1]);
            }
            if n >= 3 {
                add(&[2, 0, 0]);
                add(&[0, 2, 0]);
                add(&[2, 2, 2]);
                add(&[2, 1, 0]);
            }
        }
        4 => {
            if n >= 2 {
                add(&[0, 0, 0, 0]);
                add(&[1, 0, 0, 0]);
                add(&[1, 1, 0, 0]);
            }
            if n >= 3 {
                add(&[2, 2, 0, 0]);
                add(&[2, 1, 0, 0]);
            }
            if n >= 4 {
                add(&[3, 2, 1, 0]);
            }
        }
        _ => {
            // six packs, which is what the blocks have
            if n == 1 || sets[0] != sets[1] {
                add(&[0; 6]);
            }
            if n >= 2 && sets[0] != sets[1] {
                add(&[0, 0, 0, 0, 1, 1]);
                add(&[0, 0, 0, 1, 1, 1]);
                add(&[0, 0, 1, 1, 1, 1]);
            }
            if n >= 3 && sets[0] != sets[2] {
                add(&[0, 0, 0, 2, 2, 2]);
                add(&[0, 0, 1, 1, 2, 2]);
            }
            if n >= 4 {
                if sets[1] == sets[2] && sets[1] == sets[0] {
                    add(&[3, 0, 0, 0, 0, 0]);
                } else {
                    add(&[3, 2, 1, 0, 0, 0]);
                    add(&[3, 2, 1, 1, 0, 0]);
                }
            }
            if n >= 5 {
                add(&[4, 3, 2, 1, 0, 0]);
            }
            if n >= 6 {
                add(&[5, 4, 3, 2, 1, 0]);
            }
        }
    }
    out
}

/// A cube, as its `.draft` file and deck say. Java: `CustomLimited`.
#[derive(Clone, Debug)]
pub struct Cube {
    pub id: String,
    pub name: String,
    pub singleton: bool,
    pub template: Template,
    pub packs: usize,
    pub players: usize,
    pub land_set: Option<String>,
    /// The file of rankings that goes with it.
    pub rankings: String,
    /// The lines of the deck of its cards, and of its conspiracy section.
    pub(super) main: Vec<String>,
    conspiracies: Vec<String>,
    /// How many of its cards are known, counted when first asked for.
    count: OnceLock<usize>,
    /// The card that its pack shows, found when first asked for.
    pub(super) art: OnceLock<Option<String>>,
}

impl Cube {
    /// A cube of the person's own (`own.rs`): `id` is `own/` and the file's name.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn own(
        id: String,
        name: String,
        template: Template,
        packs: usize,
        land_set: Option<String>,
        rankings: Option<String>,
        main: Vec<String>,
    ) -> Self {
        Self {
            id,
            name,
            singleton: false,
            template,
            packs,
            players: 8,
            land_set,
            rankings: rankings.unwrap_or_else(|| "rankings_cubecobra.txt".to_owned()),
            main,
            conspiracies: Vec::new(),
            count: OnceLock::new(),
            art: OnceLock::new(),
        }
    }

    /// Whether it is one of the person's own cubes, which the built-in ones cannot be mistaken for: their ids have a
    /// `/` that a file's name has not.
    pub fn is_own(&self) -> bool {
        self.id.starts_with(super::own::PREFIX)
    }

    /// How many cards a pack has when `packs` are opened in all (0: not known): all that its template says, or less if
    /// the cube has too few `cards`.
    fn pack_size(&self, packs: usize, cards: usize) -> usize {
        let size = self.template.cards() as usize;
        cards.checked_div(packs).map_or(size, |n| size.min(n.max(1)))
    }
}

/// A pack of at most `size` cards from the sheets of a cube's slots. Every card that is dealt leaves the cube, so that
/// there are never more copies than it has; when a slot has run out, the others fill in. Forge deals the last cards of a
/// cube again when there are fewer than a pack has, and those of a cube that is not `Singleton` always.
fn deal(sheets: &mut [(String, u32, Sheet)], size: usize, rng: &JavaRandom) -> Vec<Pc> {
    let mut pack: Vec<Pc> = Vec::new();
    let mut missing = 0;
    for i in 0..sheets.len() + 1 {
        // the last round makes up for the slots that had too few
        let from = if i < sheets.len() { i..i + 1 } else { 0..sheets.len() };
        let mut want = if i < sheets.len() { sheets[i].1 as usize } else { missing };
        for slot in from {
            want = want.min(size - pack.len());
            while want > 0 && !sheets[slot].2.is_empty() {
                let n = want.min(sheets[slot].2.distinct());
                let found = sheets[slot].2.random(n as i64, true, rng);
                for (_, _, sheet) in sheets.iter_mut() {
                    sheet.remove_all(&found);
                }
                want -= found.len();
                pack.extend(found);
            }
        }
        if i < sheets.len() {
            missing += want;
        }
    }
    pack
}

/// The packs of a draft or a sealed pool that are already open: Forge's `IUnOpenedProduct`s, which for a cube of
/// single cards run out as they are opened.
#[derive(Default)]
pub struct Supply {
    cubes: HashMap<String, Vec<(String, u32, Sheet)>>,
    chaos: Option<Bag>,
    /// How many packs of a cube will be opened in all, so that a cube with a few cards too few gives packs of the same
    /// size instead of a small last one.
    cube_packs: usize,
}

impl Supply {
    /// For a draft or sealed pools: each of `players` opens `plan`.
    pub fn of(plan: &[PackSource], players: usize) -> Self {
        let cubes = plan.iter().filter(|s| matches!(s, PackSource::Cube(_))).count();
        Self { cube_packs: cubes * players, ..Self::default() }
    }
}

/// `BagRandomizer`: every item once, in a shuffled order, then again.
struct Bag {
    items: Vec<usize>,
    at: usize,
}

impl Bag {
    fn new(items: Vec<usize>, rng: &JavaRandom) -> Self {
        let mut bag = Self { items, at: 0 };
        bag.shuffle(rng);
        bag
    }

    fn shuffle(&mut self, rng: &JavaRandom) {
        for i in 0..self.items.len() {
            let r = (rng.double() * (i + 1) as f64) as usize;
            self.items.swap(r, i);
        }
    }

    fn next(&mut self, rng: &JavaRandom) -> usize {
        if self.at >= self.items.len() {
            self.shuffle(rng);
            self.at = 0;
        }
        self.at += 1;
        self.items[self.at - 1]
    }
}

impl Limited {
    /// Everything that can be drafted or played as sealed: the sets with boosters, newest first, then the blocks of
    /// several sets, the cubes (the person's own first, then the others by name), every card, and chaos.
    pub fn products(&self) -> Vec<Product> {
        let (head, built_in, tail) = self.product_parts();
        let mut out = head;
        out.extend(self.own_products());
        out.extend(built_in);
        out.extend(tail);
        out
    }

    /// What does not change while the app runs, in three parts: the sets and blocks, the built-in cubes, and the rest.
    /// The person's own cubes go between the first two (`own_products`).
    pub fn product_parts(&self) -> (Vec<Product>, Vec<Product>, Vec<Product>) {
        (self.set_products(), self.cubes_of(self.built_in_cubes()), self.last_products())
    }

    /// The person's own cubes as products, the one saved last first; read again when they have changed.
    pub fn own_products(&self) -> Vec<Product> {
        self.cubes_of(&self.own_cubes())
    }

    fn cubes_of(&self, cubes: &[Arc<Cube>]) -> Vec<Product> {
        cubes
            .iter()
            .map(|c| {
                let (draft, sealed) = (self.cube_players(c, c.packs), self.cube_players(c, 6));
                Product {
                    id: format!("cube:{}", c.id),
                    kind: Kind::Cube,
                    name: c.name.clone(),
                    code: None,
                    date: None,
                    sets: Vec::new(),
                    draft_packs: if draft >= 2 { c.packs } else { 0 },
                    sealed_packs: if sealed >= 2 { 6 } else { 0 },
                    land_set: c.land_set.clone(),
                    recommended_pod: c.players.min(draft.max(2)),
                    max_pod: c.players.min(draft.max(2)),
                    max_sealed: sealed.max(2),
                    double_pick: DoublePick::Never,
                    commander: false,
                    match_players: 2,
                }
            })
            .collect()
    }

    fn set_products(&self) -> Vec<Product> {
        let blocks = self.blocks();
        let mut out: Vec<Product> = Vec::new();
        for e in self.data.editions.iter().filter(|e| e.has_booster()) {
            // the first block that has it as its only set tells how many packs, and where the lands are from
            let own = blocks.iter().find(|b| b.sets.len() == 1 && b.sets[0] == e.code);
            // of several blocks that have it, the first by name, as Forge's list of blocks goes
            let any = blocks
                .iter()
                .filter(|b| b.sets.contains(&e.code))
                .min_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            let (draft_packs, sealed_packs) = own.map_or((3, 6), |b| (b.draft_packs, b.sealed_packs));
            let options = self.commander_options(&e.code);
            let land_set = own
                .or(any)
                .and_then(|b| b.land_set.clone())
                .or_else(|| self.has_basic_lands(&e.code).then(|| e.code.clone()));
            let (rec, max, double) = pod_options(e);
            out.push(Product {
                id: format!("set:{}", e.code),
                kind: Kind::Set,
                name: e.name.clone(),
                code: Some(e.code.clone()),
                date: Some(e.date.clone()),
                sets: vec![e.code.clone()],
                draft_packs,
                sealed_packs,
                land_set,
                recommended_pod: rec,
                max_pod: max,
                max_sealed: 8,
                double_pick: double,
                commander: options.is_some(),
                match_players: options.map_or(2, |o| o.match_players),
            });
        }
        out.extend(blocks.into_iter().filter(|b| b.sets.len() > 1));
        out
    }

    fn last_products(&self) -> Vec<Product> {
        let mut out: Vec<Product> = Vec::new();
        for (id, name) in [("full", "Every card"), ("chaos", "Chaos")] {
            out.push(Product {
                id: id.to_owned(),
                kind: if id == "full" { Kind::Full } else { Kind::Chaos },
                name: name.to_owned(),
                code: None,
                date: None,
                sets: Vec::new(),
                draft_packs: 3,
                sealed_packs: 6,
                land_set: None,
                recommended_pod: 8,
                max_pod: 8,
                max_sealed: 8,
                double_pick: DoublePick::Never,
                commander: false,
                match_players: 2,
            });
        }
        out
    }

    pub fn product(&self, id: &str) -> Option<Product> {
        self.products().into_iter().find(|p| p.id == id)
    }

    /// A mix: a set's code for each pack of a draft or a sealed pool, or `None` for a set that `seed` picks (a regular
    /// one, not one that was asked for). Everybody opens the same sets. Gives what to open and the packs.
    pub fn mix(&self, draft: bool, packs: &[Option<String>], seed: i64) -> Result<(Product, Vec<PackSource>), String> {
        if packs.is_empty() || packs.len() > 6 {
            return Err(format!("a mix of {} packs", packs.len()));
        }
        let all = self.products();
        let mut chosen: Vec<&Product> = Vec::new();
        for code in packs.iter().flatten() {
            let p = all.iter().find(|p| p.kind == Kind::Set && p.code.as_deref() == Some(code.as_str()));
            let p = p.filter(|p| if draft { p.draft_packs > 0 } else { p.sealed_packs > 0 });
            chosen.push(
                p.ok_or_else(|| format!("{code} cannot be {}", if draft { "drafted" } else { "played sealed" }))?,
            );
        }
        let mut free: Vec<&str> = self.chaos_sets().into_iter().map(|i| self.data.editions[i].code.as_str()).collect();
        free.retain(|c| !chosen.iter().any(|p| p.code.as_deref() == Some(*c)));
        let rng = JavaRandom::new(seed);
        let mut plan = Vec::new();
        for code in packs {
            let code = match code {
                Some(c) => c.clone(),
                None if free.is_empty() => return Err("no set to pick at random".to_owned()),
                None => free.swap_remove(rng.below(free.len())).to_owned(),
            };
            plan.push(PackSource::Set(code));
        }
        // the same set all along is that set, with its own rules
        if chosen.len() == packs.len() && chosen.iter().all(|p| p.id == chosen[0].id) {
            return Ok((chosen[0].clone(), plan));
        }
        let names: Vec<&str> = packs.iter().map(|c| c.as_deref().unwrap_or("?")).collect();
        let name = if chosen.is_empty() { "Random".to_owned() } else { names.join(" \u{b7} ") };
        let product = Product {
            id: "mix".to_owned(),
            kind: Kind::Mix,
            name,
            code: None,
            date: None,
            sets: Vec::new(),
            draft_packs: packs.len(),
            sealed_packs: packs.len(),
            land_set: chosen.iter().find_map(|p| p.land_set.clone()),
            recommended_pod: 8,
            max_pod: chosen.iter().map(|p| p.max_pod).min().unwrap_or(8),
            max_sealed: 8,
            double_pick: DoublePick::Never,
            commander: false,
            match_players: 2,
        };
        Ok((product, plan))
    }

    /// `res/blockdata/blocks.txt`: a name, how many packs of a draft and a sealed pool, the set that the lands are from,
    /// and the sets, the oldest first. Java: `CardBlock.Reader`.
    fn blocks(&self) -> Vec<Product> {
        let text = std::fs::read_to_string(self.res.join("blockdata/blocks.txt")).unwrap_or_default();
        let mut out = Vec::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let parts = split_paren(line, ',', 3);
            let [name, numbers, sets] = &parts[..] else { continue };
            let numbers: Vec<&str> = numbers.trim().split('/').collect();
            let [draft, sealed, land] = numbers[..] else { continue };
            let tokens = split_paren(sets, ' ', usize::MAX);
            if tokens.iter().any(|t| t.starts_with("Meta-")) {
                continue;
            }
            let codes: Vec<String> = tokens
                .iter()
                .filter_map(|t| self.data.find_edition(t).map(|e| self.data.editions[e].code.clone()))
                .collect();
            if codes.len() != tokens.len()
                || codes.iter().any(|c| !self.data.editions[self.data.find_edition(c).unwrap_or(0)].has_booster())
            {
                continue;
            }
            let options = match codes.as_slice() {
                [one] => self.commander_options(one),
                _ => None,
            };
            let (rec, max, double) = match codes.as_slice() {
                [one] => self
                    .data
                    .find_edition(one)
                    .map_or((8, 8, DoublePick::Never), |e| pod_options(&self.data.editions[e])),
                _ => (8, 8, DoublePick::Never),
            };
            out.push(Product {
                id: format!("block:{name}"),
                kind: Kind::Block,
                name: name.clone(),
                code: None,
                date: codes.last().and_then(|c| self.data.find_edition(c)).map(|e| self.data.editions[e].date.clone()),
                sets: codes,
                draft_packs: draft.parse().unwrap_or(0),
                sealed_packs: sealed.parse().unwrap_or(0),
                land_set: self.data.find_edition(land).map(|e| self.data.editions[e].code.clone()),
                recommended_pod: rec,
                max_pod: max,
                max_sealed: 8,
                double_pick: double,
                commander: options.is_some(),
                match_players: options.map_or(2, |o| o.match_players),
            });
        }
        out
    }

    /// The cubes of `res/draft`, by name: read once.
    pub fn built_in_cubes(&self) -> &[Arc<Cube>] {
        self.cubes.get_or_init(|| read_cubes(&self.res).into_iter().map(Arc::new).collect()).as_slice()
    }

    /// Every cube there is: the person's own first, then those of `res/draft`.
    pub fn cubes(&self) -> Vec<Arc<Cube>> {
        let mut all = self.own_cubes();
        all.extend(self.built_in_cubes().iter().cloned());
        all
    }

    pub fn cube(&self, id: &str) -> Option<Arc<Cube>> {
        if id.starts_with(super::own::PREFIX) {
            return self.own_cubes().into_iter().find(|c| c.id == id);
        }
        self.built_in_cubes().iter().find(|c| c.id == id).cloned()
    }

    /// Opens one pack. `supply` is what the packs of this draft or pool share.
    pub fn open_pack(&self, supply: &mut Supply, source: &PackSource, rng: &JavaRandom) -> Result<Vec<Card>, String> {
        match source {
            PackSource::Set(code) => {
                let tpl = self.template(code).ok_or_else(|| format!("{code} has no booster"))?;
                self.open(&tpl, rng)
            }
            PackSource::Full => self.open(&Template::generic(), rng),
            PackSource::Chaos => {
                if supply.chaos.is_none() {
                    let sets = self.chaos_sets();
                    if sets.is_empty() {
                        return Err("no set for chaos".to_owned());
                    }
                    supply.chaos = Some(Bag::new(sets, rng));
                }
                let set = supply.chaos.as_mut().map(|b| b.next(rng)).ok_or("no bag")?;
                let tpl = self.template(&self.data.editions[set].code).ok_or("a set without a booster")?;
                self.open(&tpl, rng)
            }
            PackSource::Cube(id) => {
                let cube = self.cube(id).ok_or_else(|| format!("no cube {id}"))?;
                if !supply.cubes.contains_key(id) {
                    let sheets = self.cube_sheets(&cube)?;
                    supply.cubes.insert(id.clone(), sheets);
                }
                let sheets = supply.cubes.get_mut(id).ok_or("no cube sheets")?;
                let pack = deal(sheets, cube.pack_size(supply.cube_packs, self.cube_count(&cube)), rng);
                if pack.is_empty() {
                    return Err("The cardpool has been depleted".to_owned());
                }
                Ok(pack.into_iter().map(|pc| self.card_of(pc)).collect())
            }
        }
    }

    /// The editions that chaos draws its packs from, newest first: the default theme. Java:
    /// `ThemedChaosDraft.DEFAULT_FILTER`.
    fn chaos_sets(&self) -> Vec<usize> {
        (0..self.data.editions.len())
            .filter(|i| {
                let e = &self.data.editions[*i];
                matches!(e.kind.to_lowercase().as_str(), "core" | "expansion" | "reprint")
                    && self.template(&e.code).is_some_and(|t| t.cards() >= 14)
            })
            .collect()
    }

    /// The cards of a cube that are known, and how many of each it has.
    pub fn cube_cards(&self, cube: &Cube) -> Vec<(Card, usize)> {
        let mut out: Vec<(Card, usize)> = Vec::new();
        for (c, n) in self.pool(&cube.main).iter().chain(self.pool(&cube.conspiracies).iter()) {
            if let Ok(pc) = c {
                out.push((self.card_of(*pc), n as usize));
            }
        }
        out
    }

    /// How many cards a cube can deal: those that are known and that a slot of its packs takes.
    pub fn cube_count(&self, cube: &Cube) -> usize {
        *cube.count.get_or_init(|| {
            let mut all: HashMap<Pc, usize> = HashMap::new();
            for (_, _, sheet) in self.cube_sheets(cube).unwrap_or_default() {
                let mut here: HashMap<Pc, usize> = HashMap::new();
                for pc in sheet.flat() {
                    *here.entry(pc).or_default() += 1;
                }
                // a card that two slots take is there once
                for (pc, n) in here {
                    let most = all.entry(pc).or_default();
                    *most = n.max(*most);
                }
            }
            all.values().sum()
        })
    }

    /// The most players that a cube has cards for when each opens `packs` packs: a pack may be one card short, no
    /// more. 0 if there are not enough for two.
    pub fn cube_players(&self, cube: &Cube, packs: usize) -> usize {
        let (cards, size) = (self.cube_count(cube), cube.template.cards() as usize);
        (2..=8).rev().find(|n| packs > 0 && cards / (n * packs) + 1 >= size).unwrap_or(0)
    }

    /// `new UnOpenedProduct(template, cards)`: a sheet for each slot, made from the cube's cards.
    fn cube_sheets(&self, cube: &Cube) -> Result<Vec<(String, u32, Sheet)>, String> {
        // the deck's cards, then a copy of them, then the sheet: three hash maps one after the other
        let deck = self.pool(&cube.main);
        let mut copy: Chm<Result<Pc, String>> = Chm::new();
        for (card, n) in deck.iter() {
            copy.add(card.clone(), card_hash(self, card), n);
        }
        for (card, n) in self.pool(&cube.conspiracies).iter() {
            copy.add(card.clone(), card_hash(self, card), n);
        }
        let mut flat: Vec<Pc> = Vec::new();
        for (card, n) in copy.iter() {
            if let Ok(pc) = card {
                flat.extend(std::iter::repeat_n(*pc, n as usize));
            }
        }
        let mut out = Vec::new();
        for (slot, n) in &cube.template.slots {
            out.push((slot.clone(), *n, self.make_sheet(slot, Some(flat.clone()))?));
        }
        Ok(out)
    }
}

fn card_hash(l: &Limited, card: &Result<Pc, String>) -> i32 {
    match card {
        Ok(pc) => l.data.hash(*pc),
        Err(name) => super::data::card_hash(name, "???", "N.A.", 1, false),
    }
}

/// What an edition says about its draft: how many are best, at most, and who gets two cards.
fn pod_options(e: &super::data::Edition) -> (usize, usize, DoublePick) {
    let int = |k: &str| e.meta(k).and_then(|v| v.parse().ok()).unwrap_or(8);
    (int("RecommendedPodSize"), int("MaxPodSize"), DoublePick::parse(e.meta("DoublePick").unwrap_or("Never")))
}

/// `res/draft/*.draft` with the decks of `res/cube`.
fn read_cubes(res: &Path) -> Vec<Cube> {
    let mut out = Vec::new();
    let Ok(dir) = std::fs::read_dir(res.join("draft")) else { return out };
    let mut files: Vec<_> =
        dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "draft")).collect();
    files.sort();
    for path in files {
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let kv: HashMap<String, String> = text
            .lines()
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_owned()))
            .collect();
        let get = |k: &str| kv.get(k).cloned();
        let id = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(file) = get("deckfile") else { continue };
        let Some((main, consp)) = read_cube_deck(res, &file) else { continue };
        let template = match get("booster").filter(|b| !b.is_empty()) {
            Some(b) => Template::parse(None, &b),
            None => Template::generic(),
        };
        let players =
            get("numplayers").and_then(|v| v.parse::<usize>().ok()).filter(|n| *n > 0).map_or(8, |n| n.clamp(2, 8));
        out.push(Cube {
            name: get("name").unwrap_or_else(|| id.clone()),
            id,
            singleton: get("singleton").is_some_and(|v| v.eq_ignore_ascii_case("true")),
            template,
            packs: get("numpacks").and_then(|v| v.parse().ok()).unwrap_or(0),
            players,
            land_set: get("landsetcode"),
            rankings: get("customrankings").unwrap_or_else(|| "rankings_cubecobra.txt".to_owned()),
            main,
            conspiracies: consp,
            count: OnceLock::new(),
            art: OnceLock::new(),
        });
    }
    out
}

/// The `[main]` and `[conspiracy]` lines of a cube's deck, which `res/cube` has under the file's name or the deck's.
fn read_cube_deck(res: &Path, name: &str) -> Option<(Vec<String>, Vec<String>)> {
    let path = res.join("cube").join(format!("{name}.dck"));
    let text = std::fs::read_to_string(path).ok()?;
    let (mut main, mut consp) = (Vec::new(), Vec::new());
    let mut into: Option<bool> = None;
    for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
        if line.starts_with('[') && line.ends_with(']') {
            into = match line.to_lowercase().as_str() {
                "[main]" => Some(false),
                "[conspiracy]" => Some(true),
                _ => None,
            };
        } else if !line.is_empty()
            && let Some(c) = into
        {
            if c { consp.push(line.to_owned()) } else { main.push(line.to_owned()) }
        }
    }
    Some((main, consp))
}
