//! The position valued in one currency, life points ("everything valued in life"), so that trade-offs are real
//! comparisons: is a card in hand worth more than the damage a creature would do, is a point of life worth more than
//! a card? General and simple on purpose: no card and no interaction is scored on its own (card sense is to come
//! from Forge's own AI hints in the card scripts).
//!
//! The value of a position for `me` is `value(me) - sum(weight * value(opponent))`, each side counting:
//!
//! - **Life**: a point is 1; the points up to [`Rates::low_life`] count [`Rates::low_mult`] times. Poison is a second
//!   pool of ten, each remaining counter being [`Rates::poison`] life, with the same extra weight when low.
//! - **Hand**: each card is worth [`Rates::card_mv`] (0.4) x its mana value, at least [`Rates::card_min`]; an instant or a
//!   card with flash that can be paid for with the mana at hand is worth [`Rates::hold`] more; only as many cards as
//!   the maximum hand size count. A spell that says it deals damage to a player is worth at least the life that it
//!   could still take from the opponent with the least (so burn waits for a use that is worth more than the card). For an opponent only the number of cards is known: each is worth the average of
//!   what is left in their hand and library together (their decklist is public; where those cards are is not looked at).
//! - **Creatures**: [`Rates::threat_turns`] x the damage they would deal, which is their power (twice with double
//!   strike) x the share that gets through (all of it if the other side has nothing that could block it, otherwise
//!   [`Rates::unblocked`], or [`Rates::trample`] / [`Rates::evasive`] for trample, flying, menace, fear, ...; none for a
//!   creature that cannot attack; doubled with infect and with lifelink, which gain life too); plus
//!   [`Rates::defend_turns`] x the damage they could block: their toughness, at most the power of the other side's
//!   strongest attacker (a third of it if the other side has no creature that could attack, deathtouch counts as the
//!   whole); plus [`Rates::body`] for being a body, [`Rates::creature_mv`] x mana value, and [`Rates::keyword`] for
//!   each of deathtouch, first strike, indestructible, hexproof (or shroud).
//! - **Mana**: the mana that the permanents make, each point worth [`Rates::mana_short`] while the side makes less than
//!   its most expensive spell costs (for the AI itself: the dearest spell in its own deck), [`Rates::mana_enough`]
//!   beyond that, and [`Rates::color`] for each source of a color that its deck needs. The lands themselves count only
//!   through this.
//! - **Other permanents**: [`Rates::permanent_mv`] x mana value, at least [`Rates::floor`]; planeswalkers
//!   [`Rates::loyalty`] a loyalty counter more.
//!
//! In a game of several players the opponent with the most on the table (all but life) counts fully, the others
//! [`Rates::other_opp`] each. A player at or below 0 life, or with ten poison counters, is out: [`LOSS`].

use forge_cards::CoreType;
use forge_engine::rules::{Amount, Base, CardRules, CounterKind, Kw, Op};
use forge_engine::state::{CardId, Game, PlayerId};

use crate::eval::{DeckStats, counters, mana_made, mana_value, poison_counters};

/// What a lost game is worth, in life points, less one for each turn it took to lose.
pub const LOSS: f64 = 100_000.0;

/// The exchange rates: how many life points each thing is worth. One struct, to be tuned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rates {
    pub low_life: f64,
    pub low_mult: f64,
    pub poison: f64,
    pub card_mv: f64,
    pub card_min: f64,
    pub hold: f64,
    pub threat_turns: f64,
    pub defend_turns: f64,
    pub unblocked: f64,
    pub trample: f64,
    pub evasive: f64,
    pub body: f64,
    pub creature_mv: f64,
    pub keyword: f64,
    pub mana_short: f64,
    pub mana_enough: f64,
    pub color: f64,
    pub permanent_mv: f64,
    pub floor: f64,
    pub loyalty: f64,
    pub other_opp: f64,
    /// How much better than passing an action has to make the position, in life points.
    pub margin: f64,
    /// The scale of the logistic that turns a difference in life points into a chance of winning.
    pub scale: f64,
}

impl Default for Rates {
    fn default() -> Self {
        Self {
            low_life: 10.0,
            low_mult: 2.0,
            poison: 2.0,
            card_mv: 0.4,
            card_min: 1.0,
            hold: 1.0,
            threat_turns: 2.0,
            defend_turns: 1.0,
            unblocked: 0.5,
            trample: 0.75,
            evasive: 0.9,
            body: 0.5,
            creature_mv: 0.3,
            keyword: 1.0,
            mana_short: 3.0,
            mana_enough: 1.6,
            color: 1.0,
            permanent_mv: 1.0,
            floor: 0.5,
            loyalty: 0.7,
            other_opp: 0.5,
            margin: 0.5,
            scale: 14.0,
        }
    }
}

impl Rates {
    /// Sets the rate called `name` (the field's name), for the command line.
    pub fn set(&mut self, name: &str, v: f64) -> Result<(), String> {
        let slot = match name {
            "low_life" => &mut self.low_life,
            "low_mult" => &mut self.low_mult,
            "poison" => &mut self.poison,
            "card_mv" => &mut self.card_mv,
            "card_min" => &mut self.card_min,
            "hold" => &mut self.hold,
            "threat_turns" => &mut self.threat_turns,
            "defend_turns" => &mut self.defend_turns,
            "unblocked" => &mut self.unblocked,
            "trample" => &mut self.trample,
            "evasive" => &mut self.evasive,
            "body" => &mut self.body,
            "creature_mv" => &mut self.creature_mv,
            "keyword" => &mut self.keyword,
            "mana_short" => &mut self.mana_short,
            "mana_enough" => &mut self.mana_enough,
            "color" => &mut self.color,
            "permanent_mv" => &mut self.permanent_mv,
            "floor" => &mut self.floor,
            "loyalty" => &mut self.loyalty,
            "other_opp" => &mut self.other_opp,
            "margin" => &mut self.margin,
            "scale" => &mut self.scale,
            _ => return Err(format!("no rate called {name}")),
        };
        *slot = v;
        Ok(())
    }
}

/// What the other side has that a player's creatures meet.
#[derive(Clone, Copy, Default)]
struct Wall {
    /// Creatures that could block.
    blockers: i64,
    /// Of those, the ones that block fliers.
    reach: i64,
    /// The strongest creature that could attack.
    power: i64,
    attackers: i64,
}

fn creature(g: &Game, id: CardId) -> bool {
    g.card(id).rules.is(CoreType::Creature)
}

fn can_attack(g: &Game, id: CardId) -> bool {
    let c = g.card(id);
    !c.now.kws.has(Kw::Defender) && !c.now.kws.has(Kw::CantAttack) && !(c.now.kws.has(Kw::StaysTapped) && c.tapped)
}

fn walls(g: &Game) -> Vec<(PlayerId, Wall)> {
    let mut out: Vec<(PlayerId, Wall)> = g.alive().into_iter().map(|p| (p, Wall::default())).collect();
    for id in g.battlefield.iter().copied().filter(|id| creature(g, *id)) {
        let c = g.card(id);
        let Some((_, w)) = out.iter_mut().find(|(p, _)| *p == c.controller) else { continue };
        if !c.now.kws.has(Kw::CantBlock) {
            w.blockers += 1;
            if c.now.kws.has(Kw::Flying) || c.now.kws.has(Kw::Reach) {
                w.reach += 1;
            }
        }
        if can_attack(g, id) {
            w.attackers += 1;
            w.power = w.power.max(i64::from(c.now.power));
        }
    }
    out
}

/// What everything the other players have is like, for one player's creatures.
fn against(all: &[(PlayerId, Wall)], p: PlayerId) -> Wall {
    let mut w = Wall::default();
    for (q, o) in all {
        if *q != p {
            w.blockers += o.blockers;
            w.reach += o.reach;
            w.power = w.power.max(o.power);
            w.attackers += o.attackers;
        }
    }
    w
}

fn mana_value_of(g: &Game, id: CardId) -> f64 {
    mana_value(&g.card(id).rules) as f64
}

fn creature_value(g: &Game, id: CardId, foe: &Wall, r: &Rates) -> f64 {
    let c = g.card(id);
    let kw = |k: Kw| c.now.kws.has(k);
    let power = f64::from(c.now.power.max(0));
    let toughness = f64::from(c.now.toughness.max(0));
    let mut threat = 0.0;
    if can_attack(g, id) {
        let hits = if kw(Kw::DoubleStrike) { 2.0 * power } else { power };
        let flier = kw(Kw::Flying) || kw(Kw::Horsemanship);
        let able = if kw(Kw::Unblockable) || kw(Kw::Shadow) {
            0
        } else if flier {
            foe.reach
        } else {
            foe.blockers
        };
        let share = if able == 0 {
            1.0
        } else if kw(Kw::Trample) {
            r.trample
        } else if flier || kw(Kw::Fear) || kw(Kw::Intimidate) || kw(Kw::Skulk) {
            r.evasive
        } else if kw(Kw::Menace) {
            (r.unblocked + r.evasive) / 2.0
        } else {
            r.unblocked
        };
        let mut v = r.threat_turns * hits * share;
        if kw(Kw::Lifelink) {
            v *= 2.0;
        }
        if kw(Kw::Infect) {
            v *= 2.0;
        }
        threat = v;
    }
    let mut defense = 0.0;
    if !kw(Kw::CantBlock) {
        let strongest = foe.power.max(1) as f64;
        let absorbs = if kw(Kw::Deathtouch) { strongest } else { toughness.min(strongest) };
        defense = r.defend_turns * absorbs * if foe.attackers == 0 { 1.0 / 3.0 } else { 1.0 };
    }
    let mut extras = r.body + r.creature_mv * mana_value_of(g, id);
    for k in [Kw::Deathtouch, Kw::FirstStrike, Kw::Indestructible] {
        if kw(k) {
            extras += r.keyword;
        }
    }
    if kw(Kw::Hexproof) || kw(Kw::Shroud) {
        extras += r.keyword;
    }
    threat + defense + extras
}

/// Life, with the points below the threshold counting more.
fn life_points(points: f64, r: &Rates) -> f64 {
    let low = points.min(r.low_life).max(0.0);
    low * r.low_mult + (points - r.low_life).max(0.0)
}

fn player_life(g: &Game, p: PlayerId, r: &Rates) -> f64 {
    let poison_left = (10 - poison_counters(g, p)).max(0) as f64;
    let poison_rates = Rates { low_life: r.low_life / 2.0, ..*r };
    life_points(f64::from(g.player(p).life), r) + r.poison * life_points(poison_left, &poison_rates)
}

fn card_worth(mv: f64, r: &Rates) -> f64 {
    (r.card_mv * mv).max(r.card_min)
}

fn whole_mv(g: &Game, id: CardId) -> f64 {
    g.card(id).whole.mana_cost.as_ref().map_or(0.0, |m| f64::from(m.mana_value()))
}

/// The mana that `p` could spend now.
fn mana_at_hand(g: &Game, p: PlayerId) -> f64 {
    let pool = g.player(p).pool.len() as i64;
    let free: i64 = g
        .battlefield
        .iter()
        .copied()
        .filter(|id| g.card(*id).controller == p && !g.card(*id).tapped)
        .map(|id| mana_made(&g.card(id).rules).0.max(0))
        .sum();
    (pool + free) as f64
}

/// The most damage that a spell can deal to a player, if it says so in plain numbers: what a burn spell could still do
/// from the hand, whatever the board is like.
fn burn(rules: &CardRules) -> i64 {
    let Some(spell) = &rules.spell else { return 0 };
    let hits_players = |e: &forge_engine::rules::Effect| {
        e.target
            .as_ref()
            .is_some_and(|t| t.filter.0.iter().any(|a| matches!(a.base, Base::Any | Base::Player | Base::Opponent)))
    };
    spell
        .chain()
        .filter_map(|e| match &e.op {
            Op::Damage { amount: Amount::Fixed(n), .. } if hits_players(e) => Some(i64::from(*n)),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

fn hand_value(g: &Game, me: PlayerId, p: PlayerId, r: &Rates) -> f64 {
    let pl = g.player(p);
    if p == me {
        let mana = mana_at_hand(g, p);
        // the opponent that burn would be aimed at: the one with the least life
        let target = g.alive().into_iter().filter(|q| *q != p).map(|q| g.player(q).life).min();
        let mut worth: Vec<f64> = pl
            .hand
            .iter()
            .map(|id| {
                let c = g.card(*id);
                let mv = whole_mv(g, *id);
                let quick = c.whole.is(CoreType::Instant) || c.whole.kws.has(Kw::Flash);
                let held = card_worth(mv, r) + if quick && mv > 0.0 && mv <= mana { r.hold } else { 0.0 };
                // a burn spell is worth at least the life it could still take: casting it at the face of someone
                // who is not near death only turns the card into the same points, so it waits for a better use
                let damage = target.map_or(0.0, |life| {
                    let n = burn(&c.whole) as f64;
                    life_points(f64::from(life), r) - life_points(f64::from(life) - n, r)
                });
                held.max(damage)
            })
            .collect();
        worth.sort_by(|a, b| b.total_cmp(a));
        let keep = pl.max_hand.map_or(worth.len(), |m| m.max(0) as usize);
        worth.iter().take(keep).sum()
    } else {
        // unknown cards: the average of what is left of the deck, wherever those cards are
        let n = pl.hand.len() + pl.library.len();
        if n == 0 {
            return 0.0;
        }
        let total: f64 = pl.hand.iter().chain(&pl.library).map(|id| card_worth(whole_mv(g, *id), r)).sum();
        pl.hand.len() as f64 * total / n as f64
    }
}

/// The mana of one side, valued: `stats` tells what it needs, if that is known.
fn mana_total(g: &Game, p: PlayerId, stats: Option<&DeckStats>, r: &Rates) -> f64 {
    let (mut total, mut counts) = (0i64, [0i64; 5]);
    for id in g.battlefield.iter().copied().filter(|id| g.card(*id).controller == p) {
        let (made, colors) = mana_made(&g.card(id).rules);
        total += made.max(0);
        for (c, n) in counts.iter_mut().enumerate() {
            if made > 0 && colors & (1 << c) != 0 {
                *n += 1;
            }
        }
    }
    match stats {
        Some(s) => {
            let short = total.min(s.cost) as f64;
            let colors: i64 = counts.iter().zip(s.pips).map(|(n, most)| (*n).min(most)).sum();
            short * r.mana_short + (total - s.cost).max(0) as f64 * r.mana_enough + colors as f64 * r.color
        }
        None => total as f64 * (r.mana_short + r.mana_enough) / 2.0,
    }
}

fn board_value(g: &Game, p: PlayerId, foe: &Wall, r: &Rates) -> f64 {
    let mut v = 0.0;
    for id in g.battlefield.iter().copied().filter(|id| g.card(*id).controller == p) {
        let c = g.card(id);
        if c.rules.is(CoreType::Creature) {
            v += creature_value(g, id, foe, r);
        } else if c.rules.is(CoreType::Land) {
            // through the mana only
        } else if c.rules.types.subtypes.iter().any(|t| t == "Aura") && c.attached_to.is_some() {
            // it gives its worth to what it is on
        } else {
            v += (r.permanent_mv * mana_value_of(g, id)).max(r.floor);
            if c.rules.is(CoreType::Planeswalker) {
                v += r.loyalty * counters(g, id, &CounterKind::Loyalty) as f64;
            }
        }
    }
    v
}

/// One player's side: what they have apart from life, and their life.
fn side(g: &Game, me: PlayerId, p: PlayerId, stats: &DeckStats, all: &[(PlayerId, Wall)], r: &Rates) -> (f64, f64) {
    let foe = against(all, p);
    let mana = mana_total(g, p, (p == me).then_some(stats), r);
    (hand_value(g, me, p, r) + board_value(g, p, &foe, r) + mana, player_life(g, p, r))
}

/// The position for `me` in life points, higher is better.
pub fn value(g: &Game, me: PlayerId, stats: &DeckStats, r: &Rates) -> f64 {
    let turn = f64::from(g.turn);
    if let Some(winner) = g.winner {
        return if winner == Some(me) { LOSS - turn } else { -LOSS + turn };
    }
    if g.player(me).lost || g.player(me).life <= 0 || poison_counters(g, me) >= 10 {
        return -LOSS + turn;
    }
    let all = walls(g);
    let (mine, my_life) = side(g, me, me, stats, &all, r);
    let mut theirs: Vec<(f64, f64)> = Vec::new();
    for p in g.alive().into_iter().filter(|p| *p != me) {
        if g.player(p).life <= 0 || poison_counters(g, p) >= 10 {
            theirs.push((0.0, -LOSS / 10.0));
        } else {
            theirs.push(side(g, me, p, stats, &all, r));
        }
    }
    // the one with the most on the table counts fully
    let danger = theirs.iter().enumerate().max_by(|a, b| a.1.0.total_cmp(&b.1.0)).map(|(i, _)| i);
    let mut value = mine + my_life;
    for (i, (assets, life)) in theirs.iter().enumerate() {
        let weight = if Some(i) == danger { 1.0 } else { r.other_opp };
        value -= weight * (assets + life);
    }
    value
}

/// [`value`] in hundredths of a life point, for [`crate::eval::Eval::score`].
pub fn score(g: &Game, me: PlayerId, stats: &DeckStats, r: &Rates) -> i64 {
    (value(g, me, stats, r) * 100.0).round() as i64
}

/// The chance to win that the position is worth: a logistic of the value, starting from an even share of the game.
pub fn chance(g: &Game, me: PlayerId, stats: &DeckStats, r: &Rates) -> f64 {
    let others = g.alive().len().saturating_sub(1).max(1) as f64;
    let prior = -others.ln();
    1.0 / (1.0 + (-(value(g, me, stats, r) / r.scale + prior)).exp())
}
