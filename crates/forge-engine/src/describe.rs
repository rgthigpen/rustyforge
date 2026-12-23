//! Words for people about cards, choices and questions: the same for every way of playing.

use forge_cards::CoreType;

use crate::decide::{Choice, Decision, Paying, Question};
use crate::rules::Zone;
use crate::state::{CardId, Game};

/// A card in a hand: its name and mana cost.
pub fn in_hand(game: &Game, id: CardId) -> String {
    let rules = &game.card(id).rules;
    match &rules.mana_cost {
        Some(cost) => format!("{} {cost}", rules.name),
        None => rules.name.clone(),
    }
}

/// A permanent: its name, power and toughness, and what is notable about it now.
pub fn permanent(game: &Game, id: CardId) -> String {
    let c = game.card(id);
    let mut text = c.rules.name.clone();
    if c.rules.is(CoreType::Creature) {
        text += &format!(" {}/{}", c.now.power, c.now.toughness);
    }
    let mut notes: Vec<String> = c.now.kws.iter().map(|k| k.name().to_lowercase()).collect();
    for (kind, n) in &c.counters {
        notes.push(format!("{n} {kind:?} counters"));
    }
    if c.tapped {
        notes.push("tapped".to_owned());
    }
    if c.rules.is(CoreType::Creature) && !c.settled {
        notes.push("new".to_owned());
    }
    if c.damage > 0 {
        notes.push(format!("{} damage", c.damage));
    }
    if let Some(to) = c.attached_to {
        notes.push(format!("on {}", game.name(to)));
    }
    if !notes.is_empty() {
        text += &format!(" ({})", notes.join(", "));
    }
    text
}

/// One of the choices of a decision.
pub fn choice(game: &Game, c: &Choice) -> String {
    match c {
        Choice::Pass => "Pass".to_owned(),
        Choice::PlayLand(id) => format!("Play {}", game.name(*id)),
        Choice::Cast(id) => format!("Cast {}", in_hand(game, *id)),
        Choice::PlayLandAs(id, way) => format!("Play {}", game.way_text(*id, *way)),
        Choice::CastAs(id, way) => format!("Cast {}", game.way_text(*id, *way)),
        Choice::Special(id, kind) => format!("{kind:?} {}", game.card(*id).whole.name),
        Choice::Activate(id, i) | Choice::MakeMana(id, i) => {
            // an ability that the card as it is now does not have (it was the ability of another face): just "activate"
            let text = game.card(*id).rules.activated.get(*i).map_or("", |a| a.text.as_str());
            format!("{}: {}", game.name(*id), if text.is_empty() { "activate" } else { text })
        }
        Choice::Card(id) => match game.card(*id).zone {
            Zone::Battlefield => format!("{}, {}", permanent(game, *id), game.player(game.card(*id).controller).name),
            _ => in_hand(game, *id),
        },
        Choice::Player(p) => game.player(*p).name.clone(),
        Choice::Attack(id, _) => format!("Attack with {}", permanent(game, *id)),
        Choice::Number(n) => n.to_string(),
        Choice::Text(text) | Choice::Mode(text) => text.clone(),
        Choice::Trigger { source, text, .. } => format!("{}: {text}", game.name(*source)),
        Choice::Replacement { source, text } => format!("{}: {text}", game.name(*source)),
        Choice::Ability { source, below, text } => format!("{}: {text} (number {})", game.name(*source), below + 1),
        Choice::Yes => "Yes".to_owned(),
        Choice::No => "No".to_owned(),
    }
}

/// A text from a card's script with the card's name where the script has CARDNAME or NICKNAME (and ORIGINALHOST).
/// Java: `SpellAbility.toUnsuppressedString`, `Trigger.toString`.
pub fn own_words(text: &str, name: &str) -> String {
    crate::log::in_own_words(text, name).replace("ORIGINALHOST", name)
}

/// What a decision asks, and the card that asks it.
pub fn question(game: &Game, d: &Decision) -> String {
    let from = d.source.map_or_else(String::new, |id| format!(" ({})", game.name(id)));
    let text = match &d.question {
        Question::Priority => match game.stack.last() {
            Some(top) => {
                // a trigger of a card in a hand or library (a miracle) does not name it
                let hidden = top.trigger.is_some()
                    && !top.ctx.source.rules.name.is_empty()
                    && matches!(top.ctx.source.zone, Zone::Hand | Zone::Library);
                let text = if hidden {
                    top.text.replace(top.ctx.source.rules.name.as_str(), "this card")
                } else {
                    top.text.clone()
                };
                format!("{:?}. On top of the stack: {text}. Respond?", game.phase)
            }
            None => format!("{:?}. What do you do?", game.phase),
        },
        Question::Mulligan => "Take a mulligan?".to_owned(),
        Question::Bottom => "Put on the bottom of your library:".to_owned(),
        Question::Mode => "Choose:".to_owned(),
        Question::X => "Choose X:".to_owned(),
        Question::Extra(extra) => format!("Also pay for {extra:?}?"),
        Question::MoreMana { .. } => "How much more mana to pay, for a +1/+1 counter each?".to_owned(),
        Question::Convoke(_) => "Tap creatures to convoke:".to_owned(),
        Question::Improvise(_) => "Tap artifacts to improvise:".to_owned(),
        Question::Delve(_) => "Exile cards to delve:".to_owned(),
        Question::PayMana(id) => format!("Pay for {}", permanent(game, *id)),
        Question::Times(extra) => format!("How often to pay for {extra:?}?"),
        Question::Exert => "Exert it as it attacks?".to_owned(),
        Question::Assist => "Ask for help with paying?".to_owned(),
        Question::Help => "How much mana to pay for this spell?".to_owned(),
        Question::OneCost => "Pay which of these as well?".to_owned(),
        Question::Door(_) => "Lock or unlock which door?".to_owned(),
        Question::Protection => "Protection from what?".to_owned(),
        Question::Splice => "Splice onto this spell:".to_owned(),
        Question::PayAttack(_) => "Pay to attack or block with this?".to_owned(),
        Question::Enlist(_) => "Tap to add its power to this attacker:".to_owned(),
        Question::OldTarget => "Which target changes:".to_owned(),
        Question::NewTarget { old, .. } => format!("New target instead of {old}:"),
        Question::KeepTargets { .. } => "Keep its targets, which are not legal any more?".to_owned(),
        Question::Gift => "Promise a gift?".to_owned(),
        Question::Target { what, .. } => format!("Target {what}:"),
        Question::RollAgain => "Roll these dice again:".to_owned(),
        Question::ChangeRoll => "Change a result by one:".to_owned(),
        Question::Shield { name, .. } => format!("How much of the shield for {name}?"),
        Question::Share { name, .. } => format!("How much to {name}?"),
        Question::Attack => "Attack with:".to_owned(),
        Question::Band(id) => format!("Which attacker does {} form a band with?", game.name(*id)),
        Question::Block(id) => format!("{} blocks:", permanent(game, *id)),
        Question::CombatDamage(a, b) => {
            format!("How much damage does {} deal to {}?", game.name(*a), game.name(*b))
        }
        Question::OrderCopies => "Order of the copies with these targets (the last one resolves first):".to_owned(),
        Question::OrderTriggers => "Order of your triggers (the last one resolves first):".to_owned(),
        Question::May(text) => format!("Use this? {text}"),
        Question::PayUnless { text, paid: false } => format!("Pay to prevent this? {text}"),
        Question::PayUnless { text, paid: true } => format!("Pay as well, although somebody has? {text}"),
        Question::Draft => "Draft a card:".to_owned(),
        Question::OpeningHand => "Use from your opening hand, in this order:".to_owned(),
        Question::PayTrigger(text) => format!("Pay for this? {text}"),
        Question::Keyword => "Which keyword?".to_owned(),
        Question::Discard => "Discard:".to_owned(),
        Question::Sacrifice => "Sacrifice:".to_owned(),
        Question::Pay(how) => match how {
            Paying::Tap => "Tap to pay:",
            Paying::Untap => "Untap to pay:",
            Paying::Unattach => "Unattach to pay:",
            Paying::Exile => "Exile to pay:",
            Paying::Return => "Return to pay:",
            Paying::GainControl => "Gain control to pay:",
            Paying::Reveal => "Reveal to pay:",
            Paying::Counters => "Remove a counter from:",
            Paying::PutCounters => "Put counters on:",
            Paying::ToLibrary => "Put into the library to pay:",
            Paying::ToGraveyard => "Put into the graveyard to pay:",
            Paying::Whose => "Whose cards?",
            Paying::Forage => "How to forage?",
            Paying::Exert => "Exert:",
        }
        .to_owned(),
        Question::CounterKind => "Remove which counter?".to_owned(),
        Question::AbilityCost => "What do you pay for it?".to_owned(),
        Question::Miracle => "Reveal it to cast it for its miracle cost?".to_owned(),
        Question::PlayAs => "Play it how?".to_owned(),

        Question::Find(text) => format!("Choose {text}:"),
        Question::Reveal => "Reveal:".to_owned(),
        Question::CardName => "Make which card?".to_owned(),
        Question::DrawUpTo => "Draw how many cards?".to_owned(),
        Question::DiscardInstead => "Discard a single card of the right kind instead?".to_owned(),
        Question::Who => "Choose a player:".to_owned(),
        Question::Surveil => "Surveil. Put into your graveyard (the rest stay on top):".to_owned(),
        Question::ScryBottom => "Scry. Put on the bottom (the rest stay on top):".to_owned(),
        Question::ScryTop => "Order on top of your library, the first on top:".to_owned(),
        Question::AttachTo => "Attach to:".to_owned(),
        Question::Arrange => "Put these away in which order?".to_owned(),
        Question::ManaColor => "Which mana?".to_owned(),
        Question::Choose(_) => "Choose".to_owned(),
        Question::Source => "Choose a source:".to_owned(),
        Question::UntapSome => "Untap:".to_owned(),
        Question::Untap => "Untap this?".to_owned(),
        Question::DamageSource => "Prevent damage from which source first?".to_owned(),
        Question::Replacement => "Which of these applies first?".to_owned(),
        Question::KeepLegend => "Keep which one?".to_owned(),
    };
    // what a script says about CARDNAME is about the card that asks
    let text = d.source.map_or(text.clone(), |id| own_words(&text, game.name(id)));
    text + &from
}
