//! The rounds of a Commander draft: tables of four, one game at each table in each of three rounds. Forge has nothing
//! for this (`LimitedMatch` plays one game of the drafters' decks); these are the app's own rules.
//!
//! - The drafters sit at tables of four or fewer: 2 -> [2], 3 -> [3], 4 -> [4], 5 -> [3, 2], 6 -> [3, 3], 7 -> [4, 3],
//!   8 -> [4, 4].
//! - A game gives one point for each player that its player outlasts at the table (the winner of four has 3, the first
//!   to lose 0). Players who lose together outlast one another not at all; players still in when a game is cut short
//!   outlast everybody who lost, and one another not.
//! - Round 1 seats the tables in the order of the draft; each later round seats everybody by points (the most first,
//!   ties by seat) and splits them again, the best together.

use rf_engine::Game;
use rf_engine::rng::JavaRandom;
use serde::{Deserialize, Serialize};

/// The most players at a table.
pub const TABLE: usize = 4;

/// How many sit at each table of `drafters`: as even as can be, the bigger ones first.
pub fn split(drafters: usize) -> Vec<usize> {
    if drafters == 0 {
        return Vec::new();
    }
    let tables = drafters.div_ceil(TABLE);
    (0..tables).map(|i| drafters / tables + usize::from(i < drafters % tables)).collect()
}

/// One table in one round: who sits there (by seat of the draft), and the points each has won once it is played.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    pub seats: Vec<usize>,
    pub points: Vec<u32>,
    pub done: bool,
}

impl Table {
    pub fn new(seats: Vec<usize>) -> Self {
        let points = vec![0; seats.len()];
        Self { seats, points, done: false }
    }

    /// The place at this table of a seat of the draft.
    pub fn place_of(&self, seat: usize) -> Option<usize> {
        self.seats.iter().position(|s| *s == seat)
    }

    /// What a seat won here, if it sat here.
    pub fn points_of(&self, seat: usize) -> Option<u32> {
        self.place_of(seat).map(|i| self.points[i])
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodRound {
    pub tables: Vec<Table>,
}

impl PodRound {
    pub fn all_done(&self) -> bool {
        self.tables.iter().all(|t| t.done)
    }

    /// The table a seat is at.
    pub fn table_of(&self, seat: usize) -> Option<usize> {
        self.tables.iter().position(|t| t.place_of(seat).is_some())
    }
}

/// People in this order, at tables.
pub fn seat_tables(order: &[usize]) -> PodRound {
    let mut at = 0;
    let tables = split(order.len())
        .into_iter()
        .map(|n| {
            at += n;
            Table::new(order[at - n..at].to_vec())
        })
        .collect();
    PodRound { tables }
}

/// How a seat has done so far.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Standing {
    pub seat: usize,
    pub points: u32,
}

/// Everybody's points, the most first, ties by seat. Tables that are not played count for nothing.
pub fn standings(drafters: usize, rounds: &[PodRound]) -> Vec<Standing> {
    let mut table: Vec<Standing> = (0..drafters).map(|seat| Standing { seat, points: 0 }).collect();
    for t in rounds.iter().flat_map(|r| &r.tables).filter(|t| t.done) {
        for (seat, points) in t.seats.iter().zip(&t.points) {
            table[*seat].points += points;
        }
    }
    table.sort_by_key(|s| (std::cmp::Reverse(s.points), s.seat));
    table
}

/// The first round: the draft's order.
pub fn first_round(drafters: usize) -> PodRound {
    seat_tables(&(0..drafters).collect::<Vec<_>>())
}

/// The next round, after `rounds`: everybody by points, the best together.
pub fn next_round(drafters: usize, rounds: &[PodRound]) -> PodRound {
    if rounds.is_empty() {
        return first_round(drafters);
    }
    let order: Vec<usize> = standings(drafters, rounds).into_iter().map(|s| s.seat).collect();
    seat_tables(&order)
}

/// The next round of an event with friends: the people sit together as far as the tables allow, by points, and nobody
/// sits alone among computers if two or more play. Who left does not sit (`playing`); `computer` says which of all
/// seats are computers.
pub fn people_first(playing: &[usize], computer: &[bool], rounds: &[PodRound]) -> PodRound {
    let order = standings(computer.len(), rounds).into_iter().map(|s| s.seat).filter(|s| playing.contains(s));
    let (computers, people): (Vec<usize>, Vec<usize>) = order.partition(|s| computer[*s]);
    let sizes = split(playing.len());
    // how many people sit at each table: full ones first, and then somebody moves over to whoever is left alone
    let mut left = people.len();
    let mut seated: Vec<usize> = sizes
        .iter()
        .map(|size| {
            let n = left.min(*size);
            left -= n;
            n
        })
        .collect();
    for i in 1..seated.len() {
        if seated[i] == 1 && seated[i - 1] > 2 {
            seated[i - 1] -= 1;
            seated[i] += 1;
        }
    }
    let (mut people, mut computers) = (people.into_iter(), computers.into_iter());
    let tables = sizes
        .iter()
        .zip(seated)
        .map(|(size, n)| Table::new(people.by_ref().take(n).chain(computers.by_ref().take(size - n)).collect()))
        .collect();
    PodRound { tables }
}

/// The points of each player of a game from when they lost: `None` is a player who has not. A player has a point for
/// each other player that lost before them (or lost at all, if they did not).
pub fn points_from(lost: &[Option<u32>]) -> Vec<u32> {
    lost.iter()
        .enumerate()
        .map(|(i, me)| {
            lost.iter()
                .enumerate()
                .filter(|(j, other)| match (me, other) {
                    (_, None) => false,
                    (None, Some(_)) => *j != i,
                    (Some(mine), Some(theirs)) => theirs < mine,
                })
                .count() as u32
        })
        .collect()
}

/// The points of a game as it stands (over, or not). A player who lost in a way that was not noted (all the others of a
/// game that somebody won by an effect) lost last, with the others who did.
pub fn points_of(game: &Game) -> Vec<u32> {
    let lost: Vec<Option<u32>> = game
        .players
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let noted = game.losses.iter().find(|(who, _)| usize::from(who.0) == i).map(|(_, at)| *at);
            noted.or(p.lost.then_some(u32::MAX))
        })
        .collect();
    points_from(&lost)
}

/// The points of a table of `n` whose game could not be played: by the draw of a seed, so that the rounds go on.
pub fn by_draw(n: usize, seed: i64) -> Vec<u32> {
    let rng = JavaRandom::new(seed);
    let mut points: Vec<u32> = (0..n as u32).collect();
    for i in (1..points.len()).rev() {
        points.swap(i, rng.below(i + 1));
    }
    points
}

/// The points of a table where the person at `you` gave up: they have none, the others what a draw of the seed gives them.
pub fn conceded(n: usize, you: usize, seed: i64) -> Vec<u32> {
    let rng = JavaRandom::new(seed);
    let mut others: Vec<u32> = (1..n as u32).collect();
    for i in (1..others.len()).rev() {
        others.swap(i, rng.below(i + 1));
    }
    let mut others = others.into_iter();
    (0..n).map(|i| if i == you { 0 } else { others.next().unwrap_or(0) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limited::rounds::ROUNDS;

    #[test]
    fn drafters_sit_at_tables_of_four_or_fewer() {
        let by_n: Vec<Vec<usize>> = (2..=8).map(split).collect();
        assert_eq!(by_n, [vec![2], vec![3], vec![4], vec![3, 2], vec![3, 3], vec![4, 3], vec![4, 4]]);
        assert!(split(0).is_empty());
    }

    #[test]
    fn the_first_round_seats_the_draft_in_order() {
        let r = first_round(7);
        assert_eq!(r.tables[0].seats, [0, 1, 2, 3]);
        assert_eq!(r.tables[1].seats, [4, 5, 6]);
        assert_eq!(r.table_of(5), Some(1));
        assert_eq!(r.table_of(9), None);
        assert!(!r.all_done());
    }

    #[test]
    fn a_player_has_a_point_for_each_one_they_outlast() {
        // the first out has 0, the winner of four 3
        assert_eq!(points_from(&[None, Some(3), Some(2), Some(1)]), [3, 2, 1, 0]);
        assert_eq!(points_from(&[Some(1), Some(2), None]), [0, 1, 2]);
        assert_eq!(points_from(&[None, Some(1)]), [1, 0]);
    }

    #[test]
    fn players_who_lose_together_do_not_outlast_each_other() {
        assert_eq!(points_from(&[None, Some(1), Some(1), Some(0)]), [3, 1, 1, 0]);
        assert_eq!(points_from(&[Some(5), Some(5), Some(5), Some(5)]), [0, 0, 0, 0]);
    }

    #[test]
    fn a_game_cut_short_ranks_the_players_as_it_stands() {
        // two still in, one out: the two outlast the one, and not each other
        assert_eq!(points_from(&[None, None, Some(4), Some(2)]), [2, 2, 1, 0]);
        // nobody lost: nobody has a point
        assert_eq!(points_from(&[None, None, None]), [0, 0, 0]);
    }

    #[test]
    fn standings_add_the_rounds_and_ties_go_by_seat() {
        let mut one = first_round(5);
        one.tables[0].points = vec![0, 2, 1];
        one.tables[0].done = true;
        one.tables[1].points = vec![1, 0];
        // the table that is not played counts for nothing
        let order: Vec<(usize, u32)> =
            standings(5, std::slice::from_ref(&one)).iter().map(|s| (s.seat, s.points)).collect();
        assert_eq!(order, [(1, 2), (2, 1), (0, 0), (3, 0), (4, 0)]);
        one.tables[1].done = true;
        let order: Vec<usize> = standings(5, std::slice::from_ref(&one)).iter().map(|s| s.seat).collect();
        assert_eq!(order, [1, 2, 3, 0, 4]);
    }

    #[test]
    fn later_rounds_seat_everybody_by_points_with_the_best_together() {
        let mut one = first_round(8);
        // seat 5 won the second table, seat 2 the first
        one.tables[0].points = vec![0, 1, 3, 2];
        one.tables[1].points = vec![1, 3, 0, 2];
        for t in &mut one.tables {
            t.done = true;
        }
        let two = next_round(8, std::slice::from_ref(&one));
        // 3 points: seats 2 and 5; 2 points: seats 3 and 7; then 1 point: seats 1 and 4; then 0: seats 0 and 6
        assert_eq!(two.tables[0].seats, [2, 5, 3, 7]);
        assert_eq!(two.tables[1].seats, [1, 4, 0, 6]);
        assert!(two.tables.iter().all(|t| !t.done && t.points.iter().all(|p| *p == 0)));
    }

    #[test]
    fn an_odd_number_of_drafters_still_fills_every_table() {
        for n in 2..=8 {
            let mut rounds: Vec<PodRound> = Vec::new();
            for r in 0..ROUNDS {
                let mut round = next_round(n, &rounds);
                let mut seen: Vec<usize> = round.tables.iter().flat_map(|t| t.seats.clone()).collect();
                seen.sort_unstable();
                assert_eq!(seen, (0..n).collect::<Vec<_>>(), "everybody sits once ({n} drafters, round {r})");
                for t in &mut round.tables {
                    t.points = (0..t.seats.len() as u32).rev().collect();
                    t.done = true;
                }
                rounds.push(round);
            }
            // the points of a table of k are 0 + 1 + .. + (k - 1), three times
            let total: u32 = standings(n, &rounds).iter().map(|s| s.points).sum();
            let one: u32 = split(n).iter().map(|k| (*k as u32) * (*k as u32 - 1) / 2).sum();
            assert_eq!(total, one * ROUNDS as u32);
        }
    }

    #[test]
    fn a_game_that_cannot_be_played_or_was_given_up_still_has_points() {
        for seed in 0..20 {
            let mut drawn = by_draw(4, seed);
            drawn.sort_unstable();
            assert_eq!(drawn, [0, 1, 2, 3]);
            let given_up = conceded(4, 0, seed);
            assert_eq!(given_up[0], 0);
            let mut rest = given_up[1..].to_vec();
            rest.sort_unstable();
            assert_eq!(rest, [1, 2, 3]);
        }
        assert_eq!(conceded(3, 2, 4)[2], 0);
        assert_eq!(by_draw(4, 7), by_draw(4, 7));
    }
}
