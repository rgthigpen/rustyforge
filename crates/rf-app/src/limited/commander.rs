//! Commander draft: a draft of a set that says `DraftType=Commander` (Commander Legends, Battle for Baldur's Gate,
//! Commander Masters, Mystery Booster Commander Edition), where each drafter picks the commander or two that lead a
//! deck of 59 to 99 cards, picks two cards from each pack, and plays a game of four. This is the engine's part, without
//! screens: what makes a draft one, who may lead a deck, whether a deck is fit, how the computers draft and build, and
//! a game of four decks. Java: `DraftOptions`, `DeckFormat.CommanderDraft` (`isCommanderDraft`,
//! `hasImpliedPartnership`, `getFreeCommanders`), `CommanderDraftUtil`, `CommanderLimitedPlayerAI`,
//! `CommanderDraftDeckBuilder`, `CommanderDeckColors`, `LimitedMatch`.
//!
//! Where Forge's code is plainly wrong, this does what it meant (docs/AI_BUGS.md).

use std::sync::atomic::{AtomicBool, Ordering};

use rf_cards::mana::Colors;
use rf_engine::rng::JavaRandom;
use rf_engine::{Agent, Outcome};
use serde::{Deserialize, Serialize};

use super::Limited;
use super::build::{Built, Plan};
use super::data::Pc;
use super::packs::Card;
use super::rank::Rankings;
use crate::cards::Card as Rules;
use crate::decks::{Deck, Line};
use crate::formats::{DeckRules, Kind};
use crate::world::World;

/// What a Commander draft set says of itself. Java: `DraftOptions`, the part that Commander draft reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CommanderOptions {
    /// `DraftFreeCommander`: a commander that every drafter may use without drafting it.
    pub free_commander: Option<String>,
    /// `DraftImpliedPartnership=SingleIdentity` (Commander Masters): every commander of one colour at most, or with
    /// Partner, may lead a deck with another. Mystery Booster Commander Edition says `MissingIdentity`, which Forge
    /// does not use for anything.
    pub implied_partnership: bool,
    /// `MaxMatchPlayers`: how many play a game after the draft.
    pub match_players: usize,
}

/// The commander or two that a drafter has chosen so far (a computer's, while it drafts). Java: the fields of
/// `CommanderLimitedPlayerAI`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lead {
    pub commander: Option<Card>,
    pub partner: Option<Card>,
}

/// One card that may lead a deck, and the cards that may lead it with this one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Leader {
    pub card: Card,
    /// A free commander, not one that was drafted.
    pub free: bool,
    pub partners: Vec<Partner>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Partner {
    pub card: Card,
    pub free: bool,
    /// `partner`, `partner with`, `friends`, `background`, `doctor` or `implied`. See `Rules::partnership`.
    pub how: &'static str,
}

/// Who may lead a deck from a pool: every card that may, with those it may lead with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Choices {
    pub implied_partnership: bool,
    pub leaders: Vec<Leader>,
}

impl Choices {
    /// Every pair that may lead together, once each (the one earlier in `leaders` first).
    pub fn pairs(&self) -> Vec<(&Card, &Card, &'static str)> {
        let mut out = Vec::new();
        for (i, a) in self.leaders.iter().enumerate() {
            for p in &a.partners {
                if self.leaders.iter().position(|l| l.card.name == p.card.name).is_some_and(|j| j > i) {
                    out.push((&a.card, &p.card, p.how));
                }
            }
        }
        out
    }
}

impl Lead {
    /// The cards that lead, the commander first.
    pub fn cards(&self) -> Vec<Card> {
        self.commander.iter().chain(&self.partner).cloned().collect()
    }

    /// A lead of up to two cards, the first the commander.
    pub fn of(cards: &[Card]) -> Self {
        Self { commander: cards.first().cloned(), partner: cards.get(1).cloned() }
    }

    pub fn is_empty(&self) -> bool {
        self.commander.is_none()
    }
}

impl Limited {
    /// Whether an edition is a Commander draft, and what it says. Java: `CardEdition.getDraftType` and
    /// `getDraftOptions`.
    pub fn commander_options(&self, set: &str) -> Option<CommanderOptions> {
        let e = &self.data.editions[self.data.find_edition(set)?];
        e.meta("DraftType").is_some_and(|t| t.eq_ignore_ascii_case("Commander")).then(|| CommanderOptions {
            free_commander: e.meta("DraftFreeCommander").filter(|n| !n.is_empty()).map(str::to_owned),
            implied_partnership: e.meta("DraftImpliedPartnership") == Some("SingleIdentity"),
            match_players: e.meta("MaxMatchPlayers").and_then(|v| v.parse().ok()).unwrap_or(2),
        })
    }

    /// `DeckFormat.getCommanderDraftOptions`: each card that is not a basic land, with the rules of the set it is of, or
    /// nothing for a card of another set.
    fn draft_options_of(&self, cards: &[Card]) -> Vec<Option<CommanderOptions>> {
        cards
            .iter()
            .filter(|c| !self.rule(c).is_some_and(|r| r.basic))
            .map(|c| self.commander_options(&c.set))
            .collect()
    }

    /// `DeckFormat.isCommanderDraft`: only if every card that is not a basic land is of a Commander draft set, since
    /// cubes and drafts of every card mix in printings from them.
    pub fn is_commander_draft(&self, cards: &[Card]) -> bool {
        let options = self.draft_options_of(cards);
        options.iter().any(Option::is_some) && options.iter().all(Option::is_some)
    }

    /// `DeckFormat.hasImpliedPartnership`.
    pub fn has_implied_partnership(&self, cards: &[Card]) -> bool {
        self.draft_options_of(cards).iter().flatten().any(|o| o.implied_partnership)
    }

    /// `DeckFormat.getFreeCommanders`: the names, as the sets give them.
    pub fn free_commanders(&self, cards: &[Card]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for name in self.draft_options_of(cards).into_iter().flatten().filter_map(|o| o.free_commander) {
            if !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }

    /// The free commanders as cards, from the set that gives each. One that the engine cannot play is left out when
    /// `only_playable`.
    pub fn free_commander_cards(&self, cards: &[Card], only_playable: bool) -> Vec<Card> {
        let mut seen: Vec<String> = Vec::new();
        let mut out = Vec::new();
        for c in cards.iter().filter(|c| !self.rule(c).is_some_and(|r| r.basic)) {
            let Some(name) = self.commander_options(&c.set).and_then(|o| o.free_commander) else { continue };
            if seen.contains(&name) {
                continue;
            }
            seen.push(name.clone());
            if only_playable && !self.world.can_play(&name) {
                continue;
            }
            let rec = self.data.request(&name, &c.set, None).or_else(|| self.data.newest(&name));
            if let Some(rec) = rec {
                out.push(self.card_of(Pc { rec, foil: false }));
            }
        }
        out
    }

    fn rules_of(&self, c: &Card) -> Option<&std::sync::Arc<Rules>> {
        self.world.cards.get(&c.name)
    }

    pub(crate) fn identity(&self, c: &Card) -> Colors {
        self.rules_of(c).map_or(Colors::NONE, |r| r.identity)
    }

    /// `CommanderDraftUtil.getCommanderColorIdentity`.
    pub fn commander_identity(&self, commanders: &[Card]) -> Colors {
        Colors(commanders.iter().fold(0, |m, c| m | self.identity(c).0))
    }

    /// A person's click on the crown of a card: if the card leads, it stops; else if exactly one card leads and the two
    /// may lead together, it becomes the partner; otherwise it becomes the only commander. A card that may not lead
    /// changes nothing. The app's own (Forge's draft screen picks a commander by another way).
    pub fn toggle_lead(&self, pool: &[Card], lead: &Lead, card: &Card) -> Lead {
        let leads = |l: &Lead, name: &str| l.cards().iter().any(|c| c.name == name);
        if leads(lead, &card.name) {
            let rest: Vec<Card> = lead.cards().into_iter().filter(|c| c.name != card.name).collect();
            return Lead::of(&rest);
        }
        let choices = self.commander_choices(pool);
        let Some(me) = choices.leaders.iter().find(|l| l.card.name == card.name) else { return lead.clone() };
        let card = me.card.clone();
        if let (Some(first), None) = (&lead.commander, &lead.partner)
            && let Some(by) = choices.leaders.iter().find(|l| l.card.name == first.name)
            && by.partners.iter().any(|p| p.card.name == card.name)
        {
            return Lead { commander: Some(first.clone()), partner: Some(card) };
        }
        Lead { commander: Some(card), partner: None }
    }

    /// Which cards the colours of the commanders do not hold, by name: those of `deck` as the deck rules judge them one
    /// after the other (a colourless commander allows one kind of basic land, and one that adds a colour lets the first
    /// cards that need it have it), and then those of `rest` (the pool or a pack), which have what is left. Java:
    /// `DeckFormat.getCommanderConformanceProblem`.
    pub fn outside_colors(&self, commanders: &[Card], deck: &[Card], rest: &[Card]) -> Vec<String> {
        let rules: Vec<&std::sync::Arc<Rules>> = commanders.iter().filter_map(|c| self.rules_of(c)).collect();
        let mut identity = rules.iter().fold(Colors::NONE, |m, c| m.union(c.identity));
        let mut wild: usize = rules.iter().map(|c| usize::from(c.adds_wild_color())).sum();
        let mut basics: Vec<&str> = Vec::new();
        let mut out: Vec<String> = Vec::new();
        for c in deck {
            let Some(r) = self.rules_of(c) else { continue };
            if identity == Colors::NONE && r.basic_land() {
                if !basics.contains(&c.name.as_str()) {
                    basics.push(&c.name);
                }
                if basics.len() < 2 {
                    continue;
                }
            }
            let missing = Colors(r.identity.0 & !identity.0).count() as usize;
            if missing == 0 {
                continue;
            }
            if missing <= wild {
                wild -= missing;
                identity = identity.union(r.identity);
            } else {
                out.push(c.name.clone());
            }
        }
        for c in rest {
            let Some(r) = self.rules_of(c) else { continue };
            if Colors(r.identity.0 & !identity.0).count() as usize > wild {
                out.push(c.name.clone());
            }
        }
        out
    }

    /// Whether nothing more can be added to a lead: two cards, or one that has no partner in the pool.
    pub fn lead_is_whole(&self, pool: &[Card], lead: &Lead) -> bool {
        match (&lead.commander, &lead.partner) {
            (Some(_), Some(_)) => true,
            (Some(first), None) => self
                .commander_choices(pool)
                .leaders
                .iter()
                .find(|l| l.card.name == first.name)
                .is_none_or(|l| l.partners.is_empty()),
            _ => false,
        }
    }

    /// Who may lead a deck, for a pool: the commanders in it and the free ones, and with whom each may, as the deck
    /// rules of a Commander draft have it (`DeckFormat.CommanderDraft`: `isLegalCommander`, `canPartner`). Cards are
    /// by name, and a card may lead with another copy of itself only if the pool has two.
    pub fn commander_choices(&self, pool: &[Card]) -> Choices {
        let implied = self.has_implied_partnership(pool);
        // each name once, with how many copies, in the order of the pool, then the free ones that the pool lacks
        let mut cards: Vec<(Card, usize, bool)> = Vec::new();
        for c in pool.iter().filter(|c| !self.rule(c).is_some_and(|r| r.basic)) {
            if !self.rules_of(c).is_some_and(|r| r.can_be_commander()) {
                continue;
            }
            match cards.iter_mut().find(|(o, _, _)| o.name == c.name) {
                Some((_, n, _)) => *n += 1,
                None => cards.push((c.clone(), 1, false)),
            }
        }
        for free in self.free_commander_cards(pool, false) {
            if !cards.iter().any(|(o, _, _)| o.name == free.name) && self.rules_of(&free).is_some() {
                cards.push((free, 1, true));
            }
        }
        let leaders = cards
            .iter()
            .map(|(a, _, free)| {
                let ra = self.rules_of(a);
                let partners = cards
                    .iter()
                    .filter(|(b, copies, _)| a.name != b.name || *copies > 1)
                    .filter_map(|(b, _, bfree)| {
                        let how = ra?.partnership(self.rules_of(b)?, implied)?;
                        Some(Partner { card: b.clone(), free: *bfree, how })
                    })
                    .collect();
                Leader { card: a.clone(), free: *free, partners }
            })
            .collect();
        Choices { implied_partnership: implied, leaders }
    }

    /// What is wrong with a deck of a Commander draft, in a few words (`DeckFormat.CommanderDraft`'s own); `None` if
    /// nothing. `pool` is all that the drafter has, `commanders` the one or two chosen (they may be a free commander
    /// that is not in it), `main` the deck without them. Lands that the deck adds are basic lands.
    pub fn commander_problem(&self, pool: &[Card], commanders: &[Card], main: &[Card]) -> Option<String> {
        // what the deck may be made of: the pool, and the free commanders
        let mut left: Vec<&Card> = pool.iter().collect();
        let free = self.free_commander_cards(pool, false);
        for c in commanders {
            match left.iter().position(|p| p.name == c.name) {
                Some(i) => {
                    left.remove(i);
                }
                None if free.iter().any(|f| f.name == c.name) => {}
                None => return Some(format!("{} was not drafted", c.name)),
            }
        }
        let isolated = left.iter().map(|c| (*c).clone()).collect::<Vec<_>>();
        for c in main.iter().filter(|c| !self.rule(c).is_some_and(|r| r.basic)) {
            match left.iter().position(|p| p.name == c.name) {
                Some(i) => {
                    left.remove(i);
                }
                None => return Some(format!("{} was not drafted", c.name)),
            }
        }
        // `DeckFormat.canPartner` looks at what the deck holds apart from its commanders
        let implied = self.has_implied_partnership(&isolated);
        let lines = |cards: &[Card]| -> Vec<Line> {
            let mut out: Vec<Line> = Vec::new();
            for c in cards {
                match out.iter_mut().find(|l| l.name == c.name) {
                    Some(l) => l.count += 1,
                    None => out.push(Line::new(1, &c.name)),
                }
            }
            out
        };
        let deck = Deck { main: lines(main), commander: lines(commanders), ..Deck::default() };
        DeckRules::commander_draft(implied).problem(&deck, &self.world.cards, &self.world.formats)
    }

    // ---- how the computers draft ---------------------------------------------------------------------------------

    fn raw(&self, c: &Card, custom: Option<&Rankings>) -> f64 {
        self.raw_score(c, custom)
    }

    /// `CommanderLimitedPlayerAI.chooseCard`: the first card is a commander if the pack has one, then a partner for it
    /// if the pack has one, and then what ranks best within the identity of the commanders. A pack without a commander
    /// before that gives the best card by rank, and the next one is looked at again.
    pub fn commander_pick(
        &self,
        pack: &[Card],
        picks: &[Card],
        lead: &mut Lead,
        custom: Option<&Rankings>,
    ) -> Option<Card> {
        if pack.is_empty() {
            return None;
        }
        let rules = |c: &Card| self.rules_of(c);
        let Some(commander) = lead.commander.clone() else {
            let mut candidates: Vec<&Card> =
                pack.iter().filter(|c| rules(c).is_some_and(|r| r.can_be_commander())).collect();
            if candidates.is_empty() {
                return self.rank_in_pack(pack, picks, Colors(31), true, custom).first().map(|c| (*c).clone());
            }
            // a Background is a partner, not a leader: those last, and the better first
            candidates.sort_by(|a, b| {
                let bg = |c: &Card| rules(c).is_some_and(|r| r.can_be_background());
                bg(a).cmp(&bg(b)).then(self.raw(b, custom).total_cmp(&self.raw(a, custom)))
            });
            lead.commander = Some(candidates[0].clone());
            return lead.commander.clone();
        };
        if lead.partner.is_none() {
            let mut candidates: Vec<&Card> = pack
                .iter()
                .filter(|c| rules(c).zip(rules(&commander)).is_some_and(|(r, cmd)| r.can_partner(cmd)))
                .collect();
            candidates.sort_by(|a, b| self.raw(b, custom).total_cmp(&self.raw(a, custom)));
            if let Some(partner) = candidates.first() {
                lead.partner = Some((*partner).clone());
                return lead.partner.clone();
            }
        }
        let colors = self.lead_colors(lead);
        self.rank_in_pack(pack, picks, colors, false, custom).first().map(|c| (*c).clone())
    }

    /// `CommanderDeckColors`: the colours of a drafter that has a commander are the identity of its commanders.
    pub fn lead_colors(&self, lead: &Lead) -> Colors {
        let cards: Vec<Card> = lead.commander.iter().chain(&lead.partner).cloned().collect();
        self.commander_identity(&cards)
    }

    // ---- how the computers build ---------------------------------------------------------------------------------

    /// `CommanderDraftDeckBuilder.scoreCommanderFit`: how many (and how good) the cards of the pool are that the
    /// identity of the candidate, with the other commander's, holds, and the quality of the candidate itself.
    fn fit(&self, candidate: &Card, primary: Option<&Card>, pool: &[Card], custom: Option<&Rankings>) -> i64 {
        let mut combined = self.identity(candidate).0;
        if let Some(p) = primary {
            combined |= self.identity(p).0;
        }
        let mut score = 0.0;
        for c in pool.iter().filter(|c| *c != candidate && Some(*c) != primary) {
            if self.identity(c).0 & !combined == 0 {
                score += self.raw(c, custom) / 2.0;
            }
        }
        score += self.raw(candidate, custom) * 2.0;
        (score * 10.0) as i64
    }

    /// The cards a computer may build a deck from, and the commanders it may take (also the free ones).
    fn leaders_of(&self, pool: &[Card], plan: &Plan<'_>) -> Vec<Card> {
        let mut out: Vec<Card> = pool
            .iter()
            .filter(|c| self.kept(c, plan) && self.rules_of(c).is_some_and(|r| r.can_be_commander()))
            .cloned()
            .collect();
        for free in self.free_commander_cards(pool, plan.only_playable) {
            if !out.iter().any(|c| c.name == free.name) {
                out.push(free);
            }
        }
        out
    }

    /// `CommanderDraftDeckBuilder.selectCommanders`: the candidate that the pool fits best, a Background only if there
    /// is nothing else (Forge's sort puts them first, against its own comment).
    fn select_commander(&self, pool: &[Card], plan: &Plan<'_>) -> Option<Card> {
        let kept: Vec<Card> = pool.iter().filter(|c| self.kept(c, plan)).cloned().collect();
        let bg = |c: &Card| self.rules_of(c).is_some_and(|r| r.can_be_background());
        self.leaders_of(pool, plan)
            .into_iter()
            .map(|c| {
                let score = self.fit(&c, None, &kept, plan.custom);
                (bg(&c), score, c)
            })
            // the first of the best, as a stable sort leaves it
            .reduce(
                |best, next| {
                    if (next.0, std::cmp::Reverse(next.1)) < (best.0, std::cmp::Reverse(best.1)) { next } else { best }
                },
            )
            .map(|(_, _, c)| c)
    }

    /// `CommanderDraftDeckBuilder.selectPartner`: of the cards that may lead with the commander (with the implied
    /// partnership of the sets), the one that the pool fits best.
    fn select_partner(&self, pool: &[Card], commander: &Card, plan: &Plan<'_>) -> Option<Card> {
        let implied = self.has_implied_partnership(pool);
        let kept: Vec<Card> = pool.iter().filter(|c| self.kept(c, plan)).cloned().collect();
        let cmd = self.rules_of(commander)?;
        let mut best: Option<(i64, Card)> = None;
        for c in self.leaders_of(pool, plan).into_iter().filter(|c| c.name != commander.name) {
            if !self.rules_of(&c).is_some_and(|r| cmd.can_partner_implied(r, implied)) {
                continue;
            }
            let score = self.fit(&c, Some(commander), &kept, plan.custom);
            if best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((score, c));
            }
        }
        best.map(|(_, c)| c)
    }

    /// The commander or two that a computer builds with: those it drafted (that the engine can play), else a free
    /// commander (`CommanderLimitedPlayerAI.resolveFallbackCommander`), else what the pool fits best; and then, as
    /// `CommanderDraftDeckBuilder` does, a partner if the pool has one that fits.
    pub fn choose_lead(&self, pool: &[Card], lead: &Lead, plan: &Plan<'_>) -> Vec<Card> {
        let ok = |c: &Card| !plan.only_playable || self.world.can_play(&c.name);
        let mut commander = lead.commander.clone().filter(|c| ok(c));
        let mut partner = lead.partner.clone().filter(|c| ok(c) && commander.is_some());
        if commander.is_none() {
            commander = self
                .free_commander_cards(pool, plan.only_playable)
                .into_iter()
                .next()
                .or_else(|| self.select_commander(pool, plan));
            partner = None;
        }
        let Some(commander) = commander else { return Vec::new() };
        if partner.is_none() {
            partner = self.select_partner(pool, &commander, plan);
        }
        std::iter::once(commander).chain(partner).collect()
    }

    /// What a computer's deck is, for the pool that it drafted (in the order of Forge's pool of cards) and what it chose
    /// while it drafted. A computer that could find no commander at all gets nothing.
    pub fn build_commander_ai(
        &self,
        pool: &[Card],
        lead: &Lead,
        plan: &Plan<'_>,
        rng: &JavaRandom,
    ) -> Result<Built, String> {
        let commanders = self.choose_lead(pool, lead, plan);
        if commanders.is_empty() {
            return Err("There is no commander to build the deck around".to_owned());
        }
        self.build_commander(pool, &commanders, plan, rng)
    }

    /// A deck for a person's pool, as a computer would build it: "build it for me".
    pub fn suggest_commander_deck(&self, pool: &[Card], plan: &Plan<'_>, rng: &JavaRandom) -> Result<Built, String> {
        let commander = self.select_commander(pool, plan).ok_or("There is no commander to build the deck around")?;
        let lead = Lead { commander: Some(commander), partner: None };
        self.build_commander_ai(pool, &lead, plan, rng)
    }
}

// ---- a game of four -------------------------------------------------------------------------------------------------

/// A deck of a Commander draft for the engine: `CommanderDraftUtil.markCommanderDraftDeck` is the `CommanderDraft`
/// tag of the deck, and its commanders are in the command zone.
pub fn deck_of(name: &str, built: &Built) -> Deck {
    let mut deck = super::hub::deck_of(name, built);
    deck.meta.push(("Tags".to_owned(), "CommanderDraft".to_owned()));
    deck
}

/// Java: `CommanderDraftUtil.isCommanderDraftDeck`, which takes a deck with a commander for one too.
pub fn is_commander_draft_deck(deck: &Deck) -> bool {
    deck.meta("Tags").is_some_and(|t| t.split(',').any(|t| t.trim() == "CommanderDraft")) || !deck.commander.is_empty()
}

/// How a game of a table went: who won it (if anybody did), and the points of each player, in the order of the decks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PodGame {
    pub winner: Option<usize>,
    pub points: Vec<u32>,
}

/// A game of Commander between computers, one deck each, to its end, as `LimitedMatch` plays a Commander draft deck:
/// with Commander's rules, 40 life and the commander in the command zone. A game that is not over after `turns` is
/// ranked as it stands (`pods::points_of`); the computers do not play ahead. `None` if it was stopped.
pub fn play_pod(
    world: &World,
    players: &[(String, &Built)],
    seed: i64,
    turns: u32,
    stop: &AtomicBool,
) -> Result<Option<PodGame>, String> {
    let decks: Vec<(String, Deck)> =
        players.iter().map(|(name, built)| (name.clone(), deck_of(&format!("{name}'s deck"), built))).collect();
    let mut game = crate::setup::game(&world.library, Kind::Commander, decks, &world.cards, seed, false, false)?;
    let mut agents: Vec<Box<dyn Agent>> = (0..players.len())
        .map(|i| Box::new(rf_ai::Ai::new(seed.wrapping_add(i as i64)).unplanned().without_playouts()) as Box<dyn Agent>)
        .collect();
    if stop.load(Ordering::SeqCst) {
        return Ok(None);
    }
    let outcome = game.play(&mut agents, turns).map_err(|e| format!("{e:?}"))?;
    let winner = match outcome {
        Outcome::Finished(Some(p)) => Some(usize::from(p.0)),
        _ => None,
    };
    Ok(Some(PodGame { winner, points: super::pods::points_of(&game) }))
}
