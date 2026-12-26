//! A sealed pool for each person, and one for each computer, each computer with the deck it builds from it.
//! Java: `SealedCardPoolGenerator`, `SealedDeckBuilder`.

use rf_engine::rng::JavaRandom;
use serde::{Deserialize, Serialize};

use super::Limited;
use super::build::{Built, Plan};
use super::java::Chm;
use super::packs::Card;
use super::products::{PackSource, Product, Supply};

/// An opponent: the pool and the deck.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opponent {
    pub pool: Vec<Card>,
    pub deck: Built,
}

/// The pools of a sealed event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sealed {
    pub product: String,
    pub name: String,
    pub plan: Vec<PackSource>,
    pub seed: i64,
    pub land_set: Option<String>,
    /// The person's packs, as they were opened.
    pub packs: Vec<Vec<Card>>,
    /// The five basic lands of the land set, as many of each as the person wants.
    pub free_lands: Vec<Card>,
    pub opponents: Vec<Opponent>,
}

/// The pools of a sealed event with several people.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedTable {
    pub product: String,
    pub name: String,
    pub plan: Vec<PackSource>,
    pub seed: i64,
    pub land_set: Option<String>,
    /// Each person's packs, as they were opened. A person is to be told of their own only.
    pub people: Vec<Vec<Vec<Card>>>,
    /// The five basic lands of the land set, which all may use.
    pub free_lands: Vec<Card>,
    pub computers: Vec<Opponent>,
}

impl SealedTable {
    /// The pool of the person `n` (from 0), all packs together.
    pub fn pool(&self, n: usize) -> Vec<Card> {
        self.people.get(n).map(|p| p.iter().flatten().cloned().collect()).unwrap_or_default()
    }
}

impl Sealed {
    /// The person's pool, all packs together.
    pub fn pool(&self) -> Vec<Card> {
        self.packs.iter().flatten().cloned().collect()
    }
}

impl Limited {
    /// Opens the packs of `plan` for the person and for each of `opponents` (Forge has seven), and builds the
    /// opponents' decks. Java: `SealedCardPoolGenerator.generateSealedDeck`.
    pub fn start_sealed(
        &self,
        product: &Product,
        plan: &[PackSource],
        opponents: usize,
        only_playable: bool,
        seed: i64,
    ) -> Result<Sealed, String> {
        let t = self.start_sealed_table(product, plan, 1, opponents, only_playable, seed, &JavaRandom::new(seed))?;
        Ok(Sealed {
            product: t.product,
            name: t.name,
            plan: t.plan,
            seed,
            land_set: t.land_set,
            packs: t.people.into_iter().next().unwrap_or_default(),
            free_lands: t.free_lands,
            opponents: t.computers,
        })
    }

    /// Pools for `people` persons and `computers` computers, all from one supply, so that a cube deals no more copies
    /// of a card than it has; the computers' decks are built. The packs are opened with `chance` (see
    /// [`Limited::start_draft_table`]). A cube that runs out is an error for a person and leaves computers out.
    #[allow(clippy::too_many_arguments)]
    pub fn start_sealed_table(
        &self,
        product: &Product,
        plan: &[PackSource],
        people: usize,
        computers: usize,
        only_playable: bool,
        seed: i64,
        chance: &JavaRandom,
    ) -> Result<SealedTable, String> {
        if plan.is_empty() {
            return Err("a sealed pool needs packs".to_owned());
        }
        if people == 0 {
            return Err("a sealed event needs a person".to_owned());
        }
        let (land_set, custom) = self.land_and_rankings(product, chance);
        let custom = custom.as_deref().and_then(|f| self.custom_rankings(f));
        let mut supply = Supply::of(plan, people + computers);
        let open = |supply: &mut Supply| -> Result<Vec<Vec<Card>>, String> {
            plan.iter().map(|source| self.open_pack(supply, source, chance)).collect()
        };
        let mut pools = Vec::new();
        for _ in 0..people {
            pools.push(open(&mut supply)?);
        }
        // Forge picks the art of the free lands by a coin
        chance.flip();
        let free_lands = ["Plains", "Island", "Swamp", "Mountain", "Forest"]
            .iter()
            .map(|n| self.basic_land(n, land_set.as_deref().unwrap_or("M13")))
            .collect();
        let mut others = Vec::new();
        for _ in 0..computers {
            let packs = match open(&mut supply) {
                Ok(p) => p,
                // a cube that has run out has no more pools
                Err(e) if e.contains("depleted") => break,
                Err(e) => return Err(e),
            };
            let mut pool: Chm<Card> = Chm::new();
            for c in packs.iter().flatten() {
                pool.add(c.clone(), c.hash(), 1);
            }
            let flat: Vec<Card> = pool.iter().flat_map(|(c, n)| std::iter::repeat_n(c.clone(), n as usize)).collect();
            let plan = Plan { land_set: land_set.as_deref(), only_playable, custom: custom.as_deref() };
            let deck = self.build_sealed(&flat, &plan, chance)?;
            others.push(Opponent { pool: flat, deck });
        }
        Ok(SealedTable {
            product: product.id.clone(),
            name: product.name.clone(),
            plan: plan.to_vec(),
            seed,
            land_set,
            people: pools,
            free_lands,
            computers: others,
        })
    }

    /// A deck for a pool that a person has: "build it for me".
    pub fn suggest_deck(
        &self,
        pool: &[Card],
        land_set: Option<&str>,
        only_playable: bool,
        seed: i64,
    ) -> Result<Built, String> {
        let mut chm: Chm<Card> = Chm::new();
        for c in pool {
            chm.add(c.clone(), c.hash(), 1);
        }
        let flat: Vec<Card> = chm.iter().flat_map(|(c, n)| std::iter::repeat_n(c.clone(), n as usize)).collect();
        let plan = Plan { land_set, only_playable, custom: None };
        self.build_sealed(&flat, &plan, &JavaRandom::new(seed))
    }
}
