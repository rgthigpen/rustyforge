//! Showing cards, putting the top of a library in another order and shuffling it.
//!
//! Everyone who plays here can see everything, so showing a card only matters if something is
//! remembered or chosen.

use std::sync::Arc;

use rf_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::events::Arrival;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader, zone};
use crate::rules::{Amount, Defined, Filter, Op, Zone};
use crate::state::{CardId, Ctx, Game, Step, Target};
use crate::turn::Stop;

/// Java: `PeekAndRevealEffect`.
#[derive(Debug)]
struct Peek {
    who: Defined,
    amount: Amount,
    from: Zone,
    filter: Filter,
    reveals: bool,
    optional: bool,
    remember_revealed: bool,
    remember_peeked: bool,
    imprint_revealed: bool,
}

/// Which cards of a hand are revealed.
#[derive(Debug)]
enum Which {
    Random,
    Defined(Defined),
    All(Filter),
    Chosen,
}

/// Java: `RevealEffect`.
#[derive(Debug)]
struct Reveal {
    /// Whoever does this from the opening hand begins. Java: `GameAction.runOpeningHandActions`.
    starts: bool,
    who: Defined,
    which: Which,
    filter: Option<Filter>,
    amount: Amount,
    any_number: bool,
    optional: bool,
    remember: bool,
}

/// Java: `RevealHandEffect`.
#[derive(Debug)]
struct RevealHand {
    who: Defined,
    kind: Option<CoreType>,
    optional: bool,
    remember: bool,
    imprint: bool,
    remember_player: bool,
    /// Only the player who does this looks at it.
    look: bool,
}

/// Java: `RearrangeTopOfLibraryEffect`.
#[derive(Debug)]
struct Rearrange {
    who: Defined,
    by: Option<Defined>,
    amount: Amount,
    may_shuffle: bool,
}

/// Java: `ShuffleEffect`.
#[derive(Debug)]
struct Shuffle {
    who: Defined,
    optional: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let filter = |key: &str| r.get(key).map(|f| l.filter(f)).transpose();
    Ok(Some(match api {
        ApiType::PeekAndReveal => {
            r.get("NoPeek");
            Op::Act(Arc::new(Peek {
                who: aim.defined_first("You")?,
                amount: l.amount(r.get("PeekAmount").unwrap_or("1"))?,
                from: r.get("SourceZone").map_or(Ok(Zone::Library), zone)?,
                filter: l.filter(r.get("RevealValid").unwrap_or("Card"))?,
                reveals: r.get("NoReveal").is_none(),
                optional: r.flag("RevealOptional")?,
                remember_revealed: r.flag("RememberRevealed")?,
                remember_peeked: r.flag("RememberPeeked")?,
                imprint_revealed: r.flag("ImprintRevealed")?,
            }))
        }
        ApiType::Reveal => {
            r.get("RevealToAll");
            let which = if r.flag("Random")? {
                Which::Random
            } else if let Some(d) = r.get("RevealDefined") {
                Which::Defined(l.defined(d)?)
            } else if let Some(f) = r.get("RevealAllValid") {
                Which::All(l.filter(f)?)
            } else {
                Which::Chosen
            };
            Op::Act(Arc::new(Reveal {
                who: aim.targets_first("You")?,
                which,
                filter: filter("RevealValid")?,
                amount: l.amount(r.get("NumCards").unwrap_or("1"))?,
                any_number: r.flag("AnyNumber")?,
                optional: r.flag("Optional")?,
                remember: r.flag("RememberRevealed")?,
                starts: r.flag("BecomeStartingPlayer")?,
            }))
        }
        ApiType::RevealHand => {
            let kind = match r.get("RevealType") {
                None => None,
                Some(name) => match CoreType::ALL.iter().find(|t| t.name() == name) {
                    Some(t) => Some(*t),
                    None => return Err(r.bad("RevealType", name)),
                },
            };
            Op::Act(Arc::new(RevealHand {
                who: aim.targets_first("You")?,
                kind,
                optional: r.flag("Optional")?,
                remember: r.flag("RememberRevealed")?,
                imprint: r.flag("ImprintRevealed")?,
                remember_player: r.flag("RememberRevealedPlayer")?,
                look: r.flag("Look")?,
            }))
        }
        ApiType::LookAt => {
            // whatever it is, it has to be understood
            aim.targets_first("Self")?;
            Op::Nothing
        }
        ApiType::RearrangeTopOfLibrary => Op::Act(Arc::new(Rearrange {
            who: aim.targets_first("You")?,
            by: r.get("RearrangePlayer").map(|d| l.defined(d)).transpose()?,
            amount: l.amount(r.need("NumCards")?)?,
            may_shuffle: r.flag("MayShuffle")?,
        })),
        ApiType::Shuffle => {
            Op::Act(Arc::new(Shuffle { who: aim.targets_first("You")?, optional: r.flag("Optional")? }))
        }
        _ => return Ok(None),
    }))
}

fn objects(g: &Game, ids: &[CardId]) -> Vec<Target> {
    ids.iter().map(|id| Target::Card(g.obj(*id))).collect()
}

impl Act for Peek {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = usize::try_from(g.amount(&self.amount, ctx, steps)).unwrap_or(0);
        for p in g.defined_players(&self.who, ctx, steps) {
            let mut cards = g.cards_of_player(p, self.from);
            cards.truncate(n);
            g.look_at(ctx.you, &cards);
            cards.retain(|id| g.matches(&self.filter, &g.snap(*id), ctx));
            let mut reveals = self.reveals && !cards.is_empty();
            if reveals && self.optional {
                let text = "reveal the cards".to_owned();
                reveals = g.ask_yes(io, ctx.you, Question::May(text), Some(ctx.source.obj.id))?;
            }
            if reveals {
                g.reveal_cards(&cards);
                for id in &cards {
                    g.note(Kind::Other, |s| s.player(p).verb("reveals").t(" ").real(*id));
                }
            }
            if if reveals { self.remember_revealed } else { self.remember_peeked } {
                g.remember(ctx, objects(g, &cards));
            }
            if reveals && self.imprint_revealed {
                let cards: Vec<_> = cards.iter().map(|id| g.obj(*id)).collect();
                g.imprint(ctx, cards);
            }
        }
        Ok(())
    }
}

impl Act for Reveal {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if self.starts {
            g.starts_instead = Some(ctx.you);
        }
        let mut n = usize::try_from(g.amount(&self.amount, ctx, steps)).unwrap_or(0);
        for p in g.defined_players(&self.who, ctx, steps) {
            let hand = g.player(p).hand.clone();
            if hand.is_empty() {
                continue;
            }
            // seen from the player whose hand it is
            let theirs = Ctx { you: p, ..ctx.clone() };
            let of = |g: &Game, f: &Filter| {
                hand.iter().copied().filter(|id| g.matches(f, &g.snap(*id), &theirs)).collect::<Vec<_>>()
            };
            let valid = self.filter.as_ref().map_or_else(|| hand.clone(), |f| of(g, f));
            let cards = match &self.which {
                Which::Defined(d) => g.defined_cards(d, ctx, steps).into_iter().map(|o| o.id).collect(),
                Which::All(f) => of(g, f),
                _ if valid.is_empty() => continue,
                Which::Random => {
                    let n = n.min(valid.len());
                    if n < valid.len() {
                        let given = io[g.who_decides(p)].revealed(g, p, &valid, n);
                        given.unwrap_or_else(|| g.at_random(io, p, &valid, n))
                    } else {
                        valid
                    }
                }
                Which::Chosen => {
                    // fewer cards in one hand also count for the players after it
                    n = n.min(valid.len());
                    if self.any_number {
                        n = valid.len();
                    }
                    let min = if self.any_number || self.optional { 0 } else { n };
                    let choices = valid.into_iter().map(Choice::Card).collect();
                    g.ask_cards(io, p, Question::Reveal, Some(ctx.source.obj.id), choices, min, n)?
                }
            };
            g.reveal_cards(&cards);
            for id in &cards {
                g.note(Kind::Other, |s| s.player(p).verb("reveals").t(" ").real(*id));
            }
            if self.remember {
                g.remember(ctx, objects(g, &cards));
            }
        }
        Ok(())
    }
}

impl Act for RevealHand {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.who, ctx, steps) {
            let mut hand = g.player(p).hand.clone();
            hand.retain(|id| self.kind.is_none_or(|t| g.card(*id).rules.is(t)));
            let question = Question::May("reveal your hand".to_owned());
            if self.optional && !g.ask_yes(io, p, question, Some(ctx.source.obj.id))? {
                continue;
            }
            if self.look {
                g.look_at(ctx.you, &hand);
            } else {
                g.reveal_cards(&hand);
            }
            g.note(Kind::Other, |s| s.player(p).verb("reveals").t(" ").their(p).t(" hand"));
            if self.remember {
                g.remember(ctx, objects(g, &hand));
            }
            if self.imprint {
                let hand: Vec<_> = hand.iter().map(|id| g.obj(*id)).collect();
                g.imprint(ctx, hand);
            }
            if self.remember_player {
                g.remember(ctx, [Target::Player(p)]);
            }
        }
        Ok(())
    }
}

impl Act for Rearrange {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let n = usize::try_from(g.amount(&self.amount, ctx, steps)).unwrap_or(0);
        for p in g.defined_players(&self.who, ctx, steps) {
            let by = match &self.by {
                None => ctx.you,
                Some(d) => match g.defined_players(d, ctx, steps).first() {
                    Some(p) => *p,
                    None => continue,
                },
            };
            let top: Vec<_> = g.player(p).library.iter().take(n).copied().collect();
            g.look_at(by, &top);
            // each goes on top of the one before
            let words = g.order_words(by, &top, Zone::Library, 0);
            let order = g.in_order_of(io, by, top, source, words)?;
            g.move_cards_with(io, &order, Zone::Library, &Arrival::default())?;
            let question = Question::May("shuffle the library".to_owned());
            if self.may_shuffle && g.ask_yes(io, by, question, source)? {
                g.shuffle(io, p);
            }
        }
        Ok(())
    }
}

impl Act for Shuffle {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.who, ctx, steps) {
            let question = || Question::May(format!("have {} shuffle", g.player(p).name));
            if !self.optional || g.ask_yes(io, ctx.you, question(), Some(ctx.source.obj.id))? {
                g.shuffle(io, p);
            }
        }
        Ok(())
    }
}
