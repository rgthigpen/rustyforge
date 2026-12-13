//! Putting cards onto the battlefield face down. Java: `ManifestEffect` and `ManifestDreadEffect`.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::events::Arrival;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Defined, Face, Filter, Op, Zone};
use crate::state::{CardId, Ctx, Game, Obj, PlayerId, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
enum From {
    Top,
    /// The better of two cards from the top; the other goes to the graveyard.
    Dread,
    These(Defined),
    Chosen(Zone, Option<Filter>),
}

#[derive(Debug)]
struct Manifest {
    from: From,
    who: Defined,
    amount: Amount,
    remember: bool,
    /// With ward {2}. Java: `CloakEffect`.
    cloak: bool,
    tapped: bool,
    shuffle: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let from = match api {
        ApiType::ManifestDread => From::Dread,
        ApiType::Manifest | ApiType::Cloak => match (r.get("Choices"), r.get("ChoiceZone"), r.get("Defined")) {
            (None, None, None | Some("TopOfLibrary")) => From::Top,
            (None, None, Some(d)) => From::These(l.defined(d)?),
            (filter, zone, None) => {
                From::Chosen(zone.map_or(Ok(Zone::Hand), crate::lower::zone)?, filter.map(|f| l.filter(f)).transpose()?)
            }
            _ => return Err("param Manifest Defined with Choices".to_owned()),
        },
        _ => return Ok(None),
    };
    let who = match r.get("DefinedPlayer") {
        Some(d) if !aim.targets => l.defined(d)?,
        Some(_) => return Err("param Manifest DefinedPlayer with targets".to_owned()),
        None if aim.targets => {
            aim.mark();
            Defined::Targets
        }
        None => Defined::You,
    };
    let amount = l.amount(r.get("Amount").unwrap_or("1"))?;
    let cloak = api == ApiType::Cloak;
    let remember = r.flag(if cloak { "RememberCloaked" } else { "RememberManifested" })?;
    let (tapped, shuffle) = (r.flag("Tapped")?, r.flag("Shuffle")?);
    Ok(Some(Op::Act(Arc::new(Manifest { from, who, amount, remember, cloak, tapped, shuffle }))))
}

impl Act for Manifest {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.amount, ctx, steps).max(0) as usize;
        let source = Some(ctx.source.obj.id);
        for p in g.defined_players(&self.who, ctx, steps) {
            let mut made = Vec::new();
            match &self.from {
                From::Top => {
                    let top: Vec<_> = g.player(p).library.iter().take(n).copied().collect();
                    for id in top {
                        made.extend(g.manifest(io, self, &[id], p)?);
                    }
                }
                From::Dread => {
                    for _ in 0..n {
                        let mut top: Vec<_> = g.player(p).library.iter().take(2).copied().collect();
                        let choices = top.iter().copied().map(Choice::Card).collect();
                        let question = Question::Find("a card to manifest".to_owned());
                        let Some(&id) = g.ask_cards(io, p, question, source, choices, 1, 1)?.first() else { continue };
                        made.extend(g.manifest(io, self, &[id], p)?);
                        top.retain(|c| *c != id);
                        g.move_cards(io, &top, Zone::Graveyard)?;
                    }
                }
                From::These(d) => {
                    let mut cards: Vec<_> = g.defined_cards(d, ctx, steps).into_iter().map(|o| o.id).collect();
                    if self.shuffle {
                        cards = g.in_random_order(io, p, cards);
                    }
                    if cards.iter().all(|id| g.card(*id).zone == Zone::Library) {
                        for id in cards {
                            made.extend(g.manifest(io, self, &[id], p)?);
                        }
                    } else {
                        made.extend(g.manifest(io, self, &cards, p)?);
                    }
                }
                From::Chosen(zone, filter) => {
                    let mut cards = g.zone_list(p, *zone).cloned().unwrap_or_default();
                    cards.retain(|id| filter.as_ref().is_none_or(|f| g.matches(f, &g.snap(*id), ctx)));
                    let n = n.min(cards.len());
                    let choices = cards.into_iter().map(Choice::Card).collect();
                    let question = Question::Find("cards to manifest".to_owned());
                    let cards = g.ask_cards(io, p, question, source, choices, n, n)?;
                    made.extend(g.manifest(io, self, &cards, p)?);
                }
            }
            if self.remember {
                g.remember(ctx, made.into_iter().map(Target::Card));
            }
        }
        Ok(())
    }
}

impl Game {
    fn manifest(&mut self, io: Io<'_, '_>, how: &Manifest, ids: &[CardId], p: PlayerId) -> Result<Vec<Obj>, Stop> {
        let face = if how.cloak { Face::Cloaked } else { Face::FaceDown };
        let how = Arrival { face: Some(face), tapped: how.tapped, controller: Some(p), ..Arrival::default() };
        let moved = self.move_cards_with(io, ids, Zone::Battlefield, &how)?;
        for o in &moved {
            self.card_mut(o.id).manifested = true;
        }
        Ok(moved)
    }
}
