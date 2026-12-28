//! Who plays whom in a tournament of up to 32, and who stands where. Nothing of a room is in here.
//!
//! Duels are Swiss. Nobody meets the same player twice while any pairing without that exists: the fewest meetings again
//! that a round needs is found exactly (a largest matching among those who have not met, by Edmonds' blossoms), and the
//! pairs are then made from the top down, each with the closest in points that still leaves that fewest possible. So a
//! round is always quickly made: there is no search that can run long.

use std::cmp::Reverse;

use serde::{Deserialize, Serialize};

use crate::online::tour_msg::Place;

/// One table of a round, or a bye (one seat, `done`). `wins`, `points` are in the order of `seats`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    /// The match's number in the room, while it is played.
    pub id: Option<u32>,
    /// Players by number.
    pub seats: Vec<u32>,
    pub wins: Vec<u32>,
    /// Commander: one for each player outlasted.
    pub points: Vec<u32>,
    /// Games that were played, drawn ones too.
    pub played: u32,
    pub done: bool,
}

impl Table {
    pub fn new(seats: Vec<u32>) -> Self {
        let zero = vec![0; seats.len()];
        Table { id: None, wins: zero.clone(), points: zero, seats, played: 0, done: false }
    }

    /// A match won without being played: `need` games, as the match length asks.
    pub fn bye(player: u32, need: u32) -> Self {
        Table { wins: vec![need], played: need, done: true, ..Table::new(vec![player]) }
    }

    fn is_bye(&self) -> bool {
        self.seats.len() == 1
    }
}

/// How many rounds there are: as `chosen`, or with 0 by the number of players.
pub fn rounds_for(commander: bool, players: usize, chosen: u32) -> u32 {
    if chosen != 0 {
        chosen
    } else if commander {
        if players <= 16 { 3 } else { 4 }
    } else if players <= 2 {
        1
    } else {
        players.next_power_of_two().trailing_zeros().max(3)
    }
}

/// Somebody to be paired, in the order of the standings.
#[derive(Clone, Copy, Debug)]
pub struct Entrant {
    pub player: u32,
    pub points: u32,
}

/// How often two players have been at a table together.
pub fn met(rounds: &[Vec<Table>], a: u32, b: u32) -> u32 {
    let both = |t: &&Table| t.seats.contains(&a) && t.seats.contains(&b);
    rounds.iter().flatten().filter(both).count() as u32
}

fn byes(rounds: &[Vec<Table>], player: u32) -> u32 {
    rounds.iter().flatten().filter(|t| t.is_bye() && t.seats[0] == player).count() as u32
}

/// The next round of duels for `order` (the best first; at most 64), after `rounds`: the pairs, the higher first, and
/// who has the bye. In the first round the order is the draw.
pub fn pair(order: &[Entrant], rounds: &[Vec<Table>]) -> (Vec<(u32, u32)>, Option<u32>) {
    let n = order.len().min(64);
    let order = &order[..n];
    // by place in `order`: with whom they have not met
    let mut fresh = vec![0u64; n];
    let mut times = vec![vec![0u32; n]; n];
    for i in 0..n {
        for j in 0..n {
            if i != j {
                times[i][j] = met(rounds, order[i].player, order[j].player);
                fresh[i] |= u64::from(times[i][j] == 0) << j;
            }
        }
    }
    let mut left: u64 = if n >= 64 { u64::MAX } else { (1 << n) - 1 };
    let repeats = |set: u64| set.count_ones() as usize / 2 - matching(&fresh, set);
    let mut bye = None;
    if n % 2 == 1 {
        // the fewest meetings again comes first, then fewest byes so far, then the lowest
        let mut who: Vec<usize> = (0..n).collect();
        who.sort_by_key(|&i| (byes(rounds, order[i].player), Reverse(i)));
        let best = who.iter().map(|&i| repeats(left & !(1 << i))).min().unwrap_or(0);
        if let Some(i) = who.into_iter().find(|&i| repeats(left & !(1 << i)) == best) {
            left &= !(1 << i);
            bye = Some(order[i].player);
        }
    }
    let mut may = repeats(left);
    let mut pairs = Vec::new();
    while left != 0 {
        let x = left.trailing_zeros() as usize;
        left &= !(1 << x);
        let mut others: Vec<usize> = (0..n).filter(|j| left & (1 << j) != 0).collect();
        others.sort_by_key(|&j| (times[x][j] > 0, order[x].points.abs_diff(order[j].points), times[x][j], j));
        let found = others.into_iter().find(|&y| {
            let used = usize::from(times[x][y] > 0);
            used <= may && used + repeats(left & !(1 << y)) == may
        });
        // there is always one: `may` is what the best pairing of these needs
        let Some(y) = found else { break };
        may -= usize::from(times[x][y] > 0);
        left &= !(1 << y);
        pairs.push((order[x].player, order[y].player));
    }
    (pairs, bye)
}

/// The size of a largest matching among the vertices of `set`, where `adj[v]` are those that `v` may be paired with
/// (Edmonds' algorithm, breadth first, blossoms shrunk by their base).
fn matching(adj: &[u64], set: u64) -> usize {
    const NONE: usize = usize::MAX;
    let n = adj.len();
    let vertices = |mask: u64| (0..n).filter(move |v| mask & (1 << v) != 0);
    let mut mate = vec![NONE; n];
    let mut size = 0;
    // most are matched at once
    for v in vertices(set) {
        if mate[v] == NONE
            && let Some(w) = vertices(adj[v] & set).find(|&w| mate[w] == NONE && w != v)
        {
            (mate[v], mate[w]) = (w, v);
            size += 1;
        }
    }
    for root in vertices(set) {
        if mate[root] != NONE {
            continue;
        }
        let mut parent = vec![NONE; n];
        let mut base: Vec<usize> = (0..n).collect();
        let mut used = 1u64 << root;
        let mut queue = vec![root];
        let mut head = 0;
        let mut end = NONE;
        'search: while head < queue.len() {
            let v = queue[head];
            head += 1;
            for to in vertices(adj[v] & set) {
                if base[v] == base[to] || mate[v] == to {
                    continue;
                }
                if to == root || (mate[to] != NONE && parent[mate[to]] != NONE) {
                    // an odd cycle: it is shrunk to its base
                    let at = common(&mate, &parent, &base, v, to);
                    let mut blossom = 0u64;
                    mark(&mate, &mut parent, &base, &mut blossom, v, at, to);
                    mark(&mate, &mut parent, &base, &mut blossom, to, at, v);
                    for i in vertices(set) {
                        if blossom & (1 << base[i]) != 0 {
                            base[i] = at;
                            if used & (1 << i) == 0 {
                                used |= 1 << i;
                                queue.push(i);
                            }
                        }
                    }
                } else if parent[to] == NONE {
                    parent[to] = v;
                    if mate[to] == NONE {
                        end = to;
                        break 'search;
                    }
                    used |= 1 << mate[to];
                    queue.push(mate[to]);
                }
            }
        }
        if end != NONE {
            size += 1;
            while end != NONE {
                let v = parent[end];
                let next = mate[v];
                (mate[end], mate[v]) = (v, end);
                end = next;
            }
        }
    }
    size
}

/// The base where the paths from `a` and `b` to the root meet.
fn common(mate: &[usize], parent: &[usize], base: &[usize], a: usize, b: usize) -> usize {
    let mut seen = 0u64;
    let mut a = base[a];
    loop {
        seen |= 1 << a;
        if mate[a] == usize::MAX {
            break;
        }
        a = base[parent[mate[a]]];
    }
    let mut b = base[b];
    while seen & (1 << b) == 0 {
        b = base[parent[mate[b]]];
    }
    b
}

/// Marks the vertices of one side of a blossom, down to its base.
fn mark(
    mate: &[usize],
    parent: &mut [usize],
    base: &[usize],
    blossom: &mut u64,
    mut v: usize,
    at: usize,
    mut child: usize,
) {
    while base[v] != at {
        *blossom |= 1 << base[v] | 1 << base[mate[v]];
        parent[v] = child;
        child = mate[v];
        v = parent[mate[v]];
    }
}

/// One player's record, as it is counted.
#[derive(Clone, Default)]
struct Record {
    points: u32,
    won: u32,
    lost: u32,
    drawn: u32,
    /// Matches (byes too), and the points of matches.
    matches: u32,
    games: u32,
    game_points: u32,
    opponents: Vec<usize>,
}

/// A third, the least that a share of wins counts as, in parts of a thousand million.
const WHOLE: u64 = 1_000_000_000;

fn share(points: u32, of: u32) -> u64 {
    let third = WHOLE / 3;
    if of == 0 { third } else { (u64::from(points) * WHOLE / (3 * u64::from(of))).max(third) }
}

/// Everybody of `lot` (one number for each player, which settles the last ties), the best first. Duels: by match
/// points, then opponents' match-win share, own game-win share, opponents' game-win share, the lot. Commander: by points,
/// then games won, the lot.
pub fn standings(commander: bool, lot: &[u32], rounds: &[Vec<Table>]) -> Vec<Place> {
    let n = lot.len();
    let mut all = vec![Record::default(); n];
    for t in rounds.iter().flatten().filter(|t| t.done) {
        for (i, &p) in t.seats.iter().enumerate() {
            let Some(r) = all.get_mut(p as usize) else { continue };
            let wins = t.wins.get(i).copied().unwrap_or(0);
            let best_other = (0..t.seats.len()).filter(|j| *j != i).map(|j| t.wins.get(j).copied().unwrap_or(0)).max();
            let (won, drawn) = match best_other {
                None => (true, false),
                Some(o) => (wins > o, wins == o && (!commander || t.wins.iter().all(|w| *w == 0))),
            };
            r.won += u32::from(won);
            r.drawn += u32::from(drawn);
            r.lost += u32::from(!won && !drawn);
            r.points += if commander {
                t.points.get(i).copied().unwrap_or(0)
            } else if won {
                3
            } else {
                u32::from(drawn)
            };
            r.matches += 1;
            let games = t.played.max(t.wins.iter().sum());
            let drawn_games = games - t.wins.iter().sum::<u32>();
            r.games += games;
            r.game_points += 3 * wins + drawn_games;
            r.opponents.extend(t.seats.iter().filter(|o| **o != p && (**o as usize) < n).map(|o| *o as usize));
        }
    }
    let match_share: Vec<u64> = all.iter().map(|r| share(r.points, r.matches)).collect();
    let game_share: Vec<u64> = all.iter().map(|r| share(r.game_points, r.games)).collect();
    let mean = |of: &[u64], who: &[usize]| {
        let sum: u64 = who.iter().map(|&o| of[o]).sum();
        sum.checked_div(who.len() as u64).unwrap_or(WHOLE / 3)
    };
    let key = |p: usize| {
        let r = &all[p];
        if commander {
            (r.points, u64::from(r.won), 0, 0)
        } else {
            (r.points, mean(&match_share, &r.opponents), game_share[p], mean(&game_share, &r.opponents))
        }
    };
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&p| (Reverse(key(p)), lot[p]));
    order
        .into_iter()
        .map(|p| {
            let r = &all[p];
            Place { player: p as u32, points: r.points, won: r.won, lost: r.lost, drawn: r.drawn }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use rf_engine::rng::JavaRandom;

    use super::*;

    #[test]
    fn rounds_by_the_number_of_players() {
        let duel: Vec<u32> = [2, 3, 8, 9, 13, 16, 17, 32].iter().map(|n| rounds_for(false, *n, 0)).collect();
        assert_eq!(duel, [1, 3, 3, 4, 4, 4, 5, 5]);
        assert_eq!((rounds_for(true, 16, 0), rounds_for(true, 17, 0), rounds_for(true, 2, 5)), (3, 4, 5));
    }

    /// The fewest meetings again that any pairing of `left` has, by trying them all.
    fn fewest(left: &[u32], rounds: &[Vec<Table>]) -> u32 {
        let without = |i: usize| [&left[..i], &left[i + 1..]].concat();
        if left.len() % 2 == 1 {
            // somebody sits out
            return (0..left.len()).map(|i| fewest(&without(i), rounds)).min().unwrap_or(0);
        }
        let Some((&x, rest)) = left.split_first() else { return 0 };
        (0..rest.len())
            .map(|i| {
                let mut others = rest.to_vec();
                let y = others.remove(i);
                u32::from(met(rounds, x, y) > 0) + fewest(&others, rounds)
            })
            .min()
            .unwrap_or(0)
    }

    /// Plays a whole tournament with random results and people who leave; every round is checked. The longest that a
    /// pairing took comes back.
    fn tournament(players: usize, rounds_of: u32, seed: i64) -> Duration {
        let rng = JavaRandom::new(seed);
        let mut lot: Vec<u32> = (0..players as u32).collect();
        for i in (1..players).rev() {
            lot.swap(i, rng.below(i + 1));
        }
        let mut rounds: Vec<Vec<Table>> = Vec::new();
        let mut here: Vec<u32> = (0..players as u32).collect();
        let mut slowest = Duration::ZERO;
        for round in 0..rounds_of {
            if here.len() < 2 {
                break;
            }
            let order: Vec<Entrant> = standings(false, &lot, &rounds)
                .into_iter()
                .filter(|p| here.contains(&p.player))
                .map(|p| Entrant { player: p.player, points: p.points })
                .collect();
            let start = Instant::now();
            let (pairs, bye) = pair(&order, &rounds);
            slowest = slowest.max(start.elapsed());
            let mut seen: Vec<u32> = pairs.iter().flat_map(|(a, b)| [*a, *b]).chain(bye).collect();
            seen.sort_unstable();
            assert_eq!(seen, here, "everybody once: {players} players, round {round}, seed {seed}");
            assert_eq!(bye.is_some(), here.len() % 2 == 1);
            let again = pairs.iter().filter(|(a, b)| met(&rounds, *a, *b) > 0).count() as u32;
            if here.len() <= 8 {
                assert_eq!(again, fewest(&here, &rounds), "{players} players, round {round}, seed {seed}");
            } else if here.len() > 2 * rounds.len() {
                // everybody has not met at least half of the others: a pairing without a meeting again exists
                assert_eq!(again, 0, "{players} players, round {round}, seed {seed}");
            }
            if let Some(b) = bye {
                // the lowest with the fewest byes, unless a meeting again stands in the way
                let least = order.iter().map(|e| byes(&rounds, e.player)).min().unwrap_or(0);
                if rounds.len() * 2 < here.len() {
                    assert_eq!(byes(&rounds, b), least, "{players} players, round {round}, seed {seed}");
                }
            }
            let mut tables: Vec<Table> = pairs
                .iter()
                .map(|(a, b)| {
                    let wins = [[2, 0], [2, 1], [0, 2], [1, 2], [1, 1], [0, 0]][rng.below(6)];
                    Table { wins: wins.to_vec(), played: 3, done: true, ..Table::new(vec![*a, *b]) }
                })
                .collect();
            tables.extend(bye.map(|b| Table::bye(b, 2)));
            rounds.push(tables);
            if rng.below(3) == 0 && !here.is_empty() {
                let gone = rng.below(here.len());
                here.remove(gone);
            }
        }
        slowest
    }

    #[test]
    fn every_size_pairs_without_meeting_again_where_that_can_be() {
        let mut slowest = Duration::ZERO;
        for players in 2..=32 {
            for seed in 0..12 {
                slowest = slowest.max(tournament(players, 7, seed * 100 + players as i64));
            }
        }
        assert!(slowest < Duration::from_millis(50), "{slowest:?}");
    }

    /// Meetings of every kind: the matching is as large as trying all finds it.
    #[test]
    fn the_largest_matching_is_found() {
        fn brute(adj: &[u64], set: u64) -> usize {
            if set == 0 {
                return 0;
            }
            let v = set.trailing_zeros() as usize;
            let rest = set & !(1 << v);
            let mut best = brute(adj, rest);
            for w in 0..adj.len() {
                if rest & adj[v] & (1 << w) != 0 {
                    best = best.max(1 + brute(adj, rest & !(1 << w)));
                }
            }
            best
        }
        let rng = JavaRandom::new(9);
        for _ in 0..3000 {
            let n = 2 + rng.below(10);
            let often = 1 + rng.below(9);
            let mut adj = vec![0u64; n];
            for i in 0..n {
                for j in i + 1..n {
                    if rng.below(10) < often {
                        adj[i] |= 1 << j;
                        adj[j] |= 1 << i;
                    }
                }
            }
            let set = (1u64 << n) - 1;
            assert_eq!(matching(&adj, set), brute(&adj, set), "{adj:?}");
        }
    }

    #[test]
    fn standings_count_points_then_opponents_then_games() {
        let table = |seats: [u32; 2], wins: [u32; 2]| Table {
            wins: wins.to_vec(),
            played: wins.iter().sum(),
            done: true,
            ..Table::new(seats.to_vec())
        };
        // 0 and 2 have 3 points after one match each; 0 beat 2-0, 2 beat 2-1
        let one = vec![table([0, 1], [2, 0]), table([2, 3], [2, 1]), Table::bye(4, 2)];
        let order = |s: Vec<Place>| s.into_iter().map(|p| p.player).collect::<Vec<_>>();
        let first = standings(false, &[4, 3, 2, 1, 0], std::slice::from_ref(&one));
        // the winners' opponents have nothing (a third each) and the bye has none (a third): the game share decides,
        // then the lot; of the losers, 1 lost to somebody who won more of the games
        assert_eq!(order(first.clone()), [4, 0, 2, 1, 3]);
        assert_eq!((first[0].points, first[0].won, first[4].lost), (3, 1, 1));
        // a draw is a point each, and a match that is not done counts for nothing
        let two = vec![table([0, 2], [1, 1]), Table::new(vec![1, 3])];
        let second = standings(false, &[0, 1, 2, 3, 4], &[one, two]);
        assert_eq!(second[0].player, 0);
        assert_eq!((second[0].points, second[0].drawn, second[1].points), (4, 1, 4));
    }

    #[test]
    fn commander_standings_add_the_points() {
        let t =
            Table { wins: vec![0, 1, 0], points: vec![0, 2, 1], played: 1, done: true, ..Table::new(vec![0, 1, 2]) };
        let cut = Table { points: vec![1, 0, 1], played: 1, done: true, ..Table::new(vec![0, 1, 2]) };
        let s = standings(true, &[0, 1, 2], &[vec![t], vec![cut]]);
        let line: Vec<(u32, u32, u32, u32, u32)> =
            s.iter().map(|p| (p.player, p.points, p.won, p.lost, p.drawn)).collect();
        assert_eq!(line, [(1, 2, 1, 0, 1), (2, 2, 0, 1, 1), (0, 1, 0, 1, 1)]);
    }
}
