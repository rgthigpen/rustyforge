//! Permanents that phase out and in again.

use crate::log::Kind;
use crate::watched::{Key, Thing};
use std::sync::Arc;

use forge_cards::{ApiType, TriggerType};

use super::{Act, Io};
use crate::lasting::Until;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::quirks::Quirk;
use crate::rules::{Defined, Filter, Kw, Op, Zone};
use crate::state::{CardId, Cause, Ctx, Game, Obj, PhasedOut, PlayerId, Step, Target};
use crate::turn::Stop;

/// Java: `PhasesEffect`.
#[derive(Debug)]
struct Phases {
    what: What,
    remember: bool,
    /// What is phased out phases in instead.
    both_ways: bool,
    /// It only comes back when an effect says so.
    stays: bool,
    /// The player can leave some of them alone.
    any_number: bool,
    /// Remembers all of them, whatever happens to them.
    remember_all: bool,
    tapped: bool,
}

#[derive(Debug)]
enum What {
    These(Defined),
    All(Option<Defined>, Filter),
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::Phases {
        return Ok(None);
    }
    let what = match r.get("AllValid") {
        Some(f) => What::All(aim.whose()?, l.filter_by_type(f)?),
        None => What::These(aim.defined_first("Self")?),
    };
    Ok(Some(Op::Act(Arc::new(Phases {
        what,
        remember: r.flag("RememberAffected")?,
        both_ways: r.flag("PhaseInOrOut")?,
        stays: r.flag("WontPhaseInNormal")?,
        any_number: r.flag("AnyNumber")?,
        remember_all: r.flag("RememberValids")?,
        tapped: r.flag("Tapped")?,
    }))))
}

impl Act for Phases {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut cards: Vec<Obj> = match &self.what {
            What::These(d) => g.defined_cards(d, ctx, steps),
            What::All(whose, f) => {
                let mut zones = vec![Zone::Battlefield];
                zones.extend(self.both_ways.then_some(Zone::PhasedOut));
                let found = zones.iter().flat_map(|z| g.find_of(*z, whose, f, ctx, steps));
                found.map(|id| g.obj(id)).collect()
            }
        };
        if self.any_number {
            let open: Vec<_> = cards.iter().copied().map(Target::Card).collect();
            let picked = g.choose_objects(io, ctx.you, ctx.source.obj.id, &open, (0, open.len()))?;
            cards.retain(|o| picked.contains(&Target::Card(*o)));
        }
        // what may not is found out before any of them do
        let away = |g: &Game, o: &Obj| g.card(o.id).zone == Zone::PhasedOut;
        cards.retain(|o| {
            let quirk = if away(g, o) { Quirk::CantPhaseIn } else { Quirk::CantPhaseOut };
            !g.is_odd(quirk, Some(&g.snap(o.id)), None)
        });
        let mut gone = Vec::new();
        for o in &cards {
            if self.both_ways && g.is_current(*o) && away(g, o) {
                g.phase_in(o.id);
                g.card_mut(o.id).tapped |= self.tapped;
                continue;
            }
            if !g.on_battlefield(*o) {
                continue;
            }
            g.phase_out(o.id, true);
            gone.push(o.id);
            if let Some(out) = g.phased.iter_mut().find(|p| p.card == o.id) {
                out.stays = self.stays;
            }
            if self.remember && !self.both_ways {
                g.remember(ctx, [Target::Card(*o)]);
            }
        }
        if self.both_ways {
            // Rule 603.8 and 608.2: a triggered ability waits for the next time that a player would receive priority,
            // and what watches this does not wait for another effect of the same kind to end. Forge's AI leaves it
            // for later, so that the second effect of The Moment sends back again what the first one has given back
            if !io[usize::from(ctx.you.0)].settles_triggers(g, ctx.you) && g.phased_in_waits() {
                g.java_mistake(
                    "The Moment ends two effects at once and the second sends back what the first gave back",
                );
            }
            g.run_phased_in(io)?;
        }
        if self.remember_all {
            g.remember(ctx, cards.into_iter().map(Target::Card));
        }
        g.all_phased_out_event(&gone);
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Game {
    /// Java: `Card.phase`. Whatever is attached phases out with it.
    pub(crate) fn phase_out(&mut self, id: CardId, direct: bool) {
        let Some(at) = self.battlefield.iter().position(|c| *c == id) else { return };
        // before it does, as nothing that is phased out triggers
        let card = self.snap(id);
        self.card_event(TriggerType::PhaseOut, card, None);
        self.collect_triggers(true);
        let after = self.battlefield[at + 1..].to_vec();
        self.battlefield.remove(at);
        self.note(Kind::Zone, |s| s.card(id).verb("phases").t(" out"));
        // links like this one break. Java: `Card.switchPhaseState`
        if let Some(partner) = self.card_mut(id).marks.paired.take() {
            self.card_mut(partner.id).marks.paired = None;
        }
        let o = self.obj(id);
        self.cards.iter_mut().filter(|c| c.encoded_on == Some(o)).for_each(|c| c.encoded_on = None);
        let card = self.card_mut(id);
        card.zone = Zone::PhasedOut;
        // nothing on the battlefield changes it any more, and that has to be worked out once
        card.altered = true;
        let by = card.controller;
        // it stops attacking and blocking at once, and what it blocked stays blocked. Java:
        // `Card.switchPhaseState` calls `Combat.removeFromCombat`
        if let Some(combat) = &mut self.combat {
            combat.withdraw(o);
        }
        self.end(|u| *u == Until::PhasesOut(o));
        self.phased.push(PhasedOut { card: id, by, direct, after, stays: false });
        let attached = |g: &Self, c: &CardId| g.card(*c).attached_to == Some(id);
        for c in self.battlefield.iter().copied().filter(|c| attached(self, c)).collect::<Vec<_>>() {
            if self.is_odd(Quirk::CantPhaseOut, Some(&self.snap(c)), None) {
                continue;
            }
            self.phase_out(c, false);
        }
    }

    /// These phased out together. Java: `TriggerType.PhaseOutAll`.
    fn all_phased_out_event(&mut self, ids: &[CardId]) {
        if !ids.is_empty() {
            let all = ids.iter().map(|id| Thing::Card(self.snap(*id))).collect::<Vec<_>>();
            self.happen_watched(TriggerType::PhaseOutAll, Cause::default().with(Key::Cards, all));
        }
    }

    /// Brings a permanent back where it was among the others, with what left together with it.
    fn phase_in(&mut self, id: CardId) {
        let Some(i) = self.phased.iter().position(|p| p.card == id) else { return };
        let was = self.phased.remove(i);
        let at = self.battlefield.iter().position(|c| was.after.contains(c)).unwrap_or(self.battlefield.len());
        self.battlefield.insert(at, id);
        self.note(Kind::Zone, |s| s.card(id).verb("phases").t(" in"));
        self.card_mut(id).zone = Zone::Battlefield;
        let indirect = |g: &Self, p: &PhasedOut| !p.direct && g.card(p.card).attached_to == Some(id);
        for c in self.phased.iter().filter(|p| indirect(self, p)).map(|p| p.card).collect::<Vec<_>>() {
            self.phase_in(c);
        }
        // what it is on can be about to phase in as well
        self.come_loose(id, &[Zone::Battlefield, Zone::PhasedOut]);
        self.phased_in_event(id);
    }

    /// Takes it off something that is in none of these zones any more.
    fn come_loose(&mut self, id: CardId, zones: &[Zone]) {
        if self.card(id).attached_to.is_some_and(|to| !zones.contains(&self.card(to).zone)) {
            self.card_mut(id).attached_to = None;
        }
    }

    /// CR 502.1: before anything untaps. Java: `Untap.doPhasing`.
    pub(crate) fn do_phasing(&mut self, p: PlayerId) {
        let mut back: Vec<_> =
            self.phased.iter().filter(|c| c.by == p && c.direct && !c.stays).map(|c| c.card).collect();
        back.retain(|id| !self.is_odd(Quirk::CantPhaseIn, Some(&self.snap(*id)), None));
        let phasing = |id: &CardId| self.card(*id).controller == p && self.has(*id, Kw::Phasing);
        let mut away: Vec<_> = self.battlefield.iter().copied().filter(phasing).collect();
        away.retain(|id| !self.is_odd(Quirk::CantPhaseOut, Some(&self.snap(*id)), None));
        for id in back {
            self.phase_in(id);
        }
        // Java: `Card.cantBeAttachedMsg`, with the next state check
        for id in self.battlefield.clone() {
            self.come_loose(id, &[Zone::Battlefield, Zone::Graveyard]);
        }
        let mut out = Vec::new();
        for id in &away {
            // what is attached to something that phases out goes with that
            if self.card(*id).attached_to.is_none_or(|to| !away.contains(&to)) {
                self.phase_out(*id, true);
                out.push(*id);
            }
        }
        self.all_phased_out_event(&out);
        self.refresh();
    }
}
