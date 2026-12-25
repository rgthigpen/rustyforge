//! A booster draft at a table of two to eight: one person and computer drafters, packs passed one way, then the other,
//! then the first again. Java: `BoosterDraft`, `LimitedPlayer`, `LimitedPlayerAI`, `DraftPack`.
//!
//! All the packs are opened when the draft starts, and nothing is drawn at random until the computers' decks are built,
//! so a draft saves as it is, at any pick, and goes on from there.

use std::collections::VecDeque;

use rf_engine::rng::JavaRandom;
use serde::{Deserialize, Serialize};

use super::Limited;
use super::build::{Built, DeckColors, Plan};
use super::commander::Lead;
use super::java::Chm;
use super::packs::Card;
use super::products::{DoublePick, PackSource, Product, Supply};

/// A pack that goes round the table. Java: `DraftPack`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pack {
    pub id: usize,
    pub cards: Vec<Card>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Seat {
    /// The packs in front of the drafter; one, but for the ends of a round.
    queue: VecDeque<Pack>,
    /// The packs of the rounds to come.
    unopened: VecDeque<Pack>,
    /// What has been picked, in order.
    picks: Vec<Card>,
    drafted_this_round: usize,
    colors: DeckColors,
    /// A Commander draft: the commander or two that the computer has taken.
    #[serde(default)]
    lead: Lead,
}

/// A draft in progress or over.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Draft {
    pub product: String,
    pub name: String,
    pub plan: Vec<PackSource>,
    pub pod: usize,
    pub seed: i64,
    /// The pick rule at this table size, which a person picks twice from a pack by.
    pub double_pick: DoublePick,
    pub land_set: Option<String>,
    /// A Commander draft (`DeckFormat.isCommanderDraft` of the packs): the drafters choose commanders, and the decks
    /// they build are 59 cards or fewer and the commander or two.
    #[serde(default)]
    pub commander: bool,
    /// The rankings of a cube's own, a file of `res/draft`.
    pub custom_rankings: Option<String>,
    /// Rounds that were started, as Forge counts them (`nextBoosterGroup`).
    round: usize,
    ready_for_computer: bool,
    over: bool,
    seats: Vec<Seat>,
    /// Where the random numbers are, for the decks the computers build.
    rng: u64,
}

impl Limited {
    /// Starts a draft of `product`, the packs coming from `plan`, at a table of `pod` (2 to 8) with the person in
    /// seat 0. `double_pick` is the product's own, if not told otherwise. The first pack is in front of the person.
    pub fn start_draft(
        &self,
        product: &Product,
        plan: &[PackSource],
        pod: usize,
        double_pick: Option<DoublePick>,
        seed: i64,
    ) -> Result<Draft, String> {
        if !(2..=8).contains(&pod) {
            return Err(format!("BoosterDraft : invalid pod size {pod}"));
        }
        if plan.is_empty() {
            return Err("a draft needs packs".to_owned());
        }
        let rng = JavaRandom::new(seed);
        let (land_set, custom_rankings) = self.land_and_rankings(product, &rng);
        let mut supply = Supply::of(plan, pod);
        let mut packs: Vec<Pack> = Vec::new();
        for source in plan {
            for _ in 0..pod {
                let cards = self.open_pack(&mut supply, source, &rng)?;
                packs.push(Pack { id: packs.len(), cards });
            }
        }
        // Forge asks the cards: those of Mystery Booster Commander Edition are mostly printings of The List and of Mystery
        // Booster 2, so that it would never be one. A draft of nothing but Commander sets is one all the same.
        let sets = |s: &PackSource| matches!(s, PackSource::Set(code) if self.commander_options(code).is_some());
        let all: Vec<Card> = packs.iter().flat_map(|p| p.cards.iter().cloned()).collect();
        let commander = plan.iter().all(sets) || self.is_commander_draft(&all);
        let mut seats: Vec<Seat> = (0..pod)
            .map(|_| Seat {
                queue: VecDeque::new(),
                unopened: VecDeque::new(),
                picks: Vec::new(),
                drafted_this_round: 0,
                colors: DeckColors::default(),
                lead: Lead::default(),
            })
            .collect();
        for (i, pack) in packs.into_iter().enumerate() {
            seats[i % pod].unopened.push_back(pack);
        }
        let mut draft = Draft {
            product: product.id.clone(),
            name: product.name.clone(),
            plan: plan.to_vec(),
            pod,
            seed,
            double_pick: double_pick.unwrap_or(product.double_pick).resolve(pod),
            land_set,
            commander,
            custom_rankings,
            round: 0,
            ready_for_computer: false,
            over: false,
            seats,
            rng: rng.state(),
        };
        draft.advance(self);
        Ok(draft)
    }

    /// Where the lands come from, and which rankings are used: a set, a cube's file, or (for every card) a set that has
    /// all the basic lands, picked at random.
    pub(crate) fn land_and_rankings(&self, product: &Product, rng: &JavaRandom) -> (Option<String>, Option<String>) {
        match product.kind {
            super::products::Kind::Full => {
                let sets: Vec<&super::data::Edition> = {
                    let mut all: Vec<&super::data::Edition> =
                        self.data.editions.iter().filter(|e| self.has_basic_lands(&e.code)).collect();
                    all.sort_by_key(|e| e.code.to_lowercase());
                    all
                };
                let pick = match sets.len() {
                    0 => None,
                    1 => Some(sets[0]),
                    n => Some(sets[rng.below(n)]),
                };
                (pick.map(|e| e.code.clone()), None)
            }
            super::products::Kind::Cube => {
                let id = product.id.trim_start_matches("cube:");
                (product.land_set.clone(), self.cube(id).map(|c| c.rankings.clone()))
            }
            _ => (product.land_set.clone(), None),
        }
    }

    fn custom(&self, file: Option<&str>) -> Option<std::sync::Arc<super::rank::Rankings>> {
        self.custom_rankings(file?)
    }
}

impl Draft {
    /// What is in front of the person, if the draft is not over.
    pub fn pack(&self) -> Option<&[Card]> {
        if self.over {
            return None;
        }
        self.seats[0].queue.front().map(|p| p.cards.as_slice())
    }

    /// How many cards the person will have picked in the end: the rounds can have packs of different sizes.
    pub fn total(&self) -> usize {
        let me = &self.seats[0];
        me.picks.len() + me.queue.iter().chain(&me.unopened).map(|p| p.cards.len()).sum::<usize>()
    }

    /// The cards of the packs that come to the person next (two passes, and the next round's pack near the end of this
    /// one), so that their pictures can be fetched before they are seen.
    pub fn coming(&self) -> Vec<&Card> {
        let adjust = if self.round % 2 == 1 { 1 } else { self.pod - 1 };
        let mut packs: Vec<&Pack> = (1..=2.min(self.pod - 1))
            .filter_map(|n| self.seats[(self.pod * 2 - n * adjust % self.pod) % self.pod].queue.front())
            .collect();
        if self.pack().is_some_and(|p| p.len() <= 4) {
            packs.extend(self.seats[0].unopened.front());
        }
        packs.into_iter().flat_map(|p| &p.cards).collect()
    }

    /// The person's picks, in order.
    pub fn picks(&self) -> &[Card] {
        &self.seats[0].picks
    }

    /// Whether it is a Commander draft.
    pub fn is_commander(&self) -> bool {
        self.commander
    }

    /// The commander or two that a seat has taken so far (a computer's; the person's if `auto_pick` picked).
    pub fn lead(&self, seat: usize) -> Option<&Lead> {
        self.seats.get(seat).map(|s| &s.lead)
    }

    /// The person's choice of commander or two, which is theirs to change until the draft is over.
    pub fn set_lead(&mut self, lead: Lead) {
        self.seats[0].lead = lead;
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    /// The round of packs the draft is in, from 1.
    pub fn round(&self) -> usize {
        self.round.clamp(1, self.plan.len())
    }

    /// The pick of the round the person is at, from 1.
    pub fn pick_number(&self) -> usize {
        self.seats[0].drafted_this_round + 1
    }

    /// Whether the pack in front of the person is one that they pick a second card from (after this pick).
    pub fn keeps_pack_after_pick(&self) -> bool {
        self.keeps(0, self.seats[0].drafted_this_round + 1)
    }

    /// Java: `BoosterDraft.keepsPackAfterPick`, for a player who has drafted `drafted` cards this round.
    fn keeps(&self, _seat: usize, drafted: usize) -> bool {
        match self.double_pick {
            DoublePick::FirstPick => drafted == 1,
            DoublePick::Always => drafted % 2 == 1,
            _ => false,
        }
    }

    /// The person takes a card from the pack in front of them; the computers pick, the packs are passed, and the next
    /// pack is in front of the person (or the draft is over).
    pub fn pick(&mut self, limited: &Limited, card: &Card) -> Result<(), String> {
        let pack = self.seats[0].queue.front().ok_or("There is no pack to pick from")?;
        if !pack.cards.contains(card) {
            return Err(format!("{} is not in this pack", card.name));
        }
        self.take(0, card);
        self.pass_packs();
        self.ready_for_computer = true;
        self.advance(limited);
        Ok(())
    }

    /// What the computer's drafter would take for the person, and the same as picking it. For testing, and for a person
    /// who does not mind.
    pub fn auto_pick(&mut self, limited: &Limited) -> Result<(), String> {
        let card = self.choose(limited, 0).ok_or("There is no pack to pick from")?;
        self.pick(limited, &card)
    }

    /// `LimitedPlayer.draftCard`: the card leaves the pack and is the drafter's.
    fn take(&mut self, seat: usize, card: &Card) {
        let s = &mut self.seats[seat];
        if let Some(pack) = s.queue.front_mut()
            && let Some(at) = pack.cards.iter().position(|c| c == card)
        {
            pack.cards.remove(at);
        }
        s.drafted_this_round += 1;
        s.picks.push(card.clone());
    }

    /// `LimitedPlayerAI.chooseCard`: the best card of the pack for the colours so far, which then count more.
    fn choose(&mut self, l: &Limited, seat: usize) -> Option<Card> {
        let custom = l.custom(self.custom_rankings.as_deref());
        let s = &self.seats[seat];
        let pack = &s.queue.front()?.cards;
        if pack.is_empty() {
            return None;
        }
        if self.commander {
            let mut lead = s.lead.clone();
            let best = l.commander_pick(pack, &s.picks, &mut lead, custom.as_deref());
            let seat = &mut self.seats[seat];
            seat.colors.mask = l.lead_colors(&lead).0;
            seat.lead = lead;
            return best;
        }
        let can_add = s.colors.can_add_more();
        let ranked = l.rank_in_pack(pack, &s.picks, s.colors.chosen(), can_add, custom.as_deref());
        let best = ranked.first().map(|c| (*c).clone())?;
        if can_add && let Some(rule) = l.rule(&best) {
            self.seats[seat].colors.add_colors_of(rule);
        }
        Some(best)
    }

    /// `BoosterDraft.nextChoice` up to the pick of the person.
    fn advance(&mut self, l: &Limited) {
        loop {
            if self.seats.iter().all(|s| s.queue.is_empty()) && !self.start_round() {
                self.over = true;
                return;
            }
            if self.ready_for_computer {
                self.computer_choose(l);
            }
            self.ready_for_computer = false;
            if self.seats[0].queue.front().is_some_and(|p| !p.cards.is_empty()) {
                return;
            }
            // nothing left in the pack: pass the empty ones on
            self.pass_packs();
            self.ready_for_computer = true;
        }
    }

    /// `BoosterDraft.startRound`.
    fn start_round(&mut self) -> bool {
        self.round += 1;
        self.ready_for_computer = true;
        if self.seats[0].unopened.is_empty() {
            return false;
        }
        for s in &mut self.seats {
            s.drafted_this_round = 0;
            if let Some(p) = s.unopened.pop_front() {
                s.queue.push_back(p);
            }
        }
        true
    }

    /// `BoosterDraft.computerChoose`.
    fn computer_choose(&mut self, l: &Limited) {
        for i in 1..self.pod {
            if let Some(card) = self.choose(l, i) {
                self.take(i, &card);
            }
        }
    }

    /// `BoosterDraft.passPacks`: each pack goes to the next seat, one way in the first round, the other in the second
    /// (or stays, for a second pick), and empty ones are put away.
    fn pass_packs(&mut self) {
        let adjust = if self.round % 2 == 1 { 1 } else { self.pod - 1 };
        let mut passing: Vec<(Pack, usize)> = Vec::new();
        for i in 0..self.pod {
            let Some(pack) = self.seats[i].queue.pop_front() else { continue };
            if pack.cards.is_empty() {
                continue;
            }
            let to = if self.keeps(i, self.seats[i].drafted_this_round) { i } else { (i + adjust) % self.pod };
            passing.push((pack, to));
        }
        for (pack, to) in passing {
            self.seats[to].queue.push_back(pack);
        }
    }

    /// What a seat has picked, and the colours the computer chose for it so far. Seat 0 is the person.
    pub fn seat(&self, seat: usize) -> Option<(&[Card], String)> {
        let s = self.seats.get(seat)?;
        Some((&s.picks, super::build::letters(s.colors.chosen())))
    }

    /// A seat's picks as Forge's pool of cards goes through them, which the order of its decks depends on.
    fn pool_order(&self, seat: usize) -> Vec<Card> {
        let mut pool: Chm<Card> = Chm::new();
        for c in &self.seats[seat].picks {
            pool.add(c.clone(), c.hash(), 1);
        }
        pool.iter().flat_map(|(c, n)| std::iter::repeat_n(c.clone(), n as usize)).collect()
    }

    /// `BoosterDraft.getComputerDecks`: the decks of the computers' seats, one after the other, and then, if
    /// `with_seat_0`, that of seat 0 as a computer would build it (for a draft that was all computers).
    pub fn decks(&self, l: &Limited, only_playable: bool, with_seat_0: bool) -> Result<Vec<Built>, String> {
        if !self.over {
            return Err("The draft is not over".to_owned());
        }
        let rng = JavaRandom::from_state(self.rng);
        let custom = l.custom(self.custom_rankings.as_deref());
        let plan = Plan { land_set: self.land_set.as_deref(), only_playable, custom: custom.as_deref() };
        let mut out = Vec::new();
        let order: Vec<usize> = (1..self.pod).chain(with_seat_0.then_some(0)).collect();
        for seat in order {
            let pool = self.pool_order(seat);
            out.push(if self.commander {
                l.build_commander_ai(&pool, &self.seats[seat].lead, &plan, &rng)?
            } else {
                l.build_drafted(&pool, self.seats[seat].colors, &plan, &rng)?
            });
        }
        Ok(out)
    }

    /// A deck for the person's picks, as `SealedDeckBuilder` builds one from a pool: "build it for me".
    pub fn suggest_deck(&self, l: &Limited, only_playable: bool) -> Result<Built, String> {
        let custom = l.custom(self.custom_rankings.as_deref());
        let plan = Plan { land_set: self.land_set.as_deref(), only_playable, custom: custom.as_deref() };
        if self.commander {
            return l.suggest_commander_deck(&self.pool_order(0), &plan, &JavaRandom::new(self.seed));
        }
        l.build_sealed(&self.pool_order(0), &plan, &JavaRandom::new(self.seed))
    }
}
