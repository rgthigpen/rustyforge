//! Which number the AI names. Java: `AiController.chooseNumber`, which goes by what the script says the number is for
//! (`AILogic`). Where it says nothing, the largest is the best.
//!
//! Never so much life that it is as good as dead, see `docs/AI_BUGS.md` section 7.

use rf_cards::CoreType;
use rf_engine::decide::Decision;
use rf_engine::rng::JavaRandom;
use rf_engine::state::{Game, PlayerId};

use crate::answer::{is, largest, numbers, smallest};

/// With this much life or less it pays none and names nothing that could cost it some. Java has the same limit.
const LOW: i32 = 5;

/// The largest number that is not above `most`, or else the smallest there is.
fn up_to(d: &Decision, most: i32) -> Vec<usize> {
    let best = numbers(d).into_iter().filter(|(_, n)| *n <= most).max_by_key(|(_, n)| *n);
    best.map_or_else(|| smallest(d), |(i, _)| vec![i])
}

/// What the creatures of `p` could take in an attack if nobody blocked.
fn attack(g: &Game, p: PlayerId) -> i32 {
    let own = g.battlefield.iter().filter(|id| g.card(**id).controller == p && is(g, **id, CoreType::Creature));
    own.fold(0, |sum, id| sum.saturating_add(g.card(*id).now.power.max(0)))
}

/// The life it can do without: it keeps half of what it started with, and more than the creatures of any one opponent
/// could take in an attack.
fn spare(g: &Game, me: PlayerId) -> i32 {
    let attack = g.opponents(me).into_iter().map(|p| attack(g, p)).max().unwrap_or(0);
    let player = g.player(me);
    player.life - (player.starting_life / 2).max(attack.saturating_add(LOW))
}

/// How much life to pay, for something that is better the more is paid: cards most of the time, so never more than
/// the library has.
pub fn life(g: &Game, d: &Decision) -> Vec<usize> {
    let cards = i32::try_from(g.player(d.player).library.len()).unwrap_or(i32::MAX);
    up_to(d, spare(g, d.player).min(cards.saturating_sub(1)))
}

/// The number, as an index into the choices.
pub fn name(g: &Game, d: &Decision, rng: &JavaRandom) -> Vec<usize> {
    let me = g.player(d.player);
    // from 0 up to and with this number
    let any = |most: i32| rng.below(usize::try_from(most).unwrap_or(0) + 1) as i32;
    let naming = g.naming.borrow();
    match naming.logic.as_deref() {
        // Shapeshifter, Volcano Hellion: it is damage to itself, or its own toughness
        Some("Min") => smallest(d),
        // Plague of Vermin: that much life for as many creatures. Java pays any amount that leaves it 5
        Some("Vermin") => up_to(d, spare(g, d.player)),
        // Wheel of Misfortune, Itazura: the highest number is damage to whoever named it
        Some("HighestLoseLife") => {
            let bid = any(me.life / 3);
            up_to(d, if me.life < bid + LOW { 0 } else { bid })
        }
        // Menacing Ogre
        Some("HighestGetCounter") => up_to(d, if me.life <= LOW { 0 } else { any(2) }),
        // Goblin Game: everybody loses what they name, and the lowest loses half of the rest
        Some("LowestLoseLife") => up_to(d, 1 + any(me.life / 3 - 1)),
        // Mind Bomb: up to three cards to discard, or as much damage instead
        Some("LoseLife") if me.life > LOW => smallest(d),
        // Plunge into Darkness: that much life to look at as many cards
        Some("DigACard") => {
            let look = 1 + any(3);
            up_to(d, if me.life < look + LOW { 0 } else { look })
        }
        // Choice of Damnations: it loses that much life, or keeps that many permanents
        Some("Damnation") => {
            let own = g.battlefield.iter().filter(|id| g.card(**id).controller == d.player).count();
            up_to(d, (me.life - 1).min(i32::try_from(own).unwrap_or(i32::MAX)))
        }
        _ => largest(d),
    }
}
