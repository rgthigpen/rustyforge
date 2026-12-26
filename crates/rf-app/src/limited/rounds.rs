//! Three rounds of best-of-three matches at the table of an event: who plays whom, and who stands where.
//!
//! All three rounds are played whatever the results. The first round pairs at random; later ones by record (Swiss),
//! nobody meeting the same player twice if that can be avoided, and with an odd number of players one has a bye
//! (a won match, 2-0), never the same one twice if that can be avoided. Forge has no rounds for a draft; this is the
//! app's own.

use rf_engine::rng::JavaRandom;
use serde::{Deserialize, Serialize};

/// How many rounds an event has.
pub const ROUNDS: usize = 3;

/// One match: two seats (`b` is `None` for a bye), the games each has won, and whether it has been played.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pairing {
    pub a: usize,
    pub b: Option<usize>,
    pub wins: [u8; 2],
    pub done: bool,
}

impl Pairing {
    pub fn seats(&self) -> impl Iterator<Item = usize> {
        std::iter::once(self.a).chain(self.b)
    }

    /// The seat the other one plays against, if `seat` is in it.
    pub fn against(&self, seat: usize) -> Option<Option<usize>> {
        if self.a == seat {
            Some(self.b)
        } else if self.b == Some(seat) {
            Some(Some(self.a))
        } else {
            None
        }
    }

    /// Which side won: `Some(0)` for `a`, `Some(1)` for `b`, `None` for a match that is tied or not played.
    pub fn winner(&self) -> Option<usize> {
        if !self.done || self.wins[0] == self.wins[1] {
            return None;
        }
        Some(usize::from(self.wins[1] > self.wins[0]))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Round {
    pub matches: Vec<Pairing>,
}

impl Round {
    pub fn all_done(&self) -> bool {
        self.matches.iter().all(|m| m.done)
    }
}

/// The cheapest pairing found so far: its cost (meetings again, distance apart) and the pairs.
type Found = Option<((usize, usize), Vec<(usize, usize)>)>;

/// How a seat has done so far.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Standing {
    pub seat: usize,
    pub won: u32,
    pub lost: u32,
    pub drawn: u32,
    pub games_won: u32,
    pub games_lost: u32,
}

/// Everybody's record, the best first: by matches won, then by games won less games lost, then games won, then by seat.
pub fn standings(seats: usize, rounds: &[Round]) -> Vec<Standing> {
    let mut table: Vec<Standing> = (0..seats).map(|seat| Standing { seat, ..Standing::default() }).collect();
    for m in rounds.iter().flat_map(|r| &r.matches).filter(|m| m.done) {
        let sides = [Some(m.a), m.b];
        for (side, seat) in sides.into_iter().enumerate() {
            let Some(seat) = seat else { continue };
            let s = &mut table[seat];
            s.games_won += u32::from(m.wins[side]);
            s.games_lost += u32::from(m.wins[1 - side]);
            match m.winner() {
                Some(w) if w == side => s.won += 1,
                Some(_) => s.lost += 1,
                None => s.drawn += 1,
            }
        }
    }
    table.sort_by_key(|s| {
        (
            std::cmp::Reverse(s.won),
            std::cmp::Reverse(i64::from(s.games_won) - i64::from(s.games_lost)),
            std::cmp::Reverse(s.games_won),
            s.seat,
        )
    });
    table
}

/// How often two seats have met.
fn met(rounds: &[Round], x: usize, y: usize) -> usize {
    rounds.iter().flat_map(|r| &r.matches).filter(|m| m.b.is_some() && m.against(x) == Some(Some(y))).count()
}

fn had_bye(rounds: &[Round], seat: usize) -> bool {
    rounds.iter().flat_map(|r| &r.matches).any(|m| m.b.is_none() && m.a == seat)
}

/// The next round for `seats` players, after `rounds`. `seed` settles the first round.
pub fn pair_round(seats: usize, rounds: &[Round], seed: i64) -> Round {
    let order: Vec<usize> = if rounds.is_empty() {
        let rng = JavaRandom::new(seed);
        let mut all: Vec<usize> = (0..seats).collect();
        for i in (1..all.len()).rev() {
            all.swap(i, rng.below(i + 1));
        }
        all
    } else {
        standings(seats, rounds).into_iter().map(|s| s.seat).collect()
    };
    let mut order = order;
    let mut bye = None;
    if order.len() % 2 == 1 {
        // the lowest in the standings that has not had one; in the first round the one left over
        let at = if rounds.is_empty() {
            order.len() - 1
        } else {
            order.iter().rposition(|s| !had_bye(rounds, *s)).unwrap_or(order.len() - 1)
        };
        bye = Some(order.remove(at));
    }
    let mut best: Found = None;
    if rounds.is_empty() {
        best = Some(((0, 0), order.chunks(2).map(|c| (c[0], c[1])).collect()));
    } else {
        search(&order, rounds, &mut Vec::new(), (0, 0), &mut best);
    }
    let mut matches: Vec<Pairing> = best
        .map(|(_, pairs)| pairs)
        .unwrap_or_default()
        .into_iter()
        .map(|(x, y)| Pairing { a: x.min(y), b: Some(x.max(y)), wins: [0, 0], done: false })
        .collect();
    if let Some(seat) = bye {
        matches.push(Pairing { a: seat, b: None, wins: [2, 0], done: true });
    }
    matches.sort_by_key(|m| m.a);
    Round { matches }
}

/// The next round of an event with friends: people play people whenever that can be, computers fill the gaps. Of all
/// seats those in `playing` are paired (who left is not), and `computer` says which of all seats are computers.
///
/// Among all pairings: the fewest meetings again, then the most matches of person against person, then the closest in
/// the standings. The first round is any of those with the most matches of people. The bye goes to a computer that has
/// not had one, if there is one; else as offline, to the lowest that has not had one.
pub fn pair_people(playing: &[usize], computer: &[bool], rounds: &[Round], rng: &JavaRandom) -> Round {
    let first = rounds.is_empty();
    let mut order: Vec<usize> = if first {
        let mut all = playing.to_vec();
        for i in (1..all.len()).rev() {
            all.swap(i, rng.below(i + 1));
        }
        all
    } else {
        standings(computer.len(), rounds).into_iter().map(|s| s.seat).filter(|s| playing.contains(s)).collect()
    };
    let mut bye = None;
    if order.len() % 2 == 1 {
        let at = order
            .iter()
            .rposition(|s| computer[*s] && !had_bye(rounds, *s))
            .or_else(|| order.iter().rposition(|s| !had_bye(rounds, *s)))
            .unwrap_or(order.len() - 1);
        bye = Some(order.remove(at));
    }
    let mut all = Vec::new();
    every_pairing(&order, &mut Vec::new(), &mut all);
    // how good a pairing is, the smallest the best
    let cost = |pairs: &Vec<(usize, usize, usize)>| {
        let again: usize = pairs.iter().map(|(x, y, _)| met(rounds, *x, *y)).sum();
        let people = pairs.iter().filter(|(x, y, _)| !computer[*x] && !computer[*y]).count();
        let apart: usize = if first { 0 } else { pairs.iter().map(|p| p.2).sum() };
        (again, usize::MAX - people, apart)
    };
    let best = all.iter().map(cost).min();
    let mut good: Vec<&Vec<(usize, usize, usize)>> = all.iter().filter(|p| Some(cost(p)) == best).collect();
    let at = if first && good.len() > 1 { rng.below(good.len()) } else { 0 };
    let mut matches: Vec<Pairing> = if good.is_empty() {
        Vec::new()
    } else {
        good.swap_remove(at)
            .iter()
            .map(|(x, y, _)| Pairing { a: *x.min(y), b: Some(*x.max(y)), wins: [0, 0], done: false })
            .collect()
    };
    if let Some(seat) = bye {
        matches.push(Pairing { a: seat, b: None, wins: [2, 0], done: true });
    }
    matches.sort_by_key(|m| m.a);
    Round { matches }
}

/// Every way to pair `left` off: the pairs, each with how many in the order were passed over to make it.
fn every_pairing(left: &[usize], taken: &mut Vec<(usize, usize, usize)>, out: &mut Vec<Vec<(usize, usize, usize)>>) {
    let Some((&x, rest)) = left.split_first() else {
        out.push(taken.clone());
        return;
    };
    for (i, &y) in rest.iter().enumerate() {
        let mut others = rest.to_vec();
        others.remove(i);
        taken.push((x, y, i));
        every_pairing(&others, taken, out);
        taken.pop();
    }
}

/// Every way to pair `left` off, keeping the cheapest: first by how many meet again, then by how far apart in the
/// standings the two are (so that the best play the best).
fn search(left: &[usize], rounds: &[Round], taken: &mut Vec<(usize, usize)>, cost: (usize, usize), best: &mut Found) {
    if best.as_ref().is_some_and(|(b, _)| *b <= cost) {
        return;
    }
    let Some((&x, rest)) = left.split_first() else {
        *best = Some((cost, taken.clone()));
        return;
    };
    for (i, &y) in rest.iter().enumerate() {
        let mut others = rest.to_vec();
        others.remove(i);
        taken.push((x, y));
        search(&others, rounds, taken, (cost.0 + met(rounds, x, y), cost.1 + i), best);
        taken.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(seats: usize, seed: i64) -> Vec<Round> {
        let mut rounds: Vec<Round> = Vec::new();
        for r in 0..ROUNDS {
            let mut round = pair_round(seats, &rounds, seed);
            // the lower seat wins, 2-1 in the first game that was close
            for (i, m) in round.matches.iter_mut().enumerate().filter(|(_, m)| !m.done) {
                m.wins = if (i + r) % 2 == 0 { [2, 1] } else { [0, 2] };
                m.done = true;
            }
            rounds.push(round);
        }
        rounds
    }

    #[test]
    fn eight_players_never_meet_twice() {
        for seed in 0..40 {
            let rounds = play(8, seed);
            for r in &rounds {
                assert_eq!(r.matches.len(), 4);
                let mut seen: Vec<usize> = r.matches.iter().flat_map(Pairing::seats).collect();
                seen.sort_unstable();
                assert_eq!(seen, (0..8).collect::<Vec<_>>(), "everybody plays, once");
            }
            for x in 0..8 {
                for y in x + 1..8 {
                    assert!(met(&rounds, x, y) <= 1, "{x} and {y} met twice (seed {seed})");
                }
            }
        }
    }

    #[test]
    fn later_rounds_pair_by_record() {
        let mut first = pair_round(8, &[], 5);
        for m in &mut first.matches {
            m.wins = [2, 0];
            m.done = true;
        }
        let winners: Vec<usize> = first.matches.iter().map(|m| m.a).collect();
        let second = pair_round(8, std::slice::from_ref(&first), 5);
        // the winners of round one play each other, and so do the losers
        for m in &second.matches {
            let b = m.b.expect("no bye with eight");
            assert_eq!(winners.contains(&m.a), winners.contains(&b), "{m:?}");
        }
    }

    #[test]
    fn an_odd_table_has_a_bye_for_somebody_new_each_round() {
        for n in [3, 5, 7] {
            for seed in 0..20 {
                let rounds = play(n, seed);
                let mut byes: Vec<usize> =
                    rounds.iter().flat_map(|r| r.matches.iter().filter(|m| m.b.is_none()).map(|m| m.a)).collect();
                assert_eq!(byes.len(), ROUNDS, "one bye a round at {n}");
                byes.sort_unstable();
                byes.dedup();
                assert_eq!(byes.len(), ROUNDS.min(n), "never the same seat twice: {n} players, seed {seed}");
                for r in &rounds {
                    assert_eq!(r.matches.len(), n.div_ceil(2));
                }
            }
        }
    }

    #[test]
    fn two_players_meet_three_times() {
        let rounds = play(2, 1);
        assert!(rounds.iter().all(|r| r.matches.len() == 1 && r.matches[0].b == Some(1)));
        assert_eq!(met(&rounds, 0, 1), 3);
    }

    #[test]
    fn the_standings_count_matches_then_games() {
        let rounds = vec![
            Round {
                matches: vec![
                    Pairing { a: 0, b: Some(1), wins: [2, 1], done: true },
                    Pairing { a: 2, b: Some(3), wins: [0, 2], done: true },
                    Pairing { a: 4, b: None, wins: [2, 0], done: true },
                ],
            },
            Round {
                matches: vec![
                    Pairing { a: 0, b: Some(3), wins: [1, 1], done: true },
                    Pairing { a: 1, b: Some(2), wins: [0, 0], done: false },
                ],
            },
        ];
        let table = standings(5, &rounds);
        let order: Vec<usize> = table.iter().map(|s| s.seat).collect();
        // seats 3, 4 and 0 have a match won each; 3 has the better games, then 4 (a bye) and 0
        assert_eq!(order[..3], [3, 4, 0]);
        let zero = table.iter().find(|s| s.seat == 0).unwrap();
        assert_eq!((zero.won, zero.lost, zero.drawn, zero.games_won, zero.games_lost), (1, 0, 1, 3, 2));
        let four = table.iter().find(|s| s.seat == 4).unwrap();
        assert_eq!((four.won, four.games_won), (1, 2));
        // the match that is not played counts for nothing
        let two = table.iter().find(|s| s.seat == 2).unwrap();
        assert_eq!((two.won, two.lost), (0, 1));
    }
}
