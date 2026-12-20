//! Attractions: cards of a deck of their own that are opened onto the battlefield and visited by rolling a die.

use std::sync::Arc;

use forge_cards::ability::SVar;
use forge_cards::{ApiType, TriggerType};

use super::{Act, Io};
use crate::events::Arrival;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Defined, Op, Trigger, Zone};
use crate::state::{CardId, Cause, Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;
use crate::watched::{Key, Thing};

/// Java: `OpenAttractionEffect`.
#[derive(Debug)]
struct Open {
    who: Defined,
    amount: Amount,
    remember: bool,
}

/// Java: `ClaimThePrizeEffect`.
#[derive(Debug)]
struct Claim(Defined);

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let op: Arc<dyn Act> = match api {
        ApiType::OpenAttraction => Arc::new(Open {
            who: aim.who("You")?,
            amount: l.amount(r.get("Amount").unwrap_or("1"))?,
            remember: r.get("Remember").is_some(),
        }),
        ApiType::ClaimThePrize => Arc::new(Claim(l.defined(r.get("Defined").unwrap_or("Self"))?)),
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Lower<'_> {
    /// `K:Visit:Effect` and `K:Prize:Effect`.
    pub(crate) fn attraction_trigger(self, what: &str, effect: &str) -> Lowered<Trigger> {
        let mode = if what == "Visit" { "VisitAttraction" } else { "ClaimPrize | Static$ True" };
        let line = format!("Mode$ {mode} | TriggerZones$ Battlefield | ValidCard$ Card.Self");
        let mut trigger = self.overridden(&line, self.sub(effect)?)?;
        if let Some(SVar::Ability(a)) = self.face.svars.get(effect) {
            let text = a.params.get("SpellDescription").unwrap_or_default();
            trigger.text = format!("{what} \u{2014} {}", text.replace("CARDNAME", &self.face.name));
        }
        Ok(trigger)
    }
}

impl Act for Open {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.amount, ctx, steps);
        let opened = g.open_batch(&[]);
        for p in g.defined_players(&self.who, ctx, steps) {
            for _ in 0..n {
                let Some(id) = g.player(p).attraction_deck.first().copied() else { break };
                g.note(Kind::Other, |s| s.player(p).verb("opens").t(" ").real(id));
                let there = g.arrive(io, &[id], Zone::Battlefield, Arrival::default())?;
                if self.remember {
                    g.remember(ctx, there.into_iter().map(Target::Card));
                }
            }
        }
        g.close_batch(opened);
        Ok(())
    }
}

impl Act for Claim {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.0, ctx, steps) {
            g.about_card_and_player(TriggerType::ClaimPrize, ctx.you, o.id);
        }
        Ok(())
    }
}

impl Game {
    /// Something a player does with a card.
    pub(crate) fn about_card_and_player(&mut self, mode: TriggerType, p: PlayerId, id: CardId) {
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), player: Some(p), ..Cause::default() }
            .with(Key::Card, [Thing::Card(card)])
            .with(Key::Player, [Thing::Player(p)]);
        self.happen_watched(mode, cause);
    }

    /// CR 703.4g. Java: `Player.rollToVisitAttractions`.
    pub(crate) fn roll_to_visit(&mut self, io: Io<'_, '_>, p: PlayerId) -> Result<(), Stop> {
        let attraction = |id: &CardId| self.card(*id).controller == p && self.is_attraction(*id);
        if self.battlefield.iter().any(attraction) {
            let rolled = self.roll_for(io, p, (1, 6, 0), 0, false, true)?;
            self.visit_attractions(p, rolled.iter().sum());
        }
        Ok(())
    }

    pub(crate) fn visit_attractions(&mut self, p: PlayerId, light: i32) {
        let lit = |id: &CardId| {
            let rules = &self.card(*id).rules;
            self.card(*id).controller == p
                && self.is_attraction(*id)
                && rules.lights.iter().any(|l| i32::from(*l) == light)
        };
        for id in self.battlefield.iter().copied().filter(lit).collect::<Vec<_>>() {
            let first = !std::mem::replace(&mut self.card_mut(id).marks.visited, true);
            self.player_mut(p).attractions_visited += i32::from(first);
            self.note(Kind::Other, |s| s.player(p).verb("visits").t(" ").card(id));
            self.about_card_and_player(TriggerType::VisitAttraction, p, id);
        }
    }

    fn is_attraction(&self, id: CardId) -> bool {
        self.card(id).rules.types.has_subtype("Attraction")
    }

    /// What has another back never goes where other cards go. Java: `GameAction.changeZone`.
    pub(crate) fn to_junkyard(&self, id: CardId, to: Zone) -> bool {
        let c = self.card(id);
        !c.token
            && c.whole.own_deck().is_some()
            && matches!(to, Zone::Graveyard | Zone::Library | Zone::Hand | Zone::Stack)
    }
}
