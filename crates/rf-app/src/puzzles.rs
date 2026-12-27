//! Forge's puzzles (`res/puzzle`): which can be played, how they are grouped, and which were solved. A game of one is
//! set up by `rf_engine::position`.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use rf_engine::PlayerId;
use rf_engine::position::Puzzle;
use rf_engine::rules::Phase;
use serde_json::{Value, json};

use crate::world::World;

/// The puzzles of a set, or of where they come from.
pub struct Group {
    /// `sets` or `others`.
    pub tab: &'static str,
    pub code: String,
    pub name: String,
    /// The day the set came out; empty for the others.
    date: String,
    pub puzzles: Vec<Listed>,
}

/// A puzzle as the list shows it.
pub struct Listed {
    /// The name of its file without `.pzl`.
    pub id: String,
    /// Empty for a numbered puzzle of a set.
    title: String,
    /// What is shown over the table.
    name: String,
    goal: String,
    level: &'static str,
    text: String,
    hand: Vec<Value>,
    /// Its number in its set, to sort by.
    number: u32,
}

impl Listed {
    /// What the page is told of the puzzle that is played.
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "goal": self.goal, "level": self.level, "text": self.text })
    }
}

/// The groups that are not of one set, by how the names of their files begin.
const OTHERS: [(&str, &str, &str); 8] = [
    ("PC_", "PC", "Perplexing Chimera"),
    ("PP", "PP", "Pauper Puzzles"),
    ("PM", "PP", "Pauper Puzzles"),
    ("PS_", "PSS", "Possibility Storm specials"),
    ("MTGP_", "MTGP", "MTG Puzzles"),
    ("Duelist_", "MTP", "Magic the Puzzling"),
    ("INQ", "INQ", "Inquest Gamer"),
    ("forge_tutorial", "TUT", "Tutorial"),
];

fn file(world: &World, id: &str) -> PathBuf {
    world.folders.res.join("puzzle").join(format!("{id}.pzl"))
}

fn parse(world: &World, id: &str) -> Result<Puzzle, String> {
    let bytes = std::fs::read(file(world, id)).map_err(|e| format!("{id}: {e}"))?;
    Puzzle::parse(&String::from_utf8_lossy(&bytes))
}

/// The set of a numbered puzzle (`PS_BLB1`, `PS_M208`, `PS_XLN0a`), its number, and the number as written.
fn numbered(world: &World, id: &str) -> Option<(usize, u32, String)> {
    let rest = id.strip_prefix("PS_")?;
    (2..=4).rev().find_map(|n| {
        let (code, number) = rest.split_at_checked(n)?;
        let digits = number.strip_suffix(['a', 'b']).unwrap_or(number);
        let n = digits.parse().ok().filter(|_| digits.bytes().all(|b| b.is_ascii_digit()))?;
        Some((world.printings.find_edition(code)?, n, number.to_owned()))
    })
}

/// Where the player is asked first, whatever the stops in the settings: the seat whose turn it is, and the step.
pub fn first_stops(puzzle: &Puzzle) -> Vec<(usize, Phase)> {
    let state = &puzzle.state;
    let whose = usize::from(state.active.0);
    // one that begins as the turn of the opponent ends is about the turn after that, from its upkeep on
    match state.phase {
        Phase::Cleanup if whose != 0 => vec![(0, Phase::Upkeep)],
        Phase::End if whose != 0 => vec![(whose, Phase::End), (0, Phase::Upkeep)],
        first => std::iter::once(first).chain(state.advance).map(|phase| (whose, phase)).collect(),
    }
}

/// How many turns there are for it, with the one it begins in. The limit is a turn of the whole game, or a number of
/// turns where that has passed already.
fn time(puzzle: &Puzzle) -> u32 {
    let turns = match puzzle.turns.checked_sub(puzzle.state.turn) {
        Some(more) => more + 1,
        None => puzzle.turns,
    };
    // the end step of the opponent is hardly a turn
    let ending = puzzle.state.active != PlayerId(0) && puzzle.state.phase == Phase::End;
    turns.saturating_sub(u32::from(ending)).max(1)
}

/// The goal in words, with the time there is for it. What it is about is in `targets`, as Forge's scripts say it.
fn goal_words(goal: &str, targets: Option<&str>, turns: u32) -> String {
    let targets = targets.unwrap_or_default();
    // `Creature.Dragon+OppCtrl`, `Card.YouCtrl+namedBroodstar`
    let named = targets.split_once("named").map(|(_, name)| name.trim());
    let kind = targets.strip_prefix("Creature.").and_then(|t| t.split(['+', ',']).next()).filter(|t| *t != "OppCtrl");
    let goal = match goal.to_lowercase().as_str() {
        "win" => "Win".to_owned(),
        "survive" => "Survive".to_owned(),
        "destroy specified creatures" | "kill specified creatures" => match kind {
            Some(kind) => format!("Destroy all their {kind}s"),
            None => "Destroy all their creatures".to_owned(),
        },
        "destroy specified permanents" | "remove specified permanents from the battlefield" => {
            "Destroy their permanents".to_owned()
        }
        "put the specified permanent on the battlefield" | "play the specified permanent" => match named {
            Some(name) => format!("Bring out {name}"),
            None => "Bring out the right card".to_owned(),
        },
        "gain control of specified permanents" => "Take all their permanents".to_owned(),
        "win before opponent's next turn" => return "Win before your opponent's next turn".to_owned(),
        _ => return goal.to_owned(),
    };
    // a limit of many turns is no limit
    match turns {
        1 => format!("{goal} this turn"),
        2 => format!("{goal} in two turns"),
        3 => format!("{goal} in three turns"),
        _ => goal,
    }
}

fn level(difficulty: &str) -> &'static str {
    match difficulty.to_lowercase().as_str() {
        "common" => "easy",
        "uncommon" => "medium",
        "rare" => "hard",
        "mythic" => "very hard",
        _ => "",
    }
}

/// The description without the opening words that the goal says already.
fn text(description: &str, both: bool) -> String {
    let description = description.trim();
    let start = "Win this turn.";
    let mut text = match description.get(..start.len()) {
        Some(said) if said.eq_ignore_ascii_case(start) => description[start.len()..].trim_start().to_owned(),
        _ => description.to_owned(),
    };
    if both {
        text += "\nYou decide for your opponent as well.";
    }
    text
}

/// The cards of the player's opening hand, as the page draws cards.
fn hand(world: &World, puzzle: &Puzzle) -> Vec<Value> {
    let index = world.index();
    let card = |(name, set, art): (&str, Option<&str>, Option<&str>)| {
        let item = index.get(name)?;
        let print = set.and_then(|set| world.printings.find(&item.name, set, art));
        Some(index.card_json(item, print))
    };
    puzzle.state.hand(PlayerId(0)).filter_map(card).collect()
}

/// Reads every puzzle file and keeps those that can be played. Nothing is set up.
pub(crate) fn read(world: &World) -> Vec<Group> {
    let Ok(dir) = std::fs::read_dir(world.folders.res.join("puzzle")) else { return Vec::new() };
    let mut groups: Vec<Group> = Vec::new();
    for path in dir.filter_map(|e| Some(e.ok()?.path())) {
        if path.extension().is_none_or(|e| e != "pzl") {
            continue;
        }
        let Some(id) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
        let Ok(puzzle) = parse(world, &id) else { continue };
        if puzzle.state.cannot(&world.library).is_some() {
            continue;
        }
        let set = numbered(world, &id);
        let (tab, code, group, date) = match &set {
            Some((edition, ..)) => {
                let e = &world.printings.editions[*edition];
                ("sets", e.code.clone(), e.name.clone(), e.date.clone())
            }
            None => {
                let found = OTHERS.iter().find(|(start, ..)| id.starts_with(start));
                let (_, code, name) = found.copied().unwrap_or(("", "OTHER", "Other puzzles"));
                ("others", code.to_owned(), name.to_owned(), String::new())
            }
        };
        // the name of the file without the series it belongs to
        let full = puzzle.name.split_once(" - ").map_or(puzzle.name.as_str(), |(_, title)| title).trim();
        let (title, name, number) = match set {
            Some((_, n, written)) => (String::new(), format!("{group} {}", written.trim_start_matches('0')), n),
            None => (full.to_owned(), full.to_owned(), 0),
        };
        let listed = Listed {
            id,
            title,
            name,
            goal: goal_words(&puzzle.goal, puzzle.targets.as_deref(), time(&puzzle)),
            level: level(&puzzle.difficulty),
            text: text(&puzzle.description, puzzle.human_control),
            hand: hand(world, &puzzle),
            number,
        };
        match groups.iter_mut().find(|g| g.code == code && g.tab == tab) {
            Some(g) => g.puzzles.push(listed),
            None => groups.push(Group { tab, code, name: group, date, puzzles: vec![listed] }),
        }
    }
    for g in &mut groups {
        g.puzzles.sort_by(|a, b| (a.number, &a.id).cmp(&(b.number, &b.id)));
    }
    // the sets newest first, then the others, the biggest first
    groups.sort_by(|a, b| {
        let size = |g: &Group| if g.tab == "others" { g.puzzles.len() } else { 0 };
        (b.tab, &b.date, size(b), &a.name).cmp(&(a.tab, &a.date, size(a), &b.name))
    });
    groups
}

/// The puzzle of this name in the list, and it read for playing.
pub fn open<'a>(world: &'a World, id: &str) -> Result<(&'a Listed, Arc<Puzzle>), String> {
    let listed = world.puzzles().iter().flat_map(|g| &g.puzzles).find(|p| p.id == id);
    let listed = listed.ok_or_else(|| format!("There is no puzzle {id}."))?;
    Ok((listed, Arc::new(parse(world, id)?)))
}

/// Where the names of the solved puzzles are kept.
pub fn solved_file() -> PathBuf {
    crate::decks::app_dir().join("solved-puzzles.json")
}

pub fn solved() -> BTreeSet<String> {
    crate::setup::load(&solved_file())
}

pub fn mark_solved(id: &str) -> Result<(), String> {
    let mut all = solved();
    all.insert(id.to_owned());
    crate::setup::save(&solved_file(), &all)
}

/// The list as the page takes it.
pub fn list(world: &World) -> Value {
    let solved = solved();
    let one = |p: &Listed| {
        json!({
            "id": p.id, "title": p.title, "goal": p.goal, "level": p.level, "text": p.text, "hand": p.hand,
            "solved": solved.contains(&p.id),
        })
    };
    let group = |g: &Group| {
        let puzzles: Vec<Value> = g.puzzles.iter().map(one).collect();
        json!({ "tab": g.tab, "code": g.code, "name": g.name, "puzzles": puzzles })
    };
    Value::Array(world.puzzles().iter().map(group).collect())
}
