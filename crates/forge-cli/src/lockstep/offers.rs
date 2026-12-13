//! Compares what could have been done with what Java says could have been done.
//!
//! With `OFFERS=true` the recorder writes an `offers` line each time a player gets priority, and an `offer` line
//! for everything that a person could play or activate then. These have the fields of an `act` line, whether
//! Forge's AI finds the mana for it, and what could be paid in addition.

use std::collections::{BTreeMap, HashMap};

use forge_engine::decide::Choice;
use forge_engine::rules::{Alt, CardRules, Way};
use forge_engine::state::{CardId, Game, PlayerId};

use super::{JavaId, Record, same_text, way_fits};

/// What is different, and in which state it was first.
#[derive(Clone, Debug, Default)]
pub(super) struct Offers {
    /// What Java offered in each state, by the place of what comes after that state in the recording.
    java: HashMap<usize, Vec<Record>>,
    /// States in which both were compared.
    pub states: usize,
    /// How many things both would allow, whether there is mana for them or not.
    pub same: usize,
    /// Those that can be paid here although Forge's AI finds no mana for them. It does not find all of it.
    pub unpaid: usize,
    pub different: BTreeMap<String, (usize, String)>,
}

/// Takes the lines about offers out of a recording.
pub(super) fn take(records: &mut Vec<Record>) -> Offers {
    let mut java: HashMap<usize, Vec<Record>> = HashMap::new();
    let mut left = Vec::with_capacity(records.len());
    for r in records.drain(..) {
        match r.kind() {
            "offers" => drop(java.insert(left.len(), Vec::new())),
            "offer" => java.entry(left.len()).or_default().push(r),
            _ => left.push(r),
        }
    }
    *records = left;
    Offers { java, ..Offers::default() }
}

impl Offers {
    /// Compares the choices that a player has with what Java offered at this place.
    pub(super) fn compare(
        &mut self,
        g: &Game,
        p: PlayerId,
        ids: &HashMap<JavaId, CardId>,
        at: usize,
        choices: &[Choice],
    ) {
        let Some(java) = self.java.remove(&at) else { return };
        self.states += 1;
        let place = format!("turn {} {:?}, p{}", g.turn, g.phase, p.0);
        // what the rules allow is compared apart from mana, because only Forge's AI can tell whether there is enough
        let allowed = g.allowed(p);
        let pairs = pair(g, &java, ids, &allowed);
        self.same += pairs.both.len();
        for r in pairs.java {
            self.note(format!("only Java can {}", asked(g, r, ids)), &place);
        }
        for c in pairs.here {
            self.note(format!("only here one can {}", told(g, c)), &place);
        }
        for (r, c) in pairs.both {
            match (r.get(11) == "yes", choices.contains(c)) {
                (true, false) => self.note(format!("only Java can pay for {}", asked(g, r, ids)), &place),
                (false, true) => self.unpaid += 1,
                _ => {}
            }
        }
    }

    fn note(&mut self, what: String, place: &str) {
        self.different.entry(what).or_insert_with(|| (0, place.to_owned())).0 += 1;
    }
}

/// What goes together, and what is left on both sides.
struct Pairs<'a> {
    both: Vec<(&'a Record, &'a Choice)>,
    java: Vec<&'a Record>,
    here: Vec<&'a Choice>,
}

fn pair<'a>(g: &Game, java: &'a [Record], ids: &HashMap<JavaId, CardId>, choices: &'a [Choice]) -> Pairs<'a> {
    let mut here: Vec<&Choice> = choices.iter().filter(|c| !matches!(c, Choice::Pass | Choice::MakeMana(..))).collect();
    let mut both = Vec::new();
    let mut left: Vec<&Record> = java.iter().collect();
    // the most exact matches first, because the text of an ability is not always the same
    for how in [Like::Same, Like::Text, Like::Cost, Like::Any] {
        left.retain(|r| {
            let found = here.iter().position(|c| fits(g, r, ids, c, how));
            both.extend(found.map(|i| (*r, here.remove(i))));
            found.is_none()
        });
    }
    // Java asks later about some, once the spell is chosen
    here.retain(|c| !java.iter().any(|r| with_extra(g, r, ids, c)));
    Pairs { both, java: left, here }
}

fn asked(g: &Game, r: &Record, ids: &HashMap<JavaId, CardId>) -> String {
    let name = ids.get(&r.id(3)).map_or("an unknown card", |id| g.name(*id));
    let way = if r.get(8) == "-" { String::new() } else { format!(" with {}", r.get(8)) };
    let face = if r.get(7) == "Original" { String::new() } else { format!(" as {}", r.get(7)) };
    let by = if r.get(9) == "-" { "" } else { " by permission" };
    let text: String = if r.get(2) == "use" { format!(": {}", r.get(4)) } else { String::new() };
    format!("{} {name}{way}{face}{by}{text}", r.get(2))
}

/// How alike an ability has to be to be taken for the same.
#[derive(Clone, Copy, PartialEq)]
enum Like {
    Same,
    Text,
    Cost,
    /// Any other ability of the same card.
    Any,
}

fn fits(g: &Game, r: &Record, ids: &HashMap<JavaId, CardId>, c: &Choice, how: Like) -> bool {
    let Some(card) = ids.get(&r.id(3)).copied() else { return false };
    let way = |id: CardId, way: Way| id == card && way_fits(g, r, ids, None, card, way);
    match (r.get(2), c) {
        ("land", Choice::PlayLand(id)) | ("cast", Choice::Cast(id)) => way(*id, Way::default()),
        ("land", Choice::PlayLandAs(id, w)) | ("cast", Choice::CastAs(id, w)) => way(*id, *w),
        (_, Choice::Special(id, kind)) => *id == card && r.get(8) == format!("{kind:?}"),
        ("use", Choice::Activate(id, n)) if *id == card => {
            let a = &g.card(card).rules.activated[*n];
            let text = same_text(g, card, &a.text, r.get(4));
            let cost = a.cost_text == r.get(6);
            match how {
                Like::Same => text && cost,
                Like::Text => text,
                Like::Cost => cost,
                Like::Any => true,
            }
        }
        _ => false,
    }
}

/// Whether this way of casting a spell is something that Java lets people add to one that it offered.
fn with_extra(g: &Game, r: &Record, ids: &HashMap<JavaId, CardId>, c: &Choice) -> bool {
    let Choice::CastAs(id, way) = c else { return false };
    let name = match g.way_alt(*id, *way) {
        Some(Alt::Buyback) => "Buyback",
        Some(Alt::Entwine) => "Entwine",
        Some(Alt::Offering) => "Offering",
        Some(Alt::MayFlash) => "Flash",
        Some(Alt::Retrace) => "Retrace",
        Some(Alt::JumpStart) => "Jumpstart",
        _ => return false,
    };
    r.get(2) == "cast" && ids.get(&r.id(3)) == Some(id) && r.get(12).split(',').any(|e| e == name)
}

fn told(g: &Game, c: &Choice) -> String {
    let way = |id: &CardId, w: &Way| {
        let alt = g.way_alt(*id, *w).map(|a| format!(" with {a:?}")).unwrap_or_default();
        let face = if w.face == Way::default().face { String::new() } else { format!(" as {:?}", w.face) };
        let by = match w.permit {
            None => "",
            Some(_) => " by permission",
        };
        format!("{}{alt}{face}{by}", g.name(*id))
    };
    let text = |rules: &CardRules, n: usize| rules.activated[n].text.clone();
    match c {
        Choice::PlayLand(id) => format!("land {}", g.name(*id)),
        Choice::Cast(id) => format!("cast {}", g.name(*id)),
        Choice::PlayLandAs(id, w) => format!("land {}", way(id, w)),
        Choice::CastAs(id, w) => format!("cast {}", way(id, w)),
        Choice::Special(id, kind) => format!("special {} {kind:?}", g.name(*id)),
        Choice::Activate(id, n) => format!("use {}: {}", g.name(*id), text(&g.card(*id).rules, *n)),
        c => format!("{c:?}"),
    }
}

/// The same for several games.
#[derive(Default)]
pub(super) struct Total {
    states: usize,
    same: usize,
    unpaid: usize,
    /// How often, in how many games, and the first place.
    different: BTreeMap<String, (usize, usize, String)>,
}

impl Total {
    pub(super) fn add(&mut self, game: &str, offers: Offers) {
        self.states += offers.states;
        self.same += offers.same;
        self.unpaid += offers.unpaid;
        for (what, (times, place)) in offers.different {
            let all = self.different.entry(what).or_insert_with(|| (0, 0, format!("game {game}, {place}")));
            all.0 += times;
            all.1 += 1;
        }
    }

    pub(super) fn tell(&self, verbose: bool) {
        if self.states == 0 {
            return;
        }
        let mut different: Vec<_> = self.different.iter().collect();
        different
            .sort_by_key(|(what, (times, games, _))| (std::cmp::Reverse(*games), std::cmp::Reverse(*times), *what));
        for (what, (times, games, place)) in different.iter().take(if verbose { usize::MAX } else { 40 }) {
            println!("{times} times in {games} games, first in {place}: {what}");
        }
        println!(
            "in {} states both allow {} things, {} of them can be paid for although Forge's AI does not, \
             and {} kinds differ",
            self.states,
            self.same,
            self.unpaid,
            self.different.len()
        );
    }
}
