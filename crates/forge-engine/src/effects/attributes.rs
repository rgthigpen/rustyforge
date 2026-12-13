//! Permanents that become prepared, and cards in exile that become plotted. Java: `AlterAttributeEffect`.

use std::sync::Arc;

use forge_cards::ability::Ability;
use forge_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::layers::{AbilityChange, Casting, Gained, What};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Alt, Defined, Face, Op, Zone};
use crate::state::{CardId, Ctx, Game, PlayerId, Step};
use crate::turn::Stop;

#[derive(Debug)]
struct Prepare {
    what: Defined,
    on: bool,
}

pub(super) fn lower(_: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::AlterAttribute {
        return Ok(None);
    }
    let attributes = r.need("Attributes")?;
    if attributes == "Plotted" && r.get("Activate").is_none() {
        return Ok(Some(Op::Act(Arc::new(Plot(aim.who("Self")?)))));
    }
    if attributes != "Prepared" {
        return Err(r.bad("Attributes", attributes));
    }
    let on = r.get("Activate").is_none() || r.flag("Activate")?;
    Ok(Some(Op::Act(Arc::new(Prepare { what: aim.who("Self")?, on }))))
}

/// Whether this says that something enters prepared.
pub(crate) fn is_enters_prepared(a: &Ability) -> bool {
    let params = a.params.iter().filter(|(k, _)| !k.contains("Desc"));
    a.api == ApiType::AlterAttribute && params.eq([("DB", "AlterAttribute"), ("Attributes", "Prepared")])
}

#[derive(Debug)]
struct Plot(Defined);

impl Act for Plot {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.0, ctx, steps) {
            if !g.is_current(o) {
                continue;
            }
            let card = g.card_mut(o.id);
            card.plotted = true;
            // a card without plot can be cast like this as well
            let rules = &card.rules;
            if !rules.is(CoreType::Land) && !rules.ways.iter().any(|way| way.alt == Alt::Plotted) {
                let casting = Casting { ways: vec![Arc::new(crate::ways::plotted())], ..Casting::default() };
                let gain = Gained { casting, ..Gained::default() };
                let change = AbilityChange { gain, ..AbilityChange::default() };
                g.alter(vec![o], vec![What::Abilities(Arc::new(change))], Vec::new());
            }
        }
        Ok(())
    }
}

impl Act for Prepare {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.what, ctx, steps) {
            if !g.on_battlefield(o) {
                continue;
            }
            if self.on {
                g.prepare(o.id, ctx.you);
            } else {
                g.unprepare(o.id);
            }
        }
        Ok(())
    }
}

impl Game {
    /// A copy of its other spell waits in exile until it is cast or the permanent leaves.
    pub(crate) fn prepare(&mut self, id: CardId, by: PlayerId) {
        let card = self.card(id);
        if card.prepared.is_some() || card.original().face(Face::PreparedSpell).is_none() {
            return;
        }
        let copy = self.create(Arc::clone(self.card(id).original()), by, Zone::Exile, true);
        self.show_face(copy, Face::PreparedSpell);
        self.player_mut(by).exile.push(copy);
        self.card_mut(copy).prepared_by = Some(id);
        self.card_mut(id).prepared = Some(copy);
    }

    pub(crate) fn unprepare(&mut self, id: CardId) {
        let Some(copy) = self.card_mut(id).prepared.take() else { return };
        if self.card(copy).zone == Zone::Exile {
            let owner = self.card(copy).owner;
            self.player_mut(owner).exile.retain(|c| *c != copy);
            let copy = self.card_mut(copy);
            (copy.zone, copy.stay) = (Zone::Nowhere, copy.stay + 1);
        }
    }
}
