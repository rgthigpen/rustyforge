//! Questions the engine asks players.
//!
//! Every choice in the game is a pick from a list, answered with indices into it. That keeps
//! players, automatic players, recordings and replays all the same shape.

use crate::state::{CardId, Game, PlayerId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// What to do with priority.
    Priority,
    Mulligan,
    /// Cards to put on the bottom after a mulligan.
    Bottom,
    Mode,
    X,
    Kick,
    /// Choose targets. `harmful` says whether the effect is bad for what it targets.
    Target {
        what: String,
        harmful: bool,
    },
    /// How much of a divided effect this target gets.
    Share(String),
    Attack,
    /// Which attacker this creature blocks.
    Block(CardId),
    /// The order in which this attacker's blockers are dealt damage.
    OrderBlockers(CardId),
    OrderTriggers,
    /// Whether to use a "may" ability.
    May(String),
    PayUnless(String),
    Discard,
    Sacrifice,
    Find(String),
    /// Cards to put on the bottom of the library; the rest stay on top in order.
    ScryBottom,
    /// The order of the cards kept on top, the first on top.
    ScryTop,
    ManaColor,
    /// Which of several legendary permanents with one name to keep.
    KeepLegend,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Pass,
    PlayLand(CardId),
    Cast(CardId),
    Activate(CardId, usize),
    Card(CardId),
    Player(PlayerId),
    Attack(CardId, PlayerId),
    Number(i32),
    Text(String),
    Yes,
    No,
}

#[derive(Clone, Debug)]
pub struct Decision {
    pub player: PlayerId,
    pub question: Question,
    /// The card that asks, if any.
    pub source: Option<CardId>,
    pub choices: Vec<Choice>,
    /// How many different choices to pick.
    pub min: usize,
    pub max: usize,
}

impl Decision {
    /// Whether `answer` picks an allowed number of different choices.
    pub fn allows(&self, answer: &[usize]) -> bool {
        (self.min..=self.max).contains(&answer.len())
            && answer.iter().enumerate().all(|(i, a)| *a < self.choices.len() && !answer[..i].contains(a))
    }

    /// The answer, if there is only one.
    pub(crate) fn forced(&self) -> Option<Vec<usize>> {
        if self.max == 0 || self.choices.is_empty() {
            return Some(Vec::new());
        }
        (self.choices.len() == 1 && self.min == 1).then(|| vec![0])
    }
}

/// Makes a player's decisions. Agents see the whole game; not peeking is up to them.
pub trait Agent {
    /// Returns indices into `decision.choices`. An answer that is not allowed ends the game
    /// with an error, so people should be asked again before this returns.
    fn decide(&mut self, game: &Game, decision: &Decision) -> Vec<usize>;
}
