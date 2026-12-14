//! A permanent trades places with a card in a hand. Java: `ZoneExchangeEffect`.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::events::Arrival;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Filter, Op, Zone};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// The source trades places with an Aura that could enchant the same permanent: "Aura swap".
#[derive(Debug)]
struct Swap {
    auras: Filter,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, _: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::ExchangeZone {
        return Ok(None);
    }
    match (r.get("Zone2"), r.get("Type")) {
        (None | Some("Hand"), Some("Aura")) => Ok(Some(Op::Act(Arc::new(Swap { auras: l.filter("Aura")? })))),
        _ => Err("param ExchangeZone of anything but Auras".to_owned()),
    }
}

impl Act for Swap {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let (p, own) = (ctx.you, ctx.source.obj);
        let card = g.card(own.id);
        if !g.on_battlefield(own) || card.owner != p || !card.rules.types.has_subtype("Aura") {
            return Ok(());
        }
        let host = card.attached_to;
        let hand: Vec<_> = g.player(p).hand.clone();
        let auras: Vec<_> = hand.into_iter().filter(|id| g.matches(&self.auras, &g.snap(*id), ctx)).collect();
        if auras.is_empty() {
            return Ok(());
        }
        let choices = auras.into_iter().map(Choice::Card).collect();
        let question = Question::Find("an Aura to swap".to_owned());
        let Some(other) = g.ask_cards(io, p, question, Some(own.id), choices, 0, 1)?.first().copied() else {
            return Ok(());
        };
        if host.is_some_and(|host| !g.can_attach_for(p, other, None, host, false)) {
            return Ok(());
        }
        g.move_cards(io, &[own.id], Zone::Hand)?;
        g.arrive(io, &[other], Zone::Battlefield, Arrival { attach_to: host, ..Arrival::default() })?;
        Ok(())
    }
}
