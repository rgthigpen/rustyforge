//! The mulligan rules. Java: `forge.game.mulligan` (`MulliganDefs.MulliganRule`).

use rf_cards::CoreType;

use crate::decide::{Agent, Choice, Decision, Question, SERUM_POWDER};
use crate::log::Kind;
use crate::rules::Zone;
use crate::state::{CardId, Game, Player, PlayerId, Unrevealed};
use crate::turn::Stop;

type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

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

/// Where a player is with their opening hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choosing {
    /// Whether to keep it.
    Hand,
    /// Which cards of the hand that is kept go to the bottom.
    Bottom,
    Done,
}

struct Opening {
    p: PlayerId,
    /// How many cards an opening hand has.
    size: usize,
    /// The mulligans taken.
    taken: usize,
    /// Whether a Serum Powder in this hand is still to be asked about.
    powder: bool,
    step: Choosing,
    /// What the others are told at the end: a mulligan, or this Serum Powder.
    told: Vec<Option<CardId>>,
}

impl Game {
    /// Java: `MulliganService.perform`, with the rule that `Game::mulligan` names. The players decide at the same time,
    /// one hand after the other, and what they decided is only told once everybody has kept a hand; in Java, as in the
    /// rules (CR 103.5), each decides in turn and the others hear it.
    pub(crate) fn deal_opening_hands(&mut self, io: Io<'_, '_>, shuffle: bool) -> Result<(), Stop> {
        // Java: `MulliganService.initializeMulligans`: the first mulligan costs no card
        let free = self.players.len() > 2 || self.variant == crate::commander::Variant::Brawl;
        let rule = self.mulligan;
        let mut hands: Vec<Opening> = Vec::new();
        for p in self.alive() {
            let size = usize::try_from(self.player(p).hand_size).unwrap_or(0);
            // Java: `HoustonMulligan.beforeFirstMulligan` draws the cards that it puts back
            let draw = if rule == Mulligan::Houston { size + HOUSTON_TUCK } else { size };
            self.deal_hand(io, p, draw, shuffle)?;
            hands.push(Opening { p, size, taken: 0, powder: true, step: Choosing::Hand, told: Vec::new() });
        }
        let seen = |q: &Player| Unrevealed { hand: q.hand.len(), library: q.library.len(), exile: q.exile.len() };
        self.opening = Some(self.players.iter().map(seen).collect());
        loop {
            let mut asked = Vec::new();
            for h in &mut hands {
                if h.step == Choosing::Hand && !self.can_mulligan(h) {
                    h.step = Choosing::Bottom;
                }
                asked.extend(self.opening_question(h, free));
            }
            if asked.is_empty() {
                break;
            }
            let answers = self.ask_together(io, &asked)?;
            for (d, answer) in asked.iter().zip(answers) {
                let Some(h) = hands.iter_mut().find(|h| h.p == d.player) else { continue };
                self.open_hand(io, h, d, &answer, free)?;
            }
        }
        self.opening = None;
        for h in hands {
            let (p, kept) = (h.p, self.player(h.p).hand.len());
            for told in h.told {
                self.note(Kind::Game, |s| match told {
                    None => s.player(p).verb("takes").t(" a mulligan"),
                    Some(powder) => s.player(p).verb("exiles").t(" ").their(p).t(" hand with ").real(powder),
                });
            }
            self.note(Kind::Game, |s| {
                s.player(p).verb("keeps").text(format!(" {kept} card{}", if kept == 1 { "" } else { "s" }))
            });
        }
        if rule == Mulligan::Vancouver {
            // Java: `VancouverMulligan.afterMulligan`, for every player once all have kept, the first player first
            let mut order = self.alive();
            let at = order.iter().position(|p| *p == self.active).unwrap_or(0);
            order.rotate_left(at);
            for p in order {
                if usize::try_from(self.player(p).hand_size).unwrap_or(0) > self.player(p).hand.len() {
                    self.scry_now(io, p, 1)?;
                }
            }
        }
        Ok(())
    }

    fn deal_hand(&mut self, io: Io<'_, '_>, p: PlayerId, draw: usize, shuffle: bool) -> Result<(), Stop> {
        if shuffle {
            let hand = self.player(p).hand.clone();
            self.move_cards(io, &hand, Zone::Library)?;
            self.shuffle(io, p);
        }
        let top: Vec<_> = self.player(p).library.iter().take(draw).copied().collect();
        self.move_cards(io, &top, Zone::Hand)?;
        Ok(())
    }

    /// Java: `canMulligan` of each rule.
    fn can_mulligan(&self, h: &Opening) -> bool {
        let hand = &self.player(h.p).hand;
        match self.mulligan {
            Mulligan::London => h.taken < h.size,
            Mulligan::Vancouver | Mulligan::Paris => !hand.is_empty(),
            Mulligan::Original => {
                let lands = hand.iter().filter(|id| self.card(**id).rules.is(CoreType::Land)).count();
                h.taken == 0 && (lands == 0 || lands == hand.len())
            }
            Mulligan::Houston => false,
        }
    }

    /// What this player is asked next about their opening hand.
    fn opening_question(&self, h: &Opening, free: bool) -> Option<Decision> {
        let of = |question, source, choices, n| Decision {
            player: h.p,
            question,
            source,
            choices,
            min: n,
            max: n,
            about: None,
        };
        match h.step {
            Choosing::Hand => {
                let yes_no = vec![Choice::Yes, Choice::No];
                Some(match self.serum_powder(h) {
                    Some(id) => of(Question::May(SERUM_POWDER.to_owned()), Some(id), yes_no, 1),
                    None => of(Question::Mulligan, None, yes_no, 1),
                })
            }
            // Java: `LondonMulligan.tuckCardsDuringMulligan`, `HoustonMulligan.keep`
            Choosing::Bottom => {
                let n = self.mulligan.bottom_if_kept(h.taken, free);
                let choices: Vec<_> = self.player(h.p).hand.iter().copied().map(Choice::Card).collect();
                let n = n.min(choices.len());
                (self.mulligan == Mulligan::London || n > 0).then(|| of(Question::Bottom, None, choices, n))
            }
            Choosing::Done => None,
        }
    }

    /// "Any time you could mulligan and Serum Powder is in your hand, you may exile all the cards from your hand, then
    /// draw that many cards." Java: `InputConfirmMulligan`, which knows the card by its name as well.
    fn serum_powder(&self, h: &Opening) -> Option<CardId> {
        let hand = &self.player(h.p).hand;
        hand.iter().copied().find(|id| h.powder && *self.card(*id).whole.name == *"Serum Powder")
    }

    /// Does what this player decided about their opening hand.
    fn open_hand(
        &mut self,
        io: Io<'_, '_>,
        h: &mut Opening,
        d: &Decision,
        answer: &[usize],
        free: bool,
    ) -> Result<(), Stop> {
        let (p, yes) = (h.p, answer == [0]);
        match (&d.question, d.source) {
            (Question::Bottom, _) => {
                for i in answer {
                    let Choice::Card(id) = d.choices[*i] else { continue };
                    let how = crate::events::Arrival { position: -1, ..Default::default() };
                    self.move_cards_with(io, &[id], Zone::Library, &how)?;
                }
                h.step = Choosing::Done;
            }
            (Question::May(_), Some(powder)) if yes => {
                h.told.push(Some(powder));
                let hand = self.player(p).hand.clone();
                self.move_cards(io, &hand, Zone::Exile)?;
                self.deal_hand(io, p, hand.len(), false)?;
            }
            (Question::May(_), _) => h.powder = false,
            _ if yes => {
                h.taken += 1;
                h.powder = true;
                h.told.push(None);
                // Java: `handSizeAfterNextMulligan`
                let draw = match self.mulligan {
                    Mulligan::Vancouver | Mulligan::Paris => (h.size + usize::from(free)).saturating_sub(h.taken),
                    _ => h.size,
                };
                self.deal_hand(io, p, draw, true)?;
            }
            _ => h.step = Choosing::Bottom,
        }
        Ok(())
    }
}
