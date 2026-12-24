//! What becomes of a spell when it is done or countered.
//!
//! Flashback, buyback, Adventures and the like are replacement effects of the spell itself. They take
//! their turn with those of other cards, and whoever controls the spell chooses which comes first.
//! Java: the replacement effects with `ValidStackSa$`, such as `CardFactoryUtil.setupAdventureAbility`.

use std::sync::{Arc, LazyLock};

use crate::effects::{Act, Io};
use crate::events::Arrival;
use crate::lower::simple;
use crate::replace::{Attempt, Occasion, Replacement, What};
use crate::rules::{Alt, CounterKind, Op, Zone};
use crate::state::{Card, CardId, Ctx, Game, Snap, Step, Target};
use crate::turn::Stop;

#[derive(Clone, Copy, Debug)]
enum Exit {
    Exile,
    Adventure,
    Omen,
    Buyback,
    Rebound,
}

impl Act for Exit {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        if !g.is_current(o) || g.card(o.id).zone != Zone::Stack {
            return Ok(());
        }
        let (owner, controller) = (g.card(o.id).owner, g.card(o.id).controller);
        match self {
            Self::Exile => drop(g.move_cards(io, &[o.id], Zone::Exile)?),
            Self::Adventure => {
                g.move_cards(io, &[o.id], Zone::Exile)?;
                if g.card(o.id).zone == Zone::Exile {
                    g.card_mut(o.id).adventurer = Some(controller);
                }
            }
            Self::Omen => {
                g.move_cards(io, &[o.id], Zone::Library)?;
                g.shuffle(io, owner);
            }
            Self::Buyback => drop(g.move_cards(io, &[o.id], Zone::Hand)?),
            Self::Rebound => g.rebound(io, o.id, controller)?,
        }
        Ok(())
    }
}

/// Something is exiled instead of wherever else it would go.
#[derive(Debug)]
struct Exiled;

impl Act for Exiled {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let Some(Attempt { affected: Target::Card(o), what: What::Move { how, .. }, .. }) = ctx.attempt.as_deref()
        else {
            return Ok(());
        };
        // a card with madness is still discarded
        let (o, how) = (*o, Arrival { how: how.how, ..Arrival::default() });
        if g.is_current(o) {
            g.move_cards_with(io, &[o.id], Zone::Exile, &how)?;
        }
        Ok(())
    }
}

/// What cards do about where they go themselves without saying so in their scripts.
struct Own {
    finality: Arc<Replacement>,
    madness: Arc<Replacement>,
    unearthed: Arc<Replacement>,
}

static OWN: LazyLock<Own> = LazyLock::new(|| {
    let exile = |from: Zone, to: Option<Zone>, discarded: Option<bool>, text: &str| {
        let on = Occasion::Moved {
            card: None,
            was: None,
            from: Some(vec![from]),
            to: to.map(|z| vec![z]),
            not_to: to.is_none().then(|| vec![Zone::Exile]),
            fizzled: None,
            discarded,
            cycled: None,
            found: false,
            by: None,
        };
        let effect = Some(simple(Op::Act(Arc::new(Exiled))));
        Arc::new(Replacement { effect, ..Replacement::new(on, text.to_owned()) })
    };
    Own {
        // Java: `Card.updateReplacementEffects`
        finality: exile(Zone::Battlefield, Some(Zone::Graveyard), None, "If CARDNAME would die, exile it instead."),
        // `CardFactoryUtil.addReplacementEffect`
        madness: exile(Zone::Hand, None, Some(true), "Madness"),
        // `ChangeZoneEffect`, where an effect in the command zone has it
        unearthed: exile(
            Zone::Battlefield,
            None,
            None,
            "If Creature would leave the battlefield,  exile it instead of putting it anywhere else.",
        ),
    }
});

impl Game {
    /// Whether a card has something of its own to do about moving.
    pub(crate) fn minds_moving(&self, c: &Card) -> bool {
        match c.zone {
            Zone::Battlefield => c.unearthed || c.counters(&finality()) > 0,
            Zone::Hand => c.rules.madness.is_some(),
            _ => false,
        }
    }

    /// What a card that is about to move does about it. `then` is the permanent as it was before.
    pub(crate) fn own_replacements(&self, then: &Snap) -> Vec<Arc<Replacement>> {
        let own = [
            (then.zone == Zone::Battlefield && then.counters(&finality()) > 0, &OWN.finality),
            (then.zone == Zone::Battlefield && self.card(then.obj.id).unearthed, &OWN.unearthed),
            (then.zone == Zone::Hand && then.rules.madness.is_some(), &OWN.madness),
        ];
        own.into_iter().filter(|(has, _)| *has).map(|(_, r)| Arc::clone(r)).collect()
    }
}

fn finality() -> CounterKind {
    CounterKind::Named("FINALITY".into())
}

impl Exit {
    /// Instead of going to one zone, or to any but exile.
    fn instead_of(self, to: Option<Zone>, text: &str) -> Arc<Replacement> {
        let on = Occasion::Moved {
            card: None,
            was: None,
            from: Some(vec![Zone::Stack]),
            to: to.map(|z| vec![z]),
            not_to: (to.is_none() && !matches!(self, Self::Omen)).then(|| vec![Zone::Exile]),
            fizzled: None,
            discarded: None,
            cycled: None,
            found: false,
            by: None,
        };
        let effect = Some(simple(Op::Act(Arc::new(self))));
        Arc::new(Replacement { effect, ..Replacement::new(on, text.to_owned()) })
    }
}

impl Game {
    /// Puts a spell where it goes when it is done or countered, which `failed` says, unless something
    /// else happens to it instead.
    pub(crate) fn leave_stack(
        &mut self,
        io: Io<'_, '_>,
        id: CardId,
        to: Zone,
        failed: bool,
        how: &Arrival,
    ) -> Result<(), Stop> {
        self.offer_exits(id, failed);
        self.move_cards_with(io, &[id], to, &Arrival { with_spell: true, ..how.clone() })?;
        self.exits.clear();
        Ok(())
    }

    /// Until something clears them.
    pub(crate) fn offer_exits(&mut self, id: CardId, failed: bool) {
        let exits = self.exits_of(id, failed);
        self.exits.extend(exits.into_iter().map(|r| (id, r)));
    }

    fn exits_of(&self, id: CardId, failed: bool) -> Vec<Arc<Replacement>> {
        let card = self.card(id);
        let (rules, alt) = (&card.rules, card.cast.and_then(|c| c.alt));
        let grave = Some(Zone::Graveyard);
        let mut out = Vec::new();
        // Java: `PlayEffect.addReplaceGraveyardEffect`
        if card.exile_after {
            let text = "If that card would be put into your graveyard this turn, exile it instead.";
            out.push(Exit::Exile.instead_of(grave, text));
        }
        // together with another cost
        let jumps = card.cast.is_some_and(|c| !c.copied && c.from == Zone::Graveyard && c.way.permit.is_none())
            && alt != Some(Alt::Retrace)
            && rules.ways.iter().any(|w| w.alt == Alt::JumpStart);
        match alt {
            Some(alt @ (Alt::BeamMeUp | Alt::Flashback | Alt::Harmonize | Alt::JumpStart)) => {
                out.push(Exit::Exile.instead_of(None, &format!("{alt:?}")));
            }
            _ if jumps => out.push(Exit::Exile.instead_of(None, "Jump-start")),
            _ => {}
        }
        if rules.aftermath {
            let name = if rules.types.has_subtype("Vengeance") { "Vengeance" } else { "Aftermath" };
            out.push(Exit::Exile.instead_of(None, name));
        }
        if failed {
            return out;
        }
        if rules.types.has_subtype("Adventure") {
            out.push(Exit::Adventure.instead_of(None, "Adventure"));
        }
        if rules.types.has_subtype("Omen") {
            out.push(Exit::Omen.instead_of(None, "Omen"));
        }
        if alt == Some(Alt::Buyback) {
            out.push(Exit::Buyback.instead_of(grave, "Buyback"));
        }
        if rules.rebound
            && card.cast.is_some_and(|c| !c.copied && c.from == Zone::Hand)
            && card.owner == card.controller
        {
            out.push(Exit::Rebound.instead_of(grave, "Rebound"));
        }
        out
    }
}
