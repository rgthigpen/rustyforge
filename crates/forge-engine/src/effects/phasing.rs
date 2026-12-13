//! Permanents that phase out and in again.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::lasting::Until;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Filter, Kw, Op, Zone};
use crate::state::{CardId, Ctx, Game, Obj, PhasedOut, PlayerId, Step, Target};
use crate::turn::Stop;

/// Java: `PhasesEffect`.
#[derive(Debug)]
struct Phases {
    what: What,
    remember: bool,
    /// What is phased out phases in instead.
    in_or_out: bool,
    stays: bool,
    /// How it phases in, if that changes it.
    tapped: Option<bool>,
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
    let tapped = match (r.get("Tapped"), r.get("Untapped")) {
        (Some(_), _) => Some(true),
        (None, Some(_)) => Some(false),
        (None, None) => None,
    };
    Ok(Some(Op::Act(Arc::new(Phases {
        what,
        remember: r.flag("RememberAffected")?,
        in_or_out: r.get("PhaseInOrOut").is_some(),
        stays: r.get("WontPhaseInNormal").is_some(),
        tapped,
    }))))
}

impl Act for Phases {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let cards: Vec<Obj> = match &self.what {
            What::These(d) => g.defined_cards(d, ctx, steps),
            What::All(whose, f) => {
                let mut found = g.find_of(Zone::Battlefield, whose, f, ctx, steps);
                if self.in_or_out {
                    let gone = g.phased.iter().map(|p| p.card).filter(|id| g.matches(f, &g.snap(*id), ctx));
                    found.extend(gone);
                }
                found.into_iter().map(|id| g.obj(id)).collect()
            }
        };
        // what can be moved is settled before anything does
        let here = |g: &Game, o: &Obj| {
            let back = self.in_or_out && g.phased.iter().any(|p| p.card == o.id) && !g.cant_phase_in(o.id);
            g.is_current(*o) && (g.on_battlefield(*o) || back)
        };
        for o in cards.into_iter().filter(|o| here(g, o)).collect::<Vec<_>>() {
            if g.on_battlefield(o) {
                g.phase_out(o.id, true);
                if let Some(gone) = g.phased.iter_mut().find(|p| p.card == o.id) {
                    gone.stays = self.stays;
                }
                if self.remember {
                    g.remember(ctx, [Target::Card(o)]);
                }
            } else {
                g.phase_in(o.id);
                // nothing triggers because of that
                if let Some(tapped) = self.tapped {
                    g.card_mut(o.id).tapped = tapped;
                }
            }
        }
        if self.in_or_out {
            g.refresh();
        }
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
        let after = self.battlefield[at + 1..].to_vec();
        self.battlefield.remove(at);
        self.say(|g| format!("{} phases out", g.name(id)));
        // links like this one break. Java: `Card.switchPhaseState`
        if let Some(partner) = self.card_mut(id).marks.paired.take() {
            self.card_mut(partner.id).marks.paired = None;
        }
        let card = self.card_mut(id);
        card.zone = Zone::PhasedOut;
        let by = card.controller;
        let o = self.obj(id);
        // it stops attacking and blocking at once, and what it blocked stays blocked. Java:
        // `Card.switchPhaseState` calls `Combat.removeFromCombat`
        if let Some(combat) = &mut self.combat {
            combat.withdraw(o);
        }
        self.end(|u| *u == Until::PhasesOut(o));
        self.phased.push(PhasedOut { card: id, by, direct, stays: false, after });
        let attached = |g: &Self, c: &CardId| g.card(*c).attached_to == Some(id);
        for c in self.battlefield.iter().copied().filter(|c| attached(self, c)).collect::<Vec<_>>() {
            self.phase_out(c, false);
        }
    }

    /// Brings a permanent back where it was among the others, with what left together with it.
    fn phase_in(&mut self, id: CardId) {
        let Some(i) = self.phased.iter().position(|p| p.card == id) else { return };
        let was = self.phased.remove(i);
        let at = self.battlefield.iter().position(|c| was.after.contains(c)).unwrap_or(self.battlefield.len());
        self.battlefield.insert(at, id);
        self.say(|g| format!("{} phases in", g.name(id)));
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
        let back: Vec<_> = self.phased.iter().filter(|c| c.by == p && c.direct && !c.stays).map(|c| c.card).collect();
        let phasing = |id: &CardId| self.card(*id).controller == p && self.has(*id, Kw::Phasing);
        let away: Vec<_> = self.battlefield.iter().copied().filter(phasing).collect();
        for id in back.into_iter().filter(|id| !self.cant_phase_in(*id)).collect::<Vec<_>>() {
            self.phase_in(id);
        }
        // Java: `Card.cantBeAttachedMsg`, with the next state check
        for id in self.battlefield.clone() {
            self.come_loose(id, &[Zone::Battlefield, Zone::Graveyard]);
        }
        for id in &away {
            // what is attached to something that phases out goes with that
            if self.card(*id).attached_to.is_none_or(|to| !away.contains(&to)) {
                self.phase_out(*id, true);
            }
        }
        self.refresh();
    }
}
