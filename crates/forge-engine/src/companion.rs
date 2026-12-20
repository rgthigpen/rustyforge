//! Companions (CR 702.139): a card from outside the game that a player may start with if the deck allows it.
//!
//! Java: `Player.assignCompanion` and `Player.createCompanionEffect`.

use std::collections::HashSet;
use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::keyword::KeywordLine;

use crate::decide::{Choice, Question, Wanted};
use crate::effects::Io;
use crate::log::Kind;
use crate::lower::{Lower, Lowered};
use crate::rules::{CardRules, Face, Filter, Zone};
use crate::state::{CardId, Game, PlayerId};
use crate::turn::Stop;

/// What the deck of a player with this companion has to be like.
#[derive(Clone, Debug, PartialEq)]
pub enum Companion {
    /// Every card in it is one of these.
    Only(Filter),
    /// Its cards other than lands have different names.
    UniqueNames,
    /// No card has the same mana symbol twice in its mana cost.
    UniqueSymbols,
    /// It has twenty cards more than it needs.
    Larger,
    /// Its cards other than lands share a card type.
    SharedType,
}

/// `Companion:Card.cmcM20:text` or `Companion:Special:UniqueNames:text`
pub(crate) fn lower(l: Lower<'_>, k: &KeywordLine) -> Lowered<Companion> {
    let mut fields = k.details.split(':');
    let first = fields.next().unwrap_or_default();
    if first != "Special" {
        return Ok(Companion::Only(l.filter(first)?));
    }
    Ok(match fields.next().unwrap_or_default() {
        "UniqueNames" => Companion::UniqueNames,
        "UniqueManaSymbols" => Companion::UniqueSymbols,
        "DeckSizePlus20" => Companion::Larger,
        "SharesCardType" => Companion::SharedType,
        other => return Err(format!("keyword Companion {other}")),
    })
}

/// Java: `Player.allCardsUniqueManaSymbols`.
fn has_unique_symbols(card: &Arc<CardRules>) -> bool {
    let halves: Vec<_> = [Face::LeftSplit, Face::RightSplit].into_iter().filter_map(|f| card.face(f)).collect();
    let faces: Vec<&CardRules> =
        if halves.is_empty() { vec![card] } else { halves.into_iter().map(|f| &**f).collect() };
    let (mut symbols, mut generic) = (Vec::new(), Vec::new());
    for mana in faces.into_iter().filter_map(|f| f.mana_cost.as_ref()) {
        for s in &mana.symbols {
            if symbols.contains(s) {
                return false;
            }
            symbols.push(*s);
        }
        // two halves that cost the same generic mana count as the same symbol twice
        if mana.generic > 0 || mana.mana_value() == 0 {
            if generic.contains(&mana.generic) {
                return false;
            }
            generic.push(mana.generic);
        }
    }
    true
}

impl Companion {
    /// Whether a deck with a hundred different cards can have this one. `companion` and `card` are in this game. A deck
    /// whose cards have to share a type is one of creatures, and one that has to be larger never fits.
    pub fn allows(&self, g: &Game, companion: CardId, card: CardId) -> bool {
        let rules = &g.card(card).whole;
        match self {
            Self::Only(f) => g.matches(f, &g.snap(card), &g.ctx(companion)),
            Self::UniqueNames => true,
            Self::UniqueSymbols => has_unique_symbols(rules),
            Self::Larger => false,
            Self::SharedType => rules.is(CoreType::Land) || rules.is(CoreType::Creature),
        }
    }
}

impl Game {
    /// The cards of a player outside the game that the deck allows as a companion. The library still has the whole
    /// deck.
    pub fn possible_companions(&self, p: PlayerId) -> Vec<CardId> {
        let deck = &self.player(p).library;
        let rules = |id: &CardId| &self.card(*id).whole;
        let spells = || deck.iter().map(rules).filter(|r| !r.is(CoreType::Land));
        let allows = |id: &CardId| {
            rules(id).companion.iter().any(|c| match c {
                Companion::Only(f) => {
                    let ctx = self.ctx(*id);
                    deck.iter().all(|c| self.matches(f, &self.snap(*c), &ctx))
                }
                Companion::UniqueNames => {
                    let mut names = HashSet::new();
                    spells().all(|r| names.insert(r.name.as_str()))
                }
                Companion::UniqueSymbols => deck.iter().all(|c| has_unique_symbols(rules(c))),
                // Java: `DeckFormat.getMainRange`, without the commanders
                Companion::Larger => deck.len() >= 20 + if self.player(p).commanders.is_empty() { 60 } else { 99 },
                Companion::SharedType => CoreType::ALL.iter().any(|t| spells().all(|r| r.is(*t))),
            })
        };
        self.player(p).sideboard.iter().copied().filter(allows).collect()
    }

    /// Before the game: whoever has cards that can be a companion may start with one.
    pub(crate) fn choose_companions(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        for p in self.alive() {
            let open = self.possible_companions(p);
            if open.is_empty() {
                continue;
            }
            let choices = open.into_iter().map(Choice::Card).collect();
            let chosen = self.ask_cards(io, p, Question::Choose(Wanted::Objects), None, choices, 0, 1)?;
            chosen.into_iter().for_each(|id| self.make_companion(id));
        }
        Ok(())
    }

    /// Puts a card from outside the game into the command zone, where its owner can take it from for {3}.
    pub fn make_companion(&mut self, id: CardId) {
        let owner = self.card(id).owner;
        self.player_mut(owner).sideboard.retain(|c| *c != id);
        self.player_mut(owner).command.push(id);
        let card = self.card_mut(id);
        (card.zone, card.companion) = (Zone::Command, true);
        self.note(Kind::Game, |s| s.player(owner).verb("starts").t(" with ").real(id).t(" as a companion"));
    }
}
