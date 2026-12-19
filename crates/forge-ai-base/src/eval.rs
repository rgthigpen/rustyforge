//! How good a position is for one player: Forge's `GameStateEvaluator` and `CreatureEvaluator`.
//!
//! Only what that player may know is looked at: opponents' hands count by size, libraries not at all.

use forge_cards::CoreType;
use forge_engine::rules::{CardRules, CounterKind, Kw, Op, Zone};
use forge_engine::state::{CardId, Game, PlayerId};

/// A score that means "won", less one point for every turn it takes (Forge: `GAME_OVER_TURN_PENALTY`).
const WON: i64 = 1 << 40;
const TURN_PENALTY: i64 = 1000;

pub fn is_won(score: i64) -> bool {
    score > WON / 2
}

pub(crate) fn mana_value(rules: &CardRules) -> i64 {
    rules.mana_cost.as_ref().map_or(0, |m| i64::from(m.mana_value()))
}

pub(crate) fn counters(g: &Game, id: CardId, kind: &CounterKind) -> i64 {
    g.card(id).counters.iter().filter(|(k, _)| k == kind).map(|(_, n)| i64::from(*n)).sum()
}

fn magnitude(rules: &CardRules, keyword: &str) -> i64 {
    let prefix = format!("{keyword}:");
    rules.named.iter().filter_map(|n| n.name.strip_prefix(&prefix)?.parse::<i64>().ok()).sum()
}

pub(crate) fn poison_counters(g: &Game, p: PlayerId) -> i64 {
    let poison = |k: &CounterKind| matches!(k, CounterKind::Named(n) if &**n == "POISON");
    g.player(p).counters.iter().filter(|(k, _)| poison(k)).map(|(_, n)| i64::from(*n)).sum()
}

/// Java: `CreatureEvaluator.evaluateCreature`, for what the rules engine knows about a creature.
pub fn creature_value(g: &Game, id: CardId) -> i64 {
    let c = g.card(id);
    let kw = |k: Kw| c.now.kws.has(k);
    let mut value = 80;
    if !c.token {
        value += 20;
    }
    let mut power = i64::from(c.now.power);
    let toughness = i64::from(c.now.toughness);
    let has = |name: &str| c.rules.named.iter().any(|n| &*n.name == name);
    if has("Prevent all combat damage that would be dealt by CARDNAME.")
        || has("Prevent all damage that would be dealt by CARDNAME.")
    {
        power = 0;
    }
    value += power * 15 + toughness * 10;
    value += mana_value(&c.rules) * 5;

    if kw(Kw::Flying) || kw(Kw::Horsemanship) {
        value += power * 10;
    }
    if kw(Kw::Unblockable) || kw(Kw::Shadow) {
        value += power * 10;
    } else {
        if kw(Kw::Fear) || kw(Kw::Intimidate) {
            value += power * 6;
        }
        if kw(Kw::Menace) {
            value += power * 4;
        }
        if kw(Kw::Skulk) {
            value += power * 3;
        }
    }
    if power > 0 {
        if kw(Kw::DoubleStrike) {
            value += 10 + power * 15;
        } else if kw(Kw::FirstStrike) {
            value += 10 + power * 5;
        }
        if kw(Kw::Deathtouch) {
            value += 25;
        }
        if kw(Kw::Lifelink) {
            value += power * 10;
        }
        if power > 1 && kw(Kw::Trample) {
            value += (power - 1) * 5;
        }
        if kw(Kw::Vigilance) {
            value += power * 5 + toughness * 5;
        }
        if kw(Kw::Infect) {
            value += power * 15;
        } else if kw(Kw::Wither) {
            value += power * 10;
        }
        value += magnitude(&c.rules, "Toxic") * 5;
        value += magnitude(&c.rules, "Afflict") * 5;
    }
    value += magnitude(&c.rules, "Annihilator") * 50;
    value += magnitude(&c.rules, "Bushido") * 16;
    value += magnitude(&c.rules, "Flanking") * 15;
    value += magnitude(&c.rules, "Exalted") * 15;
    value += magnitude(&c.rules, "Melee") * 18;
    value += magnitude(&c.rules, "Prowess") * 5;
    if kw(Kw::Reach) && !kw(Kw::Flying) {
        value += 5;
    }
    if kw(Kw::Indestructible) {
        value += 70;
    }
    if kw(Kw::Hexproof) {
        value += 35;
    } else if kw(Kw::Shroud) {
        value += 30;
    }
    if kw(Kw::Defender) {
        value -= power * 9 + 40;
    }
    if kw(Kw::CantAttack) && kw(Kw::CantBlock) {
        value = 50 + mana_value(&c.rules) * 5;
    } else if kw(Kw::CantBlock) || kw(Kw::MustAttack) {
        value -= 10;
    }
    if !c.tapped {
        value += 1;
    }
    let stuns = counters(g, id, &CounterKind::Stun);
    if kw(Kw::StaysTapped) && c.tapped {
        value = 50 + mana_value(&c.rules) * 5;
    } else {
        value -= 10 * stuns;
    }
    // abilities it can use: a little more than nothing, a little less if it costs the creature itself
    for a in c.rules.activated.iter().filter(|a| !a.is_mana && a.zone == Zone::Battlefield) {
        value += if a.cost.uses_up_source() { -10 } else { 10 };
    }
    if c.rules.activated.iter().any(|a| a.is_mana) {
        value += 10;
    }
    if kw(Kw::Phasing) {
        value -= (value / 2).max(20);
    }
    value
}

/// Mana a permanent makes: how much at most, and the colors it can make as a bit for each of white to green.
pub(crate) fn mana_made(rules: &CardRules) -> (i64, u8) {
    let (mut most, mut colors) = (0, 0u8);
    for a in rules.activated.iter().filter(|a| a.is_mana) {
        let Op::Mana(p) = &a.effect.op else { continue };
        let amount = match &p.amount {
            forge_engine::rules::Amount::Fixed(n) => i64::from(*n),
            _ => 1,
        };
        let (n, set) = match &p.kinds {
            forge_engine::rules::Kinds::One(set) | forge_engine::rules::Kinds::Each(set) => (amount, *set),
            forge_engine::rules::Kinds::Different(set) => (amount, *set),
            forge_engine::rules::Kinds::Fixed(kinds) => {
                (kinds.len() as i64 * amount, kinds.iter().fold(0, |s, k| s | 1u8 << k))
            }
            _ => (amount, 0x1f),
        };
        // paying mana to get mana is not a gain
        most = most.max(n - i64::from(a.cost.mana.mana_value()));
        colors |= set & 0x1f;
    }
    (most, colors)
}

/// Java: `GameStateEvaluator.evaluateLand`.
pub fn land_value(rules: &CardRules) -> i64 {
    let (made, colors) = mana_made(rules);
    let mut value = 3 + 100 * made + 3 * i64::from(colors.count_ones());
    for a in rules.activated.iter().filter(|a| !a.is_mana && a.zone == Zone::Battlefield) {
        value += if a.cost.uses_up_source() { 10 } else { 50 };
    }
    value + 6 * rules.statics.len() as i64
}

/// What an AI player knows about its own deck, for judging its lands (Java: `AiDeckStatistics`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeckStats {
    /// The most pips of each color that one spell has.
    pub pips: [i64; 5],
    /// The highest mana value of a spell.
    pub cost: i64,
}

impl DeckStats {
    /// From every card this player owns that is not on the stack: their own deck is no secret from them.
    pub fn of(g: &Game, p: PlayerId) -> Self {
        let pl = g.player(p);
        let cards = [&pl.hand, &pl.library, &pl.graveyard, &pl.exile].into_iter().flatten().copied();
        let on_field = g.battlefield.iter().copied().filter(|id| g.card(*id).owner == p);
        let mut stats = Self::default();
        for id in cards.chain(on_field) {
            let rules = &g.card(id).whole;
            if rules.is(CoreType::Land) {
                continue;
            }
            let Some(cost) = &rules.mana_cost else { continue };
            stats.cost = stats.cost.max(i64::from(cost.mana_value()));
            let mut pips = [0i64; 5];
            for s in &cost.symbols {
                for (c, pip) in pips.iter_mut().enumerate() {
                    if s.colors().0 & (1 << c) != 0 {
                        *pip += 1;
                    }
                }
            }
            for (most, pip) in stats.pips.iter_mut().zip(pips) {
                *most = (*most).max(pip);
            }
        }
        stats
    }
}

/// Java: `GameStateEvaluator.evalManaBase`.
fn mana_base(g: &Game, me: PlayerId, stats: &DeckStats) -> i64 {
    let (mut total, mut counts) = (0, [0i64; 5]);
    for id in g.battlefield.iter().copied().filter(|id| g.card(*id).controller == me) {
        let (made, colors) = mana_made(&g.card(id).rules);
        total += made;
        for (c, n) in counts.iter_mut().enumerate() {
            if colors & (1 << c) != 0 {
                *n += 1;
            }
        }
    }
    let mut value: i64 = counts.iter().zip(stats.pips).map(|(n, most)| (*n).min(most) * 100).sum();
    value += total.min(stats.cost) * 100;
    value + (total - stats.cost).max(0) * 5
}

/// Java: `GameStateEvaluator.evalCard`.
fn permanent_value(g: &Game, id: CardId) -> i64 {
    let c = g.card(id);
    if c.rules.is(CoreType::Creature) {
        return creature_value(g, id);
    }
    if c.rules.is(CoreType::Land) {
        return land_value(&c.rules);
    }
    // an Aura, or Equipment that is attached, gives its value to what it is on
    if c.rules.types.subtypes.iter().any(|t| t == "Aura") && c.attached_to.is_some() {
        return 0;
    }
    let mut value = 50 + 30 * mana_value(&c.rules);
    if c.rules.is(CoreType::Planeswalker) {
        value += 2 * counters(g, id, &CounterKind::Loyalty);
    }
    value
}

/// How good the position is for `me`: the higher the better. A won game is worth more the sooner it is won.
pub fn score(g: &Game, me: PlayerId, stats: &DeckStats) -> i64 {
    if let Some(winner) = g.winner {
        return if winner == Some(me) {
            WON - i64::from(g.turn) * TURN_PENALTY
        } else {
            -WON + i64::from(g.turn) * TURN_PENALTY
        };
    }
    if g.player(me).lost {
        return -WON + i64::from(g.turn) * TURN_PENALTY;
    }
    let mut score = 0;
    let (mut their_life, mut their_players) = (0, 0);
    for p in g.alive() {
        let cards = g.player(p).hand.len() as i64;
        let poison = poison_counters(g, p);
        if p == me {
            let kept = g.player(p).max_hand.map_or(cards, |m| cards.min(i64::from(m)));
            score += cards + 4 * kept;
            score += 2 * i64::from(g.player(p).life);
            score -= 5 * poison;
        } else {
            score -= 4 * cards;
            their_life += i64::from(g.player(p).life);
            their_players += 1;
            score += 5 * poison;
        }
    }
    if their_players > 0 {
        score -= 2 * their_life / their_players;
    }
    score += mana_base(g, me, stats);
    for id in g.battlefield.iter().copied() {
        let value = permanent_value(g, id);
        if g.card(id).controller == me { score += value } else { score -= value }
    }
    score
}

/// Which measure of a position the AI uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Eval {
    /// Forge's `GameStateEvaluator`, ported ([`score`]).
    Forge,
    /// Everything valued in life points ([`crate::life`]).
    Life(crate::life::Rates),
}

/// The measure that the AI has unless it is told another: life points.
impl Default for Eval {
    fn default() -> Self {
        Self::Life(crate::life::Rates::default())
    }
}

impl Eval {
    /// The score of a position for `me`, in whole points: Forge's points, or hundredths of a life point.
    pub fn score(&self, g: &Game, me: PlayerId, stats: &DeckStats) -> i64 {
        match self {
            Self::Forge => score(g, me, stats),
            Self::Life(r) => crate::life::score(g, me, stats, r),
        }
    }

    /// How much better than passing an action has to make the position, in the points of [`Eval::score`].
    pub fn margin(&self) -> i64 {
        match self {
            Self::Forge => crate::MARGIN,
            Self::Life(r) => (r.margin * 100.0).round() as i64,
        }
    }

    /// What a game at the horizon is worth to `me`, from 0 to 1, if nobody has won yet.
    pub fn chance(&self, g: &Game, me: PlayerId, stats: &DeckStats) -> f64 {
        match self {
            Self::Forge => 1.0 / (1.0 + (-(score(g, me, stats) as f64) / crate::playout::SCALE).exp()),
            Self::Life(r) => crate::life::chance(g, me, stats, r),
        }
    }
}
