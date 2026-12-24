//! What recordings say in addition since version 2: types and colours, counters outside the battlefield,
//! phased-out cards, what a trigger is about, how many there were to choose from, and how it all ended.

use std::collections::BTreeMap;

use forge_cards::CoreType;
use forge_cards::types::TypeLine;
use forge_engine::Game;
use forge_engine::rules::{CardRules, Face, Zone};
use forge_engine::state::{Card, StackItem, Target};

use super::{Follower, Record, lies_with_loser, plain};

/// Every kind of line. Others come from a newer recorder, and are only counted.
const KINDS: &str = " about act announce attack attackcost block card cardname choose coin color commander confirm cost costs \
     counters damage die draft draw dungeon effect end exert fight final gift hand heap help is keeps keyword made \
     mana mayattack mayblock modes move named number of offer offers on onstack opening order over paid pass paying \
     pending permanent phased picks player protection random replace retarget reveal sacrifice scry shuffle splice \
     stack state tap token tryattack tryblock type undrawn version waiting writes planechase planes planardeck planar ";

/// What a recording has that is no difference, but should be known: how often, by what it is.
pub type Notes = BTreeMap<String, usize>;

/// For each kind of difference, which can be about a card: the games that have it.
pub type Differing = BTreeMap<String, Vec<String>>;

/// Puts every line of a difference under its kind, not only the first: what is in front of the colon, without
/// numbers and without which player it is.
pub fn sort_out(game: &str, problem: &str, differing: &mut Differing) {
    let mut kinds: Vec<_> = problem
        .lines()
        .take_while(|l| !l.starts_with("  in turn "))
        .map(|l| {
            let what = l.split(": ").next().unwrap_or(l);
            let player = |w: &str| matches!(w, "p0" | "p1" | "p2" | "p3");
            let words = what.split(' ').map(|w| if player(w) { "a player's" } else { w });
            let words = words.map(|w| if w.contains("(CardId(") { w.split('(').next().unwrap_or(w) } else { w });
            words.collect::<Vec<_>>().join(" ").trim().to_owned()
        })
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    kinds.into_iter().for_each(|kind| differing.entry(kind).or_default().push(game.to_owned()));
}

pub fn tell_kinds(differing: &Differing) {
    let mut kinds: Vec<_> = differing.iter().collect();
    kinds.sort_by_key(|(_, games)| std::cmp::Reverse(games.len()));
    println!("{} kinds of differences, by how many games have them:", kinds.len());
    for (kind, games) in kinds {
        println!("  {} {kind}: {}", games.len(), games.iter().take(3).cloned().collect::<Vec<_>>().join(", "));
    }
    println!();
}

/// Splits a recording into its lines. Those that say how many there were to choose from belong to the line
/// before them, where neighbours matter.
pub fn read(text: &str, notes: &mut Notes) -> Vec<Record> {
    let mut records: Vec<Record> = Vec::new();
    for line in text.lines() {
        let fields: Vec<_> = line.split('\t').map(str::to_owned).collect();
        let kind = &fields[0];
        if !KINDS.contains(&format!(" {kind} ")) {
            *notes.entry(format!("lines that this replayer does not know: {kind}")).or_default() += 1;
        } else if kind == "heap" {
            // how much memory Java used, which is not about the game
        } else if kind == "undrawn" {
            let by = fields.get(1).map_or("", String::as_str);
            *notes.entry(format!("random numbers that are not in the recording: {by}")).or_default() += 1;
        } else if kind == "of" {
            let n = |i: usize| fields.get(i).and_then(|n| n.parse().ok()).unwrap_or(0);
            if let Some(last) = records.last_mut() {
                last.of = Some((n(1), n(2), n(3)));
            }
        } else {
            records.push(Record { fields, used: false, of: None });
        }
    }
    records
}

/// Says once how often each of these was there, or with `all` by what exactly.
pub fn tell(notes: &Notes, all: bool) {
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for (what, n) in notes {
        *kinds.entry(what.split(": ").next().unwrap_or(what)).or_default() += n;
    }
    for (kind, n) in kinds {
        println!("{n} {kind}");
        let mut of_it: Vec<_> = notes.iter().filter(|(what, _)| all && what.starts_with(kind)).collect();
        of_it.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        of_it.iter().take(40).for_each(|(what, n)| println!("  {n} times{}", &what[kind.len()..]));
    }
}

/// As `Recorder.types` writes them.
fn types(line: &TypeLine, rules: &CardRules) -> String {
    let mut kinds: Vec<_> = line.supertypes.iter().map(|t| t.name()).collect();
    kinds.extend(line.core.iter().map(|t| t.name()));
    kinds.sort_unstable();
    let mut subtypes: Vec<_> = line.subtypes.iter().map(String::as_str).collect();
    subtypes.extend(line.every_creature.iter().map(|_| "*"));
    subtypes.sort_unstable();
    subtypes.dedup();
    format!("{}|{}|{}", kinds.join(","), subtypes.join(","), rules.colors.0)
}

fn counters(c: &Card) -> String {
    let mut all: Vec<_> = c.counters.iter().map(|(kind, n)| format!("{}={n}", kind.name())).collect();
    all.sort_unstable();
    all.join(",")
}

impl Follower {
    /// `last` is whether somebody has won.
    pub(super) fn compare_details(
        &mut self,
        g: &Game,
        (start, end): (usize, usize),
        last: bool,
        out: &mut Vec<String>,
    ) {
        for r in self.records[start..end].iter().filter(|r| r.kind() == "is") {
            self.types_of.insert(r.id(1), r.get(2).to_owned());
        }
        let mut ids: Vec<_> = self.ids.iter().map(|(java, id)| (*java, *id)).collect();
        ids.sort_unstable();
        let said = |kind: &'static str| self.records[start..end].iter().filter(move |r| r.kind() == kind);
        // recordings made since the recorder wrote the junkyard say so
        let junkyard = self.records.iter().take(500).any(|r| r.kind() == "writes" && r.get(1) == "junkyard");
        for (java, id) in ids {
            let c = g.card(id);
            // Java writes nothing about these zones (`Record.ELSEWHERE`): a plane that Painter's Servant coloured while
            // it was face up has the colour in the last line, and no line says it has none in the planar deck
            let nowhere = matches!(
                c.zone,
                Zone::Nowhere
                    | Zone::Library
                    | Zone::Sideboard
                    | Zone::PlanarDeck
                    | Zone::AttractionDeck
                    | Zone::ContraptionDeck
                    | Zone::StickerSheets
            ) || (c.zone == Zone::Junkyard && !junkyard);
            // Java: the Initiative and the like are immutable (`Card.isImmutable`), and nothing is written about those
            let immutable =
                c.zone == Zone::Command && c.rules.types.core.is_empty() && c.rules.types.subtypes.is_empty();
            if nowhere || immutable || c.effect_of.is_some() || lies_with_loser(g, id) {
                continue;
            }
            // Java: `Game.onPlayerLost` turns everything up if only two players were left
            if last && c.face.is_down() {
                continue;
            }
            let there = matches!(c.zone, Zone::Battlefield | Zone::PhasedOut);
            // a line says what has changed, elsewhere only if it is not what the card says
            // Java writes what a card is as a prototype over its front: `Card.setSplitStateToPlayAbility`
            let front = if c.face == Face::Prototype { c.base() } else { c.original() };
            let usual = (!there).then(|| types(&front.types, front));
            let java_types = self.types_of.get(&java).cloned().or(usual).unwrap_or_else(|| "unknown".to_owned());
            let here = types(&c.rules.types, &c.rules);
            // Java: `PlayerControllerAi.playSaFromPlayEffect` can say no after the card was turned up to look at
            // what can be cast, and then nothing turns it down. Here it is a no that turns it down again
            let turned_up = c.face.is_down() && c.zone == Zone::Exile && java_types == types(&front.types, front);
            if java_types != here && !turned_up {
                out.push(format!("types of {} in {:?}: Java {java_types}, here {here}", g.name(id), c.zone));
            }
            if !there {
                // how far somebody is in a dungeon is compared with the dungeon
                let dungeon = c.rules.is(CoreType::Dungeon);
                let on = said("on").find(|r| r.id(1) == java).map_or("", |r| r.get(3));
                let here = counters(c);
                if on != here && !dungeon {
                    out.push(format!("counters on {} in {:?}: Java {on}, here {here}", g.name(id), c.zone));
                }
            }
        }
        let mut java: Vec<_> = said("phased").map(|r| [1, 3, 4, 5].map(|i| r.get(i)).join(" ")).collect();
        let mut here: Vec<_> = g
            .phased
            .iter()
            .filter(|p| !lies_with_loser(g, p.card))
            .map(|p| {
                let c = g.card(p.card);
                let id = self.java(p.card).map_or_else(|| g.name(p.card).to_owned(), |id| id.to_string());
                format!("{id} p{} {} {}", p.by.0, counters(c), self.host(c))
            })
            .collect();
        java.sort_unstable();
        here.sort_unstable();
        if java != here {
            out.push(format!("phased out: Java {java:?}, here {here:?}"));
        }
    }

    /// What something is attached to.
    pub(super) fn host(&self, c: &Card) -> String {
        let card = c.attached_to.and_then(|h| self.java(h)).map(|h| h.to_string());
        let on_player = || c.marks.enchants.filter(|_| self.version >= 2).map(|p| format!("p{}", p.0));
        card.or_else(on_player).unwrap_or_else(|| "-".to_owned())
    }

    /// The line about what triggered the ability that a `stack` line is about.
    pub(super) fn about(&self, stack: usize) -> Option<&Record> {
        let before = self.records[..stack].iter().rev().take_while(|r| r.kind() != "stack");
        before.take(3).find(|r| r.kind() == "about" && r.get(1) == self.records[stack].get(2))
    }

    /// Whether what triggered something here is in what triggered it in Java.
    pub(super) fn compare_cause(&mut self, g: &Game, at: usize, top: &StackItem) {
        // a delayed trigger is about what was remembered for it, which is not what triggered it
        let by_event = top.trigger.is_some() && top.caused();
        let Some(about) = self.about(at).filter(|_| by_event) else { return };
        let java: Vec<_> = about.fields[2..].iter().filter_map(|f| f.split_once('=')).map(|(_, v)| v).collect();
        let java: Vec<_> = java.join(",").split(',').filter_map(|t| self.target(t)).collect();
        let mut unnamed = Vec::new();
        // which player it is about is only written down by some kinds of triggers
        let players = java.iter().any(|t| matches!(t, Target::Player(_)));
        let told = |t: &Target| players || !matches!(t, Target::Player(_));
        // the same card, even if it has moved since
        let same = |a: &Target, b: &Target| match (a, b) {
            (Target::Card(a), Target::Card(b)) => a.id == b.id,
            (a, b) => a == b,
        };
        let known = |t: &Target| java.iter().any(|j| same(j, &plain(g, *t)));
        let only_here = top.about(g).into_iter().filter(|t| told(t) && !known(t));
        let only_here: Vec<_> = only_here.collect();
        // what Java names and nothing here knows is no difference, but a missing cause would show in this
        let here: Vec<_> = top.about(g).into_iter().map(|t| plain(g, t)).collect();
        for (key, values) in about.fields[2..].iter().filter_map(|f| f.split_once('=')) {
            let things: Vec<_> = values.split(',').filter_map(|t| self.target(t)).collect();
            if !things.is_empty() && things.iter().all(|t| !here.contains(t)) {
                let of = g.name(top.ctx.source.obj.id);
                unnamed.push(format!("causes that only Java names: {key} for {of}"));
            }
        }
        // a trigger of something that was just done only has what that remembers
        let event = |f: &String| !f.starts_with("Remembered=") && !f.starts_with("Player=");
        if about.fields[2..].iter().any(|f| f.starts_with("Remembered=")) && !about.fields[2..].iter().any(event) {
            return;
        }
        // what comes from something that has just been done has no event in Java, and a room of a dungeon only has
        // its name
        let room = about.fields[2..].iter().any(|f| f.starts_with("RoomName="));
        // and when life is gained it only says who does, and how much
        let life = about.fields[2..].iter().any(|f| f.starts_with("LifeAmount="));
        if !only_here.is_empty() && about.fields.len() > 2 && !room && !life {
            let java = about.fields[2..].join(" ");
            self.fail(format!("cause of {}: Java {java}, here also {only_here:?}", g.name(top.ctx.source.obj.id)));
        }
        unnamed.into_iter().for_each(|what| *self.notes.entry(what).or_default() += 1);
    }

    /// Choices that Java had somebody make before this state, out of several possible ones, and that nobody was
    /// asked to make here, although the states are equal.
    pub(super) fn note_unasked(&mut self, g: &Game, start: usize) {
        let left = self.at.min(start)..start;
        for i in left {
            let r = &self.records[i];
            let several = r.of.is_some_and(|(n, min, max)| n > 1 && max > 0 && min < n);
            // "picks" says the same again
            let again = r.kind() == "picks" && i > 0 && self.records[i - 1].kind() == "choose";
            if r.used || !several || again {
                continue;
            }
            let card = ["choose", "picks", "number"].contains(&r.kind()).then(|| self.ids.get(&r.id(2))).flatten();
            let card = card.or_else(|| self.ids.get(&r.id(1)).filter(|_| r.kind() == "modes"));
            let of = card.map_or("?", |id| g.name(*id));
            let what = if r.kind() == "choose" { r.get(3) } else { r.kind() };
            *self.notes.entry(format!("choices that nobody had to make here: {what} of {of}")).or_default() += 1;
        }
    }

    /// The last state, which nobody has priority in.
    pub(super) fn compare_end(&mut self, g: &Game) {
        if self.last_state.is_empty() || self.problem.is_some() {
            return;
        }
        let start = self.records.len();
        let last = std::mem::take(&mut self.last_state);
        self.records.extend(last);
        self.until = start;
        self.compare_block(g, None, start, self.records.len());
    }
}
