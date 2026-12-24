//! Exiling cards from the library until one can be cast for free. Java: `DiscoverEffect`, and `Cascade`
//! in `CardFactoryUtil`.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType, TriggerType};

use super::play::Play;
use super::{Act, Io};
use crate::chars::mana_value;
use crate::decide::Question;
use crate::events::Arrival;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::replace::Doing;
use crate::rules::{Alternative, Amount, Base, Cmp, Defined, Filter, Op, Prop, Zone};
use crate::state::{CardId, Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
struct Discover {
    who: Defined,
    num: Amount,
    remember: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::Discover {
        return Ok(None);
    }
    let (who, num) = (aim.who("You")?, l.amount(r.get("Num").unwrap_or("1"))?);
    Ok(Some(Op::Act(Arc::new(Discover { who, num, remember: r.flag("RememberDiscovered")? }))))
}

/// A spell worth at most this much mana.
fn up_to(n: i32) -> Filter {
    let props = vec![(false, Prop::ManaValue(Cmp::Le, Amount::Fixed(n)))];
    Filter(vec![Alternative { negated: false, base: Base::Spell, props }])
}

impl Act for Discover {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.num, ctx, steps);
        for p in g.defined_players(&self.who, ctx, steps) {
            let (found, rest) = g.exile_until(io, p, n)?;
            if let Some(id) = found {
                if self.remember {
                    let o = g.obj(id);
                    g.remember(ctx, [Target::Card(o)]);
                }
                let play = Play::free(up_to(n));
                // Asking is right, as Java does, even if something forbids to cast it (as with Weathered Runestone and
                // Drannith Magistrate): saying yes then starts nothing. By the rule for discover a card that was not cast is
                // put into the hand. Java's `DiscoverEffect` leaves it in exile if a cast was wanted and did not happen
                let (played, failed) = if play.ways(g, ctx, p, id).is_empty() {
                    let question = Question::May(format!("cast {} and not put it into the hand", g.name(id)));
                    (Vec::new(), g.ask_yes(io, p, question, Some(ctx.source.obj.id))?)
                } else {
                    play.attempt(g, io, ctx, p, vec![id], Some(1))?
                };
                if played.is_empty() {
                    if failed {
                        g.java_mistake("a card that is discovered and cannot be cast stays in exile");
                    }
                    g.move_cards(io, &[id], Zone::Hand)?;
                }
            }
            g.bottom_at_random(io, p, rest)?;
            g.player_event(TriggerType::Discover, p, n, None);
        }
        Ok(())
    }
}

/// What the cascade of a spell does.
#[derive(Debug)]
struct Cascade;

impl Act for Cascade {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let source = g.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let less = mana_value(&source) - 1;
        let (found, mut rest) = g.exile_until(io, ctx.you, less)?;
        let exiled: Vec<_> = rest.iter().chain(&found).map(|id| Target::Card(g.obj(*id))).collect();
        g.does_with(io, Target::Player(ctx.you), Doing::Cascade, 1, None, exiled)?;
        rest.retain(|id| g.card(*id).zone == Zone::Exile);
        if let Some(id) = found {
            Play::free(up_to(less)).play(g, io, ctx, ctx.you, vec![id], Some(1))?;
            if g.card(id).zone == Zone::Exile {
                rest.push(id);
            }
        }
        g.bottom_at_random(io, ctx.you, rest)?;
        Ok(())
    }
}

impl Game {
    /// The triggers of a spell with cascade that was just cast.
    pub(crate) fn cascade(&mut self, id: CardId) {
        for _ in 0..self.card(id).rules.cascade {
            let text = format!("Cascade - {}", self.name(id));
            self.line_up(id, Arc::new(Cascade), &text, Vec::new());
        }
    }

    /// Exiles cards from the top one by one until a nonland card worth at most `n`. Returns that card and
    /// the others.
    fn exile_until(&mut self, io: Io<'_, '_>, p: PlayerId, n: i32) -> Result<(Option<CardId>, Vec<CardId>), Stop> {
        let mut rest = Vec::new();
        for id in self.player(p).library.clone() {
            let snap = self.snap(id);
            let fits = !snap.rules.is(CoreType::Land) && mana_value(&snap) <= n;
            self.move_cards(io, &[id], Zone::Exile)?;
            if fits {
                return Ok((Some(id), rest));
            }
            rest.push(id);
        }
        Ok((None, rest))
    }

    fn bottom_at_random(&mut self, io: Io<'_, '_>, p: PlayerId, mut cards: Vec<CardId>) -> Result<(), Stop> {
        let given = io[self.who_decides(p)].random_cards(self, p, &cards, cards.len());
        match given {
            Some(order) => cards = order,
            None => self.rng.shuffle(&mut cards),
        }
        for id in cards {
            self.move_cards_with(io, &[id], Zone::Library, &Arrival { position: -1, ..Arrival::default() })?;
        }
        Ok(())
    }
}
