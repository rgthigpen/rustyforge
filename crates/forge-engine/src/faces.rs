//! Cards with more than one face.

use std::sync::{Arc, LazyLock};

use forge_cards::compile::{Card, Face as ScriptFace};
use forge_cards::mana::ManaCost;
use forge_cards::script::Layout;
use forge_cards::types::{TypeLine, TypeLists};
use forge_cards::{CoreType, Keyword};

use crate::decide::{Agent, Choice, Question};
use crate::events::Arrival;
use crate::lower::{CARD, Lower, Lowered, Missing, Reader, Tokens};
use crate::replace::{Attempt, What};
use crate::rules::{Alt, CardRules, Cost, CounterKind, Event, Face, Gained, Named, Way, Zone};
use crate::state::{CardId, Chars, Game, Snap, Target};
use crate::turn::Stop;

/// Translates every face and puts them together the way Java's `CardFactory.readCard` does.
pub(crate) fn lower(card: &Card, types: &TypeLists, tokens: Tokens<'_>) -> Result<CardRules, Vec<Missing>> {
    let Some(front) = card.face(0) else { return Err(vec!["layout none".to_owned()]) };
    let one = |face: &ScriptFace| Lower::new(face, types, tokens).face();
    let other = match card.layout {
        Layout::Single => return one(front),
        // only one card of the pair has what they become
        Layout::Meld if card.face(1).is_none() => {
            return one(front).map(|front| CardRules { layout: Layout::Meld, ..front });
        }
        Layout::Meld => Face::Meld,
        Layout::Transform | Layout::Modal => Face::Backside,
        Layout::Split => Face::RightSplit,
        Layout::Flip => Face::Flipped,
        Layout::Adventure | Layout::Omen => Face::Secondary,
        Layout::Prepare => Face::PreparedSpell,
        layout => return Err(vec![format!("layout {layout:?}")]),
    };
    let Some(back) = card.face(1) else { return Err(vec!["layout with a missing face".to_owned()]) };
    let (mut front, mut back) = match (one(front), one(back)) {
        (Ok(front), Ok(back)) => (front, back),
        (front, back) => return Err([front.err(), back.err()].into_iter().flatten().flatten().collect()),
    };
    back.face = other;
    back.layout = card.layout;
    front.layout = card.layout;
    if card.layout == Layout::Split {
        let fused = [0, 1]
            .iter()
            .filter_map(|i| card.face(*i))
            .any(|f| f.keywords.iter().any(|k| k.keyword == Some(Keyword::Fuse)));
        let room = front.types.has_subtype("Room") && back.types.has_subtype("Room");
        if !room && (front.is_permanent() || back.is_permanent()) {
            return Err(vec!["layout Split of permanents".to_owned()]);
        }
        let fuse = if fused {
            Some(crate::ways::fuse(&front, &back).ok_or_else(|| vec!["keyword Fuse".to_owned()])?)
        } else {
            None
        };
        own_doors(&mut front, Face::LeftSplit);
        own_doors(&mut back, Face::RightSplit);
        let mut both = join(front, back);
        both.ways.extend(fuse.map(Arc::new));
        return Ok(both);
    }
    if card.layout == Layout::Meld {
        let value = |r: &CardRules| r.mana_cost.as_ref().map_or(0, ManaCost::mana_value);
        let other = card.meld_with.as_ref().and_then(|name| tokens(&format!("{CARD}{name}")).ok());
        back.mana_value = Some(value(&front) + other.map_or(0, |other| value(&other)));
    }
    if card.layout == Layout::Transform {
        back.mana_value = Some(front.mana_cost.as_ref().map_or(0, ManaCost::mana_value));
    }
    front.faces.push(Arc::new(back));
    Ok(front)
}

/// Triggers of one half of a Room only care for their own door.
fn own_doors(half: &mut CardRules, face: Face) {
    for t in &mut half.triggers {
        if let Event::Unlocked { door: Some(door), .. } = &mut Arc::make_mut(t).event {
            *door = face;
        }
    }
}

/// A split card everywhere but on the stack is both halves at once.
fn join(mut left: CardRules, right: CardRules) -> CardRules {
    left.face = Face::LeftSplit;
    fn all<T: Clone>(a: &[T], b: &[T]) -> Vec<T> {
        a.iter().chain(b).cloned().collect()
    }
    let cost = |a: &Option<ManaCost>, b: &Option<ManaCost>| {
        let (a, b) = (a.clone()?, b.as_ref()?);
        Some(ManaCost { generic: a.generic + b.generic, symbols: [a.symbols, b.symbols.clone()].concat() })
    };
    let mut core = left.types.core.clone();
    core.extend(right.types.core.iter().filter(|t| !left.types.core.contains(t)));
    let types = TypeLine { core, ..(*left.types).clone() };
    CardRules {
        name: format!("{} // {}", left.name, right.name),
        mana_cost: cost(&left.mana_cost, &right.mana_cost),
        colors: left.colors.union(right.colors),
        types: Arc::new(types),
        kws: left.kws.union(right.kws),
        named: all(&left.named, &right.named),
        activated: all(&left.activated, &right.activated),
        triggers: all(&left.triggers, &right.triggers),
        statics: all(&left.statics, &right.statics),
        enters: all(&left.enters, &right.enters),
        replacements: all(&left.replacements, &right.replacements),
        spell: None,
        cast_only: Vec::new(),
        extra_cost: Cost::default(),
        ways: Vec::new(),
        face: Face::Original,
        faces: vec![Arc::new(left.clone()), Arc::new(right)],
        ..left
    }
}

/// Every card face down. Java: `CardUtil.getFaceDownCharacteristic`.
pub(crate) static FACE_DOWN: LazyLock<Arc<CardRules>> = LazyLock::new(|| {
    let types = TypeLine { core: vec![CoreType::Creature], ..TypeLine::default() };
    Arc::new(CardRules { types: Arc::new(types), power: 2, toughness: 2, face: Face::FaceDown, ..CardRules::default() })
});

/// What an effect says that the cards it turns face down are, if it does. Java: `CardFactoryUtil.setFaceDownState`.
pub(crate) type Looks = Option<Arc<CardRules>>;

impl Lower<'_> {
    pub(crate) fn looks(self, r: &Reader<'_>) -> Lowered<Looks> {
        let number = |key| r.get(key).map(|n| n.parse::<i32>().map_err(|_| r.bad(key, n))).transpose();
        let (power, toughness) = (number("FaceDownPower")?, number("FaceDownToughness")?);
        let types = r.get("FaceDownSetType");
        if power.is_none() && toughness.is_none() && types.is_none() {
            return Ok(None);
        }
        let mut rules = CardRules::clone(&FACE_DOWN);
        (rules.power, rules.toughness) = (power.unwrap_or(rules.power), toughness.unwrap_or(rules.toughness));
        if let Some(text) = types {
            let mut types = TypeLine::default();
            for name in text.split(" & ") {
                if self.type_or_color(name).is_none() {
                    return Err(r.bad("FaceDownSetType", name));
                }
                types.add(name);
            }
            rules.types = Arc::new(types);
        }
        rules.complete();
        Ok(Some(Arc::new(rules)))
    }
}

/// The same with ward {2}. Java: `Card.cloak`, and `FaceDownKeyword$ Ward:2` for disguise.
pub(crate) static CLOAKED: LazyLock<Arc<CardRules>> = LazyLock::new(|| {
    let mut rules = CardRules { face: Face::Cloaked, ..CardRules::clone(&FACE_DOWN) };
    let two = Cost { mana: ManaCost { generic: 2, symbols: Vec::new() }, ..Cost::default() };
    crate::ward::add(two, "Ward 2".to_owned(), &mut rules);
    let gain = Gained { triggers: rules.triggers.clone(), ..Gained::default() };
    rules.named.push(Named { name: "Ward:2".into(), redundant: false, gain });
    Arc::new(rules)
});

/// A Room that was not cast. Java: `CardUtil.getEmptyRoomCharacteristic`.
pub(crate) static EMPTY_ROOM: LazyLock<Arc<CardRules>> = LazyLock::new(|| {
    let types =
        TypeLine { core: vec![CoreType::Enchantment], subtypes: vec!["Room".to_owned()], ..TypeLine::default() };
    Arc::new(CardRules { types: Arc::new(types), face: Face::EmptyRoom, ..CardRules::default() })
});

/// The versions of a card that differ only in what they are called are all the same card.
pub(crate) fn same_variants(face: &ScriptFace) -> Lowered<()> {
    let plain = |f: &ScriptFace| ScriptFace {
        flavor_name: None,
        text: String::new(),
        oracle: String::new(),
        variants: Vec::new(),
        ..f.clone()
    };
    let base = plain(face);
    if face.variants.iter().all(|(_, v)| plain(v) == base) { Ok(()) } else { Err("layout variants".to_owned()) }
}

impl crate::state::Card {
    /// Forgets what some effect said that it is when it is face down.
    pub(crate) fn look_as_usual(&mut self) {
        if self.whole.faces.iter().any(|f| f.face == Face::FaceDown) {
            Arc::make_mut(&mut self.whole).faces.retain(|f| f.face != Face::FaceDown);
        }
    }
}

impl Game {
    /// The alternative cost a way to play a card uses.
    pub fn way_alt(&self, id: CardId, way: Way) -> Option<Alt> {
        Some(self.as_face(id, way.face).rules.ways[way.alt?].alt)
    }

    /// The face a card has on the stack when it is cast this way.
    pub fn face_cast(&self, id: CardId, way: Way) -> Face {
        let face = way.alt.and_then(|i| self.as_face(id, way.face).rules.ways[i].face).unwrap_or(way.face);
        // Java copies the spell for whatever lets it be played, and `CardTraitBase.copyHelper` drops the
        // `FaceDownKeyword$` that `putParam` had added: no ward for disguise then
        if face == Face::Cloaked && way.permit.is_some() { Face::FaceDown } else { face }
    }

    /// What a player gets to read about one way to play a card.
    pub fn way_text(&self, id: CardId, way: Way) -> String {
        let rules = &self.as_face(id, way.face).rules;
        match (way.alt, &rules.mana_cost) {
            (Some(i), _) => format!("{} with {:?}", rules.name, rules.ways[i].alt),
            (None, Some(cost)) => format!("{} {cost}", rules.name),
            (None, None) => rules.name.clone(),
        }
    }

    /// Makes a card show one of its faces. False if it already did, or has no such face.
    pub(crate) fn show_face(&mut self, id: CardId, face: Face) -> bool {
        let card = self.card_mut(id);
        if card.face == face || card.whole.face(face).is_none() && card.original().face(face).is_none() {
            return false;
        }
        card.face = face;
        if !face.is_down() {
            card.look_as_usual();
        }
        card.printed = Arc::clone(card.whole.face(face).unwrap_or(&card.whole));
        card.rules = Arc::clone(card.base());
        card.now = Chars::of(&card.rules);
        true
    }

    /// Says what a card will be when it is face down.
    pub(crate) fn set_looks(&mut self, id: CardId, looks: &Looks) {
        let card = self.card_mut(id);
        if !card.face.is_down() {
            card.look_as_usual();
            if let Some(looks) = looks {
                Arc::make_mut(&mut card.whole).faces.push(Arc::clone(looks));
            }
        }
    }

    /// Takes an Aura or Equipment off what it is attached to.
    pub(crate) fn detach(&mut self, id: CardId, from: Arc<Snap>) {
        self.card_mut(id).attached_to = None;
        if self.card(id).face == Face::Bestowed {
            self.show_face(id, Face::Original);
        }
        if self.card(id).zone == Zone::Battlefield {
            self.unattached_event(id, from);
        }
    }

    /// The same, whatever it is attached to now.
    pub(crate) fn unattach(&mut self, id: CardId) {
        if let Some(host) = self.card(id).attached_to {
            self.detach(id, self.snap(host));
        }
    }

    /// Turns a permanent face up. False if it was not face down.
    pub(crate) fn turn_up(&mut self, io: &mut [Box<dyn Agent + '_>], id: CardId, counter: bool) -> Result<bool, Stop> {
        if !self.card(id).face.is_down() {
            return Ok(false);
        }
        if !self.can_turn_up(id) {
            return Ok(false);
        }
        self.show_face(id, Face::Original);
        let time = self.tick();
        self.card_mut(id).timestamp = time;
        self.say(|g| format!("{} is turned face up", g.name(id)));
        if counter {
            let puts = vec![(Target::Card(self.obj(id)), CounterKind::P1P1, 1)];
            self.put_counters_by(io, puts, (self.card(id).controller, false))?;
        }
        self.refresh();
        let mut event = self.turning_up(id);
        self.replace(io, &mut event)?;
        self.refresh();
        self.turned_up_event(id);
        Ok(true)
    }

    fn turning_up(&self, id: CardId) -> Attempt {
        let (affected, card) = (Target::Card(self.obj(id)), Some(self.snap(id)));
        Attempt { what: What::TurnUp, affected, card, outcome: None, counting: None }
    }

    /// Java: `Card.canBeTurnedFaceUp`.
    pub(crate) fn can_turn_up(&self, id: CardId) -> bool {
        !self.cant_happen(&self.turning_up(id))
    }

    /// Java: `Card.turnFaceDown`.
    pub(crate) fn turn_down(&mut self, id: CardId) -> bool {
        let double = matches!(self.card(id).whole.layout, Layout::Transform | Layout::Modal);
        if double || !self.show_face(id, Face::FaceDown) {
            return false;
        }
        let time = self.tick();
        self.card_mut(id).timestamp = time;
        self.refresh();
        true
    }

    /// Java: `Card.canTransform`. `by_day` says whether it happens because of day and night.
    pub(crate) fn can_transform(&self, id: CardId, by_day: bool) -> bool {
        let card = self.card(id);
        if !matches!(card.whole.layout, Layout::Transform | Layout::Modal) || card.face.is_down() {
            return false;
        }
        let other = if card.face == Face::Backside { Face::Original } else { Face::Backside };
        let bound = (card.rules.daybound || card.rules.nightbound) && card.rules.is(CoreType::Creature);
        card.whole.face(other).is_some_and(|f| f.is_permanent()) && (by_day || !bound)
    }

    /// Turns a permanent over. False if that is not possible.
    pub(crate) fn transform(&mut self, id: CardId, by_day: bool) -> bool {
        if !self.can_transform(id, by_day) {
            return false;
        }
        let face = if self.card(id).face == Face::Backside { Face::Original } else { Face::Backside };
        self.say(|g| format!("{} transforms", g.name(id)));
        self.show_face(id, face);
        self.merge_again(id);
        let time = self.tick();
        let card = self.card_mut(id);
        (card.timestamp, card.transformed) = (time, time);
        self.refresh();
        self.transformed_event(id);
        true
    }

    /// What daybound and nightbound do all the time. Java: their `Mode$ Always | Static$ True` triggers.
    pub(crate) fn follow_the_sun(&mut self) {
        let bound: Vec<CardId> = self.battlefield.iter().copied().filter(|id| self.is_bound(*id)).collect();
        if bound.is_empty() {
            return;
        }
        if self.night.is_none() {
            self.set_night(!bound.iter().any(|id| self.card(*id).rules.daybound));
        }
        let day = self.night == Some(false);
        for id in bound {
            let back = self.card(id).face == Face::Backside;
            let rules = &self.card(id).rules;
            if if day { back && rules.nightbound } else { !back && rules.daybound } {
                self.transform(id, true);
            }
        }
    }

    fn is_bound(&self, id: CardId) -> bool {
        let rules = &self.card(id).rules;
        rules.daybound || rules.nightbound
    }

    /// Puts a spell somewhere else than on the battlefield when it is done or countered. Java: the
    /// replacement effects with `ValidStackSa$`, such as `CardFactoryUtil.setupAdventureAbility`.
    pub(crate) fn leave_stack(
        &mut self,
        io: &mut [Box<dyn Agent + '_>],
        id: CardId,
        to: Zone,
        failed: bool,
        how: &Arrival,
    ) -> Result<(), Stop> {
        let card = self.card(id);
        let (owner, controller, rules) = (card.owner, card.controller, Arc::clone(&card.rules));
        let alt = card.cast.and_then(|c| c.alt);
        let spent = rules.aftermath
            || card.exile_after
            || matches!(alt, Some(Alt::BeamMeUp | Alt::Flashback | Alt::Harmonize | Alt::JumpStart));
        // together with another cost
        let jumps = card.cast.is_some_and(|c| !c.copied && c.from == Zone::Graveyard && c.way.permit.is_none())
            && alt != Some(Alt::Retrace)
            && rules.ways.iter().any(|w| w.alt == Alt::JumpStart);
        let spent = spent || jumps;
        let from_hand = card.cast.is_some_and(|c| !c.copied && c.from == Zone::Hand);
        let rebounds = rules.rebound && from_hand && owner == controller;
        let (adventure, omen) = (rules.types.has_subtype("Adventure"), rules.types.has_subtype("Omen"));
        let elsewhere = !failed && (adventure || omen || alt == Some(Alt::Buyback) || rebounds);
        let others = if elsewhere && !card.exile_after { self.redirecting(id, to) } else { Vec::new() };
        if !others.is_empty() {
            // CR 616.1 as well
            let own = Choice::Replacement { source: id, text: rules.name.clone() };
            let all: Vec<_> = std::iter::once(own).chain(others).collect();
            if self.ask(io, controller, Question::Replacement, None, all, 1, 1)? != [0] {
                self.move_cards_with(io, &[id], to, how)?;
                return Ok(());
            }
        }
        let card = self.card(id);
        if elsewhere && card.exile_after && self.ask_yes(io, controller, Question::ExileInstead, Some(id))? {
            // CR 616.1: whoever controls it chooses which replacement comes first, and then there is
            // nothing left for the other one
            self.move_cards(io, &[id], Zone::Exile)?;
        } else if !failed && to != Zone::Exile && rules.types.has_subtype("Adventure") {
            self.move_cards(io, &[id], Zone::Exile)?;
            self.card_mut(id).adventurer = Some(controller);
        } else if !failed && rules.types.has_subtype("Omen") {
            self.move_cards(io, &[id], Zone::Library)?;
            self.shuffle(io, owner);
        } else if !failed && to == Zone::Graveyard && alt == Some(Alt::Buyback) {
            self.move_cards(io, &[id], Zone::Hand)?;
        } else if !failed && to == Zone::Graveyard && rebounds {
            self.rebound(io, id, controller)?;
        } else {
            self.move_cards_with(io, &[id], if spent { Zone::Exile } else { to }, how)?;
        }
        Ok(())
    }
}
