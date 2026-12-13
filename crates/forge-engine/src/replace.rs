//! Replacement effects. Java: `replacement/ReplacementHandler` and the classes next to it.
//!
//! Before something happens it is an [`Attempt`]. Every replacement effect that applies to it gets
//! one chance to change it, or to do something else instead ([`Game::replace`]).

use std::sync::Arc;

use forge_cards::ability::Replacement as Script;
use forge_cards::{ApiType, CoreType, ReplacementType};

use crate::decide::{Choice, Question};
use crate::effects::Io;
use crate::events::Arrival;
use crate::lower::{Lower, Lowered, Reader, any_zones};
use crate::rules::{Condition, Defined, Effect, Filter, Prop, Zone};
use crate::state::{CardId, Ctx, Game, PlayerId, Snap, Target};
use crate::turn::Stop;

/// In the order they are applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// Nothing happens at all, and nobody is asked.
    CantHappen,
    Control,
    Copy,
    Transform,
    Other,
}

impl Layer {
    pub const ALL: [Self; 5] = [Self::CantHappen, Self::Control, Self::Copy, Self::Transform, Self::Other];
}

/// What a replacement effect applies to. Everything left out does not matter to it.
#[derive(Clone, Debug, PartialEq)]
pub enum Occasion {
    Moved {
        card: Option<Filter>,
        /// The card as it last was, instead of as what it becomes.
        was: Option<Filter>,
        from: Option<Vec<Zone>>,
        to: Option<Vec<Zone>>,
        not_to: Option<Vec<Zone>>,
        fizzled: Option<bool>,
        discarded: Option<bool>,
    },
    /// `shield` is for regeneration.
    Destroyed {
        card: Option<Filter>,
        shield: bool,
    },
    /// `own_step` also asks whose untap step it is, from the point of view of who controls the card.
    Untapped {
        card: Option<Filter>,
        own_step: Option<Filter>,
    },
    Countered {
        card: Option<Filter>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It still happens, but not necessarily in the same way.
    Updated,
    Replaced,
    Prevented,
    Skipped,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Replacement {
    pub on: Occasion,
    pub layer: Layer,
    /// Where the card has to be. `None` is anywhere.
    pub zones: Option<Vec<Zone>>,
    pub conditions: Vec<Condition>,
    /// Who may decide not to apply it.
    pub optional: Option<Defined>,
    pub effect: Option<Arc<Effect>>,
    /// What becomes of the event, unless the effect says so itself.
    pub outcome: Outcome,
    pub text: String,
}

impl Replacement {
    /// How a card itself enters the battlefield.
    pub fn entering(card: Filter, effect: Arc<Effect>, conditions: Vec<Condition>, text: String) -> Self {
        Self {
            on: Occasion::Moved {
                card: Some(card),
                was: None,
                from: None,
                to: Some(vec![Zone::Battlefield]),
                not_to: None,
                fizzled: None,
                discarded: None,
            },
            layer: Layer::Other,
            zones: None,
            conditions,
            optional: None,
            effect: Some(effect),
            outcome: Outcome::Updated,
            text,
        }
    }

    fn only_for_itself(&self) -> bool {
        let Occasion::Moved { card: Some(f), .. } = &self.on else { return false };
        f.0.first().is_some_and(|a| a.props.first().is_some_and(|p| p.1 == Prop::SelfCard))
    }
}

/// What is about to happen.
#[derive(Clone, Debug)]
pub enum What {
    Move {
        /// The card as it is or last was.
        was: Arc<Snap>,
        from: Zone,
        to: Zone,
        how: Arrival,
    },
    Destroy {
        regenerate: bool,
    },
    /// In whose untap step, if it is one.
    Untap(Option<PlayerId>),
    Counter,
}

/// An event that has not happened yet.
#[derive(Clone, Debug)]
pub struct Attempt {
    pub what: What,
    pub affected: Target,
    /// The affected card, as what it would be.
    pub card: Option<Arc<Snap>>,
    /// Set by effects that decide it themselves.
    pub outcome: Option<Outcome>,
}

/// A replacement effect and the card it is on.
type Replacer = (Arc<Snap>, Arc<Replacement>);

impl Game {
    /// Lets replacement effects change what is about to happen. `None` if none did.
    pub(crate) fn replace(&mut self, io: Io<'_, '_>, event: &mut Attempt) -> Result<Option<Outcome>, Stop> {
        // most events have nothing to do with any
        if !self.cards.iter().any(|c| c.rules.replacements.iter().any(|r| r.on.is_about(&event.what))) {
            return Ok(None);
        }
        for layer in Layer::ALL {
            let outcome = self.replace_in(io, event, layer)?;
            if outcome.is_some() {
                return Ok(outcome);
            }
        }
        Ok(None)
    }

    /// Whether something says that this can't happen.
    pub(crate) fn cant_happen(&self, event: &Attempt) -> bool {
        !self.replacers(event, Layer::CantHappen).is_empty()
    }

    fn replace_in(&mut self, io: Io<'_, '_>, event: &mut Attempt, layer: Layer) -> Result<Option<Outcome>, Stop> {
        let mut possible = self.replacers(event, layer);
        if possible.is_empty() {
            return Ok(None);
        }
        let decider = self.decider(event);
        let chosen = if layer == Layer::CantHappen {
            0
        } else {
            let choices = possible.iter().map(|(host, r)| Choice::Replacement {
                source: host.obj.id,
                text: r.text.replace("CARDNAME", &host.rules.name),
            });
            let picked = self.ask(io, decider, Question::Replacement, None, choices.collect(), 1, 1)?;
            picked.first().copied().unwrap_or(0)
        };
        let (host, r) = possible.remove(chosen);
        self.applying.push((host.obj.id, Arc::clone(&r)));
        let mut outcome = self.apply(io, event, &host, &r, decider)?;
        if outcome.is_none() && !possible.is_empty() {
            outcome = self.replace(io, event)?;
        } else if outcome == Some(Outcome::Updated) {
            // others can still change what it has become
            let mut updated = Attempt { outcome: None, ..event.clone() };
            match self.replace(io, &mut updated)? {
                None | Some(Outcome::Updated) => *event = updated,
                other => outcome = other,
            }
        }
        self.applying.retain(|(id, a)| !(*id == host.obj.id && Arc::ptr_eq(a, &r)));
        Ok(outcome)
    }

    /// The affected player, or who controls the affected card.
    fn decider(&self, event: &Attempt) -> PlayerId {
        match (event.affected, &event.card) {
            (Target::Player(p), _) => p,
            (Target::Card(_), Some(card)) => card.controller,
            (Target::Card(o), None) => self.card(o.id).controller,
        }
    }

    fn replacers(&self, event: &Attempt, layer: Layer) -> Vec<Replacer> {
        let mut out = Vec::new();
        let wanted = |r: &Replacement| r.layer == layer && r.on.is_about(&event.what);
        let mut look = |host: &dyn Fn() -> Arc<Snap>, list: &[Arc<Replacement>], zone: Zone| {
            for r in list.iter().filter(|r| wanted(r)) {
                let applying =
                    |host: &Snap| self.applying.iter().any(|(id, a)| *id == host.obj.id && Arc::ptr_eq(a, r));
                if r.zones.as_ref().is_some_and(|z| !z.contains(&zone)) {
                    continue;
                }
                let host = host();
                if applying(&host) {
                    continue;
                }
                let ctx = self.replacing(&host, event);
                if self.applies(r, event, &ctx) && self.all_hold(&r.conditions, &ctx) {
                    out.push((host, Arc::clone(r)));
                }
            }
        };
        // a move is judged by the battlefield before everything that moves together with it did
        let batch = self.open_batch.as_ref().filter(|_| matches!(event.what, What::Move { .. }));
        for (i, c) in self.cards.iter().enumerate() {
            if c.rules.replacements.is_empty() && batch.is_none_or(|b| b.field.is_empty()) {
                continue;
            }
            let id = CardId(i as u32);
            if let Some(batch) = batch {
                if let Some(then) = batch.field.iter().find(|s| s.obj.id == id) {
                    look(&|| Arc::clone(then), &then.rules.replacements, Zone::Battlefield);
                    continue;
                }
                if c.zone == Zone::Battlefield && !batch.there.contains(&self.obj(id)) {
                    continue;
                }
            }
            let entering = matches!(event.what, What::Move { to: Zone::Battlefield, .. });
            if entering && event.affected == Target::Card(self.obj(id)) {
                look(&|| self.snap(id), &c.rules.replacements, Zone::Battlefield);
            } else if c.zone != Zone::Nowhere {
                look(&|| self.snap(id), &c.rules.replacements, c.zone);
            }
        }
        out
    }

    /// The context of a replacement effect, which is also that of the filters and amounts in it.
    fn replacing(&self, host: &Arc<Snap>, event: &Attempt) -> Ctx {
        // something that enters already belongs to whoever will control it
        let itself = event.card.as_ref().filter(|c| c.obj == host.obj);
        let mut ctx = self.ctx_of(Arc::clone(host));
        ctx.you = itself.map_or(host.controller, |c| c.controller);
        ctx.attempt = Some(Box::new(event.clone()));
        ctx
    }

    fn applies(&self, r: &Replacement, event: &Attempt, ctx: &Ctx) -> bool {
        let card = |f: &Option<Filter>| match (f, &event.card) {
            (None, _) => true,
            (Some(f), Some(card)) => self.matches(f, card, ctx),
            (Some(_), None) => false,
        };
        let has = |zones: &Option<Vec<Zone>>, z: &Zone| zones.as_ref().is_none_or(|l| l.contains(z));
        match (&r.on, &event.what) {
            (
                Occasion::Moved { card: f, was: w, from, to, not_to, fizzled, discarded },
                What::Move { was, from: here, to: there, how },
            ) => {
                // nothing that affects others applies while its own card enters
                let itself = event.affected == Target::Card(ctx.source.obj);
                has(from, here)
                    && has(to, there)
                    && not_to.as_ref().is_none_or(|l| !l.contains(there))
                    && card(f)
                    && w.as_ref().is_none_or(|f| self.matches(f, was, ctx))
                    && fizzled.is_none_or(|f| how.fizzled == Some(f))
                    && discarded.is_none_or(|d| how.discarded == d)
                    && (*there != Zone::Battlefield || r.only_for_itself() || !itself)
            }
            (Occasion::Destroyed { card: f, shield }, What::Destroy { regenerate }) => {
                let can_shield =
                    |c: &Arc<Snap>| *regenerate && !(c.rules.is(CoreType::Creature) && c.now.toughness <= 0);
                card(f) && (!shield || event.card.as_ref().is_some_and(can_shield))
            }
            (Occasion::Untapped { card: f, own_step }, What::Untap(step)) => {
                let theirs = |f: &Filter| {
                    let Some(card) = &event.card else { return false };
                    step.is_some_and(|p| self.player_matches(f, p, &Ctx { you: card.controller, ..ctx.clone() }))
                };
                card(f) && own_step.as_ref().is_none_or(theirs)
            }
            (Occasion::Countered { card: f }, What::Counter) => card(f),
            _ => false,
        }
    }

    /// Java: `executeReplacement`.
    fn apply(
        &mut self,
        io: Io<'_, '_>,
        event: &mut Attempt,
        host: &Arc<Snap>,
        r: &Arc<Replacement>,
        decider: PlayerId,
    ) -> Result<Option<Outcome>, Stop> {
        let ctx = self.replacing(host, event);
        if let Some(who) = &r.optional {
            let who = match who {
                Defined::You => ctx.you,
                _ => decider,
            };
            let question = Question::May(r.text.replace("CARDNAME", &host.rules.name));
            if !self.ask_yes(io, who, question, Some(host.obj.id))? {
                return Ok(None);
            }
        }
        self.say(|_| format!("{}: {}", host.rules.name, r.text));
        let Some(effect) = &r.effect else { return Ok(Some(r.outcome)) };
        let ctx = self.run_now(io, effect, ctx)?;
        if let Some(after) = ctx.attempt {
            *event = *after;
        }
        Ok(Some(event.outcome.unwrap_or(r.outcome)))
    }
}

impl Occasion {
    /// Whether this kind of event could be replaced. Only there to rule out most of them quickly.
    fn is_about(&self, what: &What) -> bool {
        matches!(
            (self, what),
            (Self::Moved { .. }, What::Move { .. })
                | (Self::Destroyed { .. }, What::Destroy { .. })
                | (Self::Untapped { .. }, What::Untap(_))
                | (Self::Countered { .. }, What::Counter)
        )
    }
}

impl Lower<'_> {
    /// An `R:` line, or an SVar like it.
    pub(crate) fn replacement(self, script: &Script) -> Lowered<Replacement> {
        use ReplacementType as T;
        let replaces_self =
            script.params.get("ValidCard").is_some_and(|f| !f.contains(',') && f.starts_with("Card.Self"));
        let cx = Self { replacing: Some(script.event), replaces_self, trigger: None, ..self };
        let r = Reader::new(script.event.name(), &script.params);
        r.get("Event");
        let filter = |key: &str| r.get(key).map(|f| cx.filter(f)).transpose();
        let zones = |key: &str| r.get(key).map(any_zones).transpose();
        let only = |key: &str| r.get(key).map(|v| v.eq_ignore_ascii_case("True"));
        let (mut on, mut layer) = (None, Layer::Other);
        match script.event {
            T::Moved => {
                on = Some(Occasion::Moved {
                    card: filter("ValidCard")?,
                    was: filter("ValidLKI")?,
                    from: zones("Origin")?,
                    to: zones("Destination")?,
                    not_to: zones("ExcludeDestination")?,
                    fizzled: only("Fizzle"),
                    discarded: only("Discard"),
                });
            }
            T::Destroy => {
                on = Some(Occasion::Destroyed { card: filter("ValidCard")?, shield: r.flag("Regeneration")? })
            }
            T::Untap => {
                on = Some(Occasion::Untapped {
                    card: filter("ValidCard")?,
                    own_step: filter("ValidStepTurnToController")?,
                });
            }
            T::Counter => {
                let spells = r.get("ValidSA").is_none_or(|v| v == "Spell");
                if !spells {
                    return Err("param Counter ValidSA".to_owned());
                }
                on = Some(Occasion::Countered { card: filter("ValidCard")? });
            }
            _ => {}
        }
        let Some(on) = on else { return Err(format!("replacement {}", script.event)) };
        if let Some(name) = r.get("Layer") {
            layer = match name {
                "CantHappen" => Layer::CantHappen,
                "Control" => Layer::Control,
                "Copy" => Layer::Copy,
                "Transform" => Layer::Transform,
                "Other" => Layer::Other,
                _ => return Err(r.bad("Layer", name)),
            };
        }
        let effect = r.get("ReplaceWith").map(|name| cx.sub(name)).transpose()?;
        if matches!(script.event, T::Untap | T::Counter) && (effect.is_some() || layer != Layer::CantHappen) {
            return Err(format!("replacement {} with an effect", script.event));
        }
        if effect.as_ref().is_some_and(|e| e.chain().any(|e| e.target.is_some())) {
            return Err(format!("replacement {} with targets", script.event));
        }
        let optional = match (r.flag("Optional")?, r.get("OptionalDecider")) {
            (false, None) => None,
            (true, None) => Some(Defined::Players),
            (true, Some("You")) => Some(Defined::You),
            (_, d) => return Err(format!("value {} OptionalDecider$ {}", script.event, d.unwrap_or_default())),
        };
        let first = r.get("ReplaceWith").and_then(|name| self.api_of(name));
        let outcome = match r.get("ReplacementResult") {
            Some("Updated") => Outcome::Updated,
            Some("Replaced") => Outcome::Replaced,
            Some(v) => return Err(r.bad("ReplacementResult", v)),
            None if r.flag("Prevent")? => Outcome::Prevented,
            None if matches!(first, Some(ApiType::ReplaceEffect | ApiType::ReplaceToken)) => Outcome::Updated,
            None => Outcome::Replaced,
        };
        let replacement = Replacement {
            on,
            layer,
            zones: zones("ActiveZones")?,
            conditions: cx.conditions(&r, "")?,
            optional,
            effect,
            outcome,
            text: r.get("Description").unwrap_or_default().to_owned(),
        };
        r.finish()?;
        Ok(replacement)
    }
}
