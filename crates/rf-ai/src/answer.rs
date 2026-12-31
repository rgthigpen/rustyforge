//! Answers to every question that is not about priority or combat (stage 3).
//!
//! What can be tried on a copy is tried there (see `Ai::priority`: targets, X, modes, "may" and "pay or" questions
//! that come up while an action is played out). What cannot, because the engine is in the middle of an effect, is
//! answered with what Forge's AI does (`PlayerControllerAi`, `ComputerUtil`, `ComputerUtilCard`):
//!
//! - mulligans and the London bottom: `mulliganKeepHand`, `scoreHand`, `classicMulliganBottomCards`;
//! - scry and surveil: `ComputerUtil.scryWillMoveCardToBottomOfLibrary`;
//! - discard: `AiController.chooseCardsToDiscard`; sacrifice and costs: `getWorstAI`;
//! - tutors: the land it is short of, else the best card it can cast.
//!
//! Every answer is one the question allows: where it has to choose, it chooses (Forge's AI sometimes answers with
//! nothing, see `docs/AI_BUGS.md` section 5), and it only ever picks from what the engine offers.
//!
//! No peeking: a card in somebody else's hand or in a library is worth nothing here, as far as ranking goes.

use std::collections::HashMap;

use rf_cards::{CoreType, Supertype};
use rf_engine::commander::Variant;
use rf_engine::decide::{Choice, Decision, Paying, Question, Wanted};
use rf_engine::rules::Pay;
use rf_engine::state::{CardId, Game, PlayerId, Target};

use crate::{eval, number};

/// What the AI has to remember between questions.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    /// Mulligans each player has taken since they last kept a hand.
    mulligans: Vec<usize>,
}

impl Memory {
    fn slot(&mut self, p: PlayerId) -> &mut usize {
        let i = usize::from(p.0);
        if self.mulligans.len() <= i {
            self.mulligans.resize(i + 1, 0);
        }
        &mut self.mulligans[i]
    }

    /// The hand was kept and the cards for the bottom have been chosen.
    pub fn settled(&mut self, p: PlayerId, question: &Question) {
        if *question == Question::Bottom {
            *self.slot(p) = 0;
        }
    }
}

// --- what a card is ---

pub(crate) fn mv(g: &Game, id: CardId) -> i64 {
    g.card(id).rules.mana_cost.as_ref().map_or(0, |m| i64::from(m.mana_value()))
}

pub(crate) fn is(g: &Game, id: CardId, t: CoreType) -> bool {
    g.card(id).rules.is(t)
}

fn is_basic(g: &Game, id: CardId) -> bool {
    g.card(id).rules.types.supertypes.contains(&Supertype::Basic)
}

fn makes_mana(g: &Game, id: CardId) -> bool {
    let rules = &g.card(id).rules;
    rules.activated.iter().any(|a| a.is_mana)
        || (rules.is(CoreType::Land)
            && ["Plains", "Island", "Swamp", "Mountain", "Forest"].iter().any(|t| rules.types.has_subtype(t)))
}

/// An artifact that makes mana with nothing but tapping it, and costs nothing: a Mox. Java: `OpeningHand.isFreeManaSource`.
fn is_free_mana_source(g: &Game, id: CardId) -> bool {
    let rules = &g.card(id).rules;
    rules.is(CoreType::Artifact)
        && rules.activated.iter().any(|a| {
            a.is_mana && a.cost.mana.mana_value() == 0 && a.cost.parts.iter().all(|p| matches!(p.pay, Pay::Tap))
        })
}

/// Whether `me` does not know what this card is: the engine tracks what each player has seen (`Game::knows_card`).
fn hidden(g: &Game, me: PlayerId, id: CardId) -> bool {
    !g.knows_card(me, id)
}

/// How much a card is worth to its owner, for ranking. What `me` cannot see is worth the same as anything else.
fn value(g: &Game, me: PlayerId, id: CardId) -> i64 {
    if hidden(g, me, id) {
        return 100;
    }
    let c = g.card(id);
    if c.rules.is(CoreType::Creature) {
        return eval::creature_value(g, id);
    }
    if c.rules.is(CoreType::Land) {
        return eval::land_value(&c.rules);
    }
    50 + 30 * mv(g, id)
}

pub(crate) fn cards_of(d: &Decision) -> Vec<(usize, CardId)> {
    d.choices
        .iter()
        .enumerate()
        .filter_map(|(i, c)| if let Choice::Card(id) = c { Some((i, *id)) } else { None })
        .collect()
}

fn index_of(d: &Decision, id: CardId) -> usize {
    d.choices.iter().position(|c| *c == Choice::Card(id)).unwrap_or(0)
}

/// Java: `ComputerUtilCard.getWorstLand`: tapped, basic, not a creature, without an Aura of the opponent's.
fn worst_land(g: &Game, lands: &[CardId]) -> Option<CardId> {
    let score = |id: CardId| {
        let c = g.card(id);
        i64::from(c.tapped) * 2 + i64::from(is_basic(g, id)) - 4 * i64::from(c.rules.is(CoreType::Creature))
    };
    let same = |id: CardId| lands.iter().filter(|o| g.name(**o) == g.name(id)).count();
    let mut worst: Option<CardId> = None;
    for &id in lands {
        worst = match worst {
            Some(w) if score(id) < score(w) || (score(id) == score(w) && same(id) <= same(w)) => Some(w),
            _ => Some(id),
        };
    }
    worst
}

/// Java: `getBestLandAI`: a land that is not basic, else any.
fn best_land(g: &Game, me: PlayerId, lands: &[CardId]) -> Option<CardId> {
    let nonbasic = |id: &&CardId| !is_basic(g, **id);
    let pool: Vec<CardId> = match lands.iter().filter(nonbasic).count() {
        0 => lands.to_vec(),
        _ => lands.iter().filter(nonbasic).copied().collect(),
    };
    pool.into_iter().max_by_key(|id| (value(g, me, *id), std::cmp::Reverse(id.0)))
}

/// Java: `getWorstAI` (`getWorstPermanentAI` without leanings).
pub fn worst(g: &Game, me: PlayerId, ids: &[CardId]) -> Option<CardId> {
    if ids.is_empty() {
        return None;
    }
    let lands: Vec<CardId> = ids.iter().copied().filter(|id| is(g, *id, CoreType::Land)).collect();
    if lands.len() > 6 || lands.len() == ids.len() {
        return worst_land(g, &lands);
    }
    let cheapest = |list: &[CardId]| {
        // `<=`: the last of the cheapest wins
        list.iter()
            .copied()
            .fold(None::<CardId>, |c, id| if c.is_none_or(|c| mv(g, id) <= mv(g, c)) { Some(id) } else { c })
    };
    let spare: Vec<CardId> =
        ids.iter().copied().filter(|id| is(g, *id, CoreType::Artifact) || is(g, *id, CoreType::Enchantment)).collect();
    if !spare.is_empty() {
        return cheapest(&spare);
    }
    let creatures: Vec<CardId> = ids.iter().copied().filter(|id| is(g, *id, CoreType::Creature)).collect();
    if !creatures.is_empty() {
        return creatures.into_iter().min_by_key(|id| (value(g, me, *id), id.0));
    }
    cheapest(ids)
}

/// Java: `getBestAI`: the best creature if they all are, the best land if they all are, else the dearest.
pub fn best(g: &Game, me: PlayerId, ids: &[CardId]) -> Option<CardId> {
    if ids.is_empty() {
        return None;
    }
    if ids.iter().all(|id| is(g, *id, CoreType::Creature)) {
        return ids.iter().copied().max_by_key(|id| (value(g, me, *id), std::cmp::Reverse(id.0)));
    }
    if ids.iter().all(|id| is(g, *id, CoreType::Land)) {
        return best_land(g, me, ids);
    }
    ids.iter().copied().max_by_key(|id| (mv(g, *id), std::cmp::Reverse(id.0)))
}

/// The cards, worst first.
fn worst_first(g: &Game, me: PlayerId, ids: &[CardId], n: usize) -> Vec<CardId> {
    let mut left = ids.to_vec();
    let mut out = Vec::new();
    while out.len() < n {
        let Some(w) = worst(g, me, &left) else { break };
        left.retain(|id| *id != w);
        out.push(w);
    }
    out
}

// --- the position of the player ---

fn lands_in_play(g: &Game, me: PlayerId) -> usize {
    g.battlefield
        .iter()
        .filter(|id| g.card(**id).controller == me && is(g, **id, CoreType::Land) && makes_mana(g, **id))
        .count()
}

/// What the player has and wants for deciding what goes to the bottom of a library, in the numbers of Forge's
/// `Default.ai`.
struct Plan {
    lands_otb: usize,
    hand_lands: usize,
    hand_size: usize,
    average: i64,
    creatures_otb: usize,
    most_cmc: i64,
}

impl Plan {
    fn new(g: &Game, me: PlayerId) -> Self {
        let p = g.player(me);
        let hand_lands = p.hand.iter().filter(|id| is(g, **id, CoreType::Land) && makes_mana(g, **id)).count();
        let mine = |id: &&CardId| g.card(**id).owner == me && is(g, **id, CoreType::Creature);
        let all = [&p.hand, &p.library, &p.graveyard, &p.exile, &g.battlefield];
        let creatures: Vec<CardId> = all.into_iter().flatten().filter(mine).copied().collect();
        let average = creatures
            .iter()
            .map(|id| eval::creature_value(g, *id))
            .sum::<i64>()
            .checked_div(creatures.len() as i64)
            .unwrap_or(0);
        let on_field: Vec<CardId> = g
            .battlefield
            .iter()
            .copied()
            .filter(|id| g.card(*id).controller == me && is(g, *id, CoreType::Creature))
            .collect();
        Self {
            lands_otb: lands_in_play(g, me),
            hand_lands,
            hand_size: p.hand.len(),
            average,
            creatures_otb: on_field.len(),
            most_cmc: on_field.iter().map(|id| mv(g, *id)).max().unwrap_or(0),
        }
    }

    /// Java: `ComputerUtil.scryWillMoveCardToBottomOfLibrary`.
    fn bottom(&self, g: &Game, me: PlayerId, id: CardId) -> bool {
        let land = is(g, id, CoreType::Land);
        let mut bottom = false;
        if self.lands_otb < 4
            && self.hand_lands == 0
            && ((!land && !is_free_mana_source(g, id)) || (land && !makes_mana(g, id)))
        {
            // a land is what it needs, and this is not one
            bottom = true;
        }
        if land {
            if self.lands_otb >= 7 || self.hand_lands >= (self.hand_size / 2).max(2) {
                bottom = true;
            }
            if is_basic(g, id) && self.lands_otb > 5 {
                let same =
                    g.battlefield.iter().filter(|o| g.card(**o).controller == me && g.name(**o) == g.name(id)).count();
                if same >= 2 {
                    bottom = true;
                }
            }
        } else if is(g, id, CoreType::Creature) {
            let worth = eval::creature_value(g, id);
            if worth < self.average {
                // more than enough of them, or a weak cheap one when it has dear ones already
                if self.creatures_otb > 4
                    || (self.creatures_otb > 3 && mv(g, id) <= 3 && self.most_cmc >= 4 && worth <= 160)
                {
                    bottom = true;
                }
            }
        }
        // what it could not cast soon: Default.ai has `SCRY_IMMEDIATELY_UNCASTABLE_TO_BOTTOM=true`
        if !land && mv(g, id) - (self.lands_otb + self.hand_lands) as i64 >= 1 {
            bottom = true;
        }
        bottom
    }
}

// --- mulligans ---

fn only_lands_and_creature_auras(g: &Game, hand: &[CardId]) -> bool {
    let mut aura = false;
    for &id in hand {
        if is(g, id, CoreType::Creature) {
            return false;
        }
        if is(g, id, CoreType::Land) {
            continue;
        }
        if !g.card(id).rules.types.has_subtype("Aura") {
            return false;
        }
        aura = true;
    }
    aura
}

/// Java: `ComputerUtil.scoreHand`.
fn score_hand(g: &Game, me: PlayerId, hand: &[CardId], to_return: usize) -> i64 {
    const THRESHOLD: usize = 4;
    let final_size = hand.len().saturating_sub(to_return);
    if final_size < THRESHOLD {
        return final_size as i64;
    }
    let library = &g.player(me).library;
    let in_deck = library.iter().filter(|id| is(g, **id, CoreType::Land)).count();
    if in_deck == 0 {
        return final_size as i64;
    }
    if to_return == 0 && only_lands_and_creature_auras(g, hand) {
        return 0;
    }
    let free = |id: &&CardId| mv(g, **id) <= 0 && (is(g, **id, CoreType::Land) || is_free_mana_source(g, **id));
    let lands = hand.iter().filter(free).count();
    let size = hand.len();
    let mut score = size as i64;
    if size / 2 == lands || size / 2 == lands + 1 {
        score += 10;
    }
    let castable = hand.iter().filter(|id| mv(g, **id) <= lands as i64).count();
    score += 2 * castable as i64;
    if size == THRESHOLD && lands > 0 {
        return score;
    }
    let ratio = library.len() / in_deck;
    if lands < 2 {
        // bad hands, except in a deck with few lands
        return if ratio > 6 { size as i64 } else { 0 };
    }
    if lands == size {
        return if ratio < 2 { size as i64 } else { 0 };
    }
    if size >= 7 && lands + 1 >= size {
        // flooding
        return if ratio < 2 { size as i64 } else { 0 };
    }
    score
}

/// Java: `PlayerControllerAi.classicMulliganBottomCards`.
fn bottom_cards(g: &Game, me: PlayerId, hand: &[CardId], n: usize) -> Vec<CardId> {
    let plan = Plan::new(g, me);
    let start = usize::try_from(g.player(me).hand_size).unwrap_or(7);
    let desired = start.saturating_sub(n) / 2;
    let mut out: Vec<CardId> = Vec::new();
    for _ in 0..n {
        let remaining: Vec<CardId> = hand.iter().copied().filter(|id| !out.contains(id)).collect();
        if remaining.is_empty() {
            break;
        }
        let lands: Vec<CardId> = remaining.iter().copied().filter(|id| is(g, *id, CoreType::Land)).collect();
        if !lands.is_empty() && lands.len() > desired {
            let (producing, rest): (Vec<_>, Vec<_>) = lands.iter().copied().partition(|id| makes_mana(g, *id));
            let pick = if rest.is_empty() { worst_land(g, &producing) } else { worst_land(g, &rest) };
            out.extend(pick);
            continue;
        }
        // what it would scry away anyway: the dearest first, as it is the least likely to be cast
        let mut away: Vec<CardId> =
            remaining.iter().copied().filter(|id| !is(g, *id, CoreType::Land) && plan.bottom(g, me, *id)).collect();
        away.sort_by_key(|id| std::cmp::Reverse(mv(g, *id)));
        if let Some(first) = away.first() {
            out.push(*first);
            continue;
        }
        out.extend(worst(g, me, &remaining));
    }
    out
}

fn mulligan(g: &Game, d: &Decision, taken: usize) -> Vec<usize> {
    let me = d.player;
    let hand = g.player(me).hand.clone();
    let free = g.players.len() > 2 || g.variant == Variant::Brawl;
    // Java: `cardsToBottomIfKept` of the rule
    let n = g.mulligan.bottom_if_kept(taken, free);
    let bottom = bottom_cards(g, me, &hand, n);
    let kept: Vec<CardId> = hand.iter().copied().filter(|id| !bottom.contains(id)).collect();
    let keep = !only_lands_and_creature_auras(g, &kept) && !(!hand.is_empty() && score_hand(g, me, &hand, n) <= 0);
    // yes is first
    vec![usize::from(keep)]
}

fn bottom_answer(g: &Game, d: &Decision) -> Vec<usize> {
    let me = d.player;
    let cards = cards_of(d);
    let ids: Vec<CardId> = cards.iter().map(|(_, id)| *id).collect();
    let bottom = bottom_cards(g, me, &ids, d.min);
    let mut out: Vec<usize> = bottom.into_iter().map(|id| index_of(d, id)).collect();
    // the same card cannot go twice
    out.dedup();
    fill(d, out)
}

/// An answer that has at least `d.min` different choices and at most `d.max`.
fn fill(d: &Decision, answer: Vec<usize>) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for i in answer {
        if i < d.choices.len() && !out.contains(&i) {
            out.push(i);
        }
    }
    out.truncate(d.max);
    let mut next = 0;
    while out.len() < d.min.min(d.choices.len()) {
        if !out.contains(&next) {
            out.push(next);
        }
        next += 1;
    }
    out
}

// --- looking at the top of the library ---

fn scry_away(g: &Game, d: &Decision, surveil: bool) -> Vec<usize> {
    let me = d.player;
    // Java: a surveil of a library that is nearly empty keeps everything (`SURVEIL_NUM_CARDS_IN_LIBRARY_TO_BAIL`)
    if surveil && g.player(me).library.len() <= 1 {
        return Vec::new();
    }
    let plan = Plan::new(g, me);
    let away: Vec<usize> = cards_of(d).into_iter().filter(|(_, id)| plan.bottom(g, me, *id)).map(|(i, _)| i).collect();
    fill(d, away)
}

/// The cards that stay on top, in the order in which they are drawn: a land first if it is short of them.
fn scry_order(g: &Game, d: &Decision) -> Vec<usize> {
    let me = d.player;
    let plan = Plan::new(g, me);
    let short = plan.lands_otb + plan.hand_lands < 4;
    let mut order: Vec<(i64, usize)> = cards_of(d)
        .into_iter()
        .map(|(i, id)| {
            let land = is(g, id, CoreType::Land);
            let rank = if land { if short { 0 } else { 1000 } } else { mv(g, id) * 10 + 10 };
            (rank, i)
        })
        .collect();
    order.sort();
    fill(d, order.into_iter().map(|(_, i)| i).collect())
}

// --- discarding, sacrificing and paying with cards ---

/// Java: `AiController.chooseCardsToDiscard`.
fn discard(g: &Game, d: &Decision) -> Vec<usize> {
    let me = d.player;
    let mut valid: Vec<CardId> = cards_of(d).into_iter().map(|(_, id)| id).collect();
    if valid.len() <= d.min {
        return fill(d, (0..d.choices.len()).collect());
    }
    let in_play = lands_in_play(g, me);
    let mut out = Vec::new();
    while out.len() < d.min && !valid.is_empty() {
        let lands: Vec<CardId> = valid.iter().copied().filter(|id| is(g, *id, CoreType::Land)).collect();
        let n = lands.len();
        let spare_land = n > 3 || (n > 2 && in_play > 0) || (n > 1 && in_play > 2) || (n > 0 && in_play > 5);
        let pick = if spare_land {
            worst_land(g, &lands)
        } else {
            // what it could not cast with the lands it will have, the dearest first
            let available = (in_play + usize::from(n > 0)) as i64;
            let mut dear = valid.clone();
            dear.sort_by_key(|id| std::cmp::Reverse(mv(g, *id)));
            match dear.first() {
                Some(top) if mv(g, *top) > available => Some(*top),
                _ => worst(g, me, &valid),
            }
        };
        let Some(pick) = pick else { break };
        valid.retain(|id| *id != pick);
        out.push(pick);
    }
    fill(d, out.into_iter().map(|id| index_of(d, id)).collect())
}

/// The `n` cards it minds losing least, for a cost or a sacrifice.
fn cheapest_cards(g: &Game, d: &Decision, n: usize) -> Vec<usize> {
    let ids: Vec<CardId> = cards_of(d).into_iter().map(|(_, id)| id).collect();
    fill(d, worst_first(g, d.player, &ids, n).into_iter().map(|id| index_of(d, id)).collect())
}

fn best_cards(g: &Game, d: &Decision, n: usize) -> Vec<usize> {
    let me = d.player;
    let mut ids: Vec<CardId> = cards_of(d).into_iter().map(|(_, id)| id).collect();
    ids.sort_by_key(|id| (std::cmp::Reverse(value(g, me, *id)), id.0));
    fill(d, ids.into_iter().take(n).map(|id| index_of(d, id)).collect())
}

fn paying(g: &Game, d: &Decision, how: Paying) -> Vec<usize> {
    match how {
        Paying::GainControl => best_cards(g, d, d.min.max(1).min(d.max)),
        // nothing to be gained from revealing more than it has to
        _ => cheapest_cards(g, d, d.min),
    }
}

// --- tutors ---

fn find(g: &Game, d: &Decision, what: &str) -> Vec<usize> {
    let me = d.player;
    let cards = cards_of(d);
    if cards.is_empty() {
        return fill(d, Vec::new());
    }
    let ids: Vec<CardId> = cards.iter().map(|(_, id)| *id).collect();
    // into the graveyard or exile: what it can do without, if it is its own
    let goes_away = what.contains("Graveyard") || what.contains("Exile");
    let ours = ids.iter().filter(|id| g.card(**id).owner == me).count() * 2 > ids.len();
    if goes_away && ours {
        return cheapest_cards(g, d, d.min);
    }
    let want = d.max.min(ids.len()).max(d.min);
    let mut left = ids;
    let mut out = Vec::new();
    while out.len() < want && !left.is_empty() {
        let Some(pick) = tutor(g, me, &left) else { break };
        left.retain(|id| *id != pick);
        out.push(pick);
    }
    fill(d, out.into_iter().map(|id| index_of(d, id)).collect())
}

/// The best card to fetch: a land if it is short of them, else what it can cast soonest and is best.
fn tutor(g: &Game, me: PlayerId, ids: &[CardId]) -> Option<CardId> {
    if ids.iter().any(|id| hidden(g, me, *id)) {
        return ids.first().copied();
    }
    let (lands, spells): (Vec<CardId>, Vec<CardId>) = ids.iter().copied().partition(|id| is(g, *id, CoreType::Land));
    let p = g.player(me);
    let have = lands_in_play(g, me) + p.hand.iter().filter(|id| is(g, **id, CoreType::Land)).count();
    if !lands.is_empty() && (have < 4 || spells.is_empty()) {
        return best_land(g, me, &lands);
    }
    let can_cast: Vec<CardId> = spells.iter().copied().filter(|id| mv(g, *id) <= (have + 1) as i64).collect();
    let pool = if can_cast.is_empty() { &spells } else { &can_cast };
    best(g, me, pool).or_else(|| best(g, me, ids))
}

// --- targets ---

fn controller(g: &Game, id: CardId) -> PlayerId {
    let c = g.card(id);
    if c.zone == rf_engine::rules::Zone::Battlefield { c.controller } else { c.owner }
}

/// How much a target is worth to choose; at most 0 for one that should not be.
fn target_worth(g: &Game, me: PlayerId, c: &Choice, harmful: bool) -> i64 {
    match c {
        Choice::Card(id) => {
            let theirs = controller(g, *id) != me;
            let v = value(g, me, *id);
            if theirs == harmful { 10 + v } else { -10 - v }
        }
        Choice::Player(p) => {
            let theirs = *p != me;
            let life = i64::from(g.player(*p).life);
            // the weakest opponent is the one to hurt
            if theirs == harmful { 12 + (40 - life.min(40)).max(0) } else { -50 }
        }
        _ => 0,
    }
}

fn targets(g: &Game, d: &Decision, harmful: bool) -> Vec<usize> {
    let me = d.player;
    // an X spell with several targets divides what it has, and each target costs more to cast: one is aimed at
    let x_spell = d.source.is_some_and(|id| {
        let cost = g.card(id).rules.mana_cost.as_ref();
        cost.is_some_and(|m| m.symbols.contains(&rf_cards::mana::ManaSymbol::X))
    });
    let most = if x_spell && harmful && d.min == 0 { 1 } else { d.max };
    let worth = |c: &Choice| target_worth(g, me, c, harmful);
    let mut order: Vec<usize> = (0..d.choices.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(worth(&d.choices[*i])));
    let good = order.iter().filter(|i| worth(&d.choices[**i]) > 0).count();
    order.truncate(good.clamp(d.min, most.min(d.choices.len())));
    order
}

pub(crate) fn strongest_opponent(g: &Game, me: PlayerId, players: &[PlayerId]) -> Option<PlayerId> {
    let power = |p: PlayerId| -> i64 {
        let field: i64 =
            g.battlefield.iter().filter(|id| g.card(**id).controller == p).map(|id| value(g, me, *id)).sum();
        field + 5 * i64::from(g.player(p).life)
    };
    players.iter().copied().filter(|p| *p != me).max_by_key(|p| (power(*p), std::cmp::Reverse(p.0)))
}

// --- colors, names, types ---

const COLOR_NAMES: [&str; 5] = ["white", "blue", "black", "red", "green"];

/// How much each color is wanted: the colored symbols of what it holds, and a little of what is still in the library.
fn color_need(g: &Game, me: PlayerId) -> [i64; 5] {
    let p = g.player(me);
    let mut need = [0i64; 5];
    let mut add = |id: CardId, weight: i64| {
        let Some(cost) = &g.card(id).whole.mana_cost else { return };
        for s in &cost.symbols {
            for (c, n) in need.iter_mut().enumerate() {
                if s.colors().0 & (1 << c) != 0 {
                    *n += weight;
                }
            }
        }
    };
    for id in &p.hand {
        add(*id, 4);
    }
    for id in &p.library {
        add(*id, 1);
    }
    // the colors that its lands already make are needed less
    for id in g.battlefield.iter().filter(|id| g.card(**id).controller == me && is(g, **id, CoreType::Land)) {
        let colors = g.card(*id).rules.colors.0;
        for (c, n) in need.iter_mut().enumerate() {
            if colors & (1 << c) != 0 {
                *n -= 1;
            }
        }
    }
    need
}

fn color_of_text(text: &str) -> Option<usize> {
    let t = text.to_lowercase();
    COLOR_NAMES.iter().position(|c| *c == t).or(match t.as_str() {
        "w" => Some(0),
        "u" => Some(1),
        "b" => Some(2),
        "r" => Some(3),
        "g" => Some(4),
        _ => None,
    })
}

fn colors(g: &Game, d: &Decision) -> Vec<usize> {
    let need = color_need(g, d.player);
    let mut order: Vec<(i64, usize)> = d
        .choices
        .iter()
        .enumerate()
        .map(|(i, c)| match c {
            Choice::Text(t) => (color_of_text(t).map_or(-1000, |k| need[k]), i),
            _ => (-1000, i),
        })
        .collect();
    order.sort_by_key(|(n, i)| (std::cmp::Reverse(*n), *i));
    let take = if d.min == d.max { d.min } else { d.min.max(1) }.min(d.max).min(d.choices.len());
    fill(d, order.into_iter().take(take).map(|(_, i)| i).collect())
}

/// A name that hurts the opponents most: what they play most of, out of what is on the table and in the graveyards.
fn card_name(g: &Game, d: &Decision) -> Vec<usize> {
    let me = d.player;
    let mut seen: HashMap<&str, i64> = HashMap::new();
    for p in g.opponents(me) {
        let pl = g.player(p);
        let public = pl
            .graveyard
            .iter()
            .chain(&pl.exile)
            .copied()
            .chain(g.battlefield.iter().copied().filter(|id| g.card(*id).owner == p));
        for id in public {
            if is(g, id, CoreType::Land) {
                continue;
            }
            *seen.entry(g.name(id)).or_default() += 10 + mv(g, id);
        }
    }
    let worth = |c: &Choice| match c {
        Choice::Text(t) => seen.get(t.as_str()).copied().unwrap_or(0),
        _ => 0,
    };
    let best = (0..d.choices.len()).max_by_key(|i| (worth(&d.choices[*i]), std::cmp::Reverse(*i)));
    fill(d, best.into_iter().collect())
}

/// The type that most of its cards have.
fn kind(g: &Game, d: &Decision) -> Vec<usize> {
    let me = d.player;
    let p = g.player(me);
    let mine: Vec<(CardId, i64)> = g
        .battlefield
        .iter()
        .filter(|id| g.card(**id).controller == me)
        .map(|id| (*id, 2))
        .chain(p.hand.iter().map(|id| (*id, 1)))
        .collect();
    let count =
        |name: &str| -> i64 { mine.iter().filter(|(id, _)| g.card(*id).rules.types.has(name)).map(|(_, w)| *w).sum() };
    let best = (0..d.choices.len()).max_by_key(|i| match &d.choices[*i] {
        Choice::Text(t) => (count(t), std::cmp::Reverse(*i)),
        _ => (0, std::cmp::Reverse(*i)),
    });
    fill(d, best.into_iter().collect())
}

/// Which keyword is worth most to a creature.
fn keyword(d: &Decision) -> Vec<usize> {
    const BEST: [&str; 14] = [
        "double strike",
        "flying",
        "first strike",
        "lifelink",
        "deathtouch",
        "trample",
        "menace",
        "indestructible",
        "hexproof",
        "vigilance",
        "haste",
        "reach",
        "shroud",
        "fear",
    ];
    let rank = |c: &Choice| match c {
        Choice::Text(t) => BEST.iter().position(|k| t.to_lowercase().contains(k)).unwrap_or(BEST.len()),
        _ => BEST.len(),
    };
    let best = (0..d.choices.len()).min_by_key(|i| (rank(&d.choices[*i]), *i));
    fill(d, best.into_iter().collect())
}

/// Protection from what the opponents have most of.
pub(crate) fn protection(g: &Game, d: &Decision) -> Vec<usize> {
    let me = d.player;
    let mut counts = [0i64; 5];
    for id in
        g.battlefield.iter().filter(|id| g.card(**id).controller != me && g.card(**id).controller != PlayerId(255))
    {
        let colors = g.card(*id).rules.colors.0;
        let power = i64::from(g.card(*id).now.power.max(1)) * i64::from(is(g, *id, CoreType::Creature)) + 1;
        for (c, n) in counts.iter_mut().enumerate() {
            if colors & (1 << c) != 0 {
                *n += power;
            }
        }
    }
    let rank = |c: &Choice| match c {
        Choice::Text(t) | Choice::Mode(t) => color_of_text(t).map_or(-1, |k| counts[k]),
        _ => -1,
    };
    let best = (0..d.choices.len()).max_by_key(|i| (rank(&d.choices[*i]), std::cmp::Reverse(*i)));
    fill(d, best.into_iter().collect())
}

// --- amounts ---

pub(crate) fn numbers(d: &Decision) -> Vec<(usize, i32)> {
    d.choices
        .iter()
        .enumerate()
        .filter_map(|(i, c)| if let Choice::Number(n) = c { Some((i, *n)) } else { None })
        .collect()
}

pub(crate) fn largest(d: &Decision) -> Vec<usize> {
    let best = numbers(d).into_iter().max_by_key(|(i, n)| (*n, std::cmp::Reverse(*i))).map(|(i, _)| i);
    fill(d, best.into_iter().collect())
}

pub(crate) fn smallest(d: &Decision) -> Vec<usize> {
    let best = numbers(d).into_iter().min_by_key(|(i, n)| (*n, *i)).map(|(i, _)| i);
    fill(d, best.into_iter().collect())
}

fn draw_up_to(g: &Game, d: &Decision) -> Vec<usize> {
    // never more than the library holds: drawing from an empty one loses
    let room = i32::try_from(g.player(d.player).library.len().saturating_sub(1)).unwrap_or(i32::MAX);
    let best = numbers(d).into_iter().filter(|(_, n)| *n <= room).max_by_key(|(i, n)| (*n, std::cmp::Reverse(*i)));
    match best {
        Some((i, _)) => fill(d, vec![i]),
        None => smallest(d),
    }
}

/// How much of a divided effect this target gets.
fn share(g: &Game, d: &Decision, of: Target) -> Vec<usize> {
    let me = d.player;
    let Question::Share { .. } = d.question else { return fill(d, Vec::new()) };
    let n = numbers(d);
    let pick = |want: i32| {
        n.iter().find(|(_, v)| *v >= want).or_else(|| n.last()).map(|(i, _)| *i).into_iter().collect::<Vec<_>>()
    };
    let answer = match of {
        Target::Card(o) if g.card(o.id).controller != me => {
            // enough to kill it, and the rest to the others
            let c = g.card(o.id);
            pick((c.now.toughness - c.damage).max(1))
        }
        Target::Player(p) if p != me => pick(n.last().map_or(1, |(_, v)| (*v + 1) / 2)),
        _ => smallest(d),
    };
    fill(d, answer)
}

/// How much of a shield goes to this target: all of it for what is its own, none for what is not.
fn shield(d: &Decision, me: PlayerId, g: &Game, of: Target) -> Vec<usize> {
    let mine = match of {
        Target::Player(p) => p == me,
        Target::Card(o) => g.card(o.id).controller == me,
        Target::Ability(a) => a.you == me,
    };
    if mine { largest(d) } else { smallest(d) }
}

fn damage_source(g: &Game, d: &Decision) -> Vec<usize> {
    let me = d.player;
    let rank = |c: &Choice| match c {
        Choice::Card(id) => (controller(g, *id) != me, i64::from(g.card(*id).now.power)),
        _ => (false, 0),
    };
    let best = (0..d.choices.len()).max_by_key(|i| (rank(&d.choices[*i]), std::cmp::Reverse(*i)));
    fill(d, best.into_iter().collect())
}

fn counter_kind(d: &Decision) -> Vec<usize> {
    // what hurts least to lose: counters that are bad for the permanent, then any other, +1/+1 and loyalty last
    let rank = |c: &Choice| match c {
        Choice::Text(t) => {
            let t = t.to_lowercase();
            if t.contains("-1/-1") || t.contains("m1m1") || t.contains("minus") {
                0
            } else if t.contains("+1/+1") || t.contains("p1p1") || t.contains("loyalty") {
                2
            } else {
                1
            }
        }
        _ => 1,
    };
    let best = (0..d.choices.len()).min_by_key(|i| (rank(&d.choices[*i]), *i));
    fill(d, best.into_iter().collect())
}

/// Whether to say yes to a "may": almost always, but not for what costs it something it does not have to give.
fn may(g: &Game, d: &Decision, text: &str) -> usize {
    let t = text.to_lowercase();
    let me = d.player;
    let no = t.starts_with("sacrifice")
        || t.starts_with("make a sacrifice")
        || t.starts_with("bid more")
        || t.starts_with("end the turn")
        || t.starts_with("end the combat")
        || t.starts_with("destroy them")
        || t.starts_with("change the targets")
        || t.starts_with("change whom")
        || t.contains("have ") && t.contains(" shuffle") && !t.contains(&g.player(me).name.to_lowercase())
        || t.starts_with("tribute:")
        // what is repeated as often as it likes would never end once its library is empty
        || t.starts_with("repeat this") && g.player(me).library.is_empty();
    usize::from(no)
}

fn pay_unless(g: &Game, d: &Decision, text: &str, paid: bool) -> usize {
    if paid {
        return 1;
    }
    let life = g.player(d.player).life;
    // paying life to avoid a small loss is not worth it when little is left
    usize::from(text.to_lowercase().contains("life") && life <= 6)
}

fn enlist(g: &Game, d: &Decision) -> Vec<usize> {
    let me = d.player;
    let theirs: i64 = g
        .battlefield
        .iter()
        .filter(|id| g.card(**id).controller != me && is(g, **id, CoreType::Creature))
        .map(|id| i64::from(g.card(*id).now.power.max(0)))
        .sum();
    let safe = theirs * 2 < i64::from(g.player(me).life);
    let best = cards_of(d)
        .into_iter()
        .filter(|(_, id)| g.card(*id).now.power >= 2)
        .max_by_key(|(i, id)| (g.card(*id).now.power, std::cmp::Reverse(*i)));
    match best {
        Some((i, _)) if safe => fill(d, vec![i]),
        _ => fill(d, Vec::new()),
    }
}

/// Where an Aura goes: on its owner's best creature, or on the best of the others' if it is a curse.
fn attach_to(g: &Game, d: &Decision) -> Vec<usize> {
    let me = d.player;
    let curse = d.source.is_some_and(|id| g.card(id).rules.spell.as_ref().is_some_and(|e| e.is_harmful()));
    let ids: Vec<CardId> = cards_of(d).into_iter().map(|(_, id)| id).collect();
    let side: Vec<CardId> = ids.iter().copied().filter(|id| (controller(g, *id) != me) == curse).collect();
    let pool = if side.is_empty() { &ids } else { &side };
    fill(d, best(g, me, pool).map(|id| index_of(d, id)).into_iter().collect())
}

/// What `me` answers when the question is not one to try on a copy. `None`: leave it to the caller.
pub fn choose(g: &Game, d: &Decision, mem: &mut Memory) -> Option<Vec<usize>> {
    let me = d.player;
    let most = d.max.min(d.choices.len());
    let answer = match &d.question {
        Question::Mulligan => {
            let taken = *mem.slot(me);
            let answer = mulligan(g, d, taken);
            // yes is first, and means one more
            if answer == [0] {
                *mem.slot(me) += 1;
            }
            answer
        }
        Question::Bottom => {
            let answer = bottom_answer(g, d);
            *mem.slot(me) = 0;
            answer
        }
        Question::Target { harmful, .. } => targets(g, d, *harmful),
        Question::Find(what) => find(g, d, what),
        Question::Discard => discard(g, d),
        Question::Sacrifice => cheapest_cards(g, d, d.min),
        Question::Pay(how) => paying(g, d, *how),
        Question::ScryBottom => scry_away(g, d, false),
        Question::Surveil => scry_away(g, d, true),
        Question::ScryTop => scry_order(g, d),
        Question::Arrange | Question::OrderTriggers | Question::OrderCopies => (0..most).collect(),
        Question::Mode => fill(d, (0..d.min.max(1).min(most)).collect()),
        Question::X if g.naming.borrow().life => number::life(g, d),
        Question::X | Question::Times(_) | Question::MoreMana { .. } => largest(d),
        Question::DrawUpTo => draw_up_to(g, d),
        Question::Extra(_)
        | Question::Miracle
        | Question::Untap
        | Question::PayTrigger(_)
        | Question::DiscardInstead => {
            vec![0]
        }
        Question::Gift => Vec::new(),
        // a hand that it would not keep is exchanged for another one of the same size
        Question::May(text) if text == rf_engine::decide::SERUM_POWDER => mulligan(g, d, *mem.slot(me)),
        Question::May(text) => vec![may(g, d, text)],
        Question::PayUnless { text, paid, .. } => vec![pay_unless(g, d, text, *paid)],
        Question::PayAttack(_) => vec![0],
        Question::Enlist(_) => enlist(g, d),
        Question::Assist
        | Question::Band(_)
        | Question::Door(_)
        | Question::Splice
        | Question::RollAgain
        | Question::ChangeRoll => fill(d, Vec::new()),
        Question::Help => smallest(d),
        Question::OneCost => vec![0],
        Question::AbilityCost => vec![0],
        Question::Protection => protection(g, d),
        Question::Keyword => keyword(d),
        Question::ManaColor => colors(g, d),
        Question::CardName => card_name(g, d),
        Question::Choose(Wanted::Colors) => colors(g, d),
        Question::Choose(Wanted::Type) => kind(g, d),
        Question::Choose(Wanted::Name) => card_name(g, d),
        Question::Choose(Wanted::Objects) => objects(g, d),
        Question::Who => {
            let players: Vec<PlayerId> =
                d.choices.iter().filter_map(|c| if let Choice::Player(p) = c { Some(*p) } else { None }).collect();
            let pick = strongest_opponent(g, me, &players).or_else(|| players.first().copied());
            let at = pick.and_then(|p| d.choices.iter().position(|c| *c == Choice::Player(p)));
            fill(d, at.into_iter().collect())
        }
        Question::KeepLegend => best_cards(g, d, 1),
        Question::UntapSome => best_cards(g, d, most),
        Question::OpeningHand => fill(d, (0..d.choices.len()).collect()),
        Question::DamageSource | Question::Source => damage_source(g, d),
        Question::Share { of, .. } => share(g, d, *of),
        Question::Shield { of, .. } => shield(d, me, g, *of),
        Question::CounterKind => counter_kind(d),
        Question::AttachTo => attach_to(g, d),
        // what its own text says is better, and what happens to a copy is the rules' business
        Question::KeepTargets { .. } => vec![1],
        // the first way offered, and nothing if it is optional and not worth it is for the search to find
        Question::PlayAs => fill(d, (0..d.min.max(usize::from(!d.choices.is_empty()))).collect()),
        _ => return None,
    };
    d.allows(&answer).then_some(answer)
}

/// Cards or players to choose, for what the effect does to them.
fn objects(g: &Game, d: &Decision) -> Vec<usize> {
    let me = d.player;
    let cards = cards_of(d);
    let want = d.min.max(1).min(d.max).min(d.choices.len());
    if cards.is_empty() {
        let players: Vec<PlayerId> =
            d.choices.iter().filter_map(|c| if let Choice::Player(p) = c { Some(*p) } else { None }).collect();
        let pick = strongest_opponent(g, me, &players).or_else(|| players.first().copied());
        let at = pick.and_then(|p| d.choices.iter().position(|c| *c == Choice::Player(p)));
        return fill(d, at.into_iter().collect());
    }
    let theirs: Vec<(usize, CardId)> = cards.iter().copied().filter(|(_, id)| controller(g, *id) != me).collect();
    let pool = if theirs.is_empty() { cards } else { theirs };
    let mut ids: Vec<CardId> = pool.iter().map(|(_, id)| *id).collect();
    ids.sort_by_key(|id| (std::cmp::Reverse(value(g, me, *id)), id.0));
    fill(d, ids.into_iter().take(want).map(|id| index_of(d, id)).collect())
}
