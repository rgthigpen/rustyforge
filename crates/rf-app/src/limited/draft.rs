//! A booster draft at a table of two to eight: any of the seats are people and the rest computer drafters, packs
//! passed one way, then the other, then the first again. Java: `BoosterDraft`, `LimitedPlayer`, `LimitedPlayerAI`,
//! `DraftPack`.
//!
//! Every seat has a queue of packs. A person picks from the one in front whenever there is one, and it goes on to the
//! next seat, where it waits its turn; nobody waits for the whole table. A computer picks as soon as a pack reaches it.
//! Each seat gets its packs from one neighbour only, so what it sees does not depend on who was quicker. A person who
//! leaves is skipped from then on: no computer takes their place.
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
    /// A person has chosen who leads, or that nobody does: a pick made for them leaves it so.
    #[serde(default)]
    chose_lead: bool,
    /// A person who has left for good.
    #[serde(default)]
    left: bool,
    /// How many cards the pack had that the seat opened this round.
    #[serde(default)]
    round_size: usize,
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
    over: bool,
    seats: Vec<Seat>,
    /// Where the random numbers are, for the decks the computers build. With secure chance it is a generator of its
    /// own, which has nothing to do with what opened the packs.
    rng: u64,
    /// The seats that are people, in order. Drafts saved before there could be several have the one in seat 0.
    #[serde(default = "seat_zero")]
    people: Vec<usize>,
    /// Whether the computers pass a pack on as soon as they have picked from it. Not so in drafts saved before: there
    /// each computer still holds the pack that it last picked from (see `settle`).
    #[serde(default)]
    at_once: bool,
    /// Ended because no person was left.
    #[serde(default)]
    abandoned: bool,
}

fn seat_zero() -> Vec<usize> {
    vec![0]
}

/// What everybody may know of a seat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatPublic {
    /// How many packs are in front of the seat, the one being picked from too.
    pub waiting: usize,
    pub left: bool,
}

/// What the person in one seat may know of a draft: their own pack and picks, and of the others nothing but
/// [`SeatPublic`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatView {
    pub seat: usize,
    pub over: bool,
    /// The round, from 1, and how many there are.
    pub round: usize,
    pub rounds: usize,
    /// Whether packs go to the seat with the next higher number in this round.
    pub upward: bool,
    pub pick_number: usize,
    pub total: usize,
    /// Whether the pack in front is kept for a second card after this pick.
    pub keeps_pack: bool,
    /// The pack in front; empty while there is none to pick from.
    pub pack: Vec<Card>,
    pub picks: Vec<Card>,
    pub commander: bool,
    pub lead: Lead,
    /// Every seat of the table, in order.
    pub seats: Vec<SeatPublic>,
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
        self.start_draft_table(product, plan, pod, double_pick, &[0], seed, &JavaRandom::new(seed))
    }

    /// [`Limited::start_draft`] with people in the seats `people` (one of them to all of them) and computers in the
    /// others. The packs are opened with `chance`: over the internet a secure generator, and then `seed` is another
    /// number that has nothing to do with it.
    #[allow(clippy::too_many_arguments)]
    pub fn start_draft_table(
        &self,
        product: &Product,
        plan: &[PackSource],
        pod: usize,
        double_pick: Option<DoublePick>,
        people: &[usize],
        seed: i64,
        chance: &JavaRandom,
    ) -> Result<Draft, String> {
        if !(2..=8).contains(&pod) {
            return Err(format!("BoosterDraft : invalid pod size {pod}"));
        }
        if plan.is_empty() {
            return Err("a draft needs packs".to_owned());
        }
        let mut people = people.to_vec();
        people.sort_unstable();
        people.dedup();
        if people.is_empty() || people.iter().any(|s| *s >= pod) {
            return Err(format!("a draft of {pod} with people in seats {people:?}"));
        }
        let (land_set, custom_rankings) = self.land_and_rankings(product, chance);
        let mut supply = Supply::of(plan, pod);
        let mut packs: Vec<Pack> = Vec::new();
        for source in plan {
            for _ in 0..pod {
                let cards = self.open_pack(&mut supply, source, chance)?;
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
                chose_lead: false,
                left: false,
                round_size: 0,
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
            over: false,
            seats,
            // a secure generator has no state to keep, and nothing of its key is to be written down
            rng: chance.try_state().unwrap_or_else(|| JavaRandom::new(crate::online::chance::seed()).state()),
            people,
            at_once: true,
            abandoned: false,
        };
        draft.run(self);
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
    /// What is in front of the person in seat 0, if the draft is not over.
    pub fn pack(&self) -> Option<&[Card]> {
        self.pack_for(0)
    }

    /// What is in front of a person: nothing if the draft is over, they have left, or no pack has reached them.
    pub fn pack_for(&self, seat: usize) -> Option<&[Card]> {
        if self.over || !self.is_person(seat) || self.seats[seat].left {
            return None;
        }
        self.seats[seat].queue.front().map(|p| p.cards.as_slice())
    }

    /// The seats that are people, those who have left too.
    pub fn people(&self) -> &[usize] {
        &self.people
    }

    pub fn is_person(&self, seat: usize) -> bool {
        self.people.contains(&seat)
    }

    /// The seats that are computers, in the order of [`Draft::decks`].
    pub fn computer_seats(&self) -> Vec<usize> {
        (0..self.pod).filter(|s| !self.is_person(*s)).collect()
    }

    pub fn has_left(&self, seat: usize) -> bool {
        self.seats.get(seat).is_some_and(|s| s.left)
    }

    /// How many packs are in front of a seat.
    pub fn waiting(&self, seat: usize) -> usize {
        self.seats.get(seat).map_or(0, |s| s.queue.len())
    }

    /// How many cards the person in seat 0 will have picked in the end: the rounds can have packs of different sizes.
    pub fn total(&self) -> usize {
        self.total_for(0)
    }

    /// [`Draft::total`] for any seat. While the seat waits for a pack, and after someone has left, it is an estimate.
    pub fn total_for(&self, seat: usize) -> usize {
        let Some(s) = self.seats.get(seat) else { return 0 };
        let this_round = match s.queue.front() {
            _ if s.left || self.over => 0,
            Some(p) => p.cards.len(),
            None => s.round_size.saturating_sub(s.drafted_this_round),
        };
        s.picks.len() + this_round + s.unopened.iter().map(|p| p.cards.len()).sum::<usize>()
    }

    /// The cards of the packs that come to the person in seat 0 next.
    pub fn coming(&self) -> Vec<&Card> {
        self.coming_for(0)
    }

    /// The cards of the packs that come to a person next (two passes, and the next round's pack near the end of this
    /// one), so that their pictures can be fetched before they are seen. They are other people's to know: for the
    /// host only.
    pub fn coming_for(&self, seat: usize) -> Vec<&Card> {
        let Some(me) = self.seats.get(seat) else { return Vec::new() };
        // those that wait behind the one in front, then those of the seats before this one
        let mut packs: Vec<&Pack> = me.queue.iter().skip(1).take(2).collect();
        let mut at = seat;
        for _ in 1..self.pod {
            at = (at + self.pod - self.step()) % self.pod;
            if at == seat || packs.len() >= 2.min(self.pod - 1) {
                break;
            }
            let s = &self.seats[at];
            if !s.left {
                packs.extend(s.queue.front());
            }
        }
        if self.pack_for(seat).is_some_and(|p| p.len() <= 4) {
            packs.extend(me.unopened.front());
        }
        packs.into_iter().flat_map(|p| &p.cards).collect()
    }

    /// The picks of the person in seat 0, in order.
    pub fn picks(&self) -> &[Card] {
        &self.seats[0].picks
    }

    /// Whether it is a Commander draft.
    pub fn is_commander(&self) -> bool {
        self.commander
    }

    /// The commander or two that a seat has taken so far (a computer's; a person's if `auto_pick` picked).
    pub fn lead(&self, seat: usize) -> Option<&Lead> {
        self.seats.get(seat).map(|s| &s.lead)
    }

    /// The choice of commander or two of the person in seat 0, which is theirs to change until the draft is over.
    pub fn set_lead(&mut self, lead: Lead) {
        self.seats[0].lead = lead;
        self.seats[0].chose_lead = true;
    }

    /// [`Draft::set_lead`] for any person, of cards that they have picked (or the free commanders).
    pub fn set_lead_for(&mut self, l: &Limited, seat: usize, lead: Lead) -> Result<(), String> {
        self.may_act(seat)?;
        let picks = &self.seats[seat].picks;
        let mut left: Vec<&str> = picks.iter().map(|c| c.name.as_str()).collect();
        let free = l.free_commander_cards(picks, false);
        for card in lead.cards() {
            if let Some(i) = left.iter().position(|n| *n == card.name) {
                left.remove(i);
            } else if !free.iter().any(|f| f.name == card.name) {
                return Err(format!("{} was not drafted", card.name));
            }
        }
        self.seats[seat].lead = lead;
        self.seats[seat].chose_lead = true;
        Ok(())
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    /// The round of packs the draft is in, from 1.
    pub fn round(&self) -> usize {
        self.round.clamp(1, self.plan.len())
    }

    /// The pick of the round the person in seat 0 is at, from 1.
    pub fn pick_number(&self) -> usize {
        self.pick_number_for(0)
    }

    pub fn pick_number_for(&self, seat: usize) -> usize {
        self.seats.get(seat).map_or(0, |s| s.drafted_this_round) + 1
    }

    /// Whether the pack in front of the person in seat 0 is one that they pick a second card from (after this pick).
    pub fn keeps_pack_after_pick(&self) -> bool {
        self.keeps_pack_after_pick_for(0)
    }

    pub fn keeps_pack_after_pick_for(&self, seat: usize) -> bool {
        self.keeps(self.pick_number_for(seat))
    }

    /// Java: `BoosterDraft.keepsPackAfterPick`, for a player who has drafted `drafted` cards this round.
    fn keeps(&self, drafted: usize) -> bool {
        match self.double_pick {
            DoublePick::FirstPick => drafted == 1,
            DoublePick::Always => drafted % 2 == 1,
            _ => false,
        }
    }

    /// What the person in `seat` may know, and no more.
    pub fn view(&self, seat: usize) -> Result<SeatView, String> {
        if !self.is_person(seat) {
            return Err(format!("seat {seat} is not a person's"));
        }
        let me = &self.seats[seat];
        Ok(SeatView {
            seat,
            over: self.over,
            round: self.round(),
            rounds: self.plan.len(),
            upward: self.step() == 1,
            pick_number: self.pick_number_for(seat),
            total: self.total_for(seat),
            keeps_pack: self.keeps_pack_after_pick_for(seat),
            pack: self.pack_for(seat).unwrap_or_default().to_vec(),
            picks: me.picks.clone(),
            commander: self.commander,
            lead: me.lead.clone(),
            seats: self.seats.iter().map(|s| SeatPublic { waiting: s.queue.len(), left: s.left }).collect(),
        })
    }

    /// Whether there is a person in the seat who is still in a draft that goes on.
    fn may_act(&self, seat: usize) -> Result<(), String> {
        if !self.is_person(seat) {
            return Err(format!("seat {seat} is not a person's"));
        }
        if self.seats[seat].left {
            return Err("That seat has left the draft".to_owned());
        }
        if self.over {
            return Err("The draft is over".to_owned());
        }
        Ok(())
    }

    /// The person in seat 0 takes a card from the pack in front of them.
    pub fn pick(&mut self, limited: &Limited, card: &Card) -> Result<(), String> {
        self.pick_for(limited, 0, card)
    }

    /// A person takes a card from the pack in front of them, which goes on to the next seat (or stays, for a second
    /// pick), and the computers that it reaches pick.
    pub fn pick_for(&mut self, limited: &Limited, seat: usize, card: &Card) -> Result<(), String> {
        self.may_act(seat)?;
        let pack = self.seats[seat].queue.front().ok_or("There is no pack to pick from")?;
        if !pack.cards.contains(card) {
            return Err(format!("{} is not in this pack", card.name));
        }
        self.settle();
        self.take(seat, card);
        self.after_pick(seat);
        self.run(limited);
        Ok(())
    }

    /// What the computer's drafter would take for the person in seat 0, and the same as picking it. For testing, and
    /// for a person who does not mind.
    pub fn auto_pick(&mut self, limited: &Limited) -> Result<(), String> {
        self.auto_pick_for(limited, 0)
    }

    pub fn auto_pick_for(&mut self, limited: &Limited, seat: usize) -> Result<(), String> {
        self.may_act(seat)?;
        let chosen = self.seats[seat].chose_lead.then(|| self.seats[seat].lead.clone());
        let card = self.choose(limited, seat).ok_or("There is no pack to pick from")?;
        // the drafter that looks at the pack chooses a commander too, which is not to replace the person's
        if let Some(lead) = chosen {
            self.seats[seat].lead = lead;
        }
        self.pick_for(limited, seat, &card)
    }

    /// A person leaves for good. The packs in front of them go on to the next seat that is still in, as do those that
    /// would have reached them, and the packs they have not opened stay shut. With no person left the draft is over.
    pub fn leave(&mut self, limited: &Limited, seat: usize) -> Result<(), String> {
        if !self.is_person(seat) {
            return Err(format!("seat {seat} is not a person's"));
        }
        if self.seats[seat].left {
            return Ok(());
        }
        self.settle();
        self.seats[seat].left = true;
        if !self.over {
            self.seats[seat].unopened.clear();
            // theirs go on first, so that the next seat gets the packs in the order they were in
            if self.people.iter().any(|s| !self.seats[*s].left) {
                while self.waiting(seat) > 0 {
                    self.pass(seat);
                }
            }
            self.run(limited);
        }
        Ok(())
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

    /// The packs go on, and the computers pick, until every pack is in front of a person who has to choose; when
    /// there is no pack left the next round starts, or the draft is over. Java: `BoosterDraft.nextChoice`.
    fn run(&mut self, l: &Limited) {
        if self.people.iter().all(|s| self.seats[*s].left) {
            self.over = true;
            self.abandoned = true;
            // nobody is to get what was still going round
            self.seats.iter_mut().for_each(|s| s.queue.clear());
            return;
        }
        loop {
            let mut moved = false;
            for i in 0..self.pod {
                while let Some(front) = self.seats[i].queue.front() {
                    if front.cards.is_empty() {
                        self.seats[i].queue.pop_front();
                    } else if self.seats[i].left {
                        self.pass(i);
                    } else if !self.is_person(i) {
                        // the drafter always takes something from a pack with cards
                        let Some(card) = self.choose(l, i).or_else(|| self.seats[i].queue[0].cards.first().cloned())
                        else {
                            break;
                        };
                        self.take(i, &card);
                        self.after_pick(i);
                    } else {
                        break;
                    }
                    moved = true;
                }
            }
            if moved {
                continue;
            }
            if self.seats.iter().any(|s| !s.queue.is_empty()) {
                return;
            }
            if !self.start_round() {
                self.over = true;
                return;
            }
        }
    }

    /// `BoosterDraft.startRound`.
    fn start_round(&mut self) -> bool {
        self.round += 1;
        if self.seats.iter().all(|s| s.unopened.is_empty()) {
            return false;
        }
        for s in &mut self.seats {
            s.drafted_this_round = 0;
            s.round_size = 0;
            if let Some(p) = s.unopened.pop_front() {
                s.round_size = p.cards.len();
                s.queue.push_back(p);
            }
        }
        true
    }

    /// How far round the table a pack is passed: one way in the first round, the other in the second.
    fn step(&self) -> usize {
        if self.round % 2 == 1 { 1 } else { self.pod - 1 }
    }

    /// The next seat that is still in the draft.
    fn next_in(&self, seat: usize) -> usize {
        let mut at = seat;
        for _ in 0..self.pod {
            at = (at + self.step()) % self.pod;
            if !self.seats[at].left {
                break;
            }
        }
        at
    }

    /// The pack in front of a seat goes to the back of the next one's queue.
    fn pass(&mut self, seat: usize) {
        let to = self.next_in(seat);
        if let Some(pack) = self.seats[seat].queue.pop_front() {
            self.seats[to].queue.push_back(pack);
        }
    }

    /// `BoosterDraft.passPacks`, for one pack: it is passed, or stays for a second pick, or is put away empty.
    fn after_pick(&mut self, seat: usize) {
        let s = &mut self.seats[seat];
        let Some(front) = s.queue.front() else { return };
        if front.cards.is_empty() {
            s.queue.pop_front();
        } else if !self.keeps(self.seats[seat].drafted_this_round) {
            self.pass(seat);
        }
    }

    /// A draft saved when the computers passed only as the person did: each still holds the pack it has picked from,
    /// which now goes on, all of them at once.
    fn settle(&mut self) {
        if self.at_once {
            return;
        }
        self.at_once = true;
        let mut passing: Vec<(Pack, usize)> = Vec::new();
        for i in self.computer_seats() {
            let keeps = self.keeps(self.seats[i].drafted_this_round);
            let to = self.next_in(i);
            let Some(front) = self.seats[i].queue.front() else { continue };
            if front.cards.is_empty() {
                self.seats[i].queue.pop_front();
            } else if !keeps && let Some(pack) = self.seats[i].queue.pop_front() {
                passing.push((pack, to));
            }
        }
        for (pack, to) in passing {
            self.seats[to].queue.push_back(pack);
        }
    }

    /// What a seat has picked, and the colours the computer chose for it so far. For the host only.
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

    /// `BoosterDraft.getComputerDecks`: the decks of the computers' seats, one after the other (see
    /// [`Draft::computer_seats`]), and then, if `with_seat_0` and seat 0 is a person's, that of seat 0 as a computer
    /// would build it (for a draft that was all computers).
    pub fn decks(&self, l: &Limited, only_playable: bool, with_seat_0: bool) -> Result<Vec<Built>, String> {
        if !self.over {
            return Err("The draft is not over".to_owned());
        }
        if self.abandoned {
            return Err("Everyone has left the draft".to_owned());
        }
        let rng = JavaRandom::from_state(self.rng);
        let custom = l.custom(self.custom_rankings.as_deref());
        let plan = Plan { land_set: self.land_set.as_deref(), only_playable, custom: custom.as_deref() };
        let mut out = Vec::new();
        let mut order = self.computer_seats();
        order.extend((with_seat_0 && self.is_person(0)).then_some(0));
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

    /// A deck for the picks of the person in seat 0, as `SealedDeckBuilder` builds one from a pool: "build it for me".
    pub fn suggest_deck(&self, l: &Limited, only_playable: bool) -> Result<Built, String> {
        self.suggest_deck_for(l, 0, only_playable)
    }

    pub fn suggest_deck_for(&self, l: &Limited, seat: usize, only_playable: bool) -> Result<Built, String> {
        if !self.is_person(seat) || self.seats[seat].left {
            return Err(format!("seat {seat} has no person to build for"));
        }
        let custom = l.custom(self.custom_rankings.as_deref());
        let plan = Plan { land_set: self.land_set.as_deref(), only_playable, custom: custom.as_deref() };
        if self.commander {
            return l.suggest_commander_deck(&self.pool_order(seat), &plan, &JavaRandom::new(self.seed));
        }
        l.build_sealed(&self.pool_order(seat), &plan, &JavaRandom::new(self.seed))
    }
}
