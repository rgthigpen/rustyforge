//! What one player may see of a game, for the window. Nothing in another player's hand or library is ever in it.

use forge_engine::describe::{choice, in_hand, permanent, question};
use forge_engine::rules::Zone;
use forge_engine::{Decision, Game, PlayerId, Question};
use serde_json::{Value, json};

/// How many lines of the game's log the window gets.
const LOG_LINES: usize = 40;

/// The board as `me` sees it.
pub fn board(game: &Game, me: PlayerId) -> Value {
    let players: Vec<Value> = game
        .player_ids()
        .map(|p| {
            let player = game.player(p);
            let permanents: Vec<Value> = game
                .battlefield
                .iter()
                .filter(|id| game.card(**id).controller == p)
                .map(|id| json!({ "id": id.0, "text": permanent(game, *id), "tapped": game.card(*id).tapped }))
                .collect();
            let graveyard: Vec<&str> = player.graveyard.iter().map(|id| game.name(*id)).collect();
            let exile: Vec<&str> = player.exile.iter().map(|id| game.name(*id)).collect();
            json!({
                "name": player.name,
                "me": p == me,
                "active": p == game.active,
                "life": player.life,
                "hand": player.hand.len(),
                "library": player.library.len(),
                "graveyard": graveyard,
                "exile": exile,
                "battlefield": permanents,
            })
        })
        .collect();
    let hand: Vec<Value> = game
        .player(me)
        .hand
        .iter()
        .filter(|id| game.card(**id).zone == Zone::Hand)
        .map(|id| json!({ "id": id.0, "text": in_hand(game, *id) }))
        .collect();
    let stack: Vec<&str> = game.stack.iter().rev().map(|item| item.text.as_str()).collect();
    let log = game.log.as_deref().unwrap_or_default();
    let log = &log[log.len().saturating_sub(LOG_LINES)..];
    json!({
        "turn": game.turn,
        "phase": format!("{:?}", game.phase),
        "players": players,
        "hand": hand,
        "stack": stack,
        "log": log,
    })
}

/// A question for `d.player`, with the board as that player sees it.
pub fn ask(game: &Game, d: &Decision, refusal: Option<String>) -> Value {
    // playing one of several identical cards is one choice, not several
    let mut choices: Vec<(usize, String)> = Vec::new();
    for (i, c) in d.choices.iter().enumerate() {
        let text = choice(game, c);
        if d.question != Question::Priority || choices.iter().all(|(_, t)| *t != text) {
            choices.push((i, text));
        }
    }
    let choices: Vec<Value> = choices.into_iter().map(|(i, text)| json!({ "i": i, "text": text })).collect();
    json!({
        "question": question(game, d),
        "priority": d.question == Question::Priority,
        "min": d.min,
        "max": d.max,
        "choices": choices,
        "refusal": refusal,
        "board": board(game, d.player),
    })
}
