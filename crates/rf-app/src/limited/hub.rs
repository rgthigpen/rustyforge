//! What the draft and sealed screens ask of the app: what can be opened, a draft pick by pick, the deck built from the
//! pool, and three rounds against the other seats, the matches between computers played in a background thread.
//! Every event is a file (`events.rs`) that changes only while the hub's lock is held, so that the screen and the
//! background thread never write over each other.
//!
//! The window's commands in `main.rs` are thin: they call the functions here, which is also what the tests do.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rf_engine::{Agent, Outcome};
use serde_json::{Value, json};

use super::Limited;
use super::build::{Built, Plan};
use super::commander::{self, Lead};
use super::events::{self, Event, EventKind};
use super::java::Chm;
use super::packs::Card;
use super::pods;
use super::products::{Kind, PackSource, Product};
use super::rounds::{self, ROUNDS};
use crate::builder::{self, Draft};
use crate::decks::{Deck, Line};
use crate::formats::Kind as Game;
use crate::world::World;

/// What the other seats are called, from the one after the person on.
pub const NAMES: [&str; 7] = ["Ada", "Ben", "Cleo", "Dov", "Esme", "Finn", "Gus"];

/// The size of a deck that may be played.
pub const MIN_DECK: usize = 40;

const BASICS: [&str; 5] = ["Plains", "Island", "Swamp", "Mountain", "Forest"];

pub struct Hub {
    pub limited: Arc<Limited>,
    dir: PathBuf,
    /// Held while an event is read, changed and written.
    lock: Mutex<()>,
    stop: AtomicBool,
    running: AtomicBool,
    notify: Box<dyn Fn() + Send + Sync>,
    /// The products that do not change: the sets and blocks, the built-in cubes, and the rest. The person's own cubes
    /// are read again, as they change when one is saved.
    products: OnceLock<[Vec<Product>; 3]>,
}

/// Something that computers play: a match of two, or the game of a table of a Commander draft.
enum Pending {
    /// The event, the round and the match in it, the names, decks and seed.
    Match(String, usize, usize, [String; 2], [Built; 2], i64),
    /// The event, the round and the table in it, the names and decks of the players, and the seed.
    Table(String, usize, usize, Vec<String>, Vec<Built>, i64),
}

/// How many turns the game of a table is played for before the players are ranked as they stand.
const POD_TURNS: u32 = 400;

/// The game of the person's table: who plays (the person first), their decks, and where the result goes.
pub struct TableSetup {
    pub players: Vec<(String, Deck)>,
    pub round: usize,
    pub table: usize,
    /// The seed that settles a game that is given up.
    pub seed: i64,
}

/// What the rounds of an event are drawn from, for the person in seat `you`: the app's own events, and those with
/// friends, which are kept by the host (`online/event.rs`).
pub(crate) struct Tables<'a> {
    pub event: &'a Event,
    pub names: Vec<String>,
    pub you: usize,
    pub rounds: &'a [rounds::Round],
    pub pods: &'a [pods::PodRound],
    /// The commander or two of every seat (Commander drafts).
    pub commanders: Vec<Vec<Card>>,
    /// All the rounds are played, or the event ended before them.
    pub over: bool,
}

/// The decks of the person's match, and where its result goes.
pub struct MatchSetup {
    pub you: (String, Deck),
    pub foe: (String, Deck),
    pub round: usize,
    pub pairing: usize,
}

impl Limited {
    /// The art of a set's pack: a mythic of the set, else a rare, as a picture key for `Pics` (`a|name||SET|[number]`).
    pub fn pack_art(&self, set: &str) -> Option<String> {
        let e = self.data.find_edition(set)?;
        let recs = self.data.of_edition(e);
        let by = |rarity: char| {
            recs.iter().map(|r| &self.data.recs[*r as usize]).find(|r| {
                r.rarity == rarity
                    && r.art == 1
                    && !r.variant
                    && r.section == "cards"
                    && !BASICS.contains(&r.name.as_str())
                    && !r.number.is_empty()
            })
        };
        let rec = by('M').or_else(|| by('R'))?;
        Some(format!("a|{}||{}|[{}]", rec.name, self.data.editions[e].code, rec.number))
    }
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Set => "set",
        Kind::Block => "block",
        Kind::Cube => "cube",
        Kind::Full => "full",
        Kind::Chaos => "chaos",
        Kind::Mix => "mix",
    }
}

/// Cards as the lines of a deck, the same printing counted together.
fn lines(cards: &[Card]) -> Vec<Line> {
    let mut out: Vec<(Card, usize)> = Vec::new();
    for c in cards {
        match out.iter_mut().find(|(o, _)| o.name == c.name && o.set == c.set && o.number == c.number) {
            Some((_, n)) => *n += 1,
            None => out.push((c.clone(), 1)),
        }
    }
    out.into_iter().map(|(c, n)| c.line(n)).collect()
}

/// A deck for the engine from what was built.
pub fn deck_of(name: &str, built: &Built) -> Deck {
    Deck {
        name: name.to_owned(),
        main: lines(&built.main),
        sideboard: lines(&built.sideboard),
        commander: lines(&built.commanders),
        ..Deck::default()
    }
}

fn same_printing(c: &Card, l: &Line) -> bool {
    let number = l.art.as_deref().map(|a| a.trim_matches(['[', ']']));
    c.name == l.name
        && l.set.as_deref().is_none_or(|s| s.eq_ignore_ascii_case(&c.set))
        && number.is_none_or(|n| n == c.number)
}

impl Hub {
    pub fn new(limited: Arc<Limited>, dir: PathBuf, notify: Box<dyn Fn() + Send + Sync>) -> Arc<Self> {
        Arc::new(Self {
            limited,
            dir,
            lock: Mutex::new(()),
            stop: AtomicBool::new(false),
            running: AtomicBool::new(false),
            notify,
            products: OnceLock::new(),
        })
    }

    /// Ends the background matches after the one that is being played.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    fn world(&self) -> &Arc<World> {
        &self.limited.world
    }

    fn products(&self) -> Vec<Product> {
        let [head, built_in, tail] = self.products.get_or_init(|| {
            let (head, built_in, tail) = self.limited.product_parts();
            [head, built_in, tail]
        });
        let mut all = head.clone();
        all.extend(self.limited.own_products());
        all.extend(built_in.iter().cloned());
        all.extend(tail.iter().cloned());
        all
    }

    // ---- what to open --------------------------------------------------------------------------------------------

    pub(crate) fn product_json(&self, p: &Product) -> Value {
        let art = match p.kind {
            Kind::Set => p.code.as_deref().and_then(|c| self.limited.pack_art(c)),
            Kind::Block => p.sets.first().and_then(|c| self.limited.pack_art(c)),
            // a fitting card of the cube
            Kind::Cube => self.limited.cube(p.id.trim_start_matches("cube:")).and_then(|c| self.limited.cube_art(&c)),
            _ => None,
        };
        json!({
            "id": p.id, "kind": kind_name(p.kind), "name": p.name, "code": p.code, "date": p.date,
            "draft": p.draft_packs > 0, "sealed": p.sealed_packs > 0,
            "commander": p.commander, "matchPlayers": p.match_players,
            "draftPacks": p.draft_packs, "sealedPacks": p.sealed_packs,
            "pod": p.recommended_pod.clamp(2, 8), "maxPod": p.max_pod.clamp(2, 8), "maxSealed": p.max_sealed.clamp(2, 8), "art": art,
            "own": p.id.starts_with(&format!("cube:{}", super::own::PREFIX)),
        })
    }

    /// The products and the events that are not over, the newest first.
    pub fn home(&self) -> Value {
        let products: Vec<Value> = self
            .products()
            .iter()
            // a cube of the person's own with too few cards is listed: it can still be edited
            .filter(|p| {
                p.draft_packs > 0 || p.sealed_packs > 0 || p.id.starts_with(&format!("cube:{}", super::own::PREFIX))
            })
            // the sets that only Arena has are left out, as its cards are in the search
            .filter(|p| p.kind != Kind::Set || !p.name.starts_with("Alchemy:"))
            .map(|p| self.product_json(p))
            .collect();
        let _held = self.lock.lock();
        let mut open = Vec::new();
        for s in events::list(&self.dir).into_iter().filter(|s| s.unfinished) {
            if let Ok(ev) = events::load(&self.dir, &s.id) {
                open.push(self.summary(&ev));
            }
        }
        json!({ "products": products, "events": open })
    }

    fn summary(&self, ev: &Event) -> Value {
        let (phase, label) = self.phase(ev);
        let recent: Vec<Value> = match &ev.draft {
            Some(d) => d.picks().iter().rev().take(3).rev().enumerate().map(|(i, c)| self.card_value(c, i)).collect(),
            None => self.top_cards(ev, 3),
        };
        json!({ "id": ev.id, "kind": ev.kind, "name": ev.name, "date": ev.date, "phase": phase, "label": label, "recent": recent })
    }

    fn phase(&self, ev: &Event) -> (&'static str, String) {
        if let Some(d) = &ev.draft {
            return ("draft", format!("pack {}, pick {}", d.round(), d.pick_number()));
        }
        if !ev.started() {
            return ("build", "your deck".to_owned());
        }
        ("rounds", format!("round {}", ev.rounds.len().max(ev.pods.len())))
    }

    /// Up to `n` of the best cards of the person's deck, or pool: by rarity, then mana value.
    fn top_cards(&self, ev: &Event, n: usize) -> Vec<Value> {
        let Some(you) = ev.seats.first() else { return Vec::new() };
        let from: &[Card] = if you.deck.main.is_empty() { &you.pool } else { &you.deck.main };
        let rank = |c: &Card| {
            let r = self.limited.rule(c);
            let land = r.is_some_and(|r| r.is(rf_cards::CoreType::Land));
            (!land, "CURMS".find(c.rarity).unwrap_or(0), r.map_or(0, |r| r.cmc))
        };
        let mut best: Vec<&Card> = Vec::new();
        for c in from {
            if !best.iter().any(|b| b.name == c.name) {
                best.push(c);
            }
        }
        best.sort_by_key(|c| std::cmp::Reverse(rank(c)));
        best.into_iter().take(n).enumerate().map(|(i, c)| self.card_value(c, i)).collect()
    }

    // ---- cards ---------------------------------------------------------------------------------------------------

    /// A card as the window draws it, and where it was in its pack or pile.
    pub fn card_value(&self, card: &Card, i: usize) -> Value {
        let ix = self.world().index();
        let mut v = match ix.get(&card.name) {
            Some(item) => ix.card_json(item, builder::printing(ix, &card.line(1))),
            None => json!({
                "name": card.name, "img": format!("c|{}|", card.name), "kind": "other", "mv": 0, "playable": false,
                "colors": "", "types": [], "cost": null
            }),
        };
        v["rarity"] = json!(card.rarity.to_string());
        v["foil"] = json!(card.foil);
        v["i"] = json!(i);
        v
    }

    fn cards_value(&self, cards: &[Card]) -> Vec<Value> {
        cards.iter().enumerate().map(|(i, c)| self.card_value(c, i)).collect()
    }

    // ---- events ----------------------------------------------------------------------------------------------------

    fn load(&self, id: &str) -> Result<Event, String> {
        events::load(&self.dir, id)
    }

    fn names(&self, seats: usize) -> Vec<String> {
        (0..seats).map(|i| if i == 0 { "You".to_owned() } else { NAMES[(i - 1) % NAMES.len()].to_owned() }).collect()
    }

    /// Starts a draft or a sealed pool of `product`, for `pod` players, and keeps it. `packs` is a mix: the set of each
    /// pack, or `None` for any set; then `product` is not looked at.
    pub fn start(
        &self,
        draft: bool,
        product_id: &str,
        packs: Option<&[Option<String>]>,
        pod: usize,
        seed: i64,
    ) -> Result<Value, String> {
        let (product, plan, pod) = self.opening(draft, product_id, packs, pod, seed)?;
        let event = if draft {
            let d = self.limited.start_draft(&product, &plan, pod, None, seed)?;
            Event::of_draft(&self.limited, &product, &d, true)?
        } else {
            let s = self.limited.start_sealed(&product, &plan, pod - 1, true, seed)?;
            Event::of_sealed(&product, &s, Built::default())
        };
        let _held = self.lock.lock();
        event.save(&self.dir)?;
        self.view_of(&event)
    }

    /// What a draft or a sealed pool of `product` opens, and for how many of the `pod` that were asked for.
    pub fn opening(
        &self,
        draft: bool,
        product_id: &str,
        packs: Option<&[Option<String>]>,
        pod: usize,
        seed: i64,
    ) -> Result<(Product, Vec<PackSource>, usize), String> {
        let (product, plan) = if let Some(packs) = packs {
            self.limited.mix(draft, packs, seed)?
        } else {
            let product =
                self.limited.product(product_id).ok_or_else(|| format!("No such thing to open: {product_id}"))?;
            let plan = product.plans(draft).into_iter().next().ok_or_else(|| {
                format!("{} cannot be {}", product.name, if draft { "drafted" } else { "played sealed" })
            })?;
            (product, plan)
        };
        let pod = pod.clamp(2, if draft { product.max_pod } else { product.max_sealed }.clamp(2, 8));
        Ok((product, plan, pod))
    }

    pub fn open(self: &Arc<Self>, id: &str) -> Result<Value, String> {
        let view = {
            let _held = self.lock.lock();
            self.view_of(&self.load(id)?)?
        };
        // matches that the app was closed on go on
        self.kick();
        Ok(view)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        let _held = self.lock.lock();
        events::delete(&self.dir, id)
    }

    /// What the window shows of an event as it is: the draft, the deck, or the rounds.
    fn view_of(&self, ev: &Event) -> Result<Value, String> {
        if ev.draft.is_some() {
            return Ok(self.draft_view(ev));
        }
        if !ev.started() {
            return Ok(json!({ "phase": "build", "id": ev.id, "name": ev.name, "kind": ev.kind }));
        }
        Ok(self.rounds_view(ev))
    }

    fn draft_view(&self, ev: &Event) -> Value {
        let Some(d) = &ev.draft else { return Value::Null };
        let pack = d.pack().unwrap_or(&[]);
        let pick = d.pick_number();
        let of = pack.len() + pick - 1;
        let mut view = json!({
            "phase": "draft", "id": ev.id, "name": ev.name, "kind": ev.kind,
            "round": d.round(), "rounds": d.plan.len(), "pick": pick, "of": of, "total": d.total(),
            "pack": self.cards_value(pack), "picks": self.cards_value(d.picks()),
            "seats": self.names(d.pod), "pod": d.pod,
            "direction": if d.round() % 2 == 1 { "left" } else { "right" },
            "coming": d.coming().into_iter().map(|c| self.card_value(c, 0)["img"].take()).collect::<Vec<_>>(),
            // a pack that is picked from twice: this is the first of the two
            "twice": d.keeps_pack_after_pick() && pack.len() > 1,
        });
        if d.is_commander() {
            let lead = d.lead(0).cloned().unwrap_or_default();
            view["commander"] = self.lead_value(d.picks(), &lead, &[], pack);
        }
        view
    }

    // ---- who leads -----------------------------------------------------------------------------------------------

    /// What the screens show of a person's choice of commander: the cards that lead (the first is the commander), the free
    /// commander if the engine can play it, the cards of the pool that may lead, their colour identity, whether nothing
    /// more can be added, and which cards of `deck` and of `rest` are outside that identity.
    pub(crate) fn lead_value(&self, pool: &[Card], lead: &Lead, deck: &[Card], rest: &[Card]) -> Value {
        let l = &self.limited;
        let free = l.free_commander_cards(pool, true).into_iter().next();
        let leads: Vec<String> = l
            .commander_choices(pool)
            .leaders
            .into_iter()
            .filter(|x| !x.free || free.as_ref().is_some_and(|f| f.name == x.card.name))
            .map(|x| x.card.name)
            .collect();
        let cards = lead.cards();
        let identity = l.commander_identity(&cards);
        let outside = if cards.is_empty() { Vec::new() } else { l.outside_colors(&cards, deck, rest) };
        json!({
            "lead": cards.iter().enumerate().map(|(i, c)| self.card_value(c, i)).collect::<Vec<_>>(),
            "free": free.as_ref().map(|c| self.card_value(c, 0)),
            "leads": leads,
            "identity": super::build::letters(identity),
            "whole": l.lead_is_whole(pool, lead),
            "outside": outside,
        })
    }

    /// The person clicks the crown of a card. While the draft goes on, the lead is the draft's and the draft is what is
    /// answered; once it is over, `deck` is the deck being built, and the deck is what is answered (with the commander or
    /// two as the crowns leave them, and what they leave in the pool).
    pub fn lead(&self, id: &str, name: &str, deck: Option<&Draft>) -> Result<Value, String> {
        let _held = self.lock.lock();
        let mut ev = self.load(id)?;
        if !ev.commander {
            return Err("This is not a Commander draft.".to_owned());
        }
        let l = &self.limited;
        if let Some(mut d) = ev.draft.clone() {
            let pool = d.picks().to_vec();
            let card = self.leader_named(&pool, name).ok_or_else(|| format!("{name} cannot lead a deck"))?;
            let lead = l.toggle_lead(&pool, &d.lead(0).cloned().unwrap_or_default(), &card);
            d.set_lead(lead);
            ev.draft = Some(d);
            ev.save(&self.dir)?;
            return Ok(self.draft_view(&ev));
        }
        let mut deck = deck.cloned().ok_or("There is no deck")?;
        let view = self.lead_in_deck(&mut ev, name, &mut deck)?;
        ev.save(&self.dir)?;
        Ok(view)
    }

    /// A crown is clicked in the deck that is built: who leads it now, and what that leaves in the pool.
    pub(crate) fn lead_in_deck(&self, ev: &mut Event, name: &str, deck: &mut Draft) -> Result<Value, String> {
        let l = &self.limited;
        let pool = Self::pool(ev);
        let (now, _, _) = self.resolve(ev, deck);
        let card = self.leader_named(&pool, name).ok_or_else(|| format!("{name} cannot lead a deck"))?;
        let lead = l.toggle_lead(&pool, &Lead::of(&now), &card);
        deck.commander = lines(&lead.cards());
        // the deck is named for its commanders
        let (_, main, _) = self.resolve(ev, deck);
        deck.name = Self::led_by(&lead.cards()).unwrap_or_else(|| self.deck_name(&main));
        self.keep_deck(ev, deck);
        Ok(json!(self.draft_of(ev)))
    }

    /// The card of that name that may lead from a pool: one of the pool, or the free commander.
    pub(crate) fn leader_named(&self, pool: &[Card], name: &str) -> Option<Card> {
        let choices = self.limited.commander_choices(pool);
        choices.leaders.into_iter().find(|x| x.card.name == name).map(|x| x.card)
    }

    /// What a deck being built of a Commander draft is: its commander or two, the cards of its main deck, and what is
    /// left of the pool, each taken from the pool (the free commander is not in it).
    pub(crate) fn resolve(&self, ev: &Event, draft: &Draft) -> (Vec<Card>, Vec<Card>, Vec<Card>) {
        let mut rest = Self::pool(ev);
        let land_set = Self::land_set(ev);
        let mut commanders: Vec<Card> = Vec::new();
        if ev.commander {
            let free = self.limited.free_commander_cards(&rest, false);
            for l in &draft.commander {
                for _ in 0..l.count.max(1) {
                    let at = rest
                        .iter()
                        .position(|c| same_printing(c, l))
                        .or_else(|| rest.iter().position(|c| c.name == l.name));
                    match at {
                        Some(i) => commanders.push(rest.remove(i)),
                        None => commanders.extend(free.iter().find(|f| f.name == l.name).cloned()),
                    }
                }
            }
            commanders.truncate(2);
        }
        let mut main: Vec<Card> = Vec::new();
        for l in &draft.main {
            for _ in 0..l.count {
                let at = rest
                    .iter()
                    .position(|c| same_printing(c, l))
                    .or_else(|| rest.iter().position(|c| c.name == l.name));
                match at {
                    Some(i) => main.push(rest.remove(i)),
                    // the basic lands come as the person wants them
                    None if BASICS.contains(&l.name.as_str()) => main.push(self.limited.basic_land(&l.name, &land_set)),
                    None => {}
                }
            }
        }
        (commanders, main, rest)
    }

    /// What the deck being built of a Commander draft looks like: the checked deck as the builder shows it, with its
    /// commanders, their colours, the cards outside them, and what is wrong with it (`None` if nothing).
    pub fn check(&self, id: &str, draft: &Draft) -> Result<Value, String> {
        let _held = self.lock.lock();
        Ok(self.check_of(&self.load(id)?, draft))
    }

    pub(crate) fn check_of(&self, ev: &Event, draft: &Draft) -> Value {
        let pool = Self::pool(ev);
        let (commanders, main, rest) = self.resolve(ev, draft);
        let mut plain = draft.clone();
        plain.commander.clear();
        plain.limited = true;
        let mut view = builder::check(self.world(), self.world().index(), &plain);
        let lead = Lead::of(&commanders);
        let mut about = self.lead_value(&pool, &lead, &main, &rest);
        about["problem"] = json!(self.limited.commander_problem(&pool, &commanders, &main));
        view["commanders"] =
            json!(commanders.iter().enumerate().map(|(i, c)| self.card_value(c, i)).collect::<Vec<_>>());
        view["count"] = json!(main.len() + commanders.len());
        view["target"] = json!(60);
        view["lead"] = about;
        view
    }

    /// The person takes the card at `index` of the pack in front of them.
    pub fn pick(&self, id: &str, index: usize) -> Result<Value, String> {
        let _held = self.lock.lock();
        let mut ev = self.load(id)?;
        let mut draft = ev.draft.clone().ok_or("The draft is over")?;
        let card = draft.pack().and_then(|p| p.get(index)).cloned().ok_or("That card is not in the pack")?;
        draft.pick(&self.limited, &card)?;
        ev.update_draft(&self.limited, &draft, true)?;
        // the person builds their own deck from the pool; the computer's choice waits for "build it for me"
        if ev.draft.is_none()
            && let Some(you) = ev.seats.first_mut()
        {
            you.deck = Built::default();
        }
        ev.save(&self.dir)?;
        self.view_of(&ev)
    }

    // ---- the deck --------------------------------------------------------------------------------------------------

    /// The pool the person builds from: the draft's picks or the sealed pool.
    pub(crate) fn pool(ev: &Event) -> Vec<Card> {
        ev.seats.first().map(|s| s.pool.clone()).unwrap_or_default()
    }

    pub(crate) fn land_set(ev: &Event) -> String {
        let from = ev.sealed.as_ref().and_then(|s| s.land_set.clone());
        from.or_else(|| ev.product.land_set.clone())
            .or_else(|| ev.product.code.clone())
            .unwrap_or_else(|| "M13".to_owned())
    }

    /// The person's deck and what is left of the pool as a deck being built.
    pub(crate) fn draft_of(&self, ev: &Event) -> Draft {
        let you = ev.seats.first();
        let main = you.map(|s| s.deck.main.clone()).unwrap_or_default();
        // what leads a Commander draft deck: what the deck has, else what was chosen in the draft
        let commanders: Vec<Card> = match you {
            Some(s) if !s.deck.commanders.is_empty() => s.deck.commanders.clone(),
            _ => ev.lead.cards(),
        };
        let mut rest = Self::pool(ev);
        for c in main.iter().chain(&commanders) {
            if let Some(i) = rest.iter().position(|r| r == c) {
                rest.remove(i);
            }
        }
        Draft {
            commander: lines(&commanders),
            id: None,
            name: if !ev.deck_name.is_empty() {
                ev.deck_name.clone()
            } else {
                Self::led_by(&commanders).unwrap_or_else(|| self.deck_name(&main))
            },
            kind: "duel".to_owned(),
            format: "Any".to_owned(),
            main: lines(&main),
            side: lines(&rest),
            limited: true,
            ..Draft::default()
        }
    }

    /// The name of a deck of a Commander draft: the names of its commanders as far as the comma, joined by "and".
    fn led_by(commanders: &[Card]) -> Option<String> {
        let names: Vec<&str> = commanders.iter().map(|c| c.name.split(',').next().unwrap_or(&c.name)).collect();
        (!names.is_empty()).then(|| names.join(" and "))
    }

    /// A name for a deck that has none: its colors.
    fn deck_name(&self, main: &[Card]) -> String {
        let colors = self.colors_of(main);
        let names: Vec<&str> = colors
            .chars()
            .map(|c| match c {
                'W' => "White",
                'U' => "Blue",
                'B' => "Black",
                'R' => "Red",
                _ => "Green",
            })
            .collect();
        if names.is_empty() { "New deck".to_owned() } else { format!("{} deck", names.join("-")) }
    }

    /// The colors a deck is mostly of: those with at least a few cards.
    fn colors_of(&self, main: &[Card]) -> String {
        let s = self.limited.deck_stats(main);
        let mut order: Vec<usize> = (0..5).filter(|i| s.colored_cards[*i] >= 3).collect();
        order.sort_by_key(|i| std::cmp::Reverse(s.colored_cards[*i]));
        order.truncate(2);
        order.sort_unstable();
        order.into_iter().map(|i| ["W", "U", "B", "R", "G"][i]).collect()
    }

    /// The deck being built, with the pool to take from and the lands to add.
    pub fn build(&self, id: &str) -> Result<Value, String> {
        let _held = self.lock.lock();
        let ev = self.load(id)?;
        if ev.draft.is_some() {
            return Err("The draft is not over.".to_owned());
        }
        Ok(self.build_of(&ev))
    }

    /// The deck screen between two games of a match: `played` laid out from the pool, and nothing of it kept.
    pub fn sideboard(&self, id: &str, played: &Deck) -> Result<Value, String> {
        let _held = self.lock.lock();
        let mut ev = self.load(id)?;
        let deck = Draft { name: ev.deck_name.clone(), main: played.main.clone(), limited: true, ..Draft::default() };
        self.keep_deck(&mut ev, &deck);
        Ok(self.build_of(&ev))
    }

    /// The deck for the next game of a match from the one that the screen has: at least 40 cards, of the pool and basic
    /// lands. The deck of the event stays.
    pub fn sideboarded(&self, id: &str, draft: &Draft, name: &str) -> Result<Deck, String> {
        let _held = self.lock.lock();
        let ev = self.load(id)?;
        let (_, main, rest) = self.resolve(&ev, draft);
        if main.len() != draft.main.iter().map(|l| l.count).sum::<usize>() {
            return Err("That deck has cards that are not yours.".to_owned());
        }
        if main.len() < MIN_DECK {
            return Err(format!("A deck needs {MIN_DECK} cards."));
        }
        Ok(deck_of(name, &Built { colors: String::new(), main, sideboard: rest, commanders: Vec::new() }))
    }

    /// What the screen of the deck is given, from an event whose draft is over.
    pub(crate) fn build_of(&self, ev: &Event) -> Value {
        let land_set = Self::land_set(ev);
        let lands: Vec<Line> = BASICS.iter().map(|n| self.limited.basic_land(n, &land_set).line(1)).collect();
        json!({
            "id": ev.id, "name": ev.name, "kind": ev.kind, "draft": self.draft_of(ev),
            "started": ev.started(), "lands": lands, "commander": ev.commander,
        })
    }

    /// Makes the deck from the pool as the computer players do: "build it for me".
    pub fn suggest(&self, id: &str) -> Result<Draft, String> {
        let _held = self.lock.lock();
        self.suggest_of(&mut self.load(id)?)
    }

    pub(crate) fn suggest_of(&self, ev: &mut Event) -> Result<Draft, String> {
        let pool = Self::pool(ev);
        let land_set = Self::land_set(ev);
        let seed = ev.seed;
        let built = if ev.commander {
            // round the commander that the person has chosen, or the one that the pool fits best
            let plan = Plan { land_set: Some(&land_set), only_playable: true, custom: None };
            let mut order: Chm<Card> = Chm::new();
            for c in &pool {
                order.add(c.clone(), c.hash(), 1);
            }
            let flat: Vec<Card> = order.iter().flat_map(|(c, n)| std::iter::repeat_n(c.clone(), n as usize)).collect();
            let rng = rf_engine::rng::JavaRandom::new(seed);
            let chosen = self.draft_of(ev).commander;
            let lead: Vec<Card> =
                chosen.iter().filter_map(|l| pool.iter().find(|c| same_printing(c, l)).cloned()).collect();
            if lead.is_empty() {
                self.limited.suggest_commander_deck(&flat, &plan, &rng)?
            } else {
                self.limited.build_commander(&flat, &lead, &plan, &rng)?
            }
        } else {
            self.limited.suggest_deck(&pool, Some(&land_set), true, seed)?
        };
        if ev.commander {
            ev.lead = Lead::of(&built.commanders);
        }
        if let Some(you) = ev.seats.first_mut() {
            you.deck = built;
        }
        ev.deck_name = String::new();
        Ok(self.draft_of(ev))
    }

    /// Writes the deck the person has built into the event; what is not in it is the sideboard.
    pub(crate) fn keep_deck(&self, ev: &mut Event, draft: &Draft) {
        let (commanders, main, rest) = self.resolve(ev, draft);
        let colors = if ev.commander {
            super::build::letters(self.limited.commander_identity(&commanders))
        } else {
            self.colors_of(&main)
        };
        if ev.commander {
            ev.lead = Lead::of(&commanders);
        }
        if let Some(you) = ev.seats.first_mut() {
            you.deck = Built { colors, main, sideboard: rest, commanders };
        }
        ev.deck_name = draft.name.trim().to_owned();
    }

    /// Keeps the deck as it is now, ready or not.
    pub fn save_deck(&self, id: &str, draft: &Draft) -> Result<(), String> {
        let _held = self.lock.lock();
        let mut ev = self.load(id)?;
        self.keep_deck(&mut ev, draft);
        ev.save(&self.dir)
    }

    /// The deck is chosen: at least 40 cards. The first round is paired, or (between matches) the deck is changed.
    pub fn ready(self: &Arc<Self>, id: &str, draft: &Draft) -> Result<Value, String> {
        let count: usize = draft.main.iter().map(|l| l.count).sum();
        let view = {
            let _held = self.lock.lock();
            let mut ev = self.load(id)?;
            if ev.commander {
                // the deck rules of a Commander draft (59 to 99 cards and the commander or two, in their colours)
                let (commanders, main, _) = self.resolve(&ev, draft);
                if let Some(problem) = self.limited.commander_problem(&Self::pool(&ev), &commanders, &main) {
                    return Err(problem);
                }
            } else if count < MIN_DECK {
                return Err(format!("A deck needs {MIN_DECK} cards."));
            }
            self.keep_deck(&mut ev, draft);
            if !ev.started() {
                if ev.commander {
                    ev.pods.push(pods::first_round(ev.seats.len()));
                } else {
                    ev.rounds.push(rounds::pair_round(ev.seats.len(), &[], ev.seed));
                }
            }
            ev.save(&self.dir)?;
            self.rounds_view(&ev)
        };
        self.kick();
        Ok(view)
    }

    // ---- the rounds ------------------------------------------------------------------------------------------------

    pub fn rounds(&self, id: &str) -> Result<Value, String> {
        let _held = self.lock.lock();
        let ev = self.load(id)?;
        if !ev.started() {
            return Err("The deck is not chosen yet.".to_owned());
        }
        Ok(self.rounds_view(&ev))
    }

    /// The rounds of a Commander draft: the tables of each, what each player has won, and the commanders at the tables.
    fn pods_view(&self, t: &Tables) -> Value {
        let (ev, names, you) = (t.event, &t.names, t.you);
        let n = names.len();
        let last = t.pods.last();
        let table = pods::standings(n, t.pods);
        let mine = last.and_then(|r| r.table_of(you).map(|i| json!({ "table": i, "done": r.tables[i].done })));
        let waiting = last.map_or(0, |r| r.tables.iter().filter(|t| !t.done && t.place_of(you).is_none()).count());
        let top = self.top_cards(ev, 1).into_iter().next().unwrap_or(Value::Null);
        json!({
            "phase": "rounds", "pods": true, "id": ev.id, "name": ev.name, "kind": ev.kind,
            "total": ROUNDS, "round": t.pods.len(), "seats": names,
            "rounds": t.pods.iter().map(|r| json!({
                "tables": r.tables.iter().map(|t| json!({ "seats": t.seats, "points": t.points, "done": t.done })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "standings": table.iter().map(|s| json!({ "seat": s.seat, "name": names[s.seat], "points": s.points })).collect::<Vec<_>>(),
            "commanders": t.commanders.iter().map(|cs| cs.iter().enumerate().map(|(i, c)| self.card_value(c, i)).collect::<Vec<_>>()).collect::<Vec<_>>(),
            "mine": mine, "waiting": waiting,
            "allDone": last.is_some_and(pods::PodRound::all_done),
            "over": t.over,
            "deck": { "name": ev.deck_name, "colors": ev.seats.first().map(|s| s.deck.colors.clone()).unwrap_or_default(), "top": top },
        })
    }

    fn rounds_view(&self, ev: &Event) -> Value {
        self.tables_view(&Tables {
            event: ev,
            names: self.names(ev.seats.len()),
            you: 0,
            rounds: &ev.rounds,
            pods: &ev.pods,
            commanders: ev.seats.iter().map(|s| s.deck.commanders.clone()).collect(),
            over: ev.is_over(),
        })
    }

    pub(crate) fn tables_view(&self, t: &Tables) -> Value {
        let ev = t.event;
        if ev.commander {
            return self.pods_view(t);
        }
        let (names, you) = (&t.names, t.you);
        let current = t.rounds.len();
        let last = t.rounds.last();
        let table = rounds::standings(names.len(), t.rounds);
        let mine = last.and_then(|r| {
            r.matches.iter().enumerate().find_map(|(i, m)| {
                m.against(you).map(|foe| {
                    let wins = if m.a == you { m.wins } else { [m.wins[1], m.wins[0]] };
                    let rec =
                        foe.map(|f| table.iter().find(|s| s.seat == f).map(|s| (s.won, s.lost)).unwrap_or((0, 0)));
                    json!({
                        "pairing": i, "foe": foe, "bye": foe.is_none(), "done": m.done, "wins": wins,
                        "record": rec.map(|(w, l)| format!("{w}\u{2013}{l}")),
                    })
                })
            })
        });
        let waiting = last.map_or(0, |r| r.matches.iter().filter(|m| !m.done && m.against(you).is_none()).count());
        let colors = ev.seats.first().map(|s| s.deck.colors.clone()).unwrap_or_default();
        let top = self.top_cards(ev, 1).into_iter().next().unwrap_or(Value::Null);
        json!({
            "phase": "rounds", "id": ev.id, "name": ev.name, "kind": ev.kind,
            "total": ROUNDS, "round": current, "seats": names,
            "rounds": t.rounds.iter().map(|r| json!({
                "matches": r.matches.iter().map(|m| json!({ "a": m.a, "b": m.b, "wins": m.wins, "done": m.done })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "standings": table.iter().map(|s| json!({
                "seat": s.seat, "name": names[s.seat], "won": s.won, "lost": s.lost, "drawn": s.drawn,
                "gamesWon": s.games_won, "gamesLost": s.games_lost,
            })).collect::<Vec<_>>(),
            "mine": mine, "waiting": waiting,
            "allDone": last.is_some_and(rounds::Round::all_done),
            "over": t.over,
            "deck": { "name": ev.deck_name, "colors": colors, "top": top },
        })
    }

    /// The next round is paired, once all the matches of this one are in.
    pub fn next_round(self: &Arc<Self>, id: &str) -> Result<Value, String> {
        let view = {
            let _held = self.lock.lock();
            let mut ev = self.load(id)?;
            let (done, played) = if ev.commander {
                (ev.pods.last().is_some_and(pods::PodRound::all_done), ev.pods.len())
            } else {
                (ev.rounds.last().is_some_and(rounds::Round::all_done), ev.rounds.len())
            };
            if !done {
                return Err("The other matches are still being played.".to_owned());
            }
            if played >= ROUNDS {
                return Err("All the rounds are played.".to_owned());
            }
            if ev.commander {
                let round = pods::next_round(ev.seats.len(), &ev.pods);
                ev.pods.push(round);
            } else {
                let round =
                    rounds::pair_round(ev.seats.len(), &ev.rounds, ev.seed.wrapping_add(ev.rounds.len() as i64));
                ev.rounds.push(round);
            }
            ev.save(&self.dir)?;
            self.rounds_view(&ev)
        };
        self.kick();
        Ok(view)
    }

    /// The decks of the person's match in this round.
    pub fn match_setup(&self, id: &str) -> Result<MatchSetup, String> {
        let _held = self.lock.lock();
        let ev = self.load(id)?;
        let round = ev.rounds.len().checked_sub(1).ok_or("The deck is not chosen yet.")?;
        let (pairing, m) = ev.rounds[round]
            .matches
            .iter()
            .enumerate()
            .find(|(_, m)| m.against(0).is_some())
            .ok_or("You are not in this round.")?;
        let foe = m.against(0).flatten().ok_or("You have a bye this round.")?;
        if m.done {
            return Err("That match is played.".to_owned());
        }
        let names = self.names(ev.seats.len());
        let name = if ev.deck_name.is_empty() { "Your deck".to_owned() } else { ev.deck_name.clone() };
        Ok(MatchSetup {
            you: (names[0].clone(), deck_of(&name, &ev.seats[0].deck)),
            foe: (names[foe].clone(), deck_of(&format!("{}'s deck", names[foe]), &ev.seats[foe].deck)),
            round,
            pairing,
        })
    }

    /// Whether an event is a Commander draft, whose rounds are played at tables.
    pub fn is_commander(&self, id: &str) -> bool {
        self.load(id).is_ok_and(|e| e.commander)
    }

    /// The seats of a table in the order that the game is played in: the person first, then the others as they sit.
    fn play_order(table: &pods::Table) -> Vec<usize> {
        let mut order: Vec<usize> = table.seats.iter().copied().filter(|s| *s == 0).collect();
        order.extend(table.seats.iter().copied().filter(|s| *s != 0));
        order
    }

    /// The game of the person's table in this round: the decks of everybody at it.
    pub fn table_setup(&self, id: &str) -> Result<TableSetup, String> {
        let _held = self.lock.lock();
        let ev = self.load(id)?;
        let round = ev.pods.len().checked_sub(1).ok_or("The deck is not chosen yet.")?;
        let t = ev.pods[round].table_of(0).ok_or("You are not in this round.")?;
        let table = &ev.pods[round].tables[t];
        if table.done {
            return Err("That game is played.".to_owned());
        }
        let names = self.names(ev.seats.len());
        let players = Self::play_order(table)
            .into_iter()
            .map(|seat| {
                let name = if seat == 0 && !ev.deck_name.is_empty() {
                    ev.deck_name.clone()
                } else if seat == 0 {
                    "Your deck".to_owned()
                } else {
                    format!("{}'s deck", names[seat])
                };
                (names[seat].clone(), commander::deck_of(&name, &ev.seats[seat].deck))
            })
            .collect();
        Ok(TableSetup { players, round, table: t, seed: ev.seed.wrapping_add((round * 100 + t) as i64) })
    }

    /// The game of a table is over: what each won goes into the event. `points` are in the order of `play_order`.
    pub fn record_table(self: &Arc<Self>, id: &str, round: usize, table: usize, points: &[u32]) -> Result<(), String> {
        {
            let _held = self.lock.lock();
            let mut ev = self.load(id)?;
            let t = ev.pods.get_mut(round).and_then(|r| r.tables.get_mut(table)).ok_or("No such table")?;
            let order = Self::play_order(t);
            if order.len() != points.len() {
                return Err("The points do not fit the table".to_owned());
            }
            t.points = t.seats.iter().map(|s| order.iter().position(|o| o == s).map_or(0, |i| points[i])).collect();
            t.done = true;
            ev.save(&self.dir)?;
        }
        (self.notify)();
        self.kick();
        Ok(())
    }

    /// A match is over: its games go into the event. `wins` are the person's first.
    pub fn record(self: &Arc<Self>, id: &str, round: usize, pairing: usize, wins: [u8; 2]) -> Result<(), String> {
        let m =
            self.load(id)?.rounds.get(round).and_then(|r| r.matches.get(pairing)).cloned().ok_or("No such match")?;
        self.record_match(id, round, pairing, if m.a == 0 { wins } else { [wins[1], wins[0]] })
    }

    /// The games each side of a match has won (`a` first), once it is played, by whoever played it.
    pub fn record_match(self: &Arc<Self>, id: &str, round: usize, pairing: usize, wins: [u8; 2]) -> Result<(), String> {
        {
            let _held = self.lock.lock();
            let mut ev = self.load(id)?;
            let m = ev.rounds.get_mut(round).and_then(|r| r.matches.get_mut(pairing)).ok_or("No such match")?;
            m.wins = wins;
            m.done = true;
            ev.save(&self.dir)?;
        }
        (self.notify)();
        self.kick();
        Ok(())
    }

    /// Saves the person's deck among their decks, with the rest of the pool as its sideboard.
    pub fn keep(&self, id: &str) -> Result<String, String> {
        let draft = {
            let _held = self.lock.lock();
            self.kept(&self.load(id)?)
        };
        builder::save(self.world(), &draft)
    }

    /// The person's deck as one of their own decks, with the rest of the pool as its sideboard.
    pub(crate) fn kept(&self, ev: &Event) -> Draft {
        let draft = self.draft_of(ev);
        // a Commander draft deck is kept as a Commander deck, with its commander or two
        let (kind, format) = if ev.commander { ("commander", String::new()) } else { ("duel", draft.format.clone()) };
        Draft { name: format!("{} ({})", draft.name, ev.name), limited: false, kind: kind.to_owned(), format, ..draft }
    }

    // ---- the matches between computers -----------------------------------------------------------------------------

    /// The next match of this round that two computers play, or the next table that only they sit at, if there is one:
    /// where it goes and the decks.
    fn next_pending(&self) -> Option<Pending> {
        let _held = self.lock.lock();
        for s in events::list(&self.dir).into_iter().filter(|s| s.unfinished) {
            let Ok(ev) = events::load(&self.dir, &s.id) else { continue };
            let names = self.names(ev.seats.len());
            if ev.commander {
                let Some(round) = ev.pods.len().checked_sub(1) else { continue };
                for (i, t) in ev.pods[round].tables.iter().enumerate() {
                    if t.done || t.place_of(0).is_some() {
                        continue;
                    }
                    return Some(Pending::Table(
                        ev.id.clone(),
                        round,
                        i,
                        t.seats.iter().map(|s| names[*s].clone()).collect(),
                        t.seats.iter().map(|s| ev.seats[*s].deck.clone()).collect(),
                        ev.seed.wrapping_add((round * 100 + i) as i64),
                    ));
                }
                continue;
            }
            let Some(round) = ev.rounds.len().checked_sub(1) else { continue };
            for (i, m) in ev.rounds[round].matches.iter().enumerate() {
                let (Some(b), false) = (m.b, m.done) else { continue };
                if m.a == 0 || b == 0 {
                    continue;
                }
                let seed = ev.seed.wrapping_add((round * 100 + i) as i64);
                return Some(Pending::Match(
                    ev.id.clone(),
                    round,
                    i,
                    [names[m.a].clone(), names[b].clone()],
                    [ev.seats[m.a].deck.clone(), ev.seats[b].deck.clone()],
                    seed,
                ));
            }
        }
        None
    }

    /// Starts the thread that plays the computers' matches, if it is not running. It plays them one at a time, with
    /// a rest between, and stops when there are none left or the app ends.
    pub fn kick(self: &Arc<Self>) {
        if self.stop.load(Ordering::SeqCst) || self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let hub = Arc::clone(self);
        let spawned = std::thread::Builder::new().name("limited".into()).stack_size(64 << 20).spawn(move || {
            while !hub.stop.load(Ordering::SeqCst) {
                let Some(pending) = hub.next_pending() else {
                    hub.running.store(false, Ordering::SeqCst);
                    // a match that came in while it was ending
                    if hub.next_pending().is_some() && !hub.running.swap(true, Ordering::SeqCst) {
                        continue;
                    }
                    return;
                };
                let played = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &pending {
                    Pending::Match(.., names, decks, seed) => Played::Match(simulate(
                        hub.world(),
                        [&names[0], &names[1]],
                        [&decks[0], &decks[1]],
                        *seed,
                        &hub.stop,
                    )),
                    Pending::Table(.., names, decks, seed) => {
                        let players: Vec<(String, &Built)> = names.iter().cloned().zip(decks.iter()).collect();
                        Played::Table(commander::play_pod(hub.world(), &players, *seed, POD_TURNS, &hub.stop))
                    }
                }));
                if hub.stop.load(Ordering::SeqCst) {
                    break;
                }
                {
                    let _held = hub.lock.lock();
                    match &pending {
                        Pending::Match(id, round, pairing, _, _, seed) => {
                            let wins = match played {
                                Ok(Played::Match(Ok(wins))) => wins,
                                other => {
                                    if let Ok(Played::Match(Err(e))) = other {
                                        eprintln!("A match between computers could not be played: {e}");
                                    } else {
                                        eprintln!("A match between computers could not be played: the game broke");
                                    }
                                    // the better side by the draw of the seed, so that the rounds can go on
                                    if seed % 2 == 0 { [2, 0] } else { [0, 2] }
                                }
                            };
                            if let Ok(mut ev) = events::load(&hub.dir, id)
                                && let Some(m) = ev.rounds.get_mut(*round).and_then(|r| r.matches.get_mut(*pairing))
                            {
                                m.wins = wins;
                                m.done = true;
                                let _ = ev.save(&hub.dir);
                            }
                        }
                        Pending::Table(id, round, table, names, _, seed) => {
                            let points = match played {
                                Ok(Played::Table(Ok(Some(game)))) => game.points,
                                Ok(Played::Table(Ok(None))) => break,
                                other => {
                                    if let Ok(Played::Table(Err(e))) = other {
                                        eprintln!("The game of a table could not be played: {e}");
                                    } else {
                                        eprintln!("The game of a table could not be played: the game broke");
                                    }
                                    // the points by the draw of the seed, so that the rounds can go on
                                    pods::by_draw(names.len(), *seed)
                                }
                            };
                            if let Ok(mut ev) = events::load(&hub.dir, id)
                                && let Some(t) = ev.pods.get_mut(*round).and_then(|r| r.tables.get_mut(*table))
                            {
                                t.points = points;
                                t.done = true;
                                let _ = ev.save(&hub.dir);
                            }
                        }
                    }
                }
                (hub.notify)();
                // a rest, so that the person's own game is not slowed
                std::thread::sleep(Duration::from_millis(100));
            }
            hub.running.store(false, Ordering::SeqCst);
        });
        if let Err(e) = spawned {
            self.running.store(false, Ordering::SeqCst);
            eprintln!("No thread for the matches between computers: {e}");
        }
    }

    pub fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn event_kind(&self, id: &str) -> Option<EventKind> {
        self.load(id).ok().map(|e| e.kind)
    }
}

/// What a computer played: a match of two, or the game of a table.
enum Played {
    Match(Result<[u8; 2], String>),
    Table(Result<Option<commander::PodGame>, String>),
}

/// Games between two computers, to two wins (at most five games): the games each has won. The computers do not play
/// ahead (no play-outs and no planning in the background), so that a match is quick and light.
pub fn simulate(
    world: &World,
    names: [&str; 2],
    decks: [&Built; 2],
    seed: i64,
    stop: &AtomicBool,
) -> Result<[u8; 2], String> {
    let players = vec![
        (names[0].to_owned(), deck_of(&format!("{}'s deck", names[0]), decks[0])),
        (names[1].to_owned(), deck_of(&format!("{}'s deck", names[1]), decks[1])),
    ];
    let mut wins = [0u8; 2];
    for played in 0..5 {
        if wins.iter().any(|w| *w >= 2) || stop.load(Ordering::SeqCst) {
            break;
        }
        let game_seed = seed.wrapping_add(played);
        let mut game =
            crate::setup::game(&world.library, Game::Duel, players.clone(), &world.cards, game_seed, false, false)?;
        let mut agents: Vec<Box<dyn Agent>> = (0..2)
            .map(|i| {
                Box::new(rf_ai::Ai::new(game_seed.wrapping_add(i)).unplanned().without_playouts()) as Box<dyn Agent>
            })
            .collect();
        // a game nobody won, or that could not go on, is not counted; after five there is a coin
        if let Ok(Outcome::Finished(Some(p))) = game.play(&mut agents, 150)
            && let Some(w) = wins.get_mut(usize::from(p.0))
        {
            *w += 1;
        }
    }
    if wins[0] == wins[1] {
        wins[usize::from(seed % 2 != 0)] += 1;
    }
    Ok(wins)
}
