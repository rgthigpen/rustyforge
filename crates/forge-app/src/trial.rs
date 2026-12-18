//! Trying what a player picked with priority on a copy of the game, to show them what it will do before it is done:
//! what it taps and sacrifices to pay, and what it triggers. They answer its questions (modes, targets, costs) on the
//! copy, and can take it all back until they confirm, as Java lets a person do (`PlaySpellAbility.playAbility` undoes
//! a spell with `rollbackAbility` when its targets or costs are cancelled). Once they confirm, the game itself does
//! it, and the same answers are given again.

use forge_engine::agents::Simple;
use forge_engine::decide::Choice;
use forge_engine::rng::JavaRandom;
use forge_engine::{Agent, Decision, Game, PlayerId, Stop};

/// Whether this choice at priority is tried before it is taken. Mana abilities are used at once: they only fill the
/// pool, which shows.
pub fn is_tried(c: &Choice) -> bool {
    matches!(
        c,
        Choice::PlayLand(_)
            | Choice::PlayLandAs(..)
            | Choice::Cast(_)
            | Choice::CastAs(..)
            | Choice::Activate(..)
            | Choice::Special(..)
    )
}

/// Tries `choice` for `p` on a copy of `game`, which comes back with what happened, and whether it could be done.
/// `asked` answers the questions of whoever decides for `p`; everybody else is the simple automatic player. Chance in
/// the copy follows `seed`, not the game, so that trying shows nothing of what chance will bring.
pub fn try_choice<'a>(
    game: &Game,
    p: PlayerId,
    choice: &Choice,
    asked: Box<dyn Agent + 'a>,
    seed: i64,
) -> Result<(Game, bool), Stop> {
    let mut copy = game.clone();
    copy.rng = JavaRandom::new(seed);
    let me = game.who_decides(p);
    let mut asked = Some(asked);
    let mut io: Vec<Box<dyn Agent + 'a>> = Vec::new();
    for i in 0..game.player_ids().count() {
        match asked.take_if(|_| i == me) {
            Some(a) => io.push(a),
            None => io.push(Box::new(Simple::default())),
        }
    }
    if asked.is_some() {
        return Err(Stop::Broken("nobody decides for this player".into()));
    }
    let done = copy.try_action(&mut io, p, choice)?;
    Ok((copy, done))
}

/// Whether two questions are the same, so that an answer to one answers the other.
pub fn same(a: &Decision, b: &Decision) -> bool {
    a.player == b.player
        && a.question == b.question
        && a.source == b.source
        && a.choices == b.choices
        && a.min == b.min
        && a.max == b.max
}

#[cfg(test)]
mod tests;
