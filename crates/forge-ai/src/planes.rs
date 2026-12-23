//! When to roll the planar die in a game of Planechase. Java: `RollPlanarDiceAi`, with what the planes say about it
//! (`AIRollPlanarDieParams`) and what the profiles in `res/ai` say when they say nothing.
//!
//! Forge's AI rolls only when there is nothing else it wants to do in a main phase of its own turn, which is how
//! [`Ai::priority`](crate::Ai) uses [`wants_to_roll`].

use forge_cards::CoreType;
use forge_engine::rules::Phase;
use forge_engine::state::{CardId, Game, PlayerId};

/// `DEFAULT_MAX_PLANAR_DIE_ROLLS_PER_TURN`, `DEFAULT_MIN_TURN_TO_ROLL_PLANAR_DIE`, `DEFAULT_PLANAR_DIE_ROLL_CHANCE` and
/// `PLANAR_DIE_ROLL_HESITATION_CHANCE` of every profile.
const MOST_ROLLS: i32 = 1;
const FIRST_TURN: u32 = 3;
const CHANCE: i64 = 50;
const HESITATION: i64 = 10;

/// Whether the player would roll the planar die now, because of any of the planes that are face up.
pub fn wants_to_roll(g: &Game, me: PlayerId) -> bool {
    g.planechase
        && g.active == me
        && matches!(g.phase, Phase::Main1 | Phase::Main2)
        && g.active_planes().iter().any(|plane| will_roll_on(g, me, *plane))
}

/// A chance that is decided once for each turn and number of rolls, and not again at every priority: every ask in the
/// same situation gets the same answer. Java: `RollPlanarDiceAi.stablePercent`.
fn stable_percent(g: &Game, me: PlayerId, plane: CardId, salt: i64, percent: i64) -> bool {
    if percent <= 0 {
        return false;
    }
    if percent >= 100 {
        return true;
    }
    let (turn, rolls) = (i64::from(g.turn), i64::from(g.planar_rolls));
    let mut z = ((((i64::from(me.0) * 31 + i64::from(plane.0)) * 31 + turn) * 31 + rolls) * 31).wrapping_add(salt);
    z = z.wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64);
    z = (z ^ (((z as u64) >> 30) as i64)).wrapping_mul(0xBF58_476D_1CE4_E5B9_u64 as i64);
    z = (z ^ (((z as u64) >> 27) as i64)).wrapping_mul(0x94D0_49BB_1331_11EB_u64 as i64);
    z ^= ((z as u64) >> 31) as i64;
    z.rem_euclid(100) < percent
}

/// Java: `RollPlanarDiceAi.willRollOnPlane`. The roll here is always a special action.
fn will_roll_on(g: &Game, me: PlayerId, plane: CardId) -> bool {
    let hint = g.card(plane).rules.roll_hint.clone();
    // hints without a mode disable rolling, and planes without hints roll by chance
    let mut mode = if hint.is_some() { "never".to_owned() } else { "random".to_owned() };
    let (mut most, mut chance, mut first_turn) = (MOST_ROLLS, CHANCE, FIRST_TURN);
    let (mut in_main1, mut strict) = (false, false);
    if let Some(hint) = &hint {
        for param in hint.split('|') {
            let param = param.to_lowercase();
            let Some((name, value)) = param.split_once('$') else { continue };
            let (name, value) = (name.trim(), value.trim());
            let number = |v: &str| v.parse::<i64>().ok();
            let held = |zone: &str, only_creatures: bool| zone_has_color(g, me, zone, value, only_creatures);
            let hand = i64::try_from(g.player(me).hand.len()).unwrap_or(i64::MAX);
            let graveyard = i64::try_from(g.player(me).graveyard.len()).unwrap_or(i64::MAX);
            match name {
                "mode" => mode = value.to_owned(),
                "chance" => chance = number(value).unwrap_or(chance),
                "minturn" => first_turn = number(value).map_or(first_turn, |n| n.max(0) as u32),
                "maxrollsperturn" => most = number(value).map_or(most, |n| n as i32),
                "rollinmain1" => in_main1 |= value == "true",
                "strictmaxrolls" => strict = value == "true",
                "cardsinhandle" if number(value).is_some_and(|n| hand > n) => return false,
                "cardsinhandge" if number(value).is_some_and(|n| hand < n) => return false,
                "cardsingraveyardle" if number(value).is_some_and(|n| graveyard > n) => return false,
                "cardsingraveyardge" if number(value).is_some_and(|n| graveyard < n) => return false,
                "hascreatureinplay" if !has_creature(g, [me]) => return false,
                "opphascreatureinplay" if !has_creature(g, g.opponents(me)) => return false,
                "hascolorcreatureinplay" if !held("battlefield", true) => return false,
                "hascolorinplay" if !held("battlefield", false) => return false,
                "hascoloringraveyard" if !held("graveyard", false) => return false,
                "hasvalidcardinzone" if !valid_card_in_zone(g, me, &param) => return false,
                "hasavailableinstantsorcery" if value == "true" && !has_instant_or_sorcery(g, me) => return false,
                "hasattackablecreature" if value == "true" && !can_attack(g, me) => return false,
                "stopifunlimitedhandsize" if g.player(me).max_hand.is_none() => return false,
                // what only matters to what is sorted first, or to what Forge cannot find out here
                _ => {}
            }
        }
    }
    let mut roll = match mode.as_str() {
        "always" => true,
        "random" => stable_percent(g, me, plane, 1, chance),
        _ => return false,
    };
    if g.turn < first_turn || !in_main1 && g.phase < Phase::Main2 {
        roll = false;
    }
    if roll && g.planar_rolls >= most {
        // one more roll is allowed in the second main phase, unless the plane says it is not
        let window = !strict && (g.phase == Phase::Main2 || in_main1 && g.phase == Phase::Main1);
        roll = window;
    }
    // a roll that costs mana waits for the second main phase, so that the mana is there for combat and tricks
    if g.planar_rolls > 0 && g.phase == Phase::Main1 {
        roll = false;
    }
    if roll && g.planar_rolls > 0 && !can_spend_surplus_mana(g, me) {
        roll = false;
    }
    // it hesitates now and then
    roll && !stable_percent(g, me, plane, 2, HESITATION)
}

fn has_creature(g: &Game, players: impl IntoIterator<Item = PlayerId>) -> bool {
    let players: Vec<_> = players.into_iter().collect();
    g.battlefield.iter().any(|id| players.contains(&g.card(*id).controller) && g.card(*id).rules.is(CoreType::Creature))
}

/// Whether a card of one of these colors (`w`, `u`, `b`, `r`, `g`) is in the zone. Java: `detectColorInZone`.
fn zone_has_color(g: &Game, me: PlayerId, zone: &str, colors: &str, only_creatures: bool) -> bool {
    let cards: Vec<CardId> = match zone {
        "graveyard" => g.player(me).graveyard.clone(),
        _ => g.battlefield.iter().copied().filter(|id| g.card(*id).controller == me).collect(),
    };
    let wanted = colors.chars().fold(0u8, |all, c| {
        all | match c {
            'w' => 1,
            'u' => 2,
            'b' => 4,
            'r' => 8,
            'g' => 16,
            _ => 0,
        }
    });
    cards.into_iter().any(|id| {
        (!only_creatures || g.card(id).rules.is(CoreType::Creature)) && g.card(id).rules.colors.0 & wanted != 0
    })
}

/// `HasValidCardInZone$ Battlefield:Creature.OppCtrl+!enchanted`, as far as the words of the filter are known: a word
/// that is not known does not keep the player from rolling. Java: `CardLists.getValidCards`.
fn valid_card_in_zone(g: &Game, me: PlayerId, param: &str) -> bool {
    let Some((_, value)) = param.split_once('$') else { return true };
    let mut parts = value.trim().splitn(3, ':');
    let (zone, filter) = (parts.next().unwrap_or("").trim(), parts.next().unwrap_or("").trim());
    let least = parts.next().and_then(|n| n.trim().parse::<usize>().ok()).unwrap_or(1);
    let cards: Vec<CardId> = match zone {
        "battlefield" => g.battlefield.clone(),
        "graveyard" => g.cards_in(forge_engine::rules::Zone::Graveyard),
        _ => return true,
    };
    let fits = |id: CardId| {
        let (card, base) = (g.card(id), filter.split(['.', '+']).next().unwrap_or(""));
        let kind = match base {
            "creature" => card.rules.is(CoreType::Creature),
            "land" => card.rules.is(CoreType::Land),
            "artifact" => card.rules.is(CoreType::Artifact),
            "enchantment" => card.rules.is(CoreType::Enchantment),
            "planeswalker" => card.rules.is(CoreType::Planeswalker),
            _ => true,
        };
        kind && filter.split(['.', '+']).skip(1).all(|word| property(g, me, id, word))
    };
    cards.into_iter().filter(|id| fits(*id)).count() >= least
}

fn property(g: &Game, me: PlayerId, id: CardId, word: &str) -> bool {
    let card = g.card(id);
    match word {
        "oppctrl" => card.controller != me,
        "youctrl" => card.controller == me,
        "youown" => card.owner == me,
        "oppown" => card.owner != me,
        "nonland" => !card.rules.is(CoreType::Land),
        "noncreature" => !card.rules.is(CoreType::Creature),
        "tapped" => card.tapped,
        "untapped" => !card.tapped,
        "white" => card.rules.colors.0 & 1 != 0,
        "blue" => card.rules.colors.0 & 2 != 0,
        "black" => card.rules.colors.0 & 4 != 0,
        "red" => card.rules.colors.0 & 8 != 0,
        "green" => card.rules.colors.0 & 16 != 0,
        "enchanted" => g.battlefield.iter().any(|a| g.card(*a).attached_to == Some(id)),
        "!enchanted" => !g.battlefield.iter().any(|a| g.card(*a).attached_to == Some(id)),
        _ => true,
    }
}

fn has_instant_or_sorcery(g: &Game, me: PlayerId) -> bool {
    g.player(me)
        .hand
        .iter()
        .any(|id| g.card(*id).rules.is(CoreType::Instant) || g.card(*id).rules.is(CoreType::Sorcery))
}

fn can_attack(g: &Game, me: PlayerId) -> bool {
    g.battlefield.iter().any(|id| {
        let c = g.card(*id);
        c.controller == me && c.rules.is(CoreType::Creature) && !c.tapped
    })
}

/// A second roll is only worth it when the mana is not needed for what is in hand. Java: `canSpendSurplusMana`,
/// which looks at each ability that could be played; this looks at what is in the hand and at the lands.
fn can_spend_surplus_mana(g: &Game, me: PlayerId) -> bool {
    let lands = g
        .battlefield
        .iter()
        .filter(|id| g.card(**id).controller == me && g.card(**id).rules.is(CoreType::Land) && !g.card(**id).tapped)
        .count();
    let cost = g.planar_rolls as usize;
    let cheapest = g
        .player(me)
        .hand
        .iter()
        .filter(|id| !g.card(**id).rules.is(CoreType::Land))
        .filter_map(|id| g.card(*id).rules.mana_cost.as_ref().map(|m| m.mana_value() as usize))
        .min();
    // what could be cast with all the lands is cast first
    cheapest.is_none_or(|c| c > lands) || lands >= cost + cheapest.unwrap_or(0)
}
