//! What one player may see of a game, for the window. Nothing hidden from that player is ever in it: no card of
//! another player's hand or library unless something shows it, no card in a library that nobody may look at, and no
//! face-down card that the player may not look at. Java: `CardView.canBeShownTo` and `canFaceDownBeShownTo`.

use rf_cards::CoreType;
use rf_cards::mana::Colors;
use rf_engine::decide::{Choice, FOR_MANA, Wanted};
use rf_engine::describe::{RIOT, at_work, choice, effect_text, extra_button, own_words, question, short_cost, shown};
use rf_engine::rules::{Alt, Amount, CounterKind, Face, Kw, Op, Pay, Phase, Special, Way, What, Zone};
use rf_engine::state::{CardId, Snap, StackItem, Target};
use rf_engine::{Decision, Game, PlayerId, Question};
use serde_json::{Map, Value, json};

mod arts;
mod log;
mod numbers;
pub use arts::{Art, Arts, arts, printed};
pub use log::{Book, CHUNK, CHUNK_BYTES, all as log_entries};
pub use numbers::{Numbers, Viewer};

/// The steps on the turn line (`crate::stops::NAMES`), and which one each phase is: the untap step shows as the first.
fn step(phase: Phase) -> usize {
    crate::stops::step_of(phase).unwrap_or(0)
}

/// Nobody at the table: the eyes of somebody who watches a match and does not play in it. No card is theirs, nothing
/// was shown to them but what is shown to everybody, and no text of the log is for them.
pub const NOBODY: PlayerId = PlayerId(u8::MAX);

/// What one player knows about the cards of a game, or [`NOBODY`].
struct Eyes<'a> {
    game: &'a Game,
    me: PlayerId,
    /// Cards in hidden zones, or face down, that something lets this player look at. Sorted.
    shown: Vec<CardId>,
    /// The same for every player, to tell what is shown to all from what only this player sees.
    shown_to_all: Vec<CardId>,
    /// The numbers this player gets for cards, when they are not the engine's (games over the internet).
    numbers: Option<&'a Numbers>,
    /// The printing of each card (`arts`).
    arts: &'a [Option<Art>],
}

/// For each card of the game, whether `me` may see its face where it is now.
pub fn known_to(game: &Game, me: PlayerId) -> Vec<bool> {
    let eyes = Eyes::new(game, me);
    (0..game.cards.len()).map(|i| eyes.knows(CardId(i as u32))).collect()
}

impl<'a> Eyes<'a> {
    fn new(game: &'a Game, me: PlayerId) -> Self {
        Self::with(game, me, None, &[])
    }

    fn with(game: &'a Game, me: PlayerId, numbers: Option<&'a Numbers>, arts: &'a [Option<Art>]) -> Self {
        let shown = game.shown_to(me);
        let others: Vec<Vec<CardId>> = game.player_ids().filter(|p| *p != me).map(|p| game.shown_to(p)).collect();
        let shown_to_all =
            shown.iter().copied().filter(|id| others.iter().all(|o| o.binary_search(id).is_ok())).collect();
        Self { game, me, shown, shown_to_all, numbers, arts }
    }

    /// The number that a card goes by in everything this player is sent: the engine's own, or (games over the internet)
    /// one made for this player that means nothing, which changes when this player loses track of the card
    /// (`Numbers`). Every number of a card or stack object in a message goes through here.
    fn num(&self, id: CardId) -> u32 {
        self.numbers.map_or(id.0, |n| n.of(id))
    }

    /// Whether this player may know that a card of this name is in the game: it is theirs, or they may see it. In a game
    /// over the internet a question that asks to name a card lists only these (and "another card"): the engine's list
    /// holds the names of the cards of all decks, which would give the other decks away.
    fn name_known(&self, name: &str) -> bool {
        self.game.cards.iter().enumerate().any(|(i, c)| {
            (c.whole.name == name || c.printed.name == name || c.rules.name == name)
                && (c.owner == self.me || c.token || self.knows(CardId(i as u32)))
        })
    }

    /// Words with the name of the card they are about, for a player who may know it.
    fn named_in(&self, words: String, id: Option<CardId>) -> String {
        match id.filter(|id| self.knows(*id)) {
            Some(id) => own_words(&words, self.game.name(id)),
            None => words.replace("CARDNAME", "this card"),
        }
    }

    fn shown(&self, id: CardId) -> bool {
        self.shown.binary_search(&id).is_ok()
    }

    /// Whether the face of this card, wherever it is, may be shown to this player.
    fn knows(&self, id: CardId) -> bool {
        let c = self.game.card(id);
        let down = c.face.is_down() || c.rules.name.is_empty();
        match c.zone {
            Zone::PlanarDeck => self.shown(id),
            Zone::Hand | Zone::Library => c.owner == self.me && c.zone == Zone::Hand || self.shown(id),
            Zone::Exile => !down || self.shown(id),
            Zone::Battlefield | Zone::Stack => !down || c.controller == self.me || self.shown(id),
            _ => !down || self.shown(id),
        }
    }

    /// A card that this player may see the face of. `None` if not.
    fn card(&self, id: CardId) -> Option<Value> {
        self.knows(id).then(|| self.face(id))
    }

    /// A card as this player sees it: its face, or only that it is a card.
    fn any(&self, id: CardId) -> Value {
        self.card(id).unwrap_or_else(|| self.back(id))
    }

    /// A card that a question offers this player to choose. Java shows the player each card offered from a library or
    /// a hand while they choose (`PlayerControllerHuman.tempShowCards`): the cards of a search, of a scry, of a hand
    /// that was revealed. A face-down card stays down unless this player may look at it anyway.
    fn offered(&self, id: CardId) -> Value {
        let c = self.game.card(id);
        let down = c.face.is_down() || c.rules.name.is_empty();
        let shown = matches!(c.zone, Zone::Library | Zone::Hand) && !down;
        if self.knows(id) || shown { self.face(id) } else { self.back(id) }
    }

    /// What everybody may know of a card whose face is hidden.
    fn back(&self, id: CardId) -> Value {
        let c = self.game.card(id);
        let mut out = Map::new();
        out.insert("id".into(), json!(self.num(id)));
        out.insert("hidden".into(), json!(true));
        // a face-down permanent is a 2/2 creature for everybody
        if matches!(c.zone, Zone::Battlefield | Zone::Stack) {
            out.insert("face_down".into(), json!(true));
            out.insert("types".into(), json!(c.rules.types.to_string()));
            if c.rules.is(CoreType::Creature) {
                out.insert("pt".into(), json!([c.now.power, c.now.toughness]));
            }
        }
        Value::Object(out)
    }

    /// The face of a card, which this player may see.
    fn face(&self, id: CardId) -> Value {
        let c = self.game.card(id);
        let down = c.face.is_down() || c.rules.name.is_empty();
        // a face-down card that this player may look at shows what it really is
        let rules = if down { &c.whole } else { &c.rules };
        let mut out = Map::new();
        out.insert("id".into(), json!(self.num(id)));
        out.insert("name".into(), json!(rules.name));
        if let Some(cost) = &rules.mana_cost {
            out.insert("cost".into(), json!(cost.to_string()));
        }
        out.insert("colors".into(), json!(colors(rules.colors)));
        out.insert("types".into(), json!(rules.types.to_string()));
        if rules.is(CoreType::Creature) {
            out.insert("pt".into(), json!([rules.power, rules.toughness]));
        }
        if c.token {
            out.insert("token".into(), json!(true));
        }
        // planes and phenomena lie on their side
        if rules.is_planar() {
            out.insert("wide".into(), json!(true));
        }
        if down {
            out.insert("face_down".into(), json!(true));
        }
        out.insert("img".into(), json!(self.image(id, down)));
        // no card: what it does, and the art of what made it if there is no picture of it
        if self.game.is_effect(id) {
            out.insert("effect".into(), json!(true));
            out.insert("says".into(), json!(effect_text(self.game, id)));
            out.insert("img".into(), json!(effect_image(c)));
            out.insert("art".into(), json!(c.effect_of.as_deref().and_then(|from| self.art_of(from))));
        }
        Value::Object(out)
    }

    /// The art of the card that made an effect. Java: an effect has the picture of its host card.
    fn art_of(&self, from: &Snap) -> Option<String> {
        if let Some(maker) = self.game.card(from.obj.id).effect_of.as_deref() {
            return self.art_of(maker);
        }
        // face down it has no name, and its effect does not tell whose it is
        if from.rules.name.is_empty() {
            return None;
        }
        let whole = &from.original;
        let face = if from.rules.face == Face::Backside { "back" } else { "" };
        Some(match (&whole.script, from.token) {
            (Some(script), true) => format!("b|{script}|{face}"),
            _ => arts::with_printing(self.arts, from.obj.id, &whole.name, format!("a|{}|{face}", whole.name)),
        })
    }

    /// A permanent: its face if this player may see it, and what everybody sees of it.
    fn permanent(&self, id: CardId) -> Value {
        let game = self.game;
        let c = game.card(id);
        let mut out = match self.any(id) {
            Value::Object(m) => m,
            _ => Map::new(),
        };
        out.insert("owner".into(), json!(c.owner.0));
        out.insert("controller".into(), json!(c.controller.0));
        out.insert("tapped".into(), json!(c.tapped));
        if c.rules.is(CoreType::Creature) {
            // what it is now, which may differ from what is printed
            out.insert("now".into(), json!([c.now.power, c.now.toughness]));
            out.insert("base".into(), json!([c.rules.power, c.rules.toughness]));
            let sick = !c.settled && !c.now.kws.has(Kw::Haste);
            if sick {
                out.insert("sick".into(), json!(true));
            }
        }
        let counters = counters(&c.counters);
        if !counters.is_empty() {
            out.insert("counters".into(), json!(counters));
        }
        if c.damage > 0 {
            out.insert("damage".into(), json!(c.damage));
        }
        if let Some(to) = c.attached_to {
            out.insert("attached_to".into(), json!(self.num(to)));
        }
        // the other cards of a mutated or melded permanent, to draw under it
        let under: Vec<Value> = c.merged.iter().filter(|m| **m != id).map(|m| self.any(*m)).collect();
        if !under.is_empty() {
            out.insert("merged".into(), json!(under));
        }
        // what tells it from others that look the same
        let work = at_work(game, id);
        if !work.is_empty() {
            out.insert("work".into(), json!(work));
        }
        let gained = gained(c);
        if !gained.is_empty() {
            out.insert("gained".into(), json!(gained));
        }
        let kws: Vec<&str> = c.now.kws.iter().map(|k| k.name()).collect();
        if !kws.is_empty() {
            out.insert("kws".into(), json!(kws));
        }
        if c.commander {
            out.insert("commander".into(), json!(true));
        }
        if let Some(combat) = &game.combat {
            if let Some(a) = combat.attacks.iter().find(|a| a.attacker.id == id) {
                out.insert("attacking".into(), self.target(a.defender));
                if !a.blockers.is_empty() {
                    let by: Vec<u32> = a.blockers.iter().map(|b| self.num(b.id)).collect();
                    out.insert("blocked_by".into(), json!(by));
                }
            }
            let blocked: Vec<u32> = combat
                .attacks
                .iter()
                .filter(|a| a.blockers.iter().any(|b| b.id == id))
                .map(|a| self.num(a.attacker.id))
                .collect();
            if !blocked.is_empty() {
                out.insert("blocking".into(), json!(blocked));
            }
        }
        // face down, and this player may look at it while others may not
        if c.face.is_down() && self.knows(id) {
            out.insert("seen".into(), json!(true));
        }
        Value::Object(out)
    }

    /// What a spell or ability targets, as this player may name it.
    fn target(&self, t: Target) -> Value {
        match t {
            Target::Player(p) => json!({ "player": p.0 }),
            Target::Card(o) => {
                let name = self.card(o.id).and_then(|c| c.get("name").cloned());
                json!({ "card": self.num(o.id), "name": name })
            }
            Target::Ability(a) => {
                let below = self.game.stack.iter().position(|s| s.ctx.item == a.item);
                json!({ "item": below })
            }
        }
    }

    fn player(&self, p: PlayerId) -> Value {
        let game = self.game;
        let player = game.player(p);
        let mine = p == self.me;
        // nobody sees what somebody else did with their opening hand before everybody has kept one
        let unrevealed = game.opening.as_ref().filter(|_| !mine).and_then(|o| o.get(usize::from(p.0)));
        let hand: Vec<Value> = if mine {
            player.hand.iter().filter(|id| game.card(**id).zone == Zone::Hand).map(|id| self.face(*id)).collect()
        } else {
            Vec::new()
        };
        // cards of another hand that something shows this player, such as a hand played revealed
        let shown: Vec<Value> = if mine {
            Vec::new()
        } else {
            player.hand.iter().filter(|id| self.shown(**id)).map(|id| self.face(*id)).collect()
        };
        // cards of another hand that this player saw (revealed, or looked at) and that are still there
        let seen: Vec<Value> = if mine {
            Vec::new()
        } else {
            let known = |id: &&CardId| {
                !self.shown(**id) && game.card(**id).zone == Zone::Hand && game.knows_card(self.me, **id)
            };
            player.hand.iter().filter(known).map(|id| self.face(*id)).collect()
        };
        let top = player.library.first().filter(|id| self.shown(**id)).map(|id| {
            let mut card = self.face(*id);
            let to = if self.shown_to_all.contains(id) { "all" } else { "you" };
            card["to"] = json!(to);
            card
        });
        let graveyard: Vec<Value> = player.graveyard.iter().map(|id| self.face(*id)).collect();
        let exile: Vec<Value> = player
            .exile
            .iter()
            .take(unrevealed.map_or(usize::MAX, |u| u.exile))
            .map(|id| {
                let mut card = self.any(*id);
                if self.game.card(*id).face.is_down() && self.knows(*id) {
                    card["seen"] = json!(true);
                }
                card
            })
            .collect();
        let command: Vec<Value> = player
            .command
            .iter()
            // Java draws no `DetachedCardEffect`, which is how it keeps commanders out of hands and libraries
            .filter(|id| game.card(**id).rules.name != "Commander Effect")
            // the planes are on the table of everybody, and the planar die is a button of its own
            .filter(|id| !game.card(**id).rules.is_planar() && game.card(**id).rules.name != "Planar Dice")
            // the page shows the goal of a puzzle itself
            .filter(|id| game.card(**id).rules.name != rf_engine::position::GOAL)
            .map(|id| {
                let c = game.card(*id);
                let mut card = self.any(*id);
                if c.commander {
                    card["commander"] = json!(true);
                    card["casts"] = json!(c.commander_casts);
                    // CR 903.8: two more for each time it was cast from the command zone
                    card["tax"] = json!(2 * c.commander_casts);
                }
                card
            })
            .collect();
        let battlefield: Vec<Value> = game
            .battlefield
            .iter()
            .filter(|id| game.card(**id).controller == p)
            .map(|id| self.permanent(*id))
            .collect();
        let pool = pool(&kinds(player));
        let damage: Vec<Value> = player
            .commander_damage
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|(id, n)| {
                let c = game.card(*id);
                json!({ "from": self.num(*id), "name": c.whole.name, "by": c.owner.0, "n": n })
            })
            .collect();
        json!({
            "id": p.0,
            "name": player.name,
            "me": mine,
            "active": p == game.active,
            "lost": player.lost,
            "life": player.life,
            "counters": counters(&player.counters),
            "pool": pool,
            "hand": unrevealed.map_or(player.hand.len(), |u| u.hand),
            "hand_cards": hand,
            "shown": shown,
            // cards this player saw in that hand and still knows; they are part of the "hand" count
            "seen": seen,
            "library": unrevealed.map_or(player.library.len(), |u| u.library),
            "top": top,
            "graveyard": graveyard,
            "exile": exile,
            "command": command,
            "commander_damage": damage,
            "monarch": game.monarch == Some(p),
            "initiative": game.initiative == Some(p),
            "battlefield": battlefield,
        })
    }

    /// The planes that are face up, the planar decks and the planar die, in a game of Planechase.
    fn planes(&self) -> Value {
        let game = self.game;
        let up: Vec<Value> = game.active_planes().iter().map(|id| self.any(*id)).collect();
        let decks: Vec<usize> =
            game.player_ids().map(|p| game.player(game.planar_holder(p)).planar_deck.len()).collect();
        // the die that this player has, which is asked about as a card
        let die = game
            .players
            .get(usize::from(self.me.0))
            .and_then(|p| p.command.iter().find(|id| game.card(**id).rules.name == "Planar Dice"));
        let last = game.last_planar.map(|(who, result, n)| json!({ "who": who.0, "result": result.name(), "n": n }));
        json!({
            "up": up,
            "controller": game.active_planes().first().map(|id| game.card(*id).controller.0),
            "decks": decks,
            "die": die.map(|id| self.num(*id)),
            // the dice of the others can be used by this player too, as Forge has it, and are not drawn
            "dice": game.player_ids().filter_map(|p| game.player(p).command.iter().find(|id| game.card(**id).rules.name == "Planar Dice")).map(|id| self.num(*id)).collect::<Vec<_>>(),
            "rolls": game.planar_rolls,
            "last": last,
        })
    }

    /// The picture of a card for the window to ask for: `c|name|face` for a card, `t|script|face` for a token. The
    /// printing of this copy comes with it, as the window cannot know it.
    fn image(&self, id: CardId, down: bool) -> String {
        let c = self.game.card(id);
        // an effect without a picture of its own has that of the card that made it
        if self.game.is_effect(id) {
            let maker = || Some(self.art_of(c.effect_of.as_deref()?)?.replacen("a|", "c|", 1).replacen("b|", "t|", 1));
            return effect_image(c).or_else(maker).unwrap_or_else(|| image(c, down));
        }
        arts::with_printing(self.arts, id, &c.whole.name, image(c, down))
    }

    /// The pictures of the cards of a pile, which the question has only by name: cards of those names that this player
    /// is shown, or saw on top of a library, each one once. `None` for a name that no such card has.
    fn pile_images(&self, names: &[String], used: &mut Vec<CardId>) -> Vec<Option<String>> {
        let game = self.game;
        let library = |p: PlayerId| game.player(p).library.iter().filter(|id| game.knows_card(self.me, **id));
        let mut find = |name: &String| {
            let mut seen = self.shown.iter().chain(game.player_ids().flat_map(library));
            let id = *seen.find(|id| game.card(**id).rules.name == *name && !used.contains(id))?;
            used.push(id);
            Some(self.image(id, false))
        };
        names.iter().map(&mut find).collect()
    }

    /// Spells and abilities on the stack, the oldest first, each as its card with what it targets.
    fn stack(&self) -> Vec<Value> {
        self.game.stack.iter().enumerate().map(|(i, item)| self.stack_item(i, item)).collect()
    }

    /// The spell or ability that is resolving, which is no longer on the stack: shown as an item of its own, by the same
    /// rules as the stack.
    fn resolving(&self) -> Value {
        let Some(item) = resolving_item(self.game) else { return Value::Null };
        let mut out = self.stack_item(self.game.stack.len(), item);
        // the card that it is about, such as the one that was sacrificed
        if let Some(about) = item.subject().and_then(|id| self.card(id)) {
            out["about"] = about;
        }
        out
    }

    fn stack_item(&self, i: usize, item: &rf_engine::state::StackItem) -> Value {
        let source = item.spell.unwrap_or(item.ctx.source.obj.id);
        let card = match item.spell {
            Some(id) => self.any(id),
            // an ability shows the card it comes from as it was then
            None => self.card(source).unwrap_or_else(|| self.back(source)),
        };
        let targets: Vec<Value> = targets_of(item).map(|t| self.target(t)).collect();
        let text = (item.spell.is_none() && self.knows(source)).then(|| own_words(&item.text, self.game.name(source)));
        let known = item.spell.is_some() || self.knows(source);
        let modes = if known { item.modes() } else { Vec::new() };
        let modes: Vec<String> = modes.into_iter().map(|m| own_words(m, self.game.name(source))).collect();
        json!({
            "i": i,
            "who": item.ctx.you.0,
            "spell": item.spell.is_some(),
            "trigger": item.trigger.is_some(),
            "card": card,
            "text": text,
            "modes": modes,
            "targets": targets,
        })
    }
}

/// What is resolving, or the triggered ability that somebody is asked whether to use.
fn resolving_item(game: &Game) -> Option<&StackItem> {
    game.resolving_item.as_deref().or(game.asking_item.as_deref())
}

/// How much mana of each kind is in a pool: W, U, B, R, G and colourless.
fn kinds(player: &rf_engine::state::Player) -> [i32; 6] {
    let mut pool = [0i32; 6];
    for m in &player.pool {
        pool[m.kind.min(5)] += 1;
    }
    pool
}

/// Mana by kind, for the window: the kinds there are some of.
fn pool(kinds: &[i32; 6]) -> Vec<Value> {
    ["W", "U", "B", "R", "G", "C"]
        .iter()
        .zip(kinds)
        .filter(|(_, n)| **n > 0)
        .map(|(c, n)| json!({ "c": c, "n": n }))
        .collect()
}

/// What a spell or ability on the stack targets: what its parts target, which is settled once it is on the stack.
fn targets_of(item: &StackItem) -> impl Iterator<Item = Target> + '_ {
    let steps = item.steps.iter().flat_map(|s| s.targets.iter().copied());
    // while it resolves, the targets of the part that does are also these
    steps.chain(item.ctx.targets.iter().copied().filter(|t| !item.steps.iter().any(|s| s.targets.contains(t))))
}

/// The picture of a card for the window to ask for: `c|name|face` for a card, `t|script|face` for a token.
fn image(c: &rf_engine::state::Card, down: bool) -> String {
    let rules = &c.whole;
    let face = if !down && c.face == rf_engine::rules::Face::Backside {
        "back"
    } else if rules.faces.is_empty() {
        ""
    } else {
        "front"
    };
    // a dungeon is printed beside the tokens as well
    match (&rules.script, c.token || rules.is(CoreType::Dungeon)) {
        (Some(script), true) => format!("t|{script}|{face}"),
        _ => format!("c|{}|{face}", rules.name),
    }
}

/// The picture of an emblem, the Ring and the like, which are printed beside the tokens. None for other effects.
fn effect_image(c: &rf_engine::state::Card) -> Option<String> {
    let name = c.printed.name.as_str();
    let key = match name {
        "The Monarch" => "monarch".to_owned(),
        "The Ring" => "the_ring".to_owned(),
        "The Initiative" => "initiative".to_owned(),
        "City's Blessing" => "blessing".to_owned(),
        "An Enduring Story" => "enduring_story".to_owned(),
        "Start Your Engines!" => "speed".to_owned(),
        "Max Speed!" => "max_speed".to_owned(),
        "Radiation" => "radiation".to_owned(),
        // Java: `EffectEffect`, which makes it from the name if the script does not say
        _ if name.starts_with("Emblem") => match &c.printed.emblem {
            Some(image) => image.to_lowercase(),
            None => name.to_lowercase().replace(" — ", "_").replace(',', "").replace(' ', "_"),
        },
        _ => return None,
    };
    Some(format!("t|{key}|"))
}

/// The abilities that a permanent has now and not from what it is.
fn gained(c: &rf_engine::state::Card) -> Vec<String> {
    let (now, own) = (&c.rules, &c.printed);
    let triggers = now.triggers.iter().filter(|t| !own.triggers.contains(t)).map(|t| &t.text);
    let activated = now.activated.iter().filter(|a| !own.activated.contains(a)).map(|a| &a.text);
    triggers.chain(activated).filter(|t| !t.is_empty()).map(|t| own_words(t, &now.name)).collect()
}

fn colors(c: Colors) -> String {
    "WUBRG".chars().enumerate().filter(|(i, _)| c.0 & (1 << i) != 0).map(|(_, l)| l).collect()
}

fn counters(list: &[(CounterKind, i32)]) -> Vec<Value> {
    list.iter().filter(|(_, n)| *n != 0).map(|(k, n)| json!({ "kind": k.name(), "n": n })).collect()
}

/// The board as `me` sees it. `priority` is whoever is asked to act now, if anybody.
pub fn board(game: &Game, me: PlayerId, priority: Option<PlayerId>) -> Value {
    board_in(&Eyes::new(game, me), priority)
}

fn board_in(eyes: &Eyes, priority: Option<PlayerId>) -> Value {
    let (game, me) = (eyes.game, eyes.me);
    let players: Vec<Value> = game.player_ids().map(|p| eyes.player(p)).collect();
    let mut board = json!({
        "me": (me != NOBODY).then_some(me.0),
        "turn": game.turn,
        "phase": format!("{:?}", game.phase),
        "step": step(game.phase),
        "active": game.active.0,
        "priority": priority.filter(|p| *p == me || game.opening.is_none()).map(|p| p.0),
        "players": players,
        "stack": eyes.stack(),
    });
    // what is being resolved, if anything: it has left the stack, but a question about it is still about it
    if resolving_item(game).is_some() {
        board["resolving"] = eyes.resolving();
    }
    if game.planechase {
        board["planes"] = eyes.planes();
    }
    board
}

/// The card that a choice is about, if any, for the window to light up.
fn about(c: &Choice) -> Option<(CardId, &'static str)> {
    Some(match c {
        Choice::PlayLand(id) | Choice::PlayLandAs(id, _) => (*id, "play"),
        Choice::Cast(id) | Choice::CastAs(id, _) => (*id, "cast"),
        Choice::Special(id, _) => (*id, "special"),
        Choice::Activate(id, _) => (*id, "activate"),
        Choice::MakeMana(id, _) => (*id, "mana"),
        Choice::Card(id) => (*id, "card"),
        Choice::Attack(id, _) => (*id, "attack"),
        _ => return None,
    })
}

/// Words that are too many for a card are cut.
fn short(text: &str, most: usize) -> String {
    let text = text.trim().trim_end_matches('.');
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(most - 1).collect();
    // not in the middle of a symbol, which would be drawn as one with whatever follows
    if let Some(open) = cut.rfind('{').filter(|open| !cut[*open..].contains('}')) {
        cut.truncate(open);
    }
    format!("{}…", cut.trim_end())
}

/// Mana as pips, or nothing for none.
fn mana_text(m: &rf_cards::mana::ManaCost) -> String {
    if m.symbols.is_empty() && m.generic <= 0 { String::new() } else { m.to_string() }
}

/// A word or two for one of several ways to play a card or use it, to show next to it, with what it costs.
fn way(game: &Game, c: &Choice) -> Option<String> {
    let cast = |id: CardId, w: Way| {
        let rules = &game.as_face(id, w.face).rules;
        let other = (w.face != Face::Original).then(|| rules.name.clone());
        let listed = w.alt.and_then(|i| rules.ways.get(i));
        // a card that is cast converted goes by the name of its other side
        let alt = listed.map(|a| match a.alt {
            Alt::MTMtE => game.as_face(id, Face::Backside).rules.name.clone(),
            alt => words(&format!("{alt:?}")),
        });
        let cost = match listed {
            Some(a) => mana_text(&a.cost.mana),
            None => rules.mana_cost.as_ref().map(mana_text).unwrap_or_default(),
        };
        let name = match (other, alt) {
            (Some(name), Some(alt)) => format!("{name}, {alt}"),
            (Some(name), None) => name,
            (None, Some(alt)) => alt,
            (None, None) => "Cast".to_owned(),
        };
        format!("{name} {cost}").trim().to_owned()
    };
    let ability = |id: CardId, i: usize| {
        game.card(id).rules.activated.get(i).map(|a| own_words(&a.text, game.name(id))).unwrap_or_default()
    };
    Some(match c {
        Choice::PlayLand(_) => "Play".to_owned(),
        Choice::Cast(id) => cast(*id, Way::default()),
        Choice::PlayLandAs(id, w) => format!("Play {}", game.as_face(*id, w.face).rules.name),
        Choice::CastAs(id, w) => cast(*id, *w),
        Choice::Special(_, kind) => match kind {
            Special::TurnUp | Special::Unmanifest => "Turn face up".to_owned(),
            Special::UnlockLeft | Special::UnlockRight => "Unlock".to_owned(),
            other => words(&format!("{other:?}")),
        },
        // what it costs in mana and taps, and then what it does
        // the cost of the planar die is one more for each time it was rolled this turn
        Choice::Activate(id, i) if game.rolls_planar_die(*id, *i) => {
            let cost = if game.planar_rolls > 0 { format!("{{{}}} ", game.planar_rolls) } else { String::new() };
            format!("{cost}Roll the planar die")
        }
        Choice::Activate(id, i) => match game.card(*id).rules.activated.get(*i) {
            Some(a) => {
                let mut cost = mana_text(&a.cost.mana);
                if a.cost.parts.iter().any(|p| matches!(p.pay, rf_engine::rules::Pay::Tap)) {
                    cost.push_str("{T}");
                }
                let what = short(&own_words(&a.text, game.name(*id)), 30);
                if cost.is_empty() { what } else { format!("{cost} {what}") }
            }
            None => "Use".to_owned(),
        },
        // what it makes is what matters
        Choice::MakeMana(id, i) => {
            let text = ability(*id, *i);
            // a symbol is three letters and drawn as one: what a filter land makes is to be read to its end
            short(text.split_once(": ").map_or(&text[..], |(_, made)| made), 40)
        }
        _ => return None,
    })
}

/// The letters of the five colors and colorless, in the engine's order of the kinds of mana.
const KIND_SYMBOLS: [&str; 6] = ["W", "U", "B", "R", "G", "C"];

/// For a mana ability: the lines of a menu if using it is sure to ask which of several kinds to make (`makes`), and what
/// else it costs or does apart from tapping (`also`), to tell the lines of one card apart.
fn mana_lines(game: &Game, p: PlayerId, id: CardId, index: usize, out: &mut Value) {
    let Some(a) = game.card(id).rules.activated.get(index) else { return };
    let asked = game.mana_asked_first(p, id, index).filter(|(set, _)| set.count_ones() > 1);
    let number = |n: &Amount| match n {
        Amount::Fixed(n) => format!("{n} "),
        _ => String::new(),
    };
    let mut also: Vec<String> = Vec::new();
    let mana = mana_text(&a.cost.mana);
    if !mana.is_empty() {
        also.push(format!("pay {mana}"));
    }
    for part in &a.cost.parts {
        also.push(match &part.pay {
            Pay::Life => format!("pay {}life", number(&part.amount)),
            Pay::Damage => format!("{}damage", number(&part.amount)),
            Pay::Sacrifice(What::Source) | Pay::SacrificeThis(_) => "sacrifice".to_owned(),
            Pay::Sacrifice(_) => "sacrifice another".to_owned(),
            Pay::Exile { .. } => "exile".to_owned(),
            Pay::Discard(_) => "discard".to_owned(),
            Pay::Counters(..) | Pay::AnyCounters(..) => "remove counters".to_owned(),
            Pay::TapOthers { .. } | Pay::TapAlike { .. } => "tap another".to_owned(),
            Pay::Untap => "untap".to_owned(),
            Pay::Return(_) => "return".to_owned(),
            Pay::Exert(_) => "exert".to_owned(),
            Pay::Energy => "pay energy".to_owned(),
            _ => continue,
        });
    }
    if let Some((set, amount)) = asked {
        let lines: Vec<Value> = (0..6)
            .filter(|k| set & (1 << k) != 0)
            .map(|k| json!({ "kind": k, "way": format!("Add {}", format!("{{{}}}", KIND_SYMBOLS[k]).repeat(amount)) }))
            .collect();
        out["makes"] = json!(lines);
        // what happens besides the mana, which the lines do not say
        for effect in a.effect.chain().skip_while(|e| !matches!(e.op, Op::Mana(_))).skip(1) {
            match &effect.op {
                Op::Damage { amount, .. } => also.push(format!("{}damage", number(amount))),
                Op::LoseLife { amount, .. } => also.push(format!("lose {}life", number(amount))),
                _ => {
                    let text = own_words(&a.text, game.name(id));
                    let more = text.split_once(". ").map_or("and more", |(_, more)| more);
                    also.push(short(more, 30));
                    break;
                }
            }
        }
    }
    if !also.is_empty() {
        out["also"] = json!(also.join(", "));
    }
}

/// `JumpStart` as `Jump start`.
fn words(name: &str) -> String {
    let mut out = String::new();
    for (i, ch) in name.chars().enumerate() {
        if i > 0 && ch.is_uppercase() {
            out.push(' ');
            out.extend(ch.to_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// A question for `d.player`, with the board as that player sees it.
pub fn ask(game: &Game, d: &Decision, refusal: Option<String>) -> Value {
    ask_in(&Eyes::new(game, d.player), d, refusal)
}

fn ask_in(eyes: &Eyes, d: &Decision, refusal: Option<String>) -> Value {
    let game = eyes.game;
    let mut seen: Vec<String> = Vec::new();
    // the other things asked as a name (which dungeon, which planar die roll) are public, and say what they are for
    let naming = d.question == Question::Choose(Wanted::Name) && d.about.is_none() && eyes.numbers.is_some();
    let listed = |c: &Choice| !naming || !matches!(c, Choice::Text(t) if t != "another card" && !eyes.name_known(t));
    // if nothing that may be named is left, the first few stay, without their names, so that there is something to answer
    let blank = naming && !d.choices.iter().any(listed);
    let mut choices: Vec<Value> = d
        .choices
        .iter()
        .enumerate()
        .filter(|(i, c)| listed(c) || (blank && *i < d.min.max(1)))
        .map(|(i, c)| {
            let mut text = shown(game, d, i, c);
            // the script's CARDNAME is the card's name, as it is for the player who may see the card
            if let Some(src) = d.source.filter(|id| eyes.knows(*id)) {
                text = own_words(&text, game.name(src));
            }
            if blank {
                text = "a card".to_owned();
            }
            // with several to attack, say which
            if let Choice::Attack(_, t) = c {
                text = format!("{text} at {}", game.target_name(*t));
            }
            let mut out = json!({ "i": i, "text": text });
            // playing one of several identical cards is one word in the panel, but each card is a choice of its own
            if d.question == Question::Priority {
                if seen.contains(&text) {
                    out["same"] = json!(true);
                } else {
                    seen.push(text);
                }
            }
            if let Some((id, kind)) = about(c) {
                out["card"] = json!(eyes.num(id));
                out["kind"] = json!(kind);
            }
            if let Some(way) = way(game, c) {
                out["way"] = json!(way);
            }
            if let Choice::MakeMana(id, i) = c
                && matches!(d.question, Question::Priority | Question::PayMana(_) | Question::Choose(Wanted::Ability))
            {
                mana_lines(game, d.player, *id, *i, &mut out);
            }
            match c {
                Choice::Pass => out["kind"] = json!("pass"),
                // two life for a Phyrexian symbol: the window lights the player's own life total for it
                Choice::Text(t) if t == rf_engine::decide::PAY_LIFE && matches!(d.question, Question::PayMana(_)) => {
                    out["kind"] = json!("life");
                }
                Choice::Player(p) => out["player"] = json!(p.0),
                // whom it attacks, to click
                Choice::Attack(_, t) => out["at"] = eyes.target(*t),
                Choice::Number(n) => out["n"] = json!(n),
                // where a card is, and what it is if it is not on the table: to be spread out and picked
                Choice::Card(id) => {
                    let card = game.card(*id);
                    out["zone"] = json!(format!("{:?}", card.zone));
                    out["owner"] = json!(card.owner.0);
                    if card.zone != Zone::Battlefield {
                        out["face"] = eyes.offered(*id);
                    }
                }
                // a triggered ability, a replacement effect or an ability on the stack: the card it comes from, as
                // this player may see it, and what it does if they may know
                Choice::Trigger { source, text, .. } | Choice::Replacement { source, text } => {
                    out["card"] = json!(eyes.num(*source));
                    out["kind"] = json!(if matches!(c, Choice::Trigger { .. }) { "trigger" } else { "card" });
                    out["face"] = eyes.any(*source);
                    out["what"] = json!(eyes.knows(*source).then(|| short(&own_words(text, game.name(*source)), 90)));
                    if !eyes.knows(*source) {
                        out["text"] = json!("");
                    }
                }
                Choice::Ability { source, below, text } => {
                    out["item"] = json!(below);
                    out["face"] = eyes.any(*source);
                    out["what"] = json!(eyes.knows(*source).then(|| short(&own_words(text, game.name(*source)), 90)));
                }
                _ => {}
            }
            out
        })
        .collect();
    // what kind of question, such as `Attack`, for the window to name its buttons
    let kind: String = format!("{:?}", d.question).chars().take_while(char::is_ascii_alphanumeric).collect();
    let mut extra = Map::new();
    // what kind of thing an effect asks for
    if let Question::Choose(wanted) = &d.question {
        extra.insert("wanted".into(), json!(format!("{wanted:?}")));
        // the color of mana that is about to be made: asked as any choice of mana is
        if *wanted == Wanted::Colors && d.about.as_deref() == Some(FOR_MANA) {
            extra.insert("mana".into(), json!(true));
        }
    }
    match &d.question {
        // whether the ones on top go to the bottom of the library or into the graveyard
        Question::Surveil | Question::ScryBottom => {
            extra.insert("away".into(), json!(if d.question == Question::Surveil { "graveyard" } else { "bottom" }));
        }
        // the words of the button that pays it
        Question::Extra(e) | Question::Times(e) => {
            extra.insert("extra".into(), json!(eyes.named_in(extra_button(*e, d.about.as_deref()), d.source)));
        }
        // a choice of two things, told as one: it gets their look, the first line being yes
        Question::PayUnless { .. } if d.about.as_deref() == Some(RIOT) => {
            extra.insert("question".into(), json!("Riot: which one?"));
            extra.insert("wanted".into(), json!("Either"));
            for (c, out) in d.choices.iter().zip(choices.iter_mut()) {
                out["text"] = json!(if *c == Choice::Yes { "+1/+1 counter" } else { "Haste" });
            }
        }
        Question::PayUnless { .. } => {
            if let Some(cost) = d.about.as_deref().map(short_cost) {
                extra.insert("cost".into(), json!(eyes.named_in(cost, d.source)));
            }
        }
        // entering a dungeon or ignoring a roll is not naming a card: the button says which it is
        Question::Choose(Wanted::Name) => {
            if let Some(verb) = d.about.as_deref().and_then(|a| a.split(' ').next()) {
                extra.insert("verb".into(), json!(verb));
            }
        }
        Question::MoreMana { usual } => {
            extra.insert("usual".into(), json!(usual));
        }
        _ => {}
    }
    // two piles to choose between, Fact or Fiction style: the names of the cards of each, to draw them
    if d.question == Question::Choose(Wanted::Either) {
        let mut used = Vec::new();
        for (c, out) in d.choices.iter().zip(choices.iter_mut()) {
            if let Choice::Text(text) = c
                && let Some(names) = pile(game, text)
            {
                out["pile_img"] = json!(eyes.pile_images(&names, &mut used));
                out["pile"] = json!(names);
            }
        }
    }
    match d.question {
        // all blocks are declared at once on the table: what each creature could block, and how many
        Question::Block(id) => {
            let options = game.block_options(game.card(id).controller);
            let blocks: Vec<Value> = options
                .iter()
                .map(|(b, attackers, most)| {
                    json!({ "blocker": eyes.num(*b), "attackers": attackers.iter().map(|a| eyes.num(*a)).collect::<Vec<_>>(), "most": most })
                })
                .collect();
            extra.insert("blocks".into(), json!(blocks));
            extra.insert("from".into(), json!(eyes.num(id)));
        }
        Question::PayAttack(id) => {
            extra.insert("cost".into(), json!(combat_cost(game, id)));
        }
        // what is still owed, in mana symbols
        Question::PayMana(_) => {
            extra.insert("cost".into(), json!(d.about));
        }
        // the attacker, and the creature it deals damage to
        Question::CombatDamage(from, to) => {
            extra.insert("from".into(), json!(eyes.num(from)));
            extra.insert("to".into(), json!(eyes.num(to)));
        }
        Question::Band(id) => {
            extra.insert("from".into(), json!(eyes.num(id)));
        }
        // triggers that are one and the same ability, however they are ordered, need no ordering by the player
        Question::OrderTriggers | Question::OrderCopies => {
            extra.insert("same".into(), json!(interchangeable(eyes, &d.choices)));
        }
        _ => {}
    }
    let mut out = json!({
        "question": words_of(game, d),
        "asks": kind,
        "priority": d.question == Question::Priority,
        "min": d.min,
        "max": d.max,
        "choices": choices,
        "refusal": refusal,
        // the card that asks, as this player sees it: what a target is chosen for, say
        "source": d.source.map(|id| eyes.any(id)),
        "board": board_in(eyes, Some(d.player)),
    });
    // which event a replacement effect would change; the engine words it for this player, hidden cards unnamed. Or
    // where the cards of an order go
    if let (Question::Replacement | Question::Arrange, Some(about)) = (&d.question, &d.about) {
        extra.insert("about".into(), json!(about));
    }
    if let Value::Object(m) = &mut out {
        m.extend(extra);
    }
    out
}

/// The names of the cards of a pile that a question words as `[A, B, C]`, each of them a card that is in the game: the
/// longest name that fits first, as a name can have a comma of its own. What is no card's name, such as a card that is
/// face down, is an empty name, for a card whose face is not shown.
fn pile(game: &Game, text: &str) -> Option<Vec<String>> {
    let inside = text.strip_prefix('[')?.strip_suffix(']')?;
    let mut names: Vec<&str> = game.cards.iter().map(|c| c.rules.name.as_str()).filter(|n| !n.is_empty()).collect();
    names.sort_unstable();
    names.dedup();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let mut out = Vec::new();
    let mut rest = inside;
    while !rest.is_empty() {
        let known = names.iter().find(|n| rest.strip_prefix(**n).is_some_and(|r| r.is_empty() || r.starts_with(", ")));
        let (name, after) = match known {
            Some(n) => (n.to_string(), &rest[n.len()..]),
            None => {
                let end = rest.find(", ").unwrap_or(rest.len());
                (String::new(), &rest[end..])
            }
        };
        out.push(name);
        rest = after.strip_prefix(", ").unwrap_or(after);
    }
    Some(out)
}

/// Whether the choices of an order are all the same triggered ability of cards of one name, whose faces this player may
/// see: the order of them cannot matter, so nobody is asked. A card whose face is hidden is not known to be the same as
/// another. Copies are told apart by their targets, so they are never the same.
fn interchangeable(eyes: &Eyes, choices: &[Choice]) -> bool {
    let key = |c: &Choice| match c {
        Choice::Trigger { source, text, .. } if eyes.knows(*source) => {
            Some((eyes.game.card(*source).rules.name.clone(), text.clone()))
        }
        _ => None,
    };
    let Some(first) = choices.first().and_then(key) else { return false };
    choices.len() > 1 && choices.iter().all(|c| key(c).as_ref() == Some(&first))
}

/// What a question asks, in words. An effect's "choose" says what kind of thing.
fn words_of(game: &Game, d: &Decision) -> String {
    let Question::Choose(wanted) = &d.question else { return question(game, d) };
    let what = match wanted {
        // words for what the choice is for, such as the left pile of Raging River or which dungeon to enter
        _ if d.about.as_deref().is_some_and(|a| a != FOR_MANA) => d.about.as_deref().unwrap_or_default(),
        Wanted::Objects => "Choose",
        Wanted::Number => "Choose a number",
        Wanted::Type => "Choose a type",
        Wanted::Counter => "Choose a kind of counter",
        Wanted::Name => "Name a card",
        Wanted::Colors if d.max > 1 => "Choose colors",
        Wanted::Colors => "Choose a color",
        Wanted::Ability | Wanted::Either => "Choose one",
        Wanted::Vote => "Vote",
        Wanted::Sticker => "Choose a sticker",
        Wanted::Sector => "Choose a sector",
    };
    match d.source {
        Some(id) => format!("{what} ({})", game.name(id)),
        None => what.to_owned(),
    }
}

/// The mana that attacking or blocking with this creature costs, as it is in combat now.
fn combat_cost(game: &Game, id: CardId) -> Option<String> {
    let attacks = game.combat.iter().flat_map(|c| &c.attacks);
    let cost = match attacks.clone().find(|a| a.attacker.id == id) {
        Some(a) => game.attack_cost(id, a.defender),
        None => {
            attacks.filter(|a| a.blockers.iter().any(|b| b.id == id)).find_map(|a| game.block_cost(id, a.attacker.id))
        }
    }?;
    Some(mana_text(&cost.mana)).filter(|t| !t.is_empty())
}

/// Something attacked or targeted, as `me` may name it.
pub fn target(game: &Game, me: PlayerId, t: Target) -> Value {
    Eyes::new(game, me).target(t)
}

/// The card an action at priority comes from.
fn source_of(c: &Choice) -> Option<CardId> {
    about(c).map(|(id, _)| id)
}

/// What is being tried, for a question asked while it is (`src/trial.rs`): the card it comes from as `me` sees it,
/// what it was picked as, and what was chosen to target so far.
pub fn trying(game: &Game, me: PlayerId, picked: &Choice, aims: &[Choice]) -> Value {
    trying_in(&Eyes::new(game, me), picked, aims)
}

fn trying_in(eyes: &Eyes, picked: &Choice, aims: &[Choice]) -> Value {
    let game = eyes.game;
    let card = source_of(picked).map(|id| eyes.any(id));
    let aims: Vec<Value> = aims
        .iter()
        .filter_map(|c| match c {
            Choice::Player(p) => Some(eyes.target(Target::Player(*p))),
            Choice::Card(id) => {
                Some(json!({ "card": eyes.num(*id), "name": eyes.card(*id).and_then(|c| c.get("name").cloned()) }))
            }
            _ => None,
        })
        .collect();
    json!({
        "card": card,
        "kind": about(picked).map(|(_, kind)| kind),
        "text": source_of(picked).is_none_or(|id| eyes.knows(id)).then(|| choice(game, picked)),
        "aims": aims,
    })
}

/// What an action that was tried on `copy` will do, compared with `game` as it is, as `me` may know it: what it taps,
/// which cards it uses up to pay (sacrificed, discarded, exiled…), the mana it takes from the pool, life it costs, what
/// it puts on the stack with its targets, and the permanents and cards whose abilities it triggers. Nothing that `me`
/// may not see: a card is named only if `me` knows it now, or will once it is done.
pub fn preview(game: &Game, copy: &Game, me: PlayerId, picked: &Choice) -> Value {
    preview_in(&Eyes::new(game, me), &Eyes::new(copy, me), picked)
}

fn preview_in(now: &Eyes, later: &Eyes, picked: &Choice) -> Value {
    let (game, copy, me) = (now.game, later.game, now.me);
    let source = source_of(picked);
    let old = |id: &&CardId| (id.0 as usize) < game.cards.len();
    // permanents are there for all to see, if not what they are
    let tapped: Vec<u32> = game
        .battlefield
        .iter()
        .filter(|id| !game.card(**id).tapped && copy.card(**id).tapped && copy.card(**id).zone == Zone::Battlefield)
        .map(|id| now.num(*id))
        .collect();
    let mut used: Vec<u32> = Vec::new();
    for p in game.player_ids() {
        let player = game.player(p);
        let places = [&player.hand, &player.graveyard, &player.exile, &player.command];
        for id in places.into_iter().flatten().chain(game.battlefield.iter().filter(|id| game.card(**id).owner == p)) {
            let (was, is) = (game.card(*id).zone, copy.card(*id).zone);
            let public = was == Zone::Battlefield || now.knows(*id);
            if Some(*id) != source && was != is && public && !used.contains(&now.num(*id)) {
                used.push(now.num(*id));
            }
        }
    }
    let before = kinds(game.player(me));
    let after = kinds(copy.player(me));
    let mut spent = [0i32; 6];
    for (k, n) in spent.iter_mut().enumerate() {
        *n = (before[k] - after[k]).max(0);
    }
    let life: Vec<Value> = game
        .player_ids()
        .filter(|p| game.player(*p).life != copy.player(*p).life)
        .map(|p| json!({ "player": p.0, "by": copy.player(p).life - game.player(p).life }))
        .collect();
    let new = &copy.stack[game.stack.len().min(copy.stack.len())..];
    let item = new.iter().find(|i| i.trigger.is_none()).map(|i| {
        let card = i.spell.unwrap_or(i.ctx.source.obj.id);
        let targets: Vec<Value> = targets_of(i).map(|t| later.target(t)).collect();
        json!({ "card": later.any(card), "spell": i.spell.is_some(), "targets": targets })
    });
    // what triggers, by the card it comes from: one that is not known now or later stays out, as nobody may see that
    // it is there
    let mut triggers: Vec<(CardId, PlayerId, Vec<String>)> = Vec::new();
    for t in new.iter().filter(|i| i.trigger.is_some()) {
        let from = t.ctx.source.obj.id;
        let known = old(&&from) && now.knows(from) || later.knows(from);
        if !known {
            continue;
        }
        match triggers.iter_mut().find(|(id, ..)| *id == from) {
            Some((_, _, texts)) => texts.push(own_words(&t.text, now.game.name(from))),
            None => triggers.push((from, t.ctx.you, vec![own_words(&t.text, now.game.name(from))])),
        }
    }
    let triggers: Vec<Value> = triggers
        .into_iter()
        .map(|(id, you, texts)| {
            let face = if old(&&id) { now.card(id) } else { None }.or_else(|| later.card(id));
            json!({ "card": later.num(id), "who": you.0, "n": texts.len(), "texts": texts, "face": face })
        })
        .collect();
    json!({
        "kind": about(picked).map(|(_, kind)| kind),
        "card": source.map(|id| now.num(id)),
        "text": source.is_none_or(|id| now.knows(id)).then(|| choice(game, picked)),
        "tapped": tapped,
        "used": used,
        "spent": pool(&spent),
        "life": life,
        "item": item,
        "triggers": triggers,
    })
}

#[cfg(test)]
mod tests;
