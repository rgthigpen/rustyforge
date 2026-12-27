//! Forge's puzzles: reading a `.pzl` file and setting a new game to the position it describes, with the goal it sets.
//! Java: `GameState`, which reads the `[state]` section and applies it, and `Puzzle`, which adds the goal.
//!
//! Whatever Java does, in its order, is done here. What a file asks for that cannot be done is an error that says
//! what, and is never left out: a puzzle that is set up wrong is worse than one that is missing.

use std::collections::HashMap;
use std::sync::Arc;

use rf_cards::CoreType;
use rf_cards::ability::{Ability, AbilityKind as Kind, SVar, SVars};
use rf_cards::compile::{Face as ScriptFace, compile};
use rf_cards::mana::Colors;
use rf_cards::script::{FaceSlot, RawCard};

use crate::crew::Attribute;
use crate::decide::{Choice, Decision};
use crate::designations::scripted;
use crate::events::Arrival;
use crate::library::Library;
use crate::lower::Lower;
use crate::rules::CounterKind;
use crate::rules::{CardRules, Effect, Face, Kw, ManaSpec, Phase, Tag, Zone};
use crate::state::{AbilityKind, Attack, CardId, Combat, Ctx, Game, Mana, PlayerId, StackItem, Step, Target};
use crate::turn::Stop;
use crate::{Agent, effects::Io};

/// The name of the object that holds the goal. It is not a card, and is not shown as one.
pub const GOAL: &str = "Puzzle Goal";

/// Java: `PlayerZone` in the order of `ZoneType`, in which the zones of a player are filled.
const ZONES: [Zone; 7] =
    [Zone::Hand, Zone::Library, Zone::Graveyard, Zone::Battlefield, Zone::Exile, Zone::Command, Zone::Sideboard];

/// What a `.pzl` file says: the `[metadata]` section and the position.
#[derive(Clone, Debug)]
pub struct Puzzle {
    pub name: String,
    /// As the file words it, such as `Win` or `Survive`.
    pub goal: String,
    pub url: String,
    pub turns: u32,
    pub difficulty: String,
    /// With `\n` where the file has it written out.
    pub description: String,
    pub targets: Option<String>,
    pub target_count: u32,
    /// The player also decides for the opponent.
    pub human_control: bool,
    /// There is no goal; the game just goes on from the position.
    pub hide_goal: bool,
    pub state: State,
}

/// The `[state]` section.
#[derive(Clone, Debug)]
pub struct State {
    pub turn: u32,
    pub active: PlayerId,
    pub phase: Phase,
    /// The game goes on to this phase after it is set up.
    pub advance: Option<Phase>,
    pub remove_sickness: bool,
    sides: [Side; 2],
}

#[derive(Clone, Debug, Default)]
struct Side {
    name: Option<String>,
    life: Option<i32>,
    counters: Vec<(CounterKind, i32)>,
    lands_played: u32,
    tempted: i32,
    speed: i32,
    mana: Vec<usize>,
    persistent: Vec<usize>,
    /// Abilities that cards are given, by lower-case name.
    abilities: Vec<(String, String)>,
    precast: Vec<String>,
    put_on_stack: Vec<String>,
    /// In the order of [`ZONES`].
    zones: [Vec<Entry>; 7],
}

/// One card of a zone.
#[derive(Clone, Debug)]
struct Entry {
    what: What,
    set: Option<String>,
    art: Option<String>,
    options: Vec<Opt>,
}

#[derive(Clone, Debug)]
enum What {
    Card(String),
    /// A token as the file describes it. Java: `TokenInfo`.
    Token(String),
    /// A token by the name of its script.
    TokenScript(String),
}

#[derive(Clone, Debug)]
enum Opt {
    Tapped,
    Renowned,
    Solved,
    Suspected,
    Monstrous,
    Counters(Vec<(CounterKind, i32)>),
    SummonSick,
    FaceDown { manifested: bool, cloaked: bool },
    Transformed,
    Meld(Option<String>),
    OnAdventure,
    Id(i32),
    AttachedTo(i32),
    Enchanting(PlayerId),
    Owner(PlayerId),
    Ability(String),
    Damage(i32),
    ChosenColor(Colors),
    ChosenType(String),
    ChosenType2(String),
    ChosenCards(Vec<i32>),
    Merged(Vec<String>),
    Named(Vec<String>),
    Script(String),
    Remembered(Vec<i32>),
    Imprinting(Vec<i32>),
    ExiledWith(i32),
    Attacking(Option<i32>),
    NoEtb,
    Foretold,
    IsToken,
    ClassLevel(i32),
    Unlocked(Face),
}

fn player_of(text: &str) -> PlayerId {
    // Java: `GameState.parsePlayerString`, where anything else is the first player
    let second = text.eq_ignore_ascii_case("ai") || text.eq_ignore_ascii_case("p1");
    PlayerId(u8::from(second))
}

fn phase_of(text: &str) -> Result<Option<Phase>, String> {
    Ok(Some(match text.to_ascii_uppercase().as_str() {
        "NONE" => return Ok(None),
        "UNTAP" => Phase::Untap,
        "UPKEEP" => Phase::Upkeep,
        "DRAW" => Phase::Draw,
        "MAIN1" => Phase::Main1,
        "COMBAT_BEGIN" => Phase::BeginCombat,
        "COMBAT_DECLARE_ATTACKERS" | "DECLARE_ATTACKERS" => Phase::DeclareAttackers,
        "COMBAT_DECLARE_BLOCKERS" | "DECLARE_BLOCKERS" => Phase::DeclareBlockers,
        "COMBAT_DAMAGE" => Phase::CombatDamage,
        "COMBAT_END" => Phase::EndCombat,
        "MAIN2" => Phase::Main2,
        "END_OF_TURN" => Phase::End,
        "CLEANUP" => Phase::Cleanup,
        _ => return Err(format!("phase {text}")),
    }))
}

fn number<T: std::str::FromStr>(what: &str, text: &str) -> Result<T, String> {
    text.trim().parse().map_err(|_| format!("{what} {text}"))
}

fn counters(text: &str) -> Result<Vec<(CounterKind, i32)>, String> {
    let each = text.split(',').filter(|p| !p.trim().is_empty()).map(|pair| {
        let (kind, n) = pair.split_once('=').ok_or_else(|| format!("counters {text}"))?;
        Ok((CounterKind::named(kind.trim()), number("counters", n)?))
    });
    each.collect()
}

fn mana(text: &str) -> Result<Vec<usize>, String> {
    let kind = |word: &str| match word {
        "W" => Ok(0),
        "U" => Ok(1),
        "B" => Ok(2),
        "R" => Ok(3),
        "G" => Ok(4),
        "C" => Ok(5),
        _ => Err(format!("mana {word}")),
    };
    text.split_whitespace().map(kind).collect()
}

fn ids(text: &str) -> Result<Vec<i32>, String> {
    text.split(',').map(|id| number("id", id)).collect()
}

fn names(text: &str) -> Vec<String> {
    text.split(',').map(str::to_owned).collect()
}

impl Entry {
    /// One element of a zone. Java: `GameState.processCardsForZone`.
    fn parse(element: &str) -> Result<Self, String> {
        let mut pieces = element.split('|');
        let first = pieces.next().unwrap_or_default();
        let what = if let Some(token) = first.strip_prefix("t:") {
            What::Token(token.to_owned())
        } else if let Some(script) = first.strip_prefix("T:") {
            What::TokenScript(script.to_owned())
        } else {
            What::Card(spelled(first).to_owned())
        };
        let mut entry = Self { what, set: None, art: None, options: Vec::new() };
        for info in pieces {
            let value = info.split_once(':').map(|(_, v)| v);
            let need = || value.ok_or_else(|| format!("card option {info}"));
            let option = match info.split_once(':').map_or(info, |(k, _)| k) {
                "Set" => {
                    // some files have `Set|MM2`, which Java does not read either: only the picture is lost
                    entry.set = value.map(str::to_owned).or_else(|| entry.set.take());
                    continue;
                }
                // a set code on its own, as in `Shock|AER`
                code if value.is_none()
                    && code.len() <= 4
                    && code.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) =>
                {
                    continue;
                }
                "Art" => {
                    entry.art = Some(need()?.to_owned());
                    continue;
                }
                "Tapped" => Opt::Tapped,
                "Renowned" => Opt::Renowned,
                "Solved" => Opt::Solved,
                "Suspected" => Opt::Suspected,
                "Monstrous" => Opt::Monstrous,
                "Counters" => Opt::Counters(counters(need()?)?),
                "SummonSick" => Opt::SummonSick,
                "FaceDown" => {
                    Opt::FaceDown { manifested: info.ends_with("Manifested"), cloaked: info.ends_with("Cloaked") }
                }
                "Transformed" | "Modal" => Opt::Transformed,
                "Meld" => Opt::Meld(value.map(|name| name.replace('^', ","))),
                "OnAdventure" => Opt::OnAdventure,
                "Id" => Opt::Id(number("id", need()?)?),
                "AttachedTo" | "Attaching" => Opt::AttachedTo(number("id", need()?)?),
                "EnchantingPlayer" => Opt::Enchanting(player_of(need()?)),
                "Owner" => Opt::Owner(player_of(need()?)),
                "Ability" => Opt::Ability(need()?.to_lowercase()),
                "Damage" => Opt::Damage(number("damage", need()?)?),
                "ChosenColor" => {
                    let color = |c: &str| Colors::from_name(c).ok_or_else(|| format!("color {c}"));
                    let all = need()?.split(',').map(color).collect::<Result<Vec<_>, _>>()?;
                    Opt::ChosenColor(all.into_iter().fold(Colors::NONE, Colors::union))
                }
                "ChosenType" => Opt::ChosenType(need()?.to_owned()),
                "ChosenType2" => Opt::ChosenType2(need()?.to_owned()),
                "ChosenCards" => Opt::ChosenCards(ids(need()?)?),
                "MergedCards" => Opt::Merged(names(need()?).iter().map(|n| n.replace('^', ",")).collect()),
                "NamedCard" => Opt::Named(names(need()?)),
                "ExecuteScript" => Opt::Script(need()?.to_owned()),
                "RememberedCards" => Opt::Remembered(ids(need()?)?),
                "Imprinting" => Opt::Imprinting(ids(need()?)?),
                "ExiledWith" => Opt::ExiledWith(number("id", need()?)?),
                "Attacking" => Opt::Attacking(value.map(|id| number("id", id)).transpose()?),
                "NoETBTrigs" => Opt::NoEtb,
                "Foretold" => Opt::Foretold,
                "IsToken" => Opt::IsToken,
                "ClassLevel" => Opt::ClassLevel(number("class level", need()?)?),
                "UnlockedRoom" => Opt::Unlocked(match need()? {
                    "LeftSplit" => Face::LeftSplit,
                    "RightSplit" => Face::RightSplit,
                    other => return Err(format!("room {other}")),
                }),
                _ => return Err(format!("card option {info}")),
            };
            entry.options.push(option);
        }
        Ok(entry)
    }
}

impl State {
    /// Reads the lines of a `[state]` section. Java: `GameState.parse`.
    pub fn parse<'a>(lines: impl Iterator<Item = &'a str>) -> Result<Self, String> {
        let mut state = Self {
            turn: 1,
            active: PlayerId(0),
            phase: Phase::Main1,
            advance: None,
            remove_sickness: false,
            sides: Default::default(),
        };
        let mut phase_named = false;
        for line in lines.map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            // a set code that was wrapped onto its own line, which Java does not read
            if line.starts_with("|Set:") {
                continue;
            }
            let (key, value) = line.split_once('=').ok_or_else(|| format!("state line {line}"))?;
            let (key, value) = (key.trim().to_lowercase(), value.trim());
            match key.as_str() {
                "turn" => state.turn = number("turn", value)?,
                "activeplayer" => state.active = player_of(value),
                "activephase" => {
                    state.phase = phase_of(value)?.ok_or("activephase none")?;
                    phase_named = true;
                }
                "activephaseadvance" => state.advance = phase_of(value)?,
                "removesummoningsickness" => state.remove_sickness = value.eq_ignore_ascii_case("true"),
                // the lines of abilities that cards name with `Ability:`
                _ => match key.strip_prefix("ability") {
                    Some(name) => {
                        state.sides.iter_mut().for_each(|s| s.abilities.push((name.to_owned(), value.to_owned())));
                    }
                    None => state.player_line(&key, value)?,
                },
            }
        }
        if !phase_named {
            return Err("no activephase".to_owned());
        }
        Ok(state)
    }

    fn player_line(&mut self, key: &str, value: &str) -> Result<(), String> {
        let unknown = || format!("state key {key}");
        let (p, rest) = [("human", 0), ("p0", 0), ("ai", 1), ("p1", 1)]
            .iter()
            .find_map(|(prefix, p)| Some((*p, key.strip_prefix(prefix)?)))
            .ok_or_else(unknown)?;
        let side = &mut self.sides[p];
        let zone = match rest {
            "play" | "battlefield" => Some(Zone::Battlefield),
            "hand" => Some(Zone::Hand),
            "graveyard" => Some(Zone::Graveyard),
            "library" => Some(Zone::Library),
            "exile" => Some(Zone::Exile),
            "command" => Some(Zone::Command),
            "sideboard" => Some(Zone::Sideboard),
            _ => None,
        };
        if let Some(zone) = zone {
            let at = ZONES.iter().position(|z| *z == zone).unwrap_or_default();
            // a later line replaces an earlier one, as in Java's map
            side.zones[at] = value
                .split(';')
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .map(Entry::parse)
                .collect::<Result<_, _>>()?;
            return Ok(());
        }
        let list = || value.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
        match rest {
            "life" => side.life = Some(number("life", value)?),
            "counters" => side.counters = counters(value)?,
            "landsplayed" => side.lands_played = number("lands played", value)?,
            "numringtemptedyou" => side.tempted = number("ring", value)?,
            "speed" => side.speed = number("speed", value)?,
            "name" => side.name = Some(value.to_owned()),
            "manapool" => side.mana = mana(value)?,
            "persistentmana" => side.persistent = mana(value)?,
            "precast" => side.precast = list(),
            "putonstack" => side.put_on_stack = list(),
            _ => match rest.strip_prefix("ability") {
                Some(name) => side.abilities.push((name.to_owned(), value.to_owned())),
                None => return Err(unknown()),
            },
        }
        Ok(())
    }

    /// The names of all the cards that the position needs. Tokens are not cards.
    pub fn cards(&self) -> Vec<String> {
        let mut out = Vec::new();
        for side in &self.sides {
            for e in side.zones.iter().flatten() {
                if let What::Card(name) = &e.what {
                    out.push(name.clone());
                }
                for option in &e.options {
                    match option {
                        Opt::Meld(Some(name)) => out.push(name.clone()),
                        Opt::Merged(names) => out.extend(names.iter().cloned()),
                        _ => {}
                    }
                }
            }
            for spell in side.precast.iter().chain(&side.put_on_stack) {
                let name = spell.split_once(':').or_else(|| spell.split_once("->")).map_or(spell.as_str(), |s| s.0);
                let name = name.trim();
                if name.parse::<i32>().is_err() {
                    out.push(name.replace('^', ":"));
                }
            }
        }
        out
    }

    /// The cards in a player's hand, each with the edition and picture that the file asks for.
    pub fn hand(&self, p: PlayerId) -> impl Iterator<Item = (&str, Option<&str>, Option<&str>)> {
        let at = ZONES.iter().position(|z| *z == Zone::Hand).unwrap_or_default();
        self.sides[usize::from(p.0)].zones[at].iter().filter_map(|e| match &e.what {
            What::Card(name) => Some((name.as_str(), e.set.as_deref(), e.art.as_deref())),
            _ => None,
        })
    }

    /// Why the position cannot be set up with these cards, as far as can be told without doing it: a card that the
    /// engine does not know, or a script that a card does not have.
    pub fn cannot(&self, library: &Library) -> Option<String> {
        for name in self.cards() {
            if let Err(e) = library.find(&name) {
                return Some(format!("{e:?}"));
            }
        }
        let mut ids = HashMap::new();
        let mut scripts = Vec::new();
        for e in self.sides.iter().flat_map(|s| s.zones.iter().flatten()) {
            let What::Card(name) = &e.what else {
                if let What::TokenScript(script) = &e.what
                    && let Err(why) = library.token(script)
                {
                    return Some(format!("token {script}: {why}"));
                }
                continue;
            };
            for option in &e.options {
                match option {
                    Opt::Id(n) => {
                        ids.insert(n.to_string(), name.as_str());
                    }
                    Opt::Script(script) => scripts.push((name.as_str(), script.as_str())),
                    _ => {}
                }
            }
        }
        for spell in self.sides.iter().flat_map(|s| s.precast.iter().chain(&s.put_on_stack)) {
            if let Some((name, script)) = spell.split_once(':') {
                scripts.push((ids.get(name.trim()).copied().unwrap_or(name.trim()), script.trim()));
            }
        }
        for (name, script) in scripts {
            let script = renamed(name, script.rsplit_once("->").map_or(script, |s| s.0));
            if script.parse::<usize>().is_ok() || script.starts_with("KW#") || script.starts_with("CustomScript:") {
                continue;
            }
            let face = library.cards.get(&name.replace('^', ":")).and_then(|e| e.raw.faces[0].as_ref());
            if let Some(FaceSlot::Face(face)) = face
                && !face.svars.contains_key(&script.to_ascii_lowercase())
            {
                return Some(format!("{name} has no SVar {script}"));
            }
        }
        None
    }

    /// The life each player starts with, if the file says.
    pub fn life(&self, p: PlayerId) -> Option<i32> {
        self.sides[usize::from(p.0)].life
    }
}

impl Puzzle {
    /// Reads a `.pzl` file. Java: `PuzzleIO.loadPuzzle` and `Puzzle.loadPuzzle`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let (metadata, state) = sections(text);
        let mut puzzle = Self {
            name: String::new(),
            goal: "Win".to_owned(),
            url: String::new(),
            turns: 0,
            difficulty: String::new(),
            description: String::new(),
            targets: None,
            target_count: 1,
            human_control: false,
            hide_goal: false,
            state: State::parse(state.into_iter())?,
        };
        for (key, value) in metadata {
            match key.to_ascii_lowercase().as_str() {
                "name" => puzzle.name = value.to_owned(),
                "goal" => puzzle.goal = value.to_owned(),
                "url" => puzzle.url = value.to_owned(),
                "turns" => puzzle.turns = number("turns", value)?,
                "difficulty" => puzzle.difficulty = value.to_owned(),
                "description" => puzzle.description = value.replace("\\n", "\n"),
                "targets" => puzzle.targets = Some(value.to_owned()),
                "targetcount" => puzzle.target_count = number("target count", value)?,
                "humancontrol" => puzzle.human_control = value.eq_ignore_ascii_case("true"),
                "hidegoal" => puzzle.hide_goal = value.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
        Ok(puzzle)
    }
}

/// The `key:value` lines of `[metadata]`, and the lines of `[state]`.
pub fn sections(text: &str) -> (Vec<(&str, &str)>, Vec<&str>) {
    let (mut metadata, mut state, mut section) = (Vec::new(), Vec::new(), "");
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
        } else if section.eq_ignore_ascii_case("state") {
            state.push(line);
        } else if section.eq_ignore_ascii_case("metadata")
            && let Some((key, value)) = line.split_once(':')
        {
            metadata.push((key.trim(), value.trim()));
        }
    }
    (metadata, state)
}

/// Answers what comes up while the position is set up, such as a choice to make as something enters. Whatever the
/// position says about it is set afterwards. It says no to everything that may be said no to.
#[derive(Default)]
pub struct Quiet;

impl Agent for Quiet {
    fn decide(&mut self, _: &Game, d: &Decision) -> Vec<usize> {
        match d.choices.iter().position(|c| *c == Choice::No) {
            Some(no) if d.min == 1 => vec![no],
            _ => (0..d.min).collect(),
        }
    }
}

/// One [`Quiet`] for each player.
fn quiet() -> Vec<Box<dyn Agent>> {
    vec![Box::new(Quiet), Box::new(Quiet)]
}

/// A position that is set up but for what the players take part in: see [`Opening::finish`].
pub struct Opening {
    /// The printing each card was said to have: the edition and the art.
    pub printings: Vec<(CardId, String, String)>,
    /// Who gets priority first.
    priority: PlayerId,
    attacks: Vec<(CardId, Option<CardId>)>,
}

/// What is collected while the cards are made, to be done once all of them are there.
#[derive(Default)]
struct Made {
    ids: HashMap<i32, CardId>,
    cards: Vec<(CardId, Entry)>,
}

impl Made {
    fn id(&self, id: i32) -> Result<CardId, String> {
        self.ids.get(&id).copied().ok_or_else(|| format!("no card with id {id}"))
    }
}

fn halted(stop: Stop) -> String {
    format!("the game stopped: {stop:?}")
}

/// Java's `SpellAbility.resolve` on each part, which asks no conditions and lets nobody pay to stop it.
fn bare(effect: &Effect) -> Arc<Effect> {
    let mut effect = effect.clone();
    effect.conditions.clear();
    effect.unless = None;
    effect.next = effect.next.map(|next| bare(&next));
    Arc::new(effect)
}

/// The script of a token that the file describes. Java: `TokenInfo`.
fn token_script(text: &str) -> Result<String, String> {
    let mut pieces = text.split(',');
    let mut script = format!("Name:{}\nManaCost:no cost\n", pieces.next().unwrap_or_default());
    let (mut power, mut toughness) = ("0", "0");
    for piece in pieces {
        let Some((key, value)) = piece.split_once(':') else { continue };
        match key {
            "P" => power = value,
            "T" => toughness = value,
            "Cost" if value == "no cost" => {}
            "Types" => script += &format!("Types:{}\n", value.replace('-', " ")),
            "Keywords" => {
                for keyword in value.split('-').filter(|k| !k.is_empty()) {
                    script += &format!("K:{keyword}\n");
                }
            }
            "Image" => {}
            "Color" => {
                let color = |c: &str| Colors::from_name(c).ok_or_else(|| format!("token color {c}"));
                let all = value.split(' ').map(color).collect::<Result<Vec<_>, _>>()?;
                let all = all.into_iter().fold(Colors::NONE, Colors::union);
                let named = [
                    (Colors::WHITE, "white"),
                    (Colors::BLUE, "blue"),
                    (Colors::BLACK, "black"),
                    (Colors::RED, "red"),
                    (Colors::GREEN, "green"),
                ];
                let said: Vec<_> = named.iter().filter(|(c, _)| all.0 & c.0 != 0).map(|(_, n)| *n).collect();
                if !said.is_empty() {
                    script += &format!("Colors:{}\n", said.join(","));
                }
            }
            _ => return Err(format!("token part {piece}")),
        }
    }
    if script.contains("Creature") {
        script += &format!("PT:{power}/{toughness}\n");
    }
    Ok(script)
}

/// Names that the files spell wrong. Java's search for cards finds the first one without its accent; the second
/// it does not find, and leaves the card out.
fn spelled(name: &str) -> &str {
    match name {
        "Bartolome del Presidio" => "Bartolom\u{e9} del Presidio",
        "Hematatite Talisman" => "Hematite Talisman",
        "Lim-Dul's Cohort" => "Lim-D\u{fb}l's Cohort",
        _ => name,
    }
}

/// The names that scripts of two puzzles had before the cards were written anew. Java does not find them, and leaves
/// out what the cards had exiled.
fn renamed<'a>(name: &str, script: &'a str) -> &'a str {
    match (name, script) {
        ("Brain Maggot", "TrigExile") => "TrigReveal",
        ("Suspension Field", "DBEffect") => "TrigExile",
        _ => script,
    }
}

/// The front of a card's script.
fn front<'a>(library: &'a Library, name: &str) -> Result<&'a ScriptFace, String> {
    let entry = library.cards.get(name).ok_or_else(|| format!("unknown card {name}"))?;
    entry.card.face(0).ok_or_else(|| format!("no script for {name}"))
}

/// A face with nothing but these lines.
fn made_face(library: &Library, script: &str) -> Result<ScriptFace, String> {
    let (raw, _) = RawCard::parse(script);
    let (card, _) = compile(&raw, library.types(), |_| None);
    card.face(0).cloned().ok_or_else(|| "a script without a face".to_owned())
}

/// What a line of a script does, as the card with `face` would.
fn line_effect(
    library: &Library,
    face: &ScriptFace,
    line: &str,
    targeted: Option<Target>,
) -> Result<Arc<Effect>, String> {
    let made = made_face(library, &format!("Name:Puzzle\nSVar:PuzzleLine:{line}"))?;
    let Some(SVar::Ability(a)) = made.svars.get("PuzzleLine") else { return Err(format!("script {line}")) };
    let mut a: Ability = a.clone();
    // Java: `GameState.executeScript`, which takes out what the script says it is about to aim it elsewhere
    // What would be chosen is aimed at the same way: Java leaves that choice to its AI, whatever the file says
    if let Some(target) = targeted.filter(|_| a.params.contains("Defined") || a.params.contains("Choices")) {
        a.params.remove("Defined");
        a.params.remove("Choices");
        let what = if matches!(target, Target::Player(_)) { "Player" } else { "Card" };
        a.params.set("ValidTgts", what);
        a.targets = Some(rf_cards::filter::Filter::parse(what));
    }
    // Java's `resolve` lets nobody pay to stop it
    a.params.remove("UnlessCost");
    a.params.remove("UnlessPayer");
    // the other targets of the card are none of this line's business, and would make `Targeted` ambiguous
    let mut svars = SVars::default();
    for (name, svar) in face.svars.iter() {
        if !matches!(svar, SVar::Ability(other) if other.params.contains("ValidTgts") && !line.contains(name)) {
            svars.insert(name, svar.clone());
        }
    }
    let mut face = ScriptFace { abilities: Vec::new(), svars, ..face.clone() };
    face.svars.insert("PuzzleLine", SVar::Ability(a.clone()));
    let tokens = |name: &str| library.token(name);
    let lower = Lower { in_effect: true, ..Lower::new(&face, library.types(), &tokens) };
    lower.effect(&a).map_err(|missing| format!("script {line}: {missing}"))
}

impl Puzzle {
    /// Sets a new game of two players with empty decks to the position, as far as nobody has to be asked. Java:
    /// `GameState.applyGameOnThread` up to where the combat begins.
    pub fn set_up(&self, game: &mut Game) -> Result<Opening, String> {
        let state = &self.state;
        let mut quiet = quiet();
        let io: Io<'_, '_> = &mut quiet;

        game.turn = state.turn;
        game.active = state.active;
        game.phase = state.phase;
        game.first = Some(PlayerId(0));
        game.frozen = true;
        let mut made = Made::default();
        let mut printings = Vec::new();
        for (p, side) in state.sides.iter().enumerate() {
            game.set_up_player(io, PlayerId(p as u8), side, &mut made, &mut printings)?;
        }
        game.put_attachments(&made)?;
        game.put_chosen(&made)?;
        game.put_merged(&made)?;
        game.refresh();
        // Java goes through these in no set order (`cardToScript` is a `HashMap`); here it is that of the file
        for (id, entry) in &made.cards {
            for option in &entry.options {
                if let Opt::Script(script) = option {
                    game.execute(io, (*id, 0), script, &made, game.card(*id).controller, false)?;
                }
            }
        }
        for (p, side) in state.sides.iter().enumerate() {
            for spell in &side.precast {
                game.precast(io, spell, &mut made, PlayerId(p as u8), false)?;
            }
        }
        for (id, entry) in &made.cards {
            for option in &entry.options {
                if let Opt::Damage(damage) = option {
                    game.card_mut(*id).damage = *damage;
                }
            }
        }
        // nothing that happened so far triggers anything
        game.waiting.clear();
        game.pending.clear();
        game.reset_triggers();
        let mut priority = state.active;
        for (p, side) in state.sides.iter().enumerate() {
            for spell in &side.put_on_stack {
                priority = PlayerId(p as u8);
                game.precast(io, spell, &mut made, priority, true)?;
            }
        }
        game.refresh();
        let mut attacks = Vec::new();
        for (id, entry) in &made.cards {
            for option in &entry.options {
                if let Opt::Attacking(whom) = option {
                    attacks.push((*id, whom.map(|w| made.id(w)).transpose()?));
                }
            }
        }
        Ok(Opening { printings, priority, attacks })
    }

    /// The rest of setting up: the combat, going on to a later phase, and the goal. Returns who gets priority, from
    /// where [`Game::finish_turn`] goes on.
    pub fn finish(&self, game: &mut Game, io: Io<'_, '_>, opening: &Opening) -> Result<PlayerId, Stop> {
        let state = &self.state;
        if matches!(state.phase, Phase::DeclareAttackers | Phase::DeclareBlockers) {
            game.phase = Phase::DeclareAttackers;
            game.put_combat(&opening.attacks);
            game.stack_triggers(io)?;
            if state.phase == Phase::DeclareBlockers && game.stack.is_empty() {
                game.frozen = false;
                game.advance_to(io, Phase::DeclareBlockers)?;
            }
        }
        game.unfreeze(io)?;
        if let Some(phase) = state.advance {
            game.advance_to(io, phase)?;
        }
        if state.remove_sickness {
            game.cards.iter_mut().for_each(|c| c.settled = true);
        }
        game.state_actions(io)?;
        // what the steps on the way set off goes on the stack before anybody gets priority
        if state.advance.is_some() {
            game.stack_triggers(io)?;
        }
        for (p, side) in state.sides.iter().enumerate() {
            // some positions have a player at less than no life, which only counts from here on
            if let Some(life) = side.life.filter(|life| *life <= 0) {
                game.player_mut(PlayerId(p as u8)).life = life;
            }
        }
        if !self.hide_goal {
            let rules = self.goal_rules(&game.library, game.phase).map_err(Stop::Broken)?;
            game.place(rules, PlayerId(0), Zone::Command);
        }
        if self.human_control {
            game.give_reign_for_good(PlayerId(1), PlayerId(0));
        }
        // Java's mistakes: a puzzle that begins in the upkeep of turn 1 has no draw step, as if it were the first turn of
        // a game, and one that leaves out the library is lost in the draw step, whatever its solution is
        game.begun_midway = true;
        let me = PlayerId(0);
        let drawn = game.active == me && game.phase as u8 >= Phase::Draw as u8;
        game.no_library_told = (!drawn && game.player(me).library.is_empty()).then_some(me);
        game.refresh();
        Ok(opening.priority)
    }

    /// The last turn in which the goal can be reached. Java: `turns` plus one if the position is in the cleanup step,
    /// compared with the number of the turn in the whole game.
    ///
    /// Java's mistake: a position that begins in turn 2 or later, with a limit of fewer turns than that, has a limit
    /// that is never reached, so the puzzle cannot be lost. Such a limit counts from the turn it begins in.
    fn last_turn(&self, phase: Phase) -> u32 {
        let correction = u32::from(phase == Phase::Cleanup);
        let limit = self.turns + correction;
        if self.state.turn > limit { self.state.turn + limit.saturating_sub(1) } else { limit }
    }

    /// The object that wins or loses the game. Java: `Puzzle.addGoalEnforcement`.
    fn goal_rules(&self, library: &Library, phase: Phase) -> Result<Arc<CardRules>, String> {
        let limit = self.last_turn(phase);
        let goal = self.goal.to_lowercase();
        let targets = |default: &str| self.targets.clone().unwrap_or_else(|| default.to_owned());
        let at_turn = |phase: &str, turn: u32| {
            format!("Mode$ Phase | Phase$ {phase} | TriggerZones$ Command | Static$ True | TurnCount$ {turn}")
        };
        let wins = "DB$ WinsGame | Defined$ You";
        let mut end = (at_turn("Cleanup", limit), "DB$ LosesGame | Defined$ You".to_owned());
        let mut extra = None;
        let count =
            |compare: String| format!("{wins} | ConditionCheckSVar$ PermCount | ConditionSVarCompare$ {compare}");
        let mut counted = None;
        match goal.as_str() {
            "win" => {}
            "survive" => end = (at_turn("Upkeep", limit + 1), wins.to_owned()),
            "destroy specified permanents"
            | "destroy specified creatures"
            | "remove specified permanents from the battlefield"
            | "kill specified creatures" => {
                let targets = targets("Creature.OppCtrl");
                let line = format!(
                    "Mode$ ChangesZone | Origin$ Battlefield | Destination$ Any | ValidCard$ {targets} | Static$ True"
                );
                extra = Some((line, count("EQ0".to_owned())));
                counted = Some(targets);
            }
            "put the specified permanent on the battlefield" | "play the specified permanent" => {
                let targets = self.targets.clone().ok_or("a goal without targets")?;
                let line = format!(
                    "Mode$ ChangesZone | Origin$ Any | Destination$ Battlefield | ValidCard$ {targets} | Static$ True"
                );
                extra = Some((line, count(format!("GE{}", self.target_count))));
                counted = Some(targets);
            }
            "gain control of specified permanents" => {
                let targets = targets("Card.inZoneBattlefield+OppCtrl");
                // Java also writes `ValidCards$`, which the trigger does not read
                extra = Some(("Mode$ ChangesController | Static$ True".to_owned(), count("EQ0".to_owned())));
                counted = Some(targets);
            }
            "win before opponent's next turn" => {
                end.0 = "Mode$ Phase | Phase$ Upkeep | ValidPlayer$ Opponent | TriggerZones$ Command | Static$ True"
                    .to_owned();
            }
            _ => return Err(format!("goal {}", self.goal)),
        }
        let mut script = format!("Name:{GOAL}\n");
        for (i, (trigger, effect)) in extra.into_iter().chain([end]).enumerate() {
            script += &format!("T:{trigger} | Execute$ Goal{i}\nSVar:Goal{i}:{effect}\n");
        }
        if let Some(targets) = counted {
            script += &format!("SVar:PermCount:Count$Valid {targets}\n");
        }
        let tokens = |name: &str| library.token(name);
        scripted(&script, library.types(), &tokens).map_err(|missing| format!("goal {}: {missing}", self.goal))
    }
}

impl Game {
    /// Java: `GameState.setupPlayerState`.
    fn set_up_player(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        side: &Side,
        made: &mut Made,
        printings: &mut Vec<(CardId, String, String)>,
    ) -> Result<(), String> {
        if let Some(name) = side.name.as_ref().filter(|n| !n.is_empty()) {
            self.player_mut(p).name.clone_from(name);
        }
        self.player_mut(p).hand_size = 7;
        let mut zones: [Vec<(CardId, &Entry)>; 7] = Default::default();
        for (zone, entries) in side.zones.iter().enumerate() {
            for entry in entries {
                let id = self.puzzle_card(entry, p, side)?;
                for option in &entry.options {
                    if let Opt::Id(n) = option {
                        made.ids.insert(*n, id);
                    }
                }
                if let Some(set) = &entry.set {
                    printings.push((id, set.clone(), entry.art.clone().unwrap_or_default()));
                }
                made.cards.push((id, entry.clone()));
                zones[zone].push((id, entry));
            }
        }
        if let Some(life) = side.life.filter(|life| *life >= 0) {
            self.player_mut(p).life = life;
        }
        self.player_mut(p).lands_played = side.lands_played;
        for (zone, cards) in ZONES.into_iter().zip(&zones) {
            if zone != Zone::Battlefield {
                for (id, entry) in cards {
                    self.put_there(*id, zone);
                    self.mark(*id, entry)?;
                }
                continue;
            }
            // the tokens are simply there; the other cards enter one after the other
            let (tokens, others): (Vec<_>, Vec<_>) = cards.iter().partition(|(id, _)| self.card(*id).token);
            for (id, entry) in &tokens {
                self.put_there(*id, zone);
                if entry.options.iter().any(|o| matches!(o, Opt::Transformed)) {
                    self.show_face(*id, Face::Backside);
                }
                self.mark(*id, entry)?;
            }
            for (id, entry) in &others {
                self.enter(io, *id, entry)?;
            }
        }
        self.player_mut(p).pool.clear();
        self.puzzle_mana(p, &side.mana, false);
        self.puzzle_mana(p, &side.persistent, true);
        self.player_mut(p).counters.clone_from(&side.counters);
        for _ in 0..side.tempted {
            self.raise_ring(p);
        }
        if side.speed > 0 {
            self.change_speed(p, side.speed);
        }
        self.refresh();
        Ok(())
    }

    /// A card as the file describes it, not yet anywhere.
    fn puzzle_card(&mut self, entry: &Entry, p: PlayerId, side: &Side) -> Result<CardId, String> {
        let library = self.library.clone();
        let tokens = |name: &str| library.token(name);
        let (mut rules, token) = match &entry.what {
            What::Card(name) => (library.find(name).map_err(|e| format!("{e:?}"))?, false),
            What::Token(text) => {
                let script = token_script(text)?;
                let rules = scripted(&script, library.types(), &tokens);
                (rules.map_err(|missing| format!("token {text}: {missing}"))?, true)
            }
            What::TokenScript(name) => (library.token(name)?, true),
        };
        for option in &entry.options {
            let Opt::Ability(name) = option else { continue };
            let line = side.abilities.iter().find(|(n, _)| n == name).map(|(_, line)| line);
            let line = line.ok_or_else(|| format!("no line for ability {name}"))?;
            let face = made_face(&library, &format!("Name:{}\nA:{line}", rules.name))?;
            let a = face.abilities.first().ok_or_else(|| format!("ability {line}"))?;
            let mut more = CardRules::clone(&rules);
            Lower::new(&face, library.types(), &tokens)
                .ability(a, &mut more)
                .map_err(|missing| format!("ability {line}: {missing}"))?;
            rules = Arc::new(more);
        }
        let id = self.create(rules, p, Zone::Nowhere, token);
        if entry.options.iter().any(|o| matches!(o, Opt::IsToken)) {
            self.card_mut(id).token = true;
        }
        Ok(id)
    }

    /// Puts a card into a zone without anything seeing it arrive.
    fn put_there(&mut self, id: CardId, zone: Zone) {
        let owner = self.card(id).owner;
        if let Some(list) = self.zone_list(owner, zone) {
            list.push(id);
        }
        let time = self.tick();
        let card = self.card_mut(id);
        (card.zone, card.settled, card.timestamp) = (zone, true, time);
        self.refresh();
    }

    /// A permanent that is not a token enters. Java moves it from the hand, so that what replaces entering applies.
    fn enter(&mut self, io: Io<'_, '_>, id: CardId, entry: &Entry) -> Result<(), String> {
        let p = self.card(id).controller;
        let face = entry.options.iter().find_map(|o| match o {
            Opt::FaceDown { cloaked: true, .. } => Some(Face::Cloaked),
            Opt::FaceDown { .. } => Some(Face::FaceDown),
            Opt::Transformed => Some(Face::Backside),
            Opt::Meld(_) => Some(Face::Meld),
            _ => None,
        });
        let owner = entry.options.iter().find_map(|o| if let Opt::Owner(q) = o { Some(*q) } else { None });
        if let Some(owner) = owner {
            self.card_mut(id).owner = owner;
        }
        if !entry.options.iter().any(|o| matches!(o, Opt::NoEtb)) {
            self.put_there(id, Zone::Hand);
        }
        // an Aura is put on itself for now, and on what it enchants once everything is there
        let aura = self.card(id).rules.types.has_subtype("Aura");
        // Java asks whether it is sick before it enters, which a card with haste is not, so `SummonSick` is lost
        let hasty = self.has(id, Kw::Haste);
        let how = Arrival { controller: Some(p), attach_to: aura.then_some(id), face, ..Arrival::default() };
        self.move_cards_with(io, &[id], Zone::Battlefield, &how).map_err(halted)?;
        match self.card(id).zone {
            Zone::Battlefield => {}
            // Java's mistake: a land that asks for another to be sacrificed goes to the graveyard when the file lists
            // the other one after it. The file says where it is.
            Zone::Graveyard => {
                let owner = self.card(id).owner;
                if let Some(list) = self.zone_list(owner, Zone::Graveyard) {
                    list.retain(|c| *c != id);
                }
                self.put_there(id, Zone::Battlefield);
            }
            _ => return Err(format!("{} did not enter the battlefield", self.name(id))),
        }
        // whether it is tapped and what counters it has are the file's say, not that of what happens as it enters
        let card = self.card_mut(id);
        card.counters.clear();
        card.tapped = false;
        self.mark(id, entry)?;
        if hasty {
            self.card_mut(id).settled = true;
        }
        Ok(())
    }

    /// What the file says about a card that is where it belongs.
    fn mark(&mut self, id: CardId, entry: &Entry) -> Result<(), String> {
        let battlefield = self.card(id).zone == Zone::Battlefield;
        let mut sick = false;
        for option in &entry.options {
            match option {
                Opt::Tapped => self.card_mut(id).tapped = true,
                Opt::Renowned => self.card_mut(id).renowned = true,
                Opt::Monstrous => self.card_mut(id).monstrous = true,
                Opt::Solved => self.card_mut(id).marks.solved = true,
                Opt::Suspected => {
                    let ctx = self.ctx(id);
                    self.set_attribute(self.obj(id), Attribute::Suspected, true, &ctx);
                }
                Opt::Counters(counters) => self.card_mut(id).counters.clone_from(counters),
                Opt::SummonSick => sick = true,
                Opt::FaceDown { manifested, .. } => {
                    if !battlefield {
                        self.show_face(id, Face::FaceDown);
                    }
                    self.card_mut(id).manifested = *manifested;
                }
                Opt::Transformed if !battlefield => {
                    self.show_face(id, Face::Backside);
                }
                Opt::Meld(Some(name)) => {
                    let rules = self.library.find(name).map_err(|e| format!("{e:?}"))?;
                    let owner = self.card(id).owner;
                    let other = self.create(rules, owner, Zone::Nowhere, false);
                    self.card_mut(id).merged = vec![id, other];
                }
                Opt::OnAdventure => {
                    let by = self.card(id).controller;
                    self.card_mut(id).adventurer = Some(by);
                }
                Opt::Foretold => {
                    let o = self.obj(id);
                    self.foretell_it(o, false);
                    self.show_face(id, Face::FaceDown);
                    let owner = self.card(id).owner;
                    self.card_mut(id).seen_by.push(owner);
                }
                Opt::ClassLevel(level) => self.raise_class(id, *level)?,
                Opt::Unlocked(door) => {
                    let p = self.card(id).controller;
                    self.unlock(id, p, *door);
                }
                _ => {}
            }
        }
        self.card_mut(id).settled = !sick;
        Ok(())
    }

    fn raise_class(&mut self, id: CardId, to: i32) -> Result<(), String> {
        let mut io = quiet();
        for level in 2..=to {
            let text = format!("Level {level}");
            let up = self.card(id).rules.activated.iter().find(|a| a.tag == Tag::Class && a.text == text);
            let effect = Arc::clone(&up.ok_or_else(|| format!("class level {level}"))?.effect);
            let ctx = self.ctx(id);
            self.run_now(&mut io, &effect, ctx).map_err(halted)?;
        }
        Ok(())
    }

    fn puzzle_mana(&mut self, p: PlayerId, kinds: &[usize], persistent: bool) {
        if kinds.is_empty() {
            return;
        }
        // Java makes it with a card that is nowhere
        let dummy = self.create(Arc::new(CardRules::default()), p, Zone::Nowhere, false);
        let source = self.snap(dummy);
        let spec = persistent.then(|| Arc::new(ManaSpec { persistent: true, ..ManaSpec::default() }));
        let mana = kinds.iter().map(|kind| Mana {
            kind: *kind,
            snow: false,
            source: Arc::clone(&source),
            spec: spec.clone(),
            by: p,
        });
        self.player_mut(p).pool.extend(mana);
    }

    /// Java: `GameState.handleCardAttachments`.
    fn put_attachments(&mut self, made: &Made) -> Result<(), String> {
        let mut onto = Vec::new();
        for (id, entry) in &made.cards {
            for option in &entry.options {
                if let Opt::AttachedTo(host) = option {
                    onto.push((*id, made.id(*host)?));
                }
            }
        }
        for (_, host) in &onto {
            for other in self.battlefield.clone() {
                if self.card(other).attached_to == Some(*host) {
                    self.card_mut(other).attached_to = None;
                }
            }
        }
        for (id, host) in onto {
            let types = &self.card(id).rules.types;
            if ["Aura", "Equipment", "Fortification"].iter().any(|t| types.has_subtype(t)) {
                self.card_mut(id).attached_to = None;
                let you = self.card(id).controller;
                self.set_host(id, host);
                self.reconfigured(id, you);
                self.refresh();
            }
        }
        for (id, entry) in &made.cards {
            for option in &entry.options {
                if let Opt::Enchanting(p) = option {
                    self.card_mut(*id).attached_to = None;
                    self.card_mut(*id).marks.enchants = Some(*p);
                    self.refresh();
                }
            }
        }
        Ok(())
    }

    /// Java: `GameState.handleChosenEntities` and `handleRememberedEntities`.
    fn put_chosen(&mut self, made: &Made) -> Result<(), String> {
        for (id, entry) in &made.cards {
            let id = *id;
            let objects = |g: &Self, ids: &[i32]| ids.iter().map(|n| made.id(*n).map(|c| g.obj(c))).collect();
            for option in &entry.options {
                match option {
                    Opt::ChosenColor(colors) => self.card_mut(id).chosen.colors = Some(*colors),
                    Opt::ChosenType(t) => self.card_mut(id).chosen.types = Some(t.clone()),
                    Opt::ChosenType2(t) => self.card_mut(id).chosen.second_type = Some(t.clone()),
                    Opt::Named(names) => self.card_mut(id).chosen.names.clone_from(names),
                    Opt::ChosenCards(ids) => {
                        let chosen: Result<Vec<_>, String> = objects(self, ids);
                        self.card_mut(id).chosen.cards = chosen?;
                    }
                    Opt::Remembered(ids) => {
                        let all: Result<Vec<_>, String> = objects(self, ids);
                        self.card_mut(id).remembered.extend(all?.into_iter().map(Target::Card));
                    }
                    Opt::Imprinting(ids) => {
                        let all: Result<Vec<_>, String> = objects(self, ids);
                        self.card_mut(id).imprinted.extend(all?.into_iter().map(Target::Card));
                    }
                    Opt::ExiledWith(host) => {
                        let host = made.id(*host)?;
                        let (with, by) = (self.obj(host), self.card(host).controller);
                        let card = self.card_mut(id);
                        (card.exiled_with, card.exiled_by) = (Some(with), Some(by));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Java: `GameState.handleMergedCards`.
    fn put_merged(&mut self, made: &Made) -> Result<(), String> {
        for (id, entry) in &made.cards {
            for option in &entry.options {
                let Opt::Merged(names) = option else { continue };
                for name in names {
                    let rules = self.library.find(name).map_err(|e| format!("{e:?}"))?;
                    let owner = self.card(*id).owner;
                    let below = self.create(rules, owner, Zone::Nowhere, false);
                    self.put_under(*id, below);
                }
            }
        }
        Ok(())
    }

    /// Java: `GameState.executeScript`.
    fn execute(
        &mut self,
        io: Io<'_, '_>,
        (id, side): (CardId, usize),
        script: &str,
        made: &Made,
        by: PlayerId,
        stacked: bool,
    ) -> Result<(), String> {
        let (script, target) = match script.rsplit_once("->") {
            None => (script, None),
            Some((rest, whom)) => (rest, Some(self.aimed(whom, made)?)),
        };
        let library = self.library.clone();
        let name = self.card(id).whole.name.clone();
        let (written, script) = (script, renamed(&name, script));
        if let ("DBEffect", "TrigExile", Some(Target::Card(o))) = (written, script, target) {
            // the file has the card in exile already, but what exiles it takes it from the battlefield
            let owner = self.card(o.id).owner;
            if let Some(list) = self.zone_list(owner, Zone::Exile) {
                list.retain(|c| *c != o.id);
            }
            self.put_there(o.id, Zone::Battlefield);
        }
        let mut kind = AbilityKind::None;
        let effect = if let Ok(n) = script.parse::<usize>() {
            // the spell itself comes first, then what the script says it can do
            // Java's mistake: the number of the adventure's spell is looked up in the front of the card, which has no
            // such ability, and it stops with an error
            let face = match side {
                0 => front(&library, &name)?,
                _ => library.cards.get(&name).and_then(|e| e.card.face(side)).ok_or_else(|| format!("{name} face"))?,
            };
            let n = if side == 0 { n } else { 0 };
            let spell = face.types.core.iter().any(|t| matches!(t, CoreType::Instant | CoreType::Sorcery));
            let at = if spell { Some(n) } else { n.checked_sub(1) };
            let abilities = face.abilities.iter().filter(|a| spell || a.kind != Kind::Spell);
            let a = at.and_then(|at| abilities.clone().nth(at));
            let a = a.ok_or_else(|| format!("{name} has no ability {n}"))?;
            let tokens = |name: &str| library.token(name);
            let mut rules = CardRules::default();
            Lower::new(face, library.types(), &tokens)
                .ability(a, &mut rules)
                .map_err(|missing| format!("{name} ability {n}: {missing}"))?;
            let found = rules.activated.first().map(|a| Arc::clone(&a.effect)).or(rules.spell);
            kind = AbilityKind::Activated;
            found.ok_or_else(|| format!("{name} ability {n}"))?
        } else if let Some(keyword) = script.strip_prefix("KW#") {
            // only the part that the keyword adds to the spell
            if keyword != "AwakenOnly" {
                return Err(format!("script {script}"));
            }
            let face = front(&library, &name)?;
            let awaken = face.keywords.iter().find_map(|k| k.raw.strip_prefix("Awaken:"));
            let n = awaken.and_then(|k| k.split(':').next()).ok_or_else(|| format!("{name} has no awaken"))?;
            let mut face = face.clone();
            let animate = "DB$ Animate | Defined$ ParentTarget | Power$ 0 | Toughness$ 0 | Types$ Creature,Elemental \
                | Duration$ Permanent | Keywords$ Haste";
            let made = made_face(&library, &format!("Name:Puzzle\nSVar:PuzzleAnimate:{animate}"))?;
            if let Some(animate) = made.svars.get("PuzzleAnimate") {
                face.svars.insert("PuzzleAnimate", animate.clone());
            }
            let line = format!(
                "DB$ PutCounter | CounterType$ P1P1 | CounterNum$ {n} | ValidTgts$ Land.YouCtrl | SubAbility$ PuzzleAnimate"
            );
            line_effect(&library, &face, &line, None)?
        } else {
            let face = front(&library, &name)?;
            let line = match script.strip_prefix("CustomScript:") {
                Some(line) => line.to_owned(),
                None => {
                    let raw = library.cards.get(&name).and_then(|e| match &e.raw.faces[0] {
                        Some(FaceSlot::Face(f)) => f.svars.get(&script.to_ascii_lowercase()),
                        _ => None,
                    });
                    raw.ok_or_else(|| format!("{name} has no SVar {script}"))?.1.text.clone()
                }
            };
            line_effect(&library, face, &line, target)?
        };
        self.run_aimed_at(io, id, &bare(&effect), by, kind, target, stacked)
    }

    /// The effect of a card, aimed at `target`: it resolves at once, or goes on the stack.
    #[allow(clippy::too_many_arguments)]
    fn run_aimed_at(
        &mut self,
        io: Io<'_, '_>,
        id: CardId,
        effect: &Arc<Effect>,
        by: PlayerId,
        kind: AbilityKind,
        target: Option<Target>,
        stacked: bool,
    ) -> Result<(), String> {
        let ctx = Ctx { you: by, kind, targets: target.into_iter().collect(), ..self.ctx(id) };
        let mut steps = Vec::new();
        let mut next = Some(effect);
        let mut aim = target;
        while let Some(e) = next {
            // only the first part that has a target gets it
            let targets: Vec<_> = if e.target.is_some() { aim.take().into_iter().collect() } else { Vec::new() };
            let shares = match e.target.as_ref().and_then(|t| t.divide.clone()) {
                Some(amount) if !targets.is_empty() => vec![self.amount(&amount, &ctx, &[])],
                _ => Vec::new(),
            };
            let controllers = targets
                .iter()
                .filter_map(|t| if let Target::Card(o) = t { Some((o.id, self.card(o.id).controller)) } else { None })
                .collect();
            steps.push(Step { effect: Arc::clone(e), targets, controllers, chooser: None, shares });
            next = e.next.as_ref();
        }
        let text = self.card(id).rules.name.clone();
        if stacked {
            let spell = (self.card(id).zone == Zone::Stack).then_some(id);
            self.stack.push(StackItem {
                spell,
                lost_card: false,
                ctx,
                steps,
                trigger: None,
                loyalty: false,
                tag: Tag::Plain,
                exhaust: false,
                power_up: false,
                bare: false,
                text,
            });
            if spell.is_some() {
                self.cast_event(id, by);
            }
            return Ok(());
        }
        let mut ctx = ctx;
        let this = self.tick();
        let before = self.resolving.replace(this);
        let done = self.run_steps(io, &mut ctx, &steps, 0, &text);
        self.resolving = before;
        self.refresh();
        done.map_err(halted)
    }

    fn aimed(&self, whom: &str, made: &Made) -> Result<Target, String> {
        Ok(match whom.trim() {
            w if w.eq_ignore_ascii_case("human") => Target::Player(PlayerId(0)),
            w if w.eq_ignore_ascii_case("ai") => Target::Player(PlayerId(1)),
            w => Target::Card(self.obj(made.id(number("target", w)?)?)),
        })
    }

    /// A spell or ability that was used before the position begins, or is on the stack as it does. Java:
    /// `GameState.precastSpellFromCard`.
    fn precast(
        &mut self,
        io: Io<'_, '_>,
        spell: &str,
        made: &mut Made,
        by: PlayerId,
        stacked: bool,
    ) -> Result<(), String> {
        let (mut name, mut script, mut target) = (spell, None, None);
        if let Some((n, s)) = spell.split_once(':') {
            (name, script) = (n.trim(), Some(s.trim()));
        } else if let Some((n, whom)) = spell.split_once("->") {
            (name, target) = (n.trim(), Some(self.aimed(whom, made)?));
        }
        let name = name.replace('^', ":");
        let mut other_face = 0;
        let id = if let Ok(n) = name.parse::<i32>() {
            made.id(n)?
        } else {
            let rules = self.library.find(&name).map_err(|e| format!("{e:?}"))?;
            let back = self.library.cards.get(&name).and_then(|e| e.card.face(1));
            other_face = usize::from(back.is_some_and(|f| f.name.eq_ignore_ascii_case(&name)));
            let zone = if stacked && script.is_none() { Zone::Stack } else { Zone::Nowhere };
            self.create(rules, by, zone, false)
        };
        if let Some(script) = script {
            // the player of the card is the one who does it
            let by = self.card(id).controller;
            return self.execute(io, (id, other_face), script, made, by, stacked);
        }
        // the back of a card is named: its spell is used, and the card goes nowhere
        if other_face != 0 {
            let script = spell.split_once("->").map_or_else(|| "0".to_owned(), |(_, whom)| format!("0->{whom}"));
            return self.execute(io, (id, other_face), &script, made, by, stacked);
        }
        let rules = Arc::clone(&self.card(id).rules);
        // an Aura with nothing named to enchant does nothing
        if rules.types.has_subtype("Aura") && target.is_none() {
            return Ok(());
        }
        if rules.is(CoreType::Instant) || rules.is(CoreType::Sorcery) {
            let effect = rules.spell.clone().ok_or_else(|| format!("{name} has no spell"))?;
            return self.run_aimed_at(io, id, &effect, by, AbilityKind::Spell, target, stacked);
        }
        if stacked {
            return Err(format!("{spell} on the stack"));
        }
        let mut how = Arrival { controller: Some(by), ..Arrival::default() };
        match target {
            Some(Target::Card(o)) => how.attach_to = Some(o.id),
            Some(Target::Player(p)) => how.enchants = vec![(id, p)],
            _ => {}
        }
        self.move_cards_with(io, &[id], Zone::Battlefield, &how).map_err(halted)?;
        self.refresh();
        Ok(())
    }

    /// The attack that the position is in the middle of. Nobody taps for it, and nothing triggers on it.
    fn put_combat(&mut self, attacks: &[(CardId, Option<CardId>)]) {
        let p = self.active;
        let opponent = PlayerId(1 - p.0);
        let made: Vec<_> = attacks
            .iter()
            .enumerate()
            .filter(|(_, (id, _))| self.card(*id).zone == Zone::Battlefield)
            .map(|(band, (id, whom))| Attack {
                attacker: self.obj(*id),
                defender: whom.map_or(Target::Player(opponent), |w| Target::Card(self.obj(w))),
                band,
                blocked: false,
                blockers: Vec::new(),
            })
            .collect();
        let attacked = made.iter().filter_map(|a| if let Target::Player(p) = a.defender { Some(p) } else { None });
        let attacked = attacked.collect();
        let declared = made.iter().map(|a| a.attacker).collect();
        self.combat = Some(Combat { attacks: made, attacked, declared, ..Combat::default() });
    }
}

/// The position as text, one thing per line, the same as `tools/lockstep/Puzzles.java` writes of Forge's: what
/// `rf puzzles --java` compares. Cards are told by their names, as their numbers differ.
pub fn describe(game: &Game) -> String {
    let p = |id: PlayerId| format!("p{}", id.0);
    let name = |id: CardId| game.card(id).rules.name.clone();
    let target = |t: &Target| match t {
        Target::Card(o) => name(o.id),
        Target::Player(q) => p(*q),
        Target::Ability(a) => name(a.source.id),
    };
    let sorted = |mut list: Vec<String>| {
        list.sort();
        list.join(",")
    };
    let counted = |list: &[(CounterKind, i32)]| {
        sorted(list.iter().filter(|(_, n)| *n != 0).map(|(k, n)| format!("{}={n}", k.name().to_uppercase())).collect())
    };
    let phase = match game.phase {
        Phase::Untap => "UNTAP",
        Phase::Upkeep => "UPKEEP",
        Phase::Draw => "DRAW",
        Phase::Main1 => "MAIN1",
        Phase::BeginCombat => "COMBAT_BEGIN",
        Phase::DeclareAttackers => "COMBAT_DECLARE_ATTACKERS",
        Phase::DeclareBlockers => "COMBAT_DECLARE_BLOCKERS",
        Phase::CombatDamage => "COMBAT_DAMAGE",
        Phase::EndCombat => "COMBAT_END",
        Phase::Main2 => "MAIN2",
        Phase::End => "END_OF_TURN",
        Phase::Cleanup => "CLEANUP",
    };
    let mut out = vec![format!("turn {} {phase} active {}", game.turn, p(game.active))];
    for item in &game.stack {
        let targets = item.steps.iter().flat_map(|s| &s.targets).map(target).collect::<Vec<_>>().join(",");
        out.push(format!("stack {} {} [{targets}]", p(item.ctx.you), item.ctx.source.rules.name));
    }
    let mut goal = false;
    for q in game.player_ids() {
        let player = game.player(q);
        let mut pool = [0; 6];
        player.pool.iter().for_each(|m| pool[m.kind] += 1);
        let pool = pool.map(|n: i32| n.to_string()).join(",");
        out.push(format!(
            "player {} life {} lands {} ring {} speed {} pool {pool} counters {}",
            p(q),
            player.life,
            player.lands_played,
            player.standing.tempted,
            player.standing.speed,
            counted(&player.counters),
        ));
        let zones = [
            ("hand", &player.hand),
            ("library", &player.library),
            ("graveyard", &player.graveyard),
            ("exile", &player.exile),
            ("sideboard", &player.sideboard),
        ];
        for (zone, cards) in zones {
            let each = cards.iter().map(|id| {
                let c = game.card(*id);
                let mut said = name(*id);
                if c.face.is_down() {
                    said = "(down)".to_owned();
                }
                // a card that is on an adventure counts as exiled with itself
                let with = c.exiled_with.map(|o| name(o.id)).or_else(|| c.adventurer.map(|_| name(*id)));
                if let Some(with) = with.filter(|_| zone == "exile") {
                    said += &format!("<{with}");
                }
                said
            });
            out.push(format!("{zone} {} {}", p(q), each.collect::<Vec<_>>().join("|")));
        }
        goal |= player.command.iter().any(|id| name(*id) == GOAL);
    }
    let mut permanents = Vec::new();
    for &id in &game.battlefield {
        let c = game.card(id);
        let creature = c.rules.is(CoreType::Creature);
        let host = c.attached_to.map(name).or_else(|| c.marks.enchants.map(p));
        let colors = c.chosen.colors.map_or_else(String::new, |colors| {
            let each = [(Colors::WHITE, "W"), (Colors::BLUE, "U"), (Colors::BLACK, "B"), (Colors::RED, "R")];
            let each = each.iter().chain(&[(Colors::GREEN, "G")]).filter(|(k, _)| colors.0 & k.0 != 0);
            each.map(|(_, letter)| *letter).collect()
        });
        let face = match c.face {
            Face::Original => "Original",
            Face::Backside => "Backside",
            Face::Flipped => "Flipped",
            Face::Meld => "Meld",
            Face::LeftSplit => "LeftSplit",
            Face::RightSplit => "RightSplit",
            Face::FaceDown | Face::Cloaked => "FaceDown",
            Face::EmptyRoom => "EmptyRoom",
            _ => "Other",
        };
        let sick = creature && !c.settled && !game.has(id, Kw::Haste);
        permanents.push(format!(
            "permanent {} owner {} \"{}\" {face} {} {} {} damage {} pt {} counters {} host {} color {colors} type {} \
             named {} chosen {} remembered {} imprinted {} with {} merged {}",
            p(c.controller),
            p(c.owner),
            name(id),
            if c.token { "token" } else { "card" },
            if c.tapped { "tapped" } else { "untapped" },
            if sick { "sick" } else { "ready" },
            c.damage,
            if creature { format!("{}/{}", c.now.power, c.now.toughness) } else { "-".to_owned() },
            counted(&c.counters),
            host.unwrap_or_else(|| "-".to_owned()),
            c.chosen.types.clone().unwrap_or_default(),
            sorted(c.chosen.names.clone()),
            sorted(c.chosen.cards.iter().map(|o| name(o.id)).collect()),
            sorted(c.remembered.iter().map(target).collect()),
            sorted(c.imprinted.iter().map(target).collect()),
            c.exiled_with.map_or_else(String::new, |o| name(o.id)),
            // Forge does not count the two halves of a melded card among the merged ones
            if c.face == Face::Meld { 0 } else { c.merged.len() },
        ));
    }
    permanents.sort();
    out.append(&mut permanents);
    if let Some(combat) = &game.combat {
        let mut attacks: Vec<_> = combat
            .attacks
            .iter()
            .map(|a| {
                let blockers = sorted(a.blockers.iter().map(|b| name(b.id)).collect());
                format!("attack {} -> {} blocked by {blockers}", name(a.attacker.id), target(&a.defender))
            })
            .collect();
        attacks.sort();
        out.append(&mut attacks);
    }
    out.push(format!("goal {}", if goal { "yes" } else { "no" }));
    out.join("\n") + "\n"
}
