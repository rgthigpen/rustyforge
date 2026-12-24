//! A player made of code: answers every question with a random allowed answer, made only from the messages it gets.
//! It proves that the messages are enough to play. It likes to play cards and to attack, so that games end.

use std::collections::HashMap;

use serde_json::Value;

use crate::seat::Reply;

pub struct Brain {
    state: u64,
    /// Actions taken at priority in each turn: a limit, so that nothing repeats for ever.
    acted: HashMap<u64, u32>,
    /// The last question that was about attacks or blocks, and how often it came again after a refusal.
    again: (String, u32),
    /// Every question it was asked.
    pub asked: u64,
    /// Takes back what it tries now and then ("Not yet"), and gives up paying by hand. Off, it never does.
    pub cancels: bool,
}

/// Most actions at priority in one turn.
const MOST_ACTIONS: u32 = 14;

impl Brain {
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            acted: HashMap::new(),
            again: (String::new(), 0),
            asked: 0,
            cancels: false,
        }
    }

    fn next(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() >> 11) as usize % n }
    }

    /// With chance `p` in a hundred.
    fn chance(&mut self, p: usize) -> bool {
        self.below(100) < p
    }

    fn distinct(&mut self, n: usize, k: usize) -> Vec<usize> {
        let mut all: Vec<usize> = (0..n).collect();
        for i in (1..all.len()).rev() {
            let j = self.below(i + 1);
            all.swap(i, j);
        }
        all.truncate(k);
        all
    }

    /// The answer to a question, from the question alone.
    pub fn answer(&mut self, ask: &Value) -> Reply {
        let reply = self.choose(ask);
        // a choice is answered by its own number (`i`), which is not its place in the list when a list is cut short
        match reply {
            Reply::Pick(v) => {
                let list = ask["choices"].as_array();
                Reply::Pick(
                    v.into_iter()
                        .map(|p| list.and_then(|l| l.get(p)).and_then(|c| c["i"].as_u64()).map_or(p, |i| i as usize))
                        .collect(),
                )
            }
            other => other,
        }
    }

    fn choose(&mut self, ask: &Value) -> Reply {
        self.asked += 1;
        let kind = ask["asks"].as_str().unwrap_or("");
        let choices = ask["choices"].as_array().cloned().unwrap_or_default();
        let (min, max) = (ask["min"].as_u64().unwrap_or(0) as usize, ask["max"].as_u64().unwrap_or(0) as usize);
        let turn = ask["board"]["turn"].as_u64().unwrap_or(0);
        if ask["trying"]["confirm"].as_bool() == Some(true) {
            return if self.cancels && self.chance(8) { Reply::Cancel } else { Reply::Confirm };
        }
        let refused = !ask["refusal"].is_null() || !ask["refused"].is_null();
        let tries = if refused && self.again.0 == kind { self.again.1 + 1 } else { 0 };
        self.again = (kind.to_owned(), tries);
        if ask["priority"].as_bool() == Some(true) {
            return self.priority(&choices, turn);
        }
        // paying by hand: a source of mana most of the time, Auto now and then, and rarely giving up
        if kind == "PayMana" {
            let at = |t: &str| choices.iter().position(|c| c["text"] == t);
            let sources: Vec<usize> = (0..choices.len()).filter(|i| choices[*i]["kind"] == "mana").collect();
            return Reply::Pick(vec![match (at("Auto"), at("Cancel")) {
                (_, Some(cancel)) if self.cancels && self.chance(3) => cancel,
                // two life for a Phyrexian symbol, now and then
                _ if at("Life").is_some() && self.chance(25) => at("Life").unwrap_or(0),
                (Some(auto), _) if sources.is_empty() || self.chance(30) => auto,
                _ if !sources.is_empty() => sources[self.below(sources.len())],
                _ => 0,
            }]);
        }
        match kind {
            "Attack" => return self.attack(&choices, tries),
            "Block" if ask["blocks"].is_array() => return self.block(ask, tries),
            "Mulligan" => {
                let keep = choices
                    .iter()
                    .position(|c| c["text"].as_str().is_some_and(|t| t == "No" || t.to_lowercase().contains("keep")));
                if let Some(i) = keep {
                    return Reply::Pick(vec![i]);
                }
            }
            _ => {}
        }
        let n = choices.len();
        let most = max.min(n);
        if most == 0 {
            return Reply::Pick(Vec::new());
        }
        let k = if min >= most {
            most
        } else if kind == "X" || kind == "Times" {
            min
        } else {
            min + self.below(most - min + 1)
        };
        Reply::Pick(self.distinct(n, k))
    }

    fn priority(&mut self, choices: &[Value], turn: u64) -> Reply {
        let pass = choices.iter().position(|c| c["kind"].as_str() == Some("pass")).unwrap_or(0);
        let done = *self.acted.get(&turn).unwrap_or(&0);
        let of = |kinds: &[&str]| -> Vec<usize> {
            choices
                .iter()
                .enumerate()
                .filter(|(_, c)| c["kind"].as_str().is_some_and(|k| kinds.contains(&k)))
                .map(|(i, _)| i)
                .collect()
        };
        if done < MOST_ACTIONS {
            let lands = of(&["play"]);
            let spells = of(&["cast"]);
            let others = of(&["activate", "special"]);
            let pick = if !lands.is_empty() && self.chance(90) {
                Some(lands[self.below(lands.len())])
            } else if !spells.is_empty() && self.chance(80) {
                Some(spells[self.below(spells.len())])
            } else if !others.is_empty() && self.chance(35) {
                Some(others[self.below(others.len())])
            } else {
                None
            };
            if let Some(i) = pick {
                *self.acted.entry(turn).or_default() += 1;
                return Reply::Pick(vec![i]);
            }
        }
        Reply::Pick(vec![pass])
    }

    /// Attacks with most creatures, one way each. After a refusal: with all of them, then with none, then with any.
    fn attack(&mut self, choices: &[Value], tries: u32) -> Reply {
        let mut by_card: Vec<(Value, Vec<usize>)> = Vec::new();
        for (i, c) in choices.iter().enumerate() {
            let card = c["card"].clone();
            match by_card.iter_mut().find(|(k, _)| *k == card) {
                Some((_, v)) => v.push(i),
                None => by_card.push((card, vec![i])),
            }
        }
        let mut out = Vec::new();
        for (_, options) in &by_card {
            let go = match tries {
                0 => self.chance(75),
                1 => true,
                2 => false,
                _ => self.chance(50),
            };
            if go {
                out.push(options[self.below(options.len())]);
            }
        }
        Reply::Pick(out)
    }

    /// Blocks at random. After a refusal: with none, then with everything that can on one attacker after the other,
    /// which is what a creature that has to be blocked by all wants.
    fn block(&mut self, ask: &Value, tries: u32) -> Reply {
        let number = |v: &Value| v.as_u64().unwrap_or(0) as u32;
        let options: Vec<(u32, Vec<u32>)> = ask["blocks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|o| (number(&o["blocker"]), o["attackers"].as_array().into_iter().flatten().map(number).collect()))
            .collect();
        let mut all: Vec<u32> = options.iter().flat_map(|(_, a)| a.iter().copied()).collect();
        all.sort_unstable();
        all.dedup();
        let one = if tries < 2 || all.is_empty() { None } else { Some(all[(tries as usize - 2) % all.len()]) };
        let mut pairs = Vec::new();
        for (blocker, attackers) in options {
            if let Some(a) = one.filter(|a| attackers.contains(a)) {
                pairs.push((blocker, a));
            } else if tries != 1 && !attackers.is_empty() && self.chance(50) {
                pairs.push((blocker, attackers[self.below(attackers.len())]));
            }
        }
        Reply::Blocks(pairs)
    }
}
