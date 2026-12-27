//! Sideboarding between the games of a match: the deck that was brought and the deck of the next game as rows that the
//! window shows, the deck that an arrangement of the rows makes, and whether there is anything to arrange. A draft or
//! sealed event is judged by its pool instead (`limited/hub.rs`).

use std::collections::HashMap;

use crate::decks::{Deck, Line};
use crate::formats::Kind;

/// One printing of the deck that was brought: how many of it there are, and how many are where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The printing; its count is that of the main deck and the sideboard together.
    pub line: Line,
    /// Where they are now.
    pub main: usize,
    pub side: usize,
    /// Where they were in the deck as it was brought.
    pub first_main: usize,
    pub first_side: usize,
}

fn same(a: &Line, b: &Line) -> bool {
    a.name == b.name && a.set == b.set && a.art == b.art
}

fn of(lines: &[Line], line: &Line) -> usize {
    lines.iter().filter(|l| same(l, line)).map(|l| l.count).sum()
}

/// The rows of the deck as `now`, in an order that depends on the deck that was brought only.
pub fn rows(brought: &Deck, now: &Deck) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for l in brought.main.iter().chain(&brought.sideboard) {
        if l.count == 0 || rows.iter().any(|r| same(&r.line, l)) {
            continue;
        }
        let (first_main, first_side) = (of(&brought.main, l), of(&brought.sideboard, l));
        let total = first_main + first_side;
        let main = of(&now.main, l).min(total);
        let line = Line { count: total, ..l.clone() };
        rows.push(Row { line, main, side: total - main, first_main, first_side });
    }
    rows
}

/// The deck that was brought with its cards laid out as `counts` says: main deck and sideboard of each row, in the
/// order of the rows. All else of the deck stays.
pub fn arranged(brought: &Deck, counts: &[[usize; 2]]) -> Result<Deck, String> {
    let rows = rows(brought, brought);
    let fits = |(r, [main, side]): (&Row, &[usize; 2])| main.checked_add(*side) == Some(r.line.count);
    if rows.len() != counts.len() || !rows.iter().zip(counts).all(fits) {
        return Err("Those are not the cards of your deck.".into());
    }
    let part = |at: usize| {
        rows.iter()
            .zip(counts)
            .filter(|(_, c)| c[at] > 0)
            .map(|(r, c)| Line { count: c[at], ..r.line.clone() })
            .collect()
    };
    Ok(Deck { main: part(0), sideboard: part(1), ..brought.clone() })
}

/// How many cards of each name these lines have.
fn names<'a>(lines: impl Iterator<Item = &'a Line>) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    for l in lines.filter(|l| l.count > 0) {
        *out.entry(l.name.to_lowercase()).or_default() += l.count;
    }
    out
}

/// Whether two decks are the same cards by name, wherever they are between main deck and sideboard.
pub fn same_cards(a: &Deck, b: &Deck) -> bool {
    let cards = |d: &Deck| names(d.main.iter().chain(&d.sideboard));
    cards(a) == cards(b) && names(a.commander.iter()) == names(b.commander.iter())
}

/// Whether there is sideboarding in a constructed match of this kind and so many games, with this deck.
pub fn may(kind: Kind, games: u32, brought: &Deck) -> bool {
    !kind.commander() && games > 1 && brought.sideboard.iter().any(|l| l.count > 0)
}

/// The fewest cards of the main deck (0 for no limit) and the most of the sideboard, as the window says them. There are
/// none if decks that are not legal may be played, or if the deck was brought outside them and taken all the same.
pub fn limits(kind: Kind, brought: &Deck, illegal_ok: bool) -> (usize, Option<usize>) {
    let rules = kind.rules();
    let (min, most) = (rules.main.0, rules.side.map(|s| s.1));
    let side: usize = brought.sideboard.iter().map(|l| l.count).sum();
    if illegal_ok || brought.main_count() < min || most.is_some_and(|m| side > m) { (0, None) } else { (min, most) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck() -> Deck {
        let text = "[metadata]\nName=D\n[Main]\n4 Shock|M19|1\n56 Mountain\n[Sideboard]\n2 Duress\n1 Shock|M19|1\n\
                    [Planes]\n1 Akoum\n";
        Deck::parse(text, "D")
    }

    #[test]
    fn a_printing_is_one_row_wherever_it_is() {
        let rows = rows(&deck(), &deck());
        let told: Vec<_> = rows.iter().map(|r| (r.line.name.as_str(), r.line.count, r.main, r.side)).collect();
        assert_eq!(told, [("Shock", 5, 4, 1), ("Mountain", 56, 56, 0), ("Duress", 2, 0, 2)]);
    }

    #[test]
    fn an_arrangement_keeps_the_order_and_the_rest_of_the_deck() {
        let brought = deck();
        let now = arranged(&brought, &[[5, 0], [54, 2], [2, 0]]).expect("a deck");
        assert_eq!((now.main_count(), &now.planes, &now.name), (61, &brought.planes, &brought.name));
        assert!(same_cards(&brought, &now));
        let rows = rows(&brought, &now);
        let told: Vec<_> = rows.iter().map(|r| (r.main, r.side, r.first_main, r.first_side)).collect();
        assert_eq!(told, [(5, 0, 4, 1), (54, 2, 56, 0), (2, 0, 0, 2)]);
        // through its text and back, as it goes to a host
        assert_eq!(rows, super::rows(&brought, &Deck::parse(&now.text(), "D")));
    }

    #[test]
    fn counts_that_do_not_add_up_are_refused() {
        assert!(arranged(&deck(), &[[5, 1], [56, 0], [0, 2]]).is_err());
        assert!(arranged(&deck(), &[[5, 0], [56, 0]]).is_err());
        assert!(arranged(&deck(), &[[usize::MAX, 6], [56, 0], [0, 2]]).is_err());
        let mut other = deck();
        other.main[1].count = 55;
        assert!(!same_cards(&deck(), &other));
    }

    #[test]
    fn who_may_sideboard() {
        assert!(may(Kind::Duel, 3, &deck()));
        assert!(!may(Kind::Duel, 1, &deck()) && !may(Kind::Commander, 3, &deck()));
        assert!(!may(Kind::Duel, 3, &Deck { sideboard: Vec::new(), ..deck() }));
        assert_eq!(limits(Kind::Duel, &deck(), false), (60, Some(15)));
        assert_eq!(limits(Kind::Duel, &deck(), true), (0, None));
    }
}
