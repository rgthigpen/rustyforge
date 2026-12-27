//! An event as a room's snapshot has it (`room/keeping.rs`): the draft, the pools and decks and the rounds. The time of
//! a pick is not kept, and everybody is told all of it again.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{OnlineEvent, Seat, Spec};
use crate::limited::Limited;
use crate::limited::build::Built;
use crate::limited::draft::Draft;
use crate::limited::events::Event;
use crate::limited::hub::Hub;
use crate::limited::packs::Card;
use crate::limited::pods::PodRound;
use crate::limited::products::{PackSource, Product};
use crate::limited::rounds::Round;
use crate::online::event_msg::Stage;

#[derive(Serialize, Deserialize)]
struct SavedSeat {
    name: String,
    computer: bool,
    left: bool,
    ready: bool,
    own: Event,
    swapped: Option<Built>,
    ack: u32,
    refused: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(in crate::online) struct SavedEvent {
    drafts: bool,
    product: Product,
    plan: Vec<PackSource>,
    pick_seconds: u64,
    serial: u32,
    stage: Option<Stage>,
    order: Vec<usize>,
    seats: Vec<SavedSeat>,
    draft: Option<Draft>,
    commander: bool,
    land_set: Option<String>,
    rounds: Vec<Round>,
    pods: Vec<PodRound>,
    shown: Vec<Vec<Card>>,
    live: Vec<(u32, usize)>,
    pack: Value,
}

impl OnlineEvent {
    pub(in crate::online) fn saved(&self) -> SavedEvent {
        SavedEvent {
            drafts: self.spec.draft,
            product: self.spec.product.clone(),
            plan: self.spec.plan.clone(),
            pick_seconds: self.spec.pick_seconds,
            serial: self.serial,
            stage: self.stage,
            order: self.order.clone(),
            seats: self
                .seats
                .iter()
                .map(|s| SavedSeat {
                    name: s.name.clone(),
                    computer: s.computer,
                    left: s.left,
                    ready: s.ready,
                    own: s.own.clone(),
                    swapped: s.swapped.clone(),
                    ack: s.ack,
                    refused: s.refused.clone(),
                })
                .collect(),
            draft: self.draft.clone(),
            commander: self.commander,
            land_set: self.land_set.clone(),
            rounds: self.rounds.clone(),
            pods: self.pods.clone(),
            shown: self.shown.clone(),
            live: self.live.clone(),
            pack: self.pack.clone(),
        }
    }

    /// The event again, for a room of `room_seats` seats. `None` if it does not hang together.
    pub(in crate::online) fn restored(limited: Arc<Limited>, e: SavedEvent, room_seats: usize) -> Option<Box<Self>> {
        let n = e.seats.len();
        if e.order.len() != n
            || e.order.iter().any(|s| *s >= room_seats)
            || e.seats.iter().any(|s| s.own.seats.is_empty())
        {
            return None;
        }
        Some(Box::new(OnlineEvent {
            hub: Hub::new(limited, std::path::PathBuf::new(), Box::new(|| {})),
            spec: Spec { draft: e.drafts, product: e.product, plan: e.plan, pick_seconds: e.pick_seconds },
            serial: e.serial,
            stage: e.stage,
            order: e.order,
            seats: e
                .seats
                .into_iter()
                .map(|s| Seat {
                    name: s.name,
                    computer: s.computer,
                    left: s.left,
                    ready: s.ready,
                    own: s.own,
                    swapped: s.swapped,
                    timed: None,
                    ack: s.ack,
                    refused: s.refused,
                    told: None,
                })
                .collect(),
            draft: e.draft,
            commander: e.commander,
            land_set: e.land_set,
            rounds: e.rounds,
            pods: e.pods,
            shown: e.shown,
            live: e.live,
            pack: e.pack,
        }))
    }
}
