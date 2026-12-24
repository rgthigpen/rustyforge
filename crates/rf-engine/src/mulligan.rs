//! The mulligan rules. Java: `forge.game.mulligan` (`MulliganDefs.MulliganRule`).

/// Which rule the opening hands are redrawn by. Chosen once for the game, the same for every player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mulligan {
    /// Draw seven, put one card per mulligan on the bottom.
    #[default]
    London,
    /// Draw one card fewer each time, and scry 1 after a mulligan.
    Vancouver,
    /// Draw one card fewer each time.
    Paris,
    /// Once, and only for a hand of no land or nothing but lands: draw seven new cards.
    Original,
    /// Draw ten, put three on the bottom. No mulligan.
    Houston,
}

impl Mulligan {
    pub const ALL: [Mulligan; 5] =
        [Mulligan::London, Mulligan::Vancouver, Mulligan::Paris, Mulligan::Original, Mulligan::Houston];

    /// The name that a setting saves, in lower case. `None` for any other name.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name.to_lowercase())
    }

    pub fn name(self) -> &'static str {
        match self {
            Mulligan::London => "london",
            Mulligan::Vancouver => "vancouver",
            Mulligan::Paris => "paris",
            Mulligan::Original => "original",
            Mulligan::Houston => "houston",
        }
    }

    /// How many cards of the hand that is kept still go to the bottom, when the player is asked whether to keep it.
    /// Java: `cardsToBottomIfKept`; London puts them back after the question here, so it counts them as well.
    pub fn bottom_if_kept(self, taken: usize, free: bool) -> usize {
        match self {
            Mulligan::London => taken.saturating_sub(usize::from(free)),
            Mulligan::Houston => HOUSTON_TUCK,
            _ => 0,
        }
    }
}

/// Java: `HoustonMulligan.TUCK_COUNT`.
pub const HOUSTON_TUCK: usize = 3;
