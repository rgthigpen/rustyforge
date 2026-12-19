//! A sealed pool for the person, and one for each opponent, each opponent with the deck a computer builds from it.
//! Java: `SealedCardPoolGenerator`, `SealedDeckBuilder`.

use forge_engine::rng::JavaRandom;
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
        if plan.is_empty() {
            return Err("a sealed pool needs packs".to_owned());
        }
        let rng = JavaRandom::new(seed);
        let (land_set, custom) = self.land_and_rankings(product, &rng);
        let custom = custom.as_deref().and_then(|f| self.custom_rankings(f));
        let mut supply = Supply::of(plan, opponents + 1);
        let open = |supply: &mut Supply| -> Result<Vec<Vec<Card>>, String> {
            plan.iter().map(|source| self.open_pack(supply, source, &rng)).collect()
        };
        let packs = open(&mut supply)?;
        // Forge picks the art of the free lands by a coin
        rng.flip();
        let free_lands = ["Plains", "Island", "Swamp", "Mountain", "Forest"]
            .iter()
            .map(|n| self.basic_land(n, land_set.as_deref().unwrap_or("M13")))
            .collect();
        let mut others = Vec::new();
        for _ in 0..opponents {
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
            let deck = self.build_sealed(&flat, &plan, &rng)?;
            others.push(Opponent { pool: flat, deck });
        }
        Ok(Sealed {
            product: product.id.clone(),
            name: product.name.clone(),
            plan: plan.to_vec(),
            seed,
            land_set,
            packs,
            free_lands,
            opponents: others,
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
