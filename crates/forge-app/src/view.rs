//! What one player may see of a game, for the window. Nothing hidden from that player is ever in it: no card of
//! another player's hand or library unless something shows it, no card in a library that nobody may look at, and no
//! face-down card that the player may not look at. Java: `CardView.canBeShownTo` and `canFaceDownBeShownTo`.

use forge_cards::CoreType;
use forge_cards::mana::Colors;
use forge_engine::decide::Choice;
use forge_engine::describe::{choice, question};
use forge_engine::rules::{CounterKind, Kw, Phase, Zone};
use forge_engine::state::{CardId, Target};
use forge_engine::{Decision, Game, PlayerId, Question};
use serde_json::{Map, Value, json};

/// How many lines of the game's log the window gets.
const LOG_LINES: usize = 60;

/// The steps on the turn line, and which one each phase belongs to.
fn step(phase: Phase) -> usize {
    match phase {
        Phase::Untap | Phase::Upkeep => 0,
        Phase::Draw => 1,
        Phase::Main1 => 2,
        Phase::BeginCombat | Phase::DeclareAttackers => 3,
        Phase::DeclareBlockers => 4,
        Phase::CombatDamage | Phase::EndCombat => 5,
        Phase::Main2 => 6,
        Phase::End | Phase::Cleanup => 7,
    }
}

/// What one player knows about the cards of a game.
struct Eyes<'a> {
    game: &'a Game,
    me: PlayerId,
    /// Cards in hidden zones, or face down, that something lets this player look at. Sorted.
    shown: Vec<CardId>,
    /// The same for every player, to tell what is shown to all from what only this player sees.
    shown_to_all: Vec<CardId>,
}

impl<'a> Eyes<'a> {
    fn new(game: &'a Game, me: PlayerId) -> Self {
        let shown = game.shown_to(me);
        let others: Vec<Vec<CardId>> = game.player_ids().filter(|p| *p != me).map(|p| game.shown_to(p)).collect();
        let shown_to_all =
            shown.iter().copied().filter(|id| others.iter().all(|o| o.binary_search(id).is_ok())).collect();
        Self { game, me, shown, shown_to_all }
    }

    fn shown(&self, id: CardId) -> bool {
        self.shown.binary_search(&id).is_ok()
    }

    /// Whether the face of this card, wherever it is, may be shown to this player.
    fn knows(&self, id: CardId) -> bool {
        let c = self.game.card(id);
        let down = c.face.is_down() || c.rules.name.is_empty();
        match c.zone {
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

    /// What everybody may know of a card whose face is hidden.
    fn back(&self, id: CardId) -> Value {
        let c = self.game.card(id);
        let mut out = Map::new();
        out.insert("id".into(), json!(id.0));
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
        out.insert("id".into(), json!(id.0));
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
        if down {
            out.insert("face_down".into(), json!(true));
        }
        out.insert("img".into(), json!(image(c, down)));
        Value::Object(out)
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
            out.insert("attached_to".into(), json!(to.0));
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
            }
            let blocked: Vec<u32> = combat
                .attacks
                .iter()
                .filter(|a| a.blockers.iter().any(|b| b.id == id))
                .map(|a| a.attacker.id.0)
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
                json!({ "card": o.id.0, "name": name })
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
        let mut pool = [0i32; 6];
        for m in &player.pool {
            pool[m.kind.min(5)] += 1;
        }
        let pool: Vec<Value> = ["W", "U", "B", "R", "G", "C"]
            .iter()
            .zip(pool)
            .filter(|(_, n)| *n > 0)
            .map(|(c, n)| json!({ "c": c, "n": n }))
            .collect();
        let damage: Vec<Value> = player
            .commander_damage
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|(id, n)| json!({ "from": id.0, "name": game.card(*id).whole.name, "n": n }))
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
            "hand": player.hand.len(),
            "hand_cards": hand,
            "shown": shown,
            // cards this player saw in that hand and remembers: the engine does not keep them yet
            "seen": [],
            "library": player.library.len(),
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

    /// Spells and abilities on the stack, the oldest first, each as its card with what it targets.
    fn stack(&self) -> Vec<Value> {
        let game = self.game;
        game.stack
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let source = item.spell.unwrap_or(item.ctx.source.obj.id);
                let card = match item.spell {
                    Some(id) => self.any(id),
                    // an ability shows the card it comes from as it was then
                    None => self.card(source).unwrap_or_else(|| self.back(source)),
                };
                let targets: Vec<Value> = item.ctx.targets.iter().map(|t| self.target(*t)).collect();
                let text = (item.spell.is_none() && self.knows(source)).then(|| item.text.clone());
                json!({
                    "i": i,
                    "who": item.ctx.you.0,
                    "spell": item.spell.is_some(),
                    "trigger": item.trigger.is_some(),
                    "card": card,
                    "text": text,
                    "targets": targets,
                })
            })
            .collect()
    }

    /// The lines of the game's log that name no card hidden from this player. The log is written for everybody,
    /// so a line about a card that goes from a library into a hand would give it away.
    fn log(&self) -> Vec<String> {
        let game = self.game;
        let Some(log) = game.log.as_deref() else { return Vec::new() };
        let mut hidden: Vec<&str> = Vec::new();
        for p in game.player_ids().filter(|p| *p != self.me) {
            let player = game.player(p);
            hidden.extend(player.hand.iter().chain(&player.library).map(|id| game.card(*id).whole.name.as_str()));
        }
        for id in game.battlefield.iter().chain(&game.cards_in(Zone::Exile)) {
            if !self.knows(*id) {
                hidden.push(game.card(*id).whole.name.as_str());
            }
        }
        hidden.retain(|n| !n.is_empty());
        hidden.sort_unstable();
        hidden.dedup();
        let fine = log.iter().filter(|line| !hidden.iter().any(|n| line.contains(n)));
        let lines: Vec<&String> = fine.collect();
        lines[lines.len().saturating_sub(LOG_LINES)..].iter().map(|l| (*l).clone()).collect()
    }
}

/// The picture of a card for the window to ask for: `c|name|face` for a card, `t|script|face` for a token.
fn image(c: &forge_engine::state::Card, down: bool) -> String {
    let rules = &c.whole;
    let face = if !down && c.face == forge_engine::rules::Face::Backside {
        "back"
    } else if rules.faces.is_empty() {
        ""
    } else {
        "front"
    };
    match (&rules.script, c.token) {
        (Some(script), true) => format!("t|{script}|{face}"),
        _ => format!("c|{}|{face}", rules.name),
    }
}

fn colors(c: Colors) -> String {
    "WUBRG".chars().enumerate().filter(|(i, _)| c.0 & (1 << i) != 0).map(|(_, l)| l).collect()
}

fn counters(list: &[(CounterKind, i32)]) -> Vec<Value> {
    list.iter().filter(|(_, n)| *n != 0).map(|(k, n)| json!({ "kind": k.name(), "n": n })).collect()
}

/// The board as `me` sees it. `priority` is whoever is asked to act now, if anybody.
pub fn board(game: &Game, me: PlayerId, priority: Option<PlayerId>) -> Value {
    let eyes = Eyes::new(game, me);
    let players: Vec<Value> = game.player_ids().map(|p| eyes.player(p)).collect();
    json!({
        "me": me.0,
        "turn": game.turn,
        "phase": format!("{:?}", game.phase),
        "step": step(game.phase),
        "active": game.active.0,
        "priority": priority.map(|p| p.0),
        "players": players,
        "stack": eyes.stack(),
        "log": eyes.log(),
    })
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

/// A question for `d.player`, with the board as that player sees it.
pub fn ask(game: &Game, d: &Decision, refusal: Option<String>) -> Value {
    // playing one of several identical cards is one choice, not several
    let mut choices: Vec<(usize, String)> = Vec::new();
    for (i, c) in d.choices.iter().enumerate() {
        let mut text = choice(game, c);
        // with several to attack, say which
        if let Choice::Attack(_, t) = c {
            text = format!("{text} at {}", game.target_name(*t));
        }
        if d.question != Question::Priority || choices.iter().all(|(_, t)| *t != text) {
            choices.push((i, text));
        }
    }
    let choices: Vec<Value> = choices
        .into_iter()
        .map(|(i, text)| {
            let mut out = json!({ "i": i, "text": text });
            if let Some((id, kind)) = about(&d.choices[i]) {
                out["card"] = json!(id.0);
                out["kind"] = json!(kind);
            }
            if matches!(d.choices[i], Choice::Pass) {
                out["kind"] = json!("pass");
            }
            out
        })
        .collect();
    // what kind of question, such as `Attack`, for the window to name its buttons
    let kind: String = format!("{:?}", d.question).chars().take_while(char::is_ascii_alphanumeric).collect();
    json!({
        "question": question(game, d),
        "asks": kind,
        "priority": d.question == Question::Priority,
        "min": d.min,
        "max": d.max,
        "choices": choices,
        "refusal": refusal,
        "board": board(game, d.player, Some(d.player)),
    })
}

#[cfg(test)]
mod tests;
