//! Playing at the terminal.

use std::io::{self, Write};

use forge_cards::CoreType;
use forge_engine::decide::{Refusal, Then};
use forge_engine::rules::{Phase, Zone};
use forge_engine::state::PlayerId;
use forge_engine::{Agent, Choice, Decision, Game, Question};

use crate::games::opponent;
use forge_engine::describe::{choice, in_hand, permanent, question};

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
        log.iter().skip((*from).min(log.len())).for_each(|l| println!("  {}", l.line()));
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
