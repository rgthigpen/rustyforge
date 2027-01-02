//! What happened in a game, for people: a list of entries, each made of parts that tell who and what it is about.
//!
//! The log only watches. Nothing here asks a question, draws a random number or changes the game. It is off (`None`)
//! in the copies that computers play ahead, and then nothing is formatted at all.
//!
//! An entry is one short sentence in the present tense: who or what does it, in plain Magic words, without a final
//! period. A player and a card are parts of their own, so that a window can say "You" and show the card's picture.
//! What only some players may know (the card that was drawn) is in `own`: the engine decides who by the same rules as
//! for the moves themselves, and when in doubt it stays hidden.

use std::fmt;
use std::sync::Arc;

use rf_cards::CoreType;

use crate::rules::{Op, Phase, Zone};
use crate::state::{CardId, Game, Moved, PlayerId, Snap, StackItem, Step, Target};

/// What an entry is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A turn begins.
    Turn,
    Cast,
    Activate,
    Trigger,
    /// A spell or ability did what it does.
    Resolve,
    Counter,
    /// A spell or ability with no legal target left, or a trigger that does nothing in the end.
    Fizzle,
    Attack,
    Block,
    Damage,
    /// Life gained or lost.
    Life,
    Draw,
    /// Cards that move, die, are discarded, milled, sacrificed and so on.
    Zone,
    /// The game itself: who goes first, a concession, the winner.
    Game,
    Other,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Turn => "turn",
            Kind::Cast => "cast",
            Kind::Activate => "activate",
            Kind::Trigger => "trigger",
            Kind::Resolve => "resolve",
            Kind::Counter => "counter",
            Kind::Fizzle => "fizzle",
            Kind::Attack => "attack",
            Kind::Block => "block",
            Kind::Damage => "damage",
            Kind::Life => "life",
            Kind::Draw => "draw",
            Kind::Zone => "zone",
            Kind::Game => "game",
            Kind::Other => "other",
        }
    }
}

/// A piece of the text of an entry.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Text(String),
    /// A player, by the name they have at this table.
    Player(PlayerId, String),
    /// "their" for the player, or "your" for the one who reads it.
    Their(PlayerId),
    /// "Bo's" for the player, or "your" for the one who reads it.
    Of(PlayerId, String),
    /// A card, as its name may be said.
    Card(CardId, String),
    /// A verb in the third person ("casts"), which says "cast" to the player that it is about when they read it.
    Verb(String),
}

impl Part {
    fn plain(&self) -> &str {
        match self {
            Part::Text(t) | Part::Player(_, t) | Part::Card(_, t) | Part::Verb(t) => t,
            Part::Their(_) => "their",
            Part::Of(_, t) => t,
        }
    }
}

/// What some players know more than the others.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Own {
    pub who: Vec<PlayerId>,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Entry {
    pub kind: Kind,
    pub parts: Vec<Part>,
    /// The text of an ability, as one softer line.
    pub detail: Option<String>,
    /// The spell or ability on the stack that this is about (cast, activate, trigger and what comes of them), or 0.
    pub item: u64,
    /// The spell or ability that is resolving while this is written, or 0.
    pub during: u64,
    pub turn: u32,
    pub phase: Phase,
    pub own: Option<Own>,
}

impl Entry {
    /// The text for everybody, with the text of the ability after it, if there is one.
    pub fn line(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{self}: {detail}"),
            None => self.to_string(),
        }
    }

    /// What a player reads, who may be one of those that `own` is for.
    pub fn parts_for(&self, p: PlayerId) -> &[Part] {
        match &self.own {
            Some(o) if o.who.contains(&p) => &o.parts,
            _ => &self.parts,
        }
    }
}

fn write(parts: &[Part], f: &mut fmt::Formatter<'_>) -> fmt::Result {
    parts.iter().try_for_each(|p| f.write_str(p.plain()))
}

/// The text that everybody may read.
impl fmt::Display for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write(&self.parts, f)
    }
}

/// An entry that is being made, with the game to look names up in.
pub struct Say<'a> {
    pub g: &'a Game,
    entry: Entry,
    /// The parts that are being written: the entry's own, or the ones for those who know more.
    to_own: bool,
}

impl<'a> Say<'a> {
    pub(crate) fn new(g: &'a Game, kind: Kind) -> Self {
        let during = g.resolving_item.as_ref().map_or(0, |i| item_key(g, i));
        let entry =
            Entry { kind, parts: Vec::new(), detail: None, item: 0, during, turn: g.turn, phase: g.phase, own: None };
        Self { g, entry, to_own: false }
    }

    fn put(mut self, part: Part) -> Self {
        match (&mut self.entry.own, self.to_own) {
            (Some(own), true) => own.parts.push(part),
            _ => self.entry.parts.push(part),
        }
        self
    }

    /// Plain words.
    pub fn t(self, text: &str) -> Self {
        self.put(Part::Text(text.to_owned()))
    }

    pub fn text(self, text: String) -> Self {
        self.put(Part::Text(text))
    }

    /// A verb, after a space.
    pub fn verb(self, third: &str) -> Self {
        self.t(" ").put(Part::Verb(third.to_owned()))
    }

    pub fn player(self, p: PlayerId) -> Self {
        let name = self.g.player(p).name.clone();
        self.put(Part::Player(p, name))
    }

    pub fn their(self, p: PlayerId) -> Self {
        self.put(Part::Their(p))
    }

    /// "Bo's", or "your" to Bo.
    pub fn of(self, p: PlayerId) -> Self {
        let name = format!("{}'s", self.g.player(p).name);
        self.put(Part::Of(p, name))
    }

    /// A card by its name, if everybody may know it, and "a card" otherwise. A face-down card is that, too.
    pub fn card(self, id: CardId) -> Self {
        let g = self.g;
        let name = &g.card(id).rules.name;
        if name.is_empty() {
            return self.t("a face-down card");
        }
        if !g.player_ids().all(|p| g.knows_card(p, id)) {
            return self.t("a card");
        }
        let name = name.clone();
        self.put(Part::Card(id, name))
    }

    /// "the battlefield", "Bo's hand", "exile".
    pub fn zone(self, zone: Zone, owner: PlayerId) -> Self {
        match zone {
            Zone::Battlefield => self.t("the battlefield"),
            Zone::Exile => self.t("exile"),
            Zone::Stack => self.t("the stack"),
            Zone::Command => self.t("the command zone"),
            Zone::Hand => self.of(owner).t(" hand"),
            Zone::Library => self.of(owner).t(" library"),
            Zone::Graveyard => self.of(owner).t(" graveyard"),
            other => self.text(format!("{other:?}").to_lowercase()),
        }
    }

    /// " (2/2)" for a creature as it is now.
    pub fn size(self, id: CardId) -> Self {
        let now = self.g.snap(id).now;
        self.text(format!(" ({}/{})", now.power, now.toughness))
    }

    /// A spell by its card, an ability as "Card's ability" or "Card's trigger".
    pub fn stacked(self, item: &StackItem) -> Self {
        match item.spell {
            Some(id) => self.card(id),
            None => {
                let source = item.ctx.source.obj.id;
                let what = if item.trigger.is_some() { "'s trigger" } else { "'s ability" };
                let name = item.ctx.source.rules.name.clone();
                let said = if name.is_empty() { self.t("a face-down card") } else { self.card(source) };
                said.t(what)
            }
        }
    }

    /// A card by the name that it had, for one that is not where it was, or whose face was just turned down.
    pub fn named(self, id: CardId, name: &str) -> Self {
        if name.is_empty() {
            return self.t("a face-down card");
        }
        self.put(Part::Card(id, name.to_owned()))
    }

    /// The card as it really is, whatever it shows. Only for what is written for those who may know it.
    pub fn real(self, id: CardId) -> Self {
        let name = self.g.card(id).whole.name.clone();
        self.put(Part::Card(id, name))
    }

    /// "A, B and C".
    pub fn cards(self, ids: &[CardId]) -> Self {
        let mut s = self;
        for (i, id) in ids.iter().enumerate() {
            if i > 0 {
                s = s.t(if i + 1 == ids.len() { " and " } else { ", " });
            }
            s = s.card(id.to_owned());
        }
        s
    }

    pub fn target(self, t: Target) -> Self {
        match t {
            Target::Card(o) => self.card(o.id),
            Target::Player(p) => self.player(p),
            Target::Ability(a) => {
                let source = a.source.id;
                self.t("an ability of ").card(source)
            }
        }
    }

    /// " targeting A, B", or nothing for no targets.
    pub fn aimed(self, targets: &[Target]) -> Self {
        if targets.is_empty() {
            return self;
        }
        self.t(" targeting ").list(targets)
    }

    /// "A, B".
    pub fn list(self, targets: &[Target]) -> Self {
        let mut s = self;
        for (i, t) in targets.iter().enumerate() {
            if i > 0 {
                s = s.t(", ");
            }
            s = s.target(*t);
        }
        s
    }

    /// The text of an ability, on a line of its own.
    pub fn detail(mut self, text: &str) -> Self {
        let text = text.trim().trim_end_matches('.');
        if !text.is_empty() {
            self.entry.detail = Some(text.to_owned());
        }
        self
    }

    /// The text of an ability of this card. If somebody may not know the card, its name is left out of the text.
    pub fn ability(self, id: CardId, text: &str) -> Self {
        let g = self.g;
        let card = g.card(id);
        if g.player_ids().all(|p| g.knows_card(p, id)) {
            return self.detail(&in_own_words(text, &card.rules.name));
        }
        let mut plain = text.replace("CARDNAME", "this card").replace("NICKNAME", "this card");
        for name in [&card.whole.name, &card.rules.name, &card.printed.name] {
            if !name.is_empty() {
                plain = plain.replace(name.as_str(), "this card");
            }
        }
        self.detail(&plain)
    }

    /// The spell or ability that this is about.
    pub fn item(mut self, key: u64) -> Self {
        self.entry.item = key;
        self
    }

    /// What `who` read instead of the rest of the entry, until [`Say::all`] or the end.
    pub fn own(mut self, who: Vec<PlayerId>) -> Self {
        if who.is_empty() {
            return self;
        }
        self.entry.own = Some(Own { who, parts: Vec::new() });
        self.to_own = true;
        self
    }

    /// Back to the words that everybody reads.
    pub fn all(mut self) -> Self {
        self.to_own = false;
        self
    }

    pub(crate) fn finish(self) -> Entry {
        self.entry
    }
}

/// The number that the log goes by for a spell or ability on the stack, the same while it is there, or 0.
pub fn item_key(g: &Game, item: &StackItem) -> u64 {
    match item.spell {
        Some(id) => g.card(id).timestamp,
        None => item.ctx.item,
    }
}

/// A player's verb in the second person: "casts" to "cast", "is" to "are".
pub fn second_person(third: &str) -> String {
    match third {
        "is" => "are".to_owned(),
        "has" => "have".to_owned(),
        "does" => "do".to_owned(),
        "goes" => "go".to_owned(),
        _ => {
            if let Some(s) = third.strip_suffix("ies") {
                format!("{s}y")
            } else if ["ches", "shes", "sses", "xes", "zes"].iter().any(|e| third.ends_with(e)) {
                third[..third.len() - 2].to_owned()
            } else {
                third.strip_suffix('s').unwrap_or(third).to_owned()
            }
        }
    }
}

impl Game {
    /// Writes an entry, if the game keeps a log. Nothing is formatted otherwise.
    pub fn note(&mut self, kind: Kind, say: impl for<'a> FnOnce(Say<'a>) -> Say<'a>) {
        if self.log.is_none() {
            return;
        }
        let entry = say(Say::new(self, kind)).finish();
        if let Some(log) = &mut self.log {
            log.push(entry);
        }
    }

    /// Does what `f` does without logging what it moves, for what has said it already: cards that go to `to`, or all of
    /// them. A card that ends up somewhere else (exiled instead) is told.
    pub(crate) fn hushed<T>(&mut self, to: Option<Zone>, f: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.hush.replace(to);
        let out = f(self);
        self.hush = before;
        out
    }

    /// "X is countered by Y", for what has just been taken off the stack.
    pub(crate) fn said_counter(&mut self, gone: &StackItem) {
        let by = self.resolving_item.clone();
        let key = item_key(self, gone);
        self.note(Kind::Counter, |s| {
            let said = s.stacked(gone).verb("is").t(" countered");
            let said = match &by {
                Some(by) if item_key(said.g, by) != key => said.t(" by ").stacked(by),
                _ => said,
            };
            said.item(key)
        });
    }

    /// "Ann chooses Elf". What is chosen in secret only they read.
    pub(crate) fn said_choice(&mut self, p: PlayerId, what: &str, secret: bool) {
        let what = what.trim().trim_end_matches('.');
        self.note(Kind::Other, |s| {
            if secret {
                let said = s.player(p).verb("chooses").t(" in secret");
                return said.own(vec![p]).player(p).verb("chooses").text(format!(" {what}"));
            }
            s.player(p).verb("chooses").text(format!(" {what}"))
        });
    }

    /// "X's trigger does nothing": its condition does not hold any more, or its player does not want it or pay for it.
    pub(crate) fn said_nothing(&mut self, item: &StackItem) {
        let key = item_key(self, item);
        self.note(Kind::Fizzle, |s| s.stacked(item).verb("does").t(" nothing").item(key));
    }

    /// "Ann mills A and B", for cards that are in a graveyard now.
    pub(crate) fn said_mill(&mut self, p: PlayerId, ids: &[CardId]) {
        if !ids.is_empty() {
            self.note(Kind::Zone, |s| s.player(p).verb("mills").t(" ").cards(ids));
        }
    }

    /// The players who know this card now, unless everybody does.
    pub(crate) fn those_who_know(&self, id: CardId) -> Option<Vec<PlayerId>> {
        let who: Vec<PlayerId> = self.player_ids().filter(|p| self.knows_card(*p, id)).collect();
        (who.len() < self.players.len()).then_some(who)
    }
}

/// The text of an ability with the name of its card where Forge's scripts only stand for it.
pub(crate) fn in_own_words(text: &str, name: &str) -> String {
    text.replace("CARDNAME", name).replace("NICKNAME", crate::lower::nickname(name))
}

/// The modes that were chosen for a spell or ability, as they are printed. One that was chosen twice is there twice.
pub(crate) fn modes(steps: &[Step]) -> Vec<&str> {
    let mut chosen = Vec::new();
    for step in steps {
        let Op::Charm { modes, .. } = &step.effect.op else { continue };
        let of = |s: &Step| modes.iter().find(|(e, _)| Arc::ptr_eq(e, &s.effect)).map(|(_, text)| text.trim());
        chosen.extend(steps.iter().filter_map(of));
    }
    chosen
}

/// The text of a spell or ability with the modes that were chosen for it, in place of all that there are to choose from:
/// "When Ravager Wurm enters: Destroy target land". Nothing to add to a spell without modes.
pub(crate) fn with_modes(text: &str, steps: &[Step]) -> String {
    let chosen: Vec<&str> = modes(steps).into_iter().map(|t| t.trim_end_matches('.')).collect();
    if chosen.is_empty() {
        return text.to_owned();
    }
    let modes = chosen.join("; ");
    match text.split_once(", choose ") {
        Some((when, _)) => format!("{when}: {modes}"),
        None => modes,
    }
}

/// "an Elf", "a stun counter": the word with its article.
pub(crate) fn with_article(word: &str) -> String {
    let vowel = word.chars().next().is_some_and(|c| "aeiouAEIOU".contains(c));
    format!("{} {word}", if vowel { "an" } else { "a" })
}

impl Snap {
    /// Only creatures and planeswalkers die; other permanents are put into a graveyard.
    fn can_die(&self) -> bool {
        self.rules.is(CoreType::Creature) || self.rules.is(CoreType::Planeswalker)
    }
}

/// "3, 5 and 6" for the numbers on dice.
pub(crate) fn said_rolls(rolls: &[i32]) -> String {
    let names: Vec<String> = rolls.iter().map(ToString::to_string).collect();
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.join(""),
    }
}

/// What a card that moved is told as: "Grizzly Bears dies", "Ann puts a card into their hand".
fn move_text<'a>(s: Say<'a>, real: bool, id: CardId, old: &Snap, to: Zone) -> Say<'a> {
    let (from, owner) = (old.zone, old.owner);
    let card = |s: Say<'a>| if real { s.real(id) } else { s.card(id) };
    if matches!(from, Zone::Hand | Zone::Library) {
        // from where nobody else looks
        let said = card(s.player(owner).verb("puts").t(" "));
        return match to {
            Zone::Exile => said.t(" into exile"),
            Zone::Battlefield => said.t(" onto the battlefield"),
            Zone::Hand | Zone::Library | Zone::Graveyard => said.t(" into ").their(owner).t(if to == Zone::Hand {
                " hand"
            } else if to == Zone::Library {
                " library"
            } else {
                " graveyard"
            }),
            _ => said,
        };
    }
    let said = card(s);
    match (from, to) {
        (Zone::Battlefield, Zone::Graveyard) if old.can_die() => said.verb("dies"),
        (_, Zone::Graveyard) => said.verb("is").t(" put into ").of(owner).t(" graveyard"),
        (_, Zone::Exile) => said.verb("is").t(" exiled"),
        (_, Zone::Hand) => said.verb("returns").t(" to ").of(owner).t(" hand"),
        (_, Zone::Library) => said.verb("is").t(" put into ").of(owner).t(" library"),
        (_, Zone::Battlefield) => said.verb("enters").t(" the battlefield"),
        _ => said,
    }
}

impl Game {
    /// A card has moved. The things that say what they do themselves (a spell that is cast or resolves, a draw, a
    /// land that is played, a discard, a mill, a token that is made) are left out.
    pub(crate) fn said_move(&mut self, id: CardId, old: &Snap, to: Zone, how: Option<Moved>, land: bool) {
        if self.log.is_none() || self.hush.is_some_and(|z| z.is_none_or(|z| z == to)) || old.zone == to {
            return;
        }
        let said_already =
            to == Zone::Graveyard && matches!(how, Some(Moved::Discarded | Moved::Milled | Moved::Surveilled));
        let stack_matters = old.zone == Zone::Stack && to != Zone::Battlefield || to == Zone::Stack;
        let skip_to = !matches!(to, Zone::Graveyard | Zone::Exile | Zone::Hand | Zone::Library | Zone::Battlefield);
        let skip_from = old.zone == Zone::Nowhere || old.zone == Zone::Stack || old.token && to == Zone::Battlefield;
        if said_already || stack_matters || skip_to || skip_from || land && to == Zone::Battlefield {
            return;
        }
        let who = self.those_who_know(id);
        self.note(Kind::Zone, |s| {
            let said = move_text(s, false, id, old, to);
            match who {
                Some(who) if !who.is_empty() => move_text(said.own(who), true, id, old, to),
                _ => said,
            }
        });
    }
}
