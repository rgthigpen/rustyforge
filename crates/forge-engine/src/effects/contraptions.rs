//! Contraptions: cards of a deck of their own that are assembled onto one of three sprockets, and cranked
//! when the CRANK! counter gets there.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType, TriggerType};

use super::{Act, Io};
use crate::decide::{Choice, Question, Wanted};
use crate::events::Arrival;
use crate::layers::What;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::replace::{self, Attempt};
use crate::rules::{Amount, Defined, Op, Zone};
use crate::state::{CardId, Ctx, Game, PlayerId, Snap, Step, Target};
use crate::turn::Stop;

/// Java: `AssembleContraptionEffect`.
#[derive(Debug)]
struct Assemble {
    /// A player, or a permanent that does it for its controller.
    who: Option<Defined>,
    amount: Amount,
    /// These instead of the top of the deck, and whether they have to change sprockets.
    these: Option<(Defined, bool)>,
    remember: bool,
}

/// What a check of a Contraption comes to.
pub(crate) enum Sprocket {
    None,
    New,
}

/// Java: `AdvanceCrankEffect`.
#[derive(Debug)]
struct Advance(Defined);

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let op: Arc<dyn Act> = match api {
        ApiType::AssembleContraption => {
            let these = r.get("DefinedContraption").map(|d| l.defined_with(d, aim.targets)).transpose()?;
            aim.mark();
            Arc::new(Assemble {
                who: r.get("DefinedAssembler").map(|d| l.defined(d)).transpose()?,
                amount: l.amount(r.get("Amount").unwrap_or("1"))?,
                these: these.map(|d| (d, r.get("Reassemble").is_some())),
                remember: r.get("Remember").is_some(),
            })
        }
        ApiType::AdvanceCrank => Arc::new(Advance(aim.who("You")?)),
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Assemble {
    /// Who gets the Contraptions, and the creature that does it for them.
    fn assemblers(&self, g: &Game, ctx: &Ctx, steps: &[Step]) -> Vec<(PlayerId, Option<Arc<Snap>>)> {
        let itself = ctx.source.rules.is(CoreType::Creature).then_some(&Defined::Source);
        let who = self.who.as_ref().or(itself).unwrap_or(&Defined::You);
        let cards: Vec<_> = g.defined_cards(who, ctx, steps).into_iter().filter_map(|o| g.known(o)).collect();
        if cards.is_empty() {
            return g.defined_players(who, ctx, steps).into_iter().map(|p| (p, None)).collect();
        }
        cards.into_iter().map(|s| (s.controller, Some(s))).collect()
    }
}

impl Act for Assemble {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let assemblers = self.assemblers(g, ctx, steps);
        let opened = g.open_batch(&[]);
        if let Some((these, other)) = &self.these {
            for o in g.defined_cards(these, ctx, steps) {
                let Some((p, _)) = assemblers.first() else { break };
                if !g.on_battlefield(o) {
                    continue;
                }
                let time = g.tick();
                g.alter_at(time, vec![o], vec![What::Control(*p)], Vec::new());
                g.refresh();
                // none if it has just changed sides, so that it can go to the same one again
                let now = g.card(o.id).marks.sprocket;
                if self.remember {
                    g.remember(ctx, [Target::Card(o)]);
                }
                let sprockets = (1..=3).filter(|n| !other || *n != now).collect();
                g.choose_sprocket(io, o.id, sprockets)?;
            }
        } else {
            let n = g.amount(&self.amount, ctx, steps);
            for (p, by) in assemblers {
                for _ in 0..n {
                    if g.replace(io, &mut Attempt::about_player(p, replace::What::Assemble(by.clone())))?.is_some() {
                        continue;
                    }
                    let Some(id) = g.player(p).contraption_deck.first().copied() else { break };
                    g.note(Kind::Other, |s| s.player(p).verb("assembles").t(" ").real(id));
                    let there = g.arrive(io, &[id], Zone::Battlefield, Arrival::default())?;
                    g.choose_sprocket(io, id, vec![1, 2, 3])?;
                    if self.remember {
                        g.remember(ctx, there.into_iter().map(Target::Card));
                    }
                }
            }
        }
        g.close_batch(opened);
        Ok(())
    }
}

impl Act for Advance {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.0, ctx, steps) {
            g.advance_crank(io, p)?;
        }
        Ok(())
    }
}

impl Game {
    fn choose_sprocket(&mut self, io: Io<'_, '_>, id: CardId, sprockets: Vec<i32>) -> Result<(), Stop> {
        if self.card(id).zone == Zone::Battlefield {
            let n = self.choose_number(io, self.card(id).controller, id, sprockets)?;
            self.card_mut(id).marks.sprocket = n;
            self.note(Kind::Other, |s| s.card(id).verb("is").text(format!(" on sprocket {n}")));
        }
        Ok(())
    }

    fn is_contraption(&self, id: CardId) -> bool {
        self.card(id).rules.types.has_subtype("Contraption")
    }

    fn contraptions(&self, p: PlayerId) -> Vec<CardId> {
        let own = |id: &CardId| self.card(*id).controller == p && self.is_contraption(*id);
        self.battlefield.iter().copied().filter(own).collect()
    }

    /// In the upkeep of somebody who controls a Contraption. Java: `PhaseHandler.onPhaseBegin`.
    pub(crate) fn crank_in_upkeep(&mut self, io: Io<'_, '_>, p: PlayerId) -> Result<(), Stop> {
        if self.contraptions(p).is_empty() { Ok(()) } else { self.advance_crank(io, p) }
    }

    /// Java: `Player.advanceCrankCounter`.
    fn advance_crank(&mut self, io: Io<'_, '_>, p: PlayerId) -> Result<(), Stop> {
        let counter = self.player(p).crank % 3 + 1;
        self.player_mut(p).crank = counter;
        let all = self.contraptions(p);
        if !all.is_empty() {
            self.show_sprockets(p);
        }
        let here: Vec<_> = all.into_iter().filter(|id| self.card(*id).marks.sprocket == counter).collect();
        if here.is_empty() {
            return Ok(());
        }
        let (most, choices) = (here.len(), here.into_iter().map(Choice::Card).collect());
        for id in self.ask_cards(io, p, Question::Choose(Wanted::Objects), None, choices, 0, most)? {
            self.note(Kind::Other, |s| s.player(p).verb("cranks").t(" ").card(id));
            self.about_card_and_player(TriggerType::CrankContraption, p, id);
        }
        Ok(())
    }

    /// One on no sprocket has to go, and one that has changed sides needs a new one. What was done, if
    /// anything. Java: `GameAction.stateBasedAction_Contraption`.
    pub(crate) fn check_sprocket(&mut self, io: Io<'_, '_>, id: CardId) -> Result<Option<Sprocket>, Stop> {
        match self.card(id).marks.sprocket {
            _ if !self.is_contraption(id) => Ok(None),
            0 => Ok(Some(Sprocket::None)),
            1..=3 => Ok(None),
            _ => self.choose_sprocket(io, id, vec![1, 2, 3]).map(|()| Some(Sprocket::New)),
        }
    }
}
