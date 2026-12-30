//! How the AI votes. Java: `ComputerUtil.vote`, which goes by what the script says the vote is about (`AILogic`).
//!
//! Differences from Java are mistakes of Forge's AI, see `docs/AI_BUGS.md` section 7: it weighs itself against all its
//! opponents together, votes for its own permanents to be exiled, and gives an opponent an extra turn.

use rf_cards::CoreType;
use rf_engine::decide::{Choice, Decision};
use rf_engine::rng::JavaRandom;
use rf_engine::rules::Zone;
use rf_engine::state::{CardId, Game, PlayerId, Voting};

use crate::answer::{best, cards_of, is, mv, protection, strongest_opponent};

/// The vote, as an index into the choices.
pub fn vote(g: &Game, d: &Decision, rng: &JavaRandom) -> Vec<usize> {
    if d.choices.is_empty() {
        return Vec::new();
    }
    let known = g.voting.as_ref().and_then(|v| match d.choices[0] {
        Choice::Card(_) => for_a_card(g, d, v),
        Choice::Player(_) => for_a_player(g, d, v),
        _ => for_an_effect(g, d, v),
    });
    // Java: `Aggregates.random`, where the script says nothing
    vec![known.unwrap_or_else(|| rng.below(d.choices.len()))]
}

fn count(v: &Voting, c: &Choice) -> usize {
    v.cast.iter().filter(|(voted, _)| voted == c).count()
}

/// The choice that is ahead, if there are votes: the first of them if several are.
fn leading(d: &Decision, v: &Voting) -> Option<usize> {
    let ahead = (0..d.choices.len()).max_by_key(|i| (count(v, &d.choices[*i]), std::cmp::Reverse(*i)));
    ahead.filter(|i| count(v, &d.choices[*i]) > 0)
}

/// Java: `Judgment`. What gets the most votes is exiled, destroyed or stunned, or comes back from the graveyard of the
/// one who asks.
fn for_a_card(g: &Game, d: &Decision, v: &Voting) -> Option<usize> {
    let me = d.player;
    let cards = cards_of(d);
    let index = |id: CardId| cards.iter().find(|(_, c)| *c == id).map(|(i, _)| *i);
    let ids = |of: &dyn Fn(CardId) -> bool| cards.iter().map(|(_, id)| *id).filter(|id| of(*id)).collect::<Vec<_>>();
    let worst = |ids: Vec<CardId>| ids.into_iter().min_by_key(|id| (mv(g, *id), id.0));
    if cards.iter().all(|(_, id)| g.card(*id).zone == Zone::Graveyard) {
        // a card more or less for the one who asks: an opponent adds none to those that have votes
        return if v.by == me {
            best(g, me, &ids(&|_| true)).and_then(index)
        } else {
            leading(d, v).or_else(|| worst(ids(&|_| true)).and_then(index))
        };
    }
    let theirs = ids(&|id| g.card(id).controller != me);
    match leading(d, v) {
        // with the others, if it does not hurt
        Some(i) if matches!(d.choices[i], Choice::Card(id) if theirs.contains(&id)) => Some(i),
        // one's own is the only thing left to vote for
        ahead if theirs.is_empty() => ahead.or_else(|| worst(ids(&|_| true)).and_then(index)),
        _ => best(g, me, &theirs).and_then(index),
    }
}

/// Java has no rule for it. Votes are cards for whoever gets them (Círdan the Shipwright), or only for the one who asks,
/// while they hurt the others (Mob Verdict, where nobody can vote for themselves).
fn for_a_player(g: &Game, d: &Decision, v: &Voting) -> Option<usize> {
    let index = |p: PlayerId| d.choices.iter().position(|c| *c == Choice::Player(p));
    if let Some(i) = index(d.player) {
        return Some(i);
    }
    let of = |c: &Choice| if let Choice::Player(p) = c { Some(*p) } else { None };
    let hurt: Vec<PlayerId> = d.choices.iter().filter_map(of).filter(|p| *p != v.by).collect();
    strongest_opponent(g, d.player, &hurt).and_then(index)
}

fn for_an_effect(g: &Game, d: &Decision, v: &Voting) -> Option<usize> {
    let me = d.player;
    let opponent = v.by != me;
    let votes = |i: usize| d.choices.get(i).map_or(0, |c| count(v, c));
    // which of two: the first if this holds
    let first = |yes: bool| usize::from(!yes);
    let creatures = |p: PlayerId| {
        let all = g.battlefield.iter().filter(|id| g.card(**id).controller == p && is(g, **id, CoreType::Creature));
        all.count()
    };
    // what the average opponent has; Java adds up what all of them have, which is always more in a game of four
    let foes = g.opponents(me);
    let average = |of: &dyn Fn(PlayerId) -> i64| foes.iter().map(|p| of(*p)).sum::<i64>() / foes.len().max(1) as i64;
    let hand = |p: PlayerId| g.player(p).hand.len();
    let i = match v.logic.as_deref()? {
        // Tyrant's Choice: each opponent sacrifices a creature, or loses 4 life
        "Torture" => first(opponent && (creatures(me) == 0 || g.player(me).life <= 4)),
        // Magister of Worth: all creatures come back from the graveyards, or all are destroyed
        "GraceOrCondemnation" => {
            let buried = |p: PlayerId| {
                g.player(p).graveyard.iter().filter(|id| is(g, **id, CoreType::Creature)).count() + creatures(p)
            };
            first(buried(me) as i64 > average(&|p| buried(p) as i64))
        }
        // Coercive Portal: all but lands is destroyed, or the one who asks draws a card
        "CarnageOrHomage" => {
            let worth = |p: PlayerId| -> i64 {
                let own = g.battlefield.iter().filter(|id| g.card(**id).controller == p);
                own.filter(|id| !is(g, **id, CoreType::Land)).map(|id| mv(g, *id) + 1).sum()
            };
            first(worth(me) + 3 < average(&worth))
        }
        // Council Guardian: protection from the colors with the most votes
        "Protection" => leading(d, v).or_else(|| protection(g, d).first().copied())?,
        // Messenger Jays: a +1/+1 counter, or draw a card and discard one
        "FeatherOrQuill" => {
            let decked = votes(1) + 1 >= g.player(v.by).library.len();
            // with no hand the card drawn is discarded again
            first(if opponent { !decked && hand(v.by) > 0 } else { decked || hand(v.by) == 0 })
        }
        // Lieutenants of the Guard: a +1/+1 counter, or a 1/1 token, which is worth more
        "StrengthOrNumbers" => first(opponent),
        // Orchard Elemental: two +1/+1 counters, which are worth more while it is there, or 3 life
        "SproutOrHarvest" => {
            let there = d.source.is_some_and(|id| g.card(id).zone == Zone::Battlefield);
            first(there != opponent)
        }
        // Capital Punishment: for each vote the opponents sacrifice a creature, or discard a card
        "DeathOrTaxes" if opponent => {
            let tokens = g.battlefield.iter().filter(|id| {
                let c = g.card(**id);
                c.controller == me && c.token && is(g, **id, CoreType::Creature)
            });
            // what it does not have it cannot lose
            let free = creatures(me) <= votes(0);
            first(free || (hand(me) > votes(1) && tokens.count() > votes(0)))
        }
        "DeathOrTaxes" => first(foes.iter().any(|p| creatures(*p) > 0)),
        // Plea for Power: an extra turn, or three cards
        "Always" => first(!opponent),
        _ => return None,
    };
    Some(i.min(d.choices.len() - 1))
}
