//! The words of the questions, as the window gets them, asked of real cards in set up positions.

#[path = "support/mod.rs"]
mod support;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use rf_app::view;
use rf_app::world::World;
use rf_engine::rules::{CounterKind, Zone};
use rf_engine::state::CardId;
use rf_engine::{Agent, Decision, Game, PlayerId, Question, describe};
use serde_json::Value;

const ME: PlayerId = PlayerId(0);
const YOU: PlayerId = PlayerId(1);

/// Makes the next of the listed moves that is offered, and otherwise does as little as it must. Keeps what the window
/// would get of every question but who has priority.
struct Scripted {
    moves: Rc<RefCell<VecDeque<String>>>,
    asked: Rc<RefCell<Vec<Value>>>,
    /// As somebody in a room on the internet is asked.
    online: bool,
}

impl Agent for Scripted {
    fn decide(&mut self, game: &Game, d: &Decision) -> Vec<usize> {
        if d.question != Question::Priority {
            let ask = if self.online {
                let mut viewer = view::Viewer::online(d.player, Default::default());
                viewer.observe(game);
                viewer.ask(game, d, None)
            } else {
                view::ask(game, d, None)
            };
            self.asked.borrow_mut().push(ask);
        }
        let mut moves = self.moves.borrow_mut();
        let mut picked = Vec::new();
        while picked.len() < d.max {
            let Some(next) = moves.front() else { break };
            if next == "nothing" {
                moves.pop_front();
                return Vec::new();
            }
            let found = (0..d.choices.len())
                .find(|i| !picked.contains(i) && describe::choice(game, &d.choices[*i]).contains(next.as_str()));
            let Some(i) = found else { break };
            moves.pop_front();
            picked.push(i);
        }
        for i in 0..d.choices.len() {
            if picked.len() < d.min && !picked.contains(&i) {
                picked.push(i);
            }
        }
        picked
    }
}

struct Table<'a> {
    world: &'a World,
    game: Game,
    moves: Rc<RefCell<VecDeque<String>>>,
    asked: Rc<RefCell<Vec<Value>>>,
    online: bool,
}

impl<'a> Table<'a> {
    fn new(world: &'a World) -> Self {
        let forest = world.library.find("Forest").expect("Forest");
        let decks = ["me", "you"].map(|name| (name.to_owned(), vec![forest.clone(); 10])).to_vec();
        let game = Game::new(world.library.clone(), decks, 1, true);
        Self { world, game, moves: Rc::default(), asked: Rc::default(), online: false }
    }

    fn put(&mut self, p: PlayerId, zone: Zone, names: &[&str]) -> Vec<CardId> {
        let rules = |name: &&str| self.world.library.find(name).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let all: Vec<_> = names.iter().map(rules).collect();
        all.into_iter().map(|r| self.game.place(r, p, zone)).collect()
    }

    fn field(&mut self, p: PlayerId, names: &[&str]) -> Vec<CardId> {
        self.put(p, Zone::Battlefield, names)
    }

    fn hand(&mut self, names: &[&str]) -> Vec<CardId> {
        self.put(ME, Zone::Hand, names)
    }

    /// Plays my turn with these moves and returns what was asked.
    fn run(&mut self, moves: &[&str]) -> Vec<Value> {
        self.moves.borrow_mut().extend(moves.iter().map(|m| (*m).to_owned()));
        let mut agents: Vec<Box<dyn Agent>> = [true, false]
            .into_iter()
            .map(|mine| {
                let moves = if mine { Rc::clone(&self.moves) } else { Rc::default() };
                Box::new(Scripted { moves, asked: Rc::clone(&self.asked), online: self.online }) as Box<dyn Agent>
            })
            .collect();
        let until = self.game.turn + 1;
        self.game.resume(&mut agents, until).expect("plays");
        self.asked.borrow().clone()
    }
}

#[track_caller]
fn of<'a>(asked: &'a [Value], kind: &str) -> &'a Value {
    asked.iter().find(|a| a["asks"] == kind).unwrap_or_else(|| panic!("no {kind} in {asked:#?}"))
}

fn texts(ask: &Value) -> Vec<&str> {
    ask["choices"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect()
}

fn with_cards(test: impl FnOnce(&World)) {
    match support::world() {
        Some(world) => test(&world),
        None => eprintln!("no cards here"),
    }
}

#[test]
fn one_of_several_costs() {
    with_cards(|world| {
        let mut t = Table::new(world);
        t.field(ME, &["Mountain"; 4]);
        t.hand(&["Lightning Bolt", "Redirect Lightning"]);
        let asked = t.run(&["Cast Lightning Bolt", "you", "Cast Redirect Lightning"]);
        assert_eq!(texts(of(&asked, "OneCost")), ["Pay 5 life", "Pay {2}"]);

        let mut t = Table::new(world);
        t.field(ME, &["Forest"; 4]);
        t.hand(&["Thunderherd Migration", "Colossal Dreadmaw"]);
        let asked = t.run(&["Cast Thunderherd Migration"]);
        assert_eq!(texts(of(&asked, "OneCost")), ["Reveal a Dinosaur card", "Pay {1}"]);
    });
}

#[test]
fn a_cost_for_an_ability() {
    with_cards(|world| {
        let mut t = Table::new(world);
        t.field(ME, &["New Perspectives", "Island", "Island"]);
        t.hand(&["Shimmerscale Drake", "Forest", "Forest", "Forest", "Forest", "Forest", "Forest", "Forest"]);
        let asked = t.run(&["Shimmerscale Drake: "]);
        let ask = of(&asked, "AbilityCost");
        assert_eq!(texts(ask), ["Pay {2}, discard Shimmerscale Drake", "Discard Shimmerscale Drake"]);

        let mut t = Table::new(world);
        t.field(ME, &["Bruenor Battlehammer", "Bonesplitter", "Plains"]);
        let asked = t.run(&["Bonesplitter: "]);
        assert_eq!(texts(of(&asked, "AbilityCost")), ["Pay {1}", "Pay {0}"]);
    });
}

#[test]
fn kinds_of_counters() {
    with_cards(|world| {
        for (kind, said) in [(CounterKind::P1P1, "+1/+1"), (CounterKind::M1M1, "\u{2212}1/\u{2212}1")] {
            let mut t = Table::new(world);
            let bears = t.field(ME, &["Grizzly Bears", "Grizzly Bears", "Nesting Grounds", "Forest"])[0];
            t.game.card_mut(bears).counters = vec![(kind, 1), (CounterKind::named("CHARGE"), 1)];
            let asked = t.run(&["Move a counter", "Grizzly Bears", "Grizzly Bears"]);
            let ask = asked.iter().find(|a| a["wanted"] == "Counter").unwrap_or_else(|| panic!("{asked:#?}"));
            assert_eq!(texts(ask), [said, "Charge"]);
        }
    });
}

#[test]
fn where_a_countered_spell_goes() {
    with_cards(|world| {
        let mut t = Table::new(world);
        t.field(ME, &["Mountain", "Island", "Island", "Island"]);
        t.hand(&["Lightning Bolt", "Hinder"]);
        let asked = t.run(&["Cast Lightning Bolt", "you", "Cast Hinder", "Lightning Bolt"]);
        let ask = asked.iter().find(|a| a["wanted"] == "Type").unwrap_or_else(|| panic!("{asked:#?}"));
        assert_eq!(ask["question"], "Put it where? (Lightning Bolt)");
        assert_eq!(texts(ask), ["Bottom of library", "Top of library"]);
    });
}

#[test]
fn an_optional_cost_of_the_card_text() {
    with_cards(|world| {
        let mut t = Table::new(world);
        t.field(ME, &["Forest", "Mountain", "Mountain", "Mountain"]);
        t.hand(&["Undergrowth"]);
        let asked = t.run(&["Cast Undergrowth"]);
        let ask = of(&asked, "Extra");
        assert_eq!(ask["question"], "Also pay {2}{R}? (Undergrowth)");
        assert_eq!(ask["extra"], "Pay {2}{R}");

        let mut t = Table::new(world);
        t.field(ME, &["Swamp", "Grizzly Bears"]);
        t.hand(&["Requiting Hex"]);
        let asked = t.run(&["Cast Requiting Hex"]);
        let ask = of(&asked, "Extra");
        assert_eq!(ask["question"], "Also blight 1? (Requiting Hex)");
        assert_eq!(ask["extra"], "Blight 1");
    });
}

#[test]
fn how_many_of_an_announced_number() {
    with_cards(|world| {
        let mut t = Table::new(world);
        t.field(ME, &["Island", "Island", "Island", "Grizzly Bears"]);
        t.hand(&["March of Swirling Mist", "Counterspell"]);
        let asked = t.run(&["Cast March of Swirling Mist"]);
        let ask = of(&asked, "Times");
        assert_eq!(ask["question"], "How many blue cards to exile? (March of Swirling Mist)");

        let mut t = Table::new(world);
        t.field(ME, &["Forest"; 6]);
        t.hand(&["Taste of Paradise"]);
        let asked = t.run(&["Cast Taste of Paradise"]);
        assert_eq!(of(&asked, "Times")["question"], "How many times to pay {1}{G}? (Taste of Paradise)");
    });
}

#[test]
fn an_optional_ability_reads_as_a_sentence() {
    with_cards(|world| {
        let mut t = Table::new(world);
        t.field(ME, &["Plains", "Plains", "Plains", "Grizzly Bears", "Grizzly Bears", "Grizzly Bears"]);
        t.hand(&["Slaughter the Strong"]);
        let asked = t.run(&["Cast Slaughter the Strong", "nothing"]);
        assert_eq!(of(&asked, "May")["question"], "Stop choosing? (Slaughter the Strong)");
    });
}

#[test]
fn the_tax_on_an_attack() {
    with_cards(|world| {
        let mut t = Table::new(world);
        t.field(ME, &["Forest", "Forest", "Grizzly Bears"]);
        t.field(YOU, &["Ghostly Prison"]);
        let asked = t.run(&["Attack with Grizzly Bears"]);
        // the window draws the braces as a mana symbol
        assert_eq!(of(&asked, "PayAttack")["cost"], "{2}");
    });
}

#[test]
fn a_dungeon_and_a_planar_die() {
    with_cards(|world| {
        let mut t = Table::new(world);
        t.field(ME, &["Nadaar, Selfless Paladin"]);
        let asked = t.run(&["Attack with Nadaar"]);
        let ask = asked.iter().find(|a| a["wanted"] == "Name").unwrap_or_else(|| panic!("{asked:#?}"));
        assert_eq!(ask["question"], "Enter which dungeon? (Nadaar, Selfless Paladin)");
        assert_eq!(ask["verb"], "Enter");

        let mut t = Table::new(world);
        t.game.planechase = true;
        t.put(ME, Zone::PlanarDeck, &["Akoum", "Agyrem"]);
        t.put(YOU, Zone::PlanarDeck, &["Akoum"]);
        t.field(ME, &["Ichor Elixir"]);
        let asked = t.run(&["Planar Dice"]);
        let ask = asked.iter().find(|a| a["wanted"] == "Name").unwrap_or_else(|| panic!("{asked:#?}"));
        assert_eq!(ask["question"], "Ignore which planar die roll?");
        assert_eq!(ask["verb"], "Ignore");
    });
}

#[test]
fn a_room_shows_dungeons_and_planar_die_rolls() {
    with_cards(|world| {
        // both are public, unlike the names of cards, which a room hides
        let choices = |online| {
            let mut t = Table::new(world);
            t.online = online;
            t.field(ME, &["Nadaar, Selfless Paladin"]);
            let asked = t.run(&["Attack with Nadaar"]);
            let dungeons = asked.iter().find(|a| a["wanted"] == "Name").map(texts).unwrap_or_default().join("; ");

            let mut t = Table::new(world);
            t.online = online;
            t.game.planechase = true;
            t.put(ME, Zone::PlanarDeck, &["Akoum", "Agyrem"]);
            t.put(YOU, Zone::PlanarDeck, &["Akoum"]);
            t.field(ME, &["Ichor Elixir"]);
            let asked = t.run(&["Planar Dice"]);
            let rolls = asked.iter().find(|a| a["wanted"] == "Name").map(texts).unwrap_or_default().join("; ");
            (dungeons, rolls)
        };
        let (dungeons, rolls) = choices(true);
        assert_eq!(dungeons, "Dungeon of the Mad Mage; Lost Mine of Phandelver; Tomb of Annihilation");
        assert_eq!(rolls.split("; ").count(), 2, "{rolls}");
        assert_eq!((dungeons, rolls), choices(false));
    });
}

#[test]
fn choices_start_with_a_capital() {
    with_cards(|world| {
        let mut t = Table::new(world);
        t.field(ME, &["Plains", "Grizzly Bears"]);
        t.hand(&["Gods Willing"]);
        let asked = t.run(&["Cast Gods Willing", "Grizzly Bears"]);
        assert_eq!(texts(of(&asked, "Protection")), ["White", "Blue", "Black", "Red", "Green"]);

        let mut t = Table::new(world);
        t.field(ME, &["Swamp", "Swamp"]);
        t.hand(&["Gollum, Riddle Master"]);
        let asked = t.run(&["Cast Gollum"]);
        let ask = asked.iter().find(|a| a["wanted"] == "Either").unwrap_or_else(|| panic!("{asked:#?}"));
        assert_eq!(texts(ask), ["Odd", "Even"]);
    });
}

#[test]
fn conspire_says_what_is_tapped() {
    with_cards(|world| {
        let mut t = Table::new(world);
        t.field(ME, &["Mountain", "Mountain", "Mountain", "Mountain", "Raging Goblin", "Raging Goblin"]);
        t.hand(&["Burn Trail"]);
        let asked = t.run(&["Cast Burn Trail", "you"]);
        let cost = "tap 2 untapped creatures you control that share a color with it";
        assert_eq!(of(&asked, "Extra")["question"], format!("Also pay for Conspire: {cost}? (Burn Trail)"));
    });
}

#[test]
fn kicker_says_its_mana() {
    with_cards(|world| {
        let mut t = Table::new(world);
        t.field(ME, &["Plains", "Island"]);
        let bears = t.field(YOU, &["Grizzly Bears"])[0];
        t.game.card_mut(bears).tapped = true;
        t.hand(&["Runic Shot"]);
        let asked = t.run(&["Cast Runic Shot"]);
        let ask = of(&asked, "Extra");
        assert_eq!(ask["question"], "Also pay for Kicker {U}? (Runic Shot)");
        assert_eq!(ask["extra"], "Kicker {U}");
    });
}

#[test]
fn bargain_says_what_is_sacrificed() {
    with_cards(|world| {
        let mut t = Table::new(world);
        t.field(ME, &["Swamp", "Swamp", "Swamp", "Bonesplitter"]);
        t.hand(&["Rowan's Grim Search"]);
        let asked = t.run(&["Cast Rowan's Grim Search"]);
        let ask = of(&asked, "Extra");
        let question = "Also pay for Bargain: sacrifice an artifact, enchantment or token? (Rowan's Grim Search)";
        assert_eq!(ask["question"], question);
        assert_eq!(ask["extra"], "Bargain");
    });
}

#[test]
fn paying_to_stop_an_effect_says_how_much() {
    with_cards(|world| {
        // I counter my own spell, so that I am asked to pay
        let mut t = Table::new(world);
        t.field(ME, &["Mountain", "Island", "Island", "Forest", "Forest", "Forest"]);
        t.hand(&["Lightning Bolt", "Mana Leak"]);
        let asked = t.run(&["Cast Lightning Bolt", "you", "Cast Mana Leak", "Lightning Bolt"]);
        let ask = of(&asked, "PayUnless");
        let question = ask["question"].as_str().unwrap_or_default();
        assert!(question.starts_with("Pay {3} to prevent this? "), "{question}");
        assert_eq!(ask["cost"], "Pay {3}");
    });
}

#[test]
fn paying_to_make_an_effect_happen_does_not_say_prevent() {
    with_cards(|world| {
        // "that player may pay {2}. If the player does, they draw a card"
        let mut t = Table::new(world);
        t.field(ME, &["Unifying Theory", "Forest", "Forest", "Forest", "Forest"]);
        t.hand(&["Grizzly Bears"]);
        let asked = t.run(&["Cast Grizzly Bears"]);
        let ask = of(&asked, "PayUnless");
        let question = ask["question"].as_str().unwrap_or_default();
        assert!(question.starts_with("Pay {2} to do this? "), "{question}");
        assert_eq!(ask["cost"], "Pay {2}");
    });
}

#[test]
fn riot_is_a_choice_of_two_things() {
    with_cards(|world| {
        // the first line, the counter, is what yes does; the second is haste, so that it can attack at once
        for (answer, power, life) in [("Yes", 3, 20), ("No", 2, 18)] {
            let mut t = Table::new(world);
            t.field(ME, &["Mountain", "Forest"]);
            let goblin = t.hand(&["Zhur-Taa Goblin"])[0];
            let asked = t.run(&["Cast Zhur-Taa Goblin", answer, "Attack with Zhur-Taa Goblin"]);
            let ask = of(&asked, "PayUnless");
            assert_eq!(ask["question"], "Riot: which one?");
            assert_eq!(ask["wanted"], "Either");
            assert_eq!(texts(ask), ["+1/+1 counter", "Haste"]);
            assert_eq!(ask["cost"], Value::Null);
            assert_eq!((t.game.card(goblin).now.power, t.game.player(YOU).life), (power, life), "{answer}");
        }
    });
}

#[test]
fn paying_to_stop_an_effect_with_an_x() {
    with_cards(|world| {
        // an X that was paid for the spell is that much
        let mut t = Table::new(world);
        t.field(ME, &["Mountain", "Island", "Island", "Forest", "Forest", "Forest"]);
        t.hand(&["Lightning Bolt", "Broken Ambitions"]);
        let asked = t.run(&["Cast Lightning Bolt", "you", "Cast Broken Ambitions", "2", "Lightning Bolt"]);
        let ask = of(&asked, "PayUnless");
        assert_eq!(ask["cost"], "Pay {2}");
    });
}
