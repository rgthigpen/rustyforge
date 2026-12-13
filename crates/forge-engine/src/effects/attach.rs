//! Moving Auras and Equipment.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::decide::Question;
use crate::lower::{Aim, Lower, Lowered, Reader, zone};
use crate::replace::{self, Attempt};
use crate::rules::{CardRules, Defined, Filter, Kw, Op, Zone};
use crate::state::{CardId, Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;

/// Java: `AttachEffect`.
#[derive(Debug)]
struct Attach {
    what: What,
    to: Where,
    chooser: Defined,
    optional: bool,
    remember: bool,
}

#[derive(Debug)]
enum What {
    Defined(Defined),
    Choose(Zone, Filter),
}

#[derive(Debug)]
enum Where {
    Defined(Defined),
    /// Anything that matches and can have it, with `true` except what it is on now.
    Choose(Zone, Filter, bool),
    /// A player whom it can enchant.
    Player(Defined),
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::Attach {
        return Ok(None);
    }
    if r.peek("SP").is_some() {
        return Err("value Attach of a spell".to_owned());
    }
    let from = || zone(r.get("ChoiceZone").unwrap_or("Battlefield"));
    let choices = r.get("Choices").map(|f| l.filter(f)).transpose()?;
    let object = r.get("Object").map(|d| l.defined_with(d, aim.targets)).transpose()?;
    let place = |aim: &Aim<'_, '_>| match r.get("Defined") {
        Some(d) => {
            aim.mark();
            l.defined_with(d, aim.targets).map(Where::Defined)
        }
        None => aim.who("Self").map(Where::Defined),
    };
    let players = r.get("PlayerChoices").map(|d| l.defined(d)).transpose()?;
    if players.is_some() && (object.is_none() || choices.is_some()) {
        return Err(r.bad("PlayerChoices", "without an object"));
    }
    let (what, to) = match (object, choices) {
        (Some(d), None) if players.is_some() => {
            if aim.targets {
                aim.mark();
            }
            (What::Defined(d), Where::Player(players.unwrap_or(Defined::Players)))
        }
        (Some(d), Some(f)) => {
            if aim.targets {
                aim.mark();
            }
            (What::Defined(d), Where::Choose(from()?, f, r.get("Move").is_some()))
        }
        (Some(d), None) => (What::Defined(d), place(aim)?),
        (None, Some(f)) => (What::Choose(from()?, f), place(aim)?),
        (None, None) => (What::Defined(Defined::Source), place(aim)?),
    };
    Ok(Some(Op::Act(Arc::new(Attach {
        what,
        to,
        chooser: l.defined(r.get("Chooser").unwrap_or("You"))?,
        optional: r.get("Optional").is_some(),
        remember: r.get("RememberAttached").is_some(),
    }))))
}

impl Game {
    /// Whether something with these rules could be attached to a permanent.
    pub(crate) fn could_attach(&self, what: &CardRules, you: PlayerId, host: CardId) -> bool {
        let snap = self.snap(host);
        if let Some(enchant) = &what.enchant {
            let mut ctx = self.ctx(host);
            ctx.you = you;
            return self.matches(enchant, &snap, &ctx);
        }
        what.types.has_subtype("Equipment") && !what.is(CoreType::Creature) && snap.types().is(CoreType::Creature)
    }

    fn may_attach(&self, id: CardId, host: CardId) -> bool {
        let c = self.card(id);
        let zone = self.card(host).zone;
        let there = zone == Zone::Battlefield || c.rules.enchant.as_ref().is_some_and(|f| f.names_zone(zone));
        let creature = c.rules.is(CoreType::Creature) && !self.has(id, Kw::Reconfigure);
        if id == host || !there || creature {
            return false;
        }
        match &c.rules.enchant {
            Some(enchant) => self.matches(enchant, &self.snap(host), &self.ctx(id)),
            None => self.could_attach(&c.rules, c.controller, host),
        }
    }

    /// The same to a player, which no trigger asks for.
    fn attach_to_player(&mut self, id: CardId, p: PlayerId) {
        let c = self.card(id);
        if c.rules.is(CoreType::Creature) || c.marks.enchants == Some(p) || !self.can_enchant_player(id, p) {
            return;
        }
        if let Some(old) = c.attached_to {
            self.unattached_event(id, self.snap(old));
        }
        let time = self.tick();
        let card = self.card_mut(id);
        (card.attached_to, card.marks.enchants, card.timestamp) = (None, Some(p), time);
        self.refresh();
    }

    /// Attaches a permanent if that is possible. Java: `Card.attachToEntity`.
    pub(crate) fn attach(&mut self, id: CardId, host: CardId, you: PlayerId) {
        if self.may_attach(id, host) && self.card(id).attached_to != Some(host) {
            self.set_host(id, host);
            self.reconfigured(id, you);
        }
    }
}

impl Act for Attach {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj.id;
        let Some(&p) = g.defined_players(&self.chooser, ctx, steps).first() else { return Ok(()) };
        // something that chooses what it is attached to as it enters
        if let (What::Defined(Defined::Source | Defined::Replaced), Where::Choose(from, f, _)) = (&self.what, &self.to)
            && let Some(Attempt { what: replace::What::Move { to: Zone::Battlefield, .. }, affected, .. }) =
                ctx.attempt.as_deref()
            && let Target::Card(entering) = *affected
        {
            let open =
                g.find(*from, f, ctx).into_iter().filter(|h| g.can_attach_for(ctx.you, entering.id, None, *h, false));
            let open: Vec<_> = open.map(|id| Target::Card(g.obj(id))).collect();
            let chosen = g.choose_objects(io, p, source, &open, (1, 1))?;
            if let Some(Attempt { what: replace::What::Move { how, .. }, .. }) = ctx.attempt.as_deref_mut()
                && let Some(Target::Card(host)) = chosen.first()
            {
                how.hosts.push((entering.id, host.id));
            }
            return Ok(());
        }
        let found = |g: &Game, from: Zone, f: &Filter| -> Vec<Target> {
            g.find(from, f, ctx).into_iter().map(|id| Target::Card(g.obj(id))).collect()
        };
        let mut what = match &self.what {
            What::Defined(d) => g.defined_cards(d, ctx, steps),
            What::Choose(from, f) => {
                let open = found(g, *from, f);
                let chosen = g.choose_objects(io, p, source, &open, (1, 1))?;
                chosen.into_iter().filter_map(|t| if let Target::Card(o) = t { Some(o) } else { None }).collect()
            }
        };
        what.retain(|o| g.on_battlefield(*o));
        if what.is_empty() {
            return Ok(());
        }
        let open = match &self.to {
            Where::Defined(d) => g.defined(d, ctx, steps),
            Where::Choose(from, f, moving) => {
                let mut open = found(g, *from, f);
                open.retain(|t| {
                    let Target::Card(host) = t else { return false };
                    what.iter()
                        .all(|o| g.may_attach(o.id, host.id) && !(*moving && g.card(o.id).attached_to == Some(host.id)))
                });
                open
            }
            Where::Player(whom) => {
                let players = g.defined_players(whom, ctx, steps).into_iter();
                let free = |p: &PlayerId| what.iter().all(|o| g.can_enchant_player(o.id, *p));
                players.filter(free).map(Target::Player).collect()
            }
        };
        let chosen = g.choose_objects(io, p, source, &open, (1, 1))?;
        let Some(&to) = chosen.first() else { return Ok(()) };
        for o in what {
            if self.optional && !g.ask_yes(io, p, Question::May("Attach it".to_owned()), Some(source))? {
                continue;
            }
            let there = match to {
                Target::Card(host) if g.is_current(host) => {
                    g.attach(o.id, host.id, ctx.you);
                    g.card(o.id).attached_to == Some(host.id)
                }
                Target::Player(host) => {
                    g.attach_to_player(o.id, host);
                    g.card(o.id).marks.enchants == Some(host)
                }
                _ => false,
            };
            if self.remember && there {
                g.remember(ctx, [Target::Card(o)]);
            }
        }
        Ok(())
    }
}
