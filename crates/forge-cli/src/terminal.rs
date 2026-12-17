//! Playing at the terminal.

use std::io::{self, Write};

use forge_cards::CoreType;
use forge_engine::decide::{Paying, Refusal, Then};
use forge_engine::rules::{Phase, Zone};
use forge_engine::state::{CardId, PlayerId};
use forge_engine::{Agent, Choice, Decision, Game, Question};

use crate::games::opponent;

/// Asks a person. Nothing the opponent's hand contains is ever shown.
#[derive(Default)]
pub struct Human {
    logged: usize,
    shown_turn: Option<(u32, Phase)>,
    /// Pass without asking until this turn, unless something is on the stack.
    skip_turn: Option<u32>,
}

const HELP: &str = "\
Type the number of a choice. Where several are allowed, separate them with spaces,
in order if the order matters. An empty line passes, says no, or chooses nothing.

  b         show the battlefield
  g         show the graveyards
  r NUMBER  read a card from the list of choices
  e         pass until the next turn, but stop if the opponent does something
  q         quit";

impl Human {
    pub fn show_log(game: &Game, from: &mut usize) {
        let log = game.log.as_deref().unwrap_or_default();
        // taking back an action also takes back its log
        log.iter().skip((*from).min(log.len())).for_each(|l| println!("  {l}"));
        *from = log.len();
    }

    fn show_board(game: &Game, me: PlayerId) {
        for p in [opponent(me), me] {
            let player = game.player(p);
            println!(
                "\n{}: {} life, {} cards in hand, {} in library, {} in graveyard",
                player.name,
                player.life,
                player.hand.len(),
                player.library.len(),
                player.graveyard.len()
            );
            let own = game.battlefield.iter().copied().filter(|id| game.card(*id).controller == p);
            let (lands, others): (Vec<_>, Vec<_>) = own.partition(|id| game.card(*id).rules.is(CoreType::Land));
            if !lands.is_empty() {
                let untapped = lands.iter().filter(|id| !game.card(**id).tapped).count();
                let names: Vec<_> = lands.iter().map(|id| game.name(*id)).collect();
                println!("  Lands ({untapped} of {} untapped): {}", lands.len(), names.join(", "));
            }
            others.iter().for_each(|id| println!("  {}", permanent(game, *id)));
        }
        let hand: Vec<_> = game.player(me).hand.iter().map(|id| in_hand(game, *id)).collect();
        println!("\nYour hand: {}", if hand.is_empty() { "empty".to_owned() } else { hand.join(", ") });
        for id in game.shown_to(me) {
            let card = game.card(id);
            if !(card.zone == Zone::Hand && card.owner == me) {
                println!("You can see {} in {}'s {:?}", card.whole.name, game.player(card.owner).name, card.zone);
            }
        }
    }

    fn show_graveyards(game: &Game, me: PlayerId) {
        for p in [opponent(me), me] {
            let names: Vec<_> = game.player(p).graveyard.iter().map(|id| game.name(*id)).collect();
            println!(
                "{}: {}",
                game.player(p).name,
                if names.is_empty() { "empty".to_owned() } else { names.join(", ") }
            );
        }
    }
}

fn in_hand(game: &Game, id: CardId) -> String {
    let rules = &game.card(id).rules;
    match &rules.mana_cost {
        Some(cost) => format!("{} {cost}", rules.name),
        None => rules.name.clone(),
    }
}

fn permanent(game: &Game, id: CardId) -> String {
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

fn choice(game: &Game, c: &Choice) -> String {
    match c {
        Choice::Pass => "Pass".to_owned(),
        Choice::PlayLand(id) => format!("Play {}", game.name(*id)),
        Choice::Cast(id) => format!("Cast {}", in_hand(game, *id)),
        Choice::PlayLandAs(id, way) => format!("Play {}", game.way_text(*id, *way)),
        Choice::CastAs(id, way) => format!("Cast {}", game.way_text(*id, *way)),
        Choice::Special(id, kind) => format!("{kind:?} {}", game.card(*id).whole.name),
        Choice::Activate(id, i) | Choice::MakeMana(id, i) => {
            let text = &game.card(*id).rules.activated[*i].text;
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

fn question(game: &Game, d: &Decision) -> String {
    let from = d.source.map_or_else(String::new, |id| format!(" ({})", game.name(id)));
    let text = match &d.question {
        Question::Priority => match game.stack.last() {
            Some(top) => format!("{:?}. On top of the stack: {}. Respond?", game.phase, top.text),
            None => format!("{:?}. What do you do?", game.phase),
        },
        Question::Mulligan => "Take a mulligan?".to_owned(),
        Question::Bottom => "Put on the bottom of your library:".to_owned(),
        Question::Mode => "Choose:".to_owned(),
        Question::X => "Choose X:".to_owned(),
        Question::Extra(extra) => format!("Also pay for {extra:?}?"),
        Question::MoreMana { .. } => "How much more mana to pay, for a +1/+1 counter each?".to_owned(),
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
    text + &from
}

impl Agent for Human {
    fn refused(&mut self, game: &Game, why: &Refusal) -> Then {
        println!("{}. Declare again.", why.text(game));
        Then::AskAgain
    }

    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        Self::show_log(game, &mut self.logged);
        if d.question == Question::Priority {
            if self.skip_turn == Some(game.turn) && game.stack.is_empty() {
                return vec![0];
            }
            self.skip_turn = None;
            // nobody wants to be asked in every upkeep
            let own = game.active == d.player;
            let quiet = game.stack.is_empty()
                && match game.phase {
                    Phase::Main1 | Phase::Main2 => !own,
                    Phase::DeclareBlockers | Phase::DeclareAttackers => false,
                    Phase::End => own,
                    _ => true,
                };
            if quiet {
                return vec![0];
            }
        }
        if self.shown_turn != Some((game.turn, game.phase)) {
            self.shown_turn = Some((game.turn, game.phase));
            Self::show_board(game, d.player);
        }
        println!("\n{}", question(game, d));
        // playing one of several identical cards is one choice, not several
        let mut shown: Vec<(usize, String)> = Vec::new();
        for (i, c) in d.choices.iter().enumerate() {
            let text = choice(game, c);
            if d.question != Question::Priority || shown.iter().all(|(_, t)| *t != text) {
                shown.push((i, text));
            }
        }
        for (n, (_, text)) in shown.iter().enumerate() {
            println!("  {}. {text}", n + 1);
        }
        let pick = |word: &str| Some(shown.get(word.parse::<usize>().ok()?.checked_sub(1)?)?.0);
        loop {
            print!("> ");
            let mut line = String::new();
            if io::stdout().flush().is_err() || io::stdin().read_line(&mut line).unwrap_or(0) == 0 {
                println!();
                std::process::exit(0);
            }
            let words: Vec<_> = line.split_whitespace().collect();
            let answer: Option<Vec<usize>> = match words[..] {
                ["?" | "help"] => {
                    println!("{HELP}");
                    continue;
                }
                ["b"] => {
                    Self::show_board(game, d.player);
                    continue;
                }
                ["g"] => {
                    Self::show_graveyards(game, d.player);
                    continue;
                }
                ["q" | "quit"] => std::process::exit(0),
                ["e"] if d.question == Question::Priority => {
                    self.skip_turn = Some(game.turn);
                    return vec![0];
                }
                ["r", n] => {
                    match pick(n).map(|i| &d.choices[i]) {
                        Some(
                            Choice::PlayLand(id)
                            | Choice::Cast(id)
                            | Choice::PlayLandAs(id, _)
                            | Choice::CastAs(id, _)
                            | Choice::Special(id, _)
                            | Choice::Activate(id, _)
                            | Choice::Card(id)
                            | Choice::Attack(id, _),
                        ) => {
                            let rules = &game.card(*id).rules;
                            println!("{}\n{}\n{}", in_hand(game, *id), rules.types, rules.oracle);
                        }
                        _ => println!("That is not a card."),
                    }
                    continue;
                }
                [] if d.question == Question::Priority => Some(vec![0]),
                [] if d.choices == [Choice::Yes, Choice::No] => Some(vec![1]),
                _ => words.iter().map(|w| pick(w)).collect(),
            };
            match answer {
                Some(a) if d.allows(&a) => return a,
                _ if d.min == d.max => println!("Choose {} of them by number, or ? for help.", d.min),
                _ => println!("Choose {} to {} of them by number, or ? for help.", d.min, d.max.min(d.choices.len())),
            }
        }
    }
}
