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

use forge_engine::{Agent, Outcome};
use serde_json::{Value, json};

use super::Limited;
use super::build::Built;
use super::events::{self, Event, EventKind};
use super::packs::Card;
use super::products::{Kind, Product};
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

/// A match between computers to be played: the event, the round and the match in it, the names, decks and seed.
type Pending = (String, usize, usize, [String; 2], [Built; 2], i64);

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

    fn product_json(&self, p: &Product) -> Value {
        let art = match p.kind {
            Kind::Set => p.code.as_deref().and_then(|c| self.limited.pack_art(c)),
            Kind::Block => p.sets.first().and_then(|c| self.limited.pack_art(c)),
            // a fitting card of the cube
            Kind::Cube => self.limited.cube(p.id.trim_start_matches("cube:")).and_then(|c| self.limited.cube_art(&c)),
            _ => None,
        };
        json!({
            "id": p.id, "kind": kind_name(p.kind), "name": p.name, "code": p.code, "date": p.date,
            // a Commander draft has its engine (`commander.rs`) but no screens yet
            "draft": p.draft_packs > 0 && !p.commander, "sealed": p.sealed_packs > 0,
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
        if ev.rounds.is_empty() {
            return ("build", "your deck".to_owned());
        }
        ("rounds", format!("round {}", ev.rounds.len()))
    }

    /// Up to `n` of the best cards of the person's deck, or pool: by rarity, then mana value.
    fn top_cards(&self, ev: &Event, n: usize) -> Vec<Value> {
        let Some(you) = ev.seats.first() else { return Vec::new() };
        let from: &[Card] = if you.deck.main.is_empty() { &you.pool } else { &you.deck.main };
        let rank = |c: &Card| {
            let r = self.limited.rule(c);
            let land = r.is_some_and(|r| r.is(forge_cards::CoreType::Land));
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
        if draft && product.commander {
            return Err(format!("{} is a Commander draft, which has no screens yet", product.name));
        }
        let pod = pod.clamp(2, if draft { product.max_pod } else { product.max_sealed }.clamp(2, 8));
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
        if ev.rounds.is_empty() {
            return Ok(json!({ "phase": "build", "id": ev.id, "name": ev.name, "kind": ev.kind }));
        }
        Ok(self.rounds_view(ev))
    }

    fn draft_view(&self, ev: &Event) -> Value {
        let Some(d) = &ev.draft else { return Value::Null };
        let pack = d.pack().unwrap_or(&[]);
        let pick = d.pick_number();
        let of = pack.len() + pick - 1;
        json!({
            "phase": "draft", "id": ev.id, "name": ev.name, "kind": ev.kind,
            "round": d.round(), "rounds": d.plan.len(), "pick": pick, "of": of, "total": d.total(),
            "pack": self.cards_value(pack), "picks": self.cards_value(d.picks()),
            "seats": self.names(d.pod), "pod": d.pod,
            "direction": if d.round() % 2 == 1 { "left" } else { "right" },
            "coming": d.coming().into_iter().map(|c| self.card_value(c, 0)["img"].take()).collect::<Vec<_>>(),
        })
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
    fn pool(ev: &Event) -> Vec<Card> {
        ev.seats.first().map(|s| s.pool.clone()).unwrap_or_default()
    }

    fn land_set(ev: &Event) -> String {
        let from = ev.sealed.as_ref().and_then(|s| s.land_set.clone());
        from.or_else(|| ev.product.land_set.clone())
            .or_else(|| ev.product.code.clone())
            .unwrap_or_else(|| "M13".to_owned())
    }

    /// The person's deck and what is left of the pool as a deck being built.
    fn draft_of(&self, ev: &Event) -> Draft {
        let you = ev.seats.first();
        let main = you.map(|s| s.deck.main.clone()).unwrap_or_default();
        let mut rest = Self::pool(ev);
        for c in &main {
            if let Some(i) = rest.iter().position(|r| r == c) {
                rest.remove(i);
            }
        }
        Draft {
            id: None,
            name: if ev.deck_name.is_empty() { self.deck_name(&main) } else { ev.deck_name.clone() },
            kind: "duel".to_owned(),
            format: "Any".to_owned(),
            main: lines(&main),
            side: lines(&rest),
            limited: true,
            ..Draft::default()
        }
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
        let land_set = Self::land_set(&ev);
        let lands: Vec<Line> = BASICS.iter().map(|n| self.limited.basic_land(n, &land_set).line(1)).collect();
        Ok(json!({
            "id": ev.id, "name": ev.name, "kind": ev.kind, "draft": self.draft_of(&ev),
            "started": !ev.rounds.is_empty(), "lands": lands,
        }))
    }

    /// Makes the deck from the pool as the computer players do: "build it for me".
    pub fn suggest(&self, id: &str) -> Result<Draft, String> {
        let _held = self.lock.lock();
        let mut ev = self.load(id)?;
        let pool = Self::pool(&ev);
        let land_set = Self::land_set(&ev);
        let seed = ev.seed;
        let built = self.limited.suggest_deck(&pool, Some(&land_set), true, seed)?;
        if let Some(you) = ev.seats.first_mut() {
            you.deck = built;
        }
        ev.deck_name = String::new();
        let draft = self.draft_of(&ev);
        Ok(draft)
    }

    /// Writes the deck the person has built into the event; what is not in it is the sideboard.
    fn keep_deck(&self, ev: &mut Event, draft: &Draft) {
        let mut rest = Self::pool(ev);
        let land_set = Self::land_set(ev);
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
        let colors = self.colors_of(&main);
        if let Some(you) = ev.seats.first_mut() {
            you.deck = Built { colors, main, sideboard: rest, commanders: Vec::new() };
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
        if count < MIN_DECK {
            return Err(format!("A deck needs {MIN_DECK} cards."));
        }
        let view = {
            let _held = self.lock.lock();
            let mut ev = self.load(id)?;
            self.keep_deck(&mut ev, draft);
            if ev.rounds.is_empty() {
                ev.rounds.push(rounds::pair_round(ev.seats.len(), &[], ev.seed));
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
        if ev.rounds.is_empty() {
            return Err("The deck is not chosen yet.".to_owned());
        }
        Ok(self.rounds_view(&ev))
    }

    fn rounds_view(&self, ev: &Event) -> Value {
        let names = self.names(ev.seats.len());
        let current = ev.rounds.len();
        let last = ev.rounds.last();
        let table = rounds::standings(ev.seats.len(), &ev.rounds);
        let mine = last.and_then(|r| {
            r.matches.iter().enumerate().find_map(|(i, m)| {
                m.against(0).map(|foe| {
                    let wins = if m.a == 0 { m.wins } else { [m.wins[1], m.wins[0]] };
                    let rec =
                        foe.map(|f| table.iter().find(|s| s.seat == f).map(|s| (s.won, s.lost)).unwrap_or((0, 0)));
                    json!({
                        "pairing": i, "foe": foe, "bye": foe.is_none(), "done": m.done, "wins": wins,
                        "record": rec.map(|(w, l)| format!("{w}\u{2013}{l}")),
                    })
                })
            })
        });
        let waiting = last.map_or(0, |r| r.matches.iter().filter(|m| !m.done && m.against(0).is_none()).count());
        let you = ev.seats.first();
        let colors = you.map(|s| s.deck.colors.clone()).unwrap_or_default();
        let top = self.top_cards(ev, 1).into_iter().next().unwrap_or(Value::Null);
        let over = ev.is_over();
        json!({
            "phase": "rounds", "id": ev.id, "name": ev.name, "kind": ev.kind,
            "total": ROUNDS, "round": current, "seats": names,
            "rounds": ev.rounds.iter().map(|r| json!({
                "matches": r.matches.iter().map(|m| json!({ "a": m.a, "b": m.b, "wins": m.wins, "done": m.done })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "standings": table.iter().map(|s| json!({
                "seat": s.seat, "name": names[s.seat], "won": s.won, "lost": s.lost, "drawn": s.drawn,
                "gamesWon": s.games_won, "gamesLost": s.games_lost,
            })).collect::<Vec<_>>(),
            "mine": mine, "waiting": waiting,
            "allDone": last.is_some_and(rounds::Round::all_done),
            "over": over,
            "deck": { "name": ev.deck_name, "colors": colors, "top": top },
        })
    }

    /// The next round is paired, once all the matches of this one are in.
    pub fn next_round(self: &Arc<Self>, id: &str) -> Result<Value, String> {
        let view = {
            let _held = self.lock.lock();
            let mut ev = self.load(id)?;
            let done = ev.rounds.last().is_some_and(rounds::Round::all_done);
            if !done {
                return Err("The other matches are still being played.".to_owned());
            }
            if ev.rounds.len() >= ROUNDS {
                return Err("All the rounds are played.".to_owned());
            }
            let round = rounds::pair_round(ev.seats.len(), &ev.rounds, ev.seed.wrapping_add(ev.rounds.len() as i64));
            ev.rounds.push(round);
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
            let ev = self.load(id)?;
            Draft { name: format!("{} ({})", self.draft_of(&ev).name, ev.name), limited: false, ..self.draft_of(&ev) }
        };
        builder::save(self.world(), &draft)
    }

    // ---- the matches between computers -----------------------------------------------------------------------------

    /// The next match of this round that two computers play, if there is one: where it goes and the decks.
    fn next_pending(&self) -> Option<Pending> {
        let _held = self.lock.lock();
        for s in events::list(&self.dir).into_iter().filter(|s| s.unfinished) {
            let Ok(ev) = events::load(&self.dir, &s.id) else { continue };
            let Some(round) = ev.rounds.len().checked_sub(1) else { continue };
            for (i, m) in ev.rounds[round].matches.iter().enumerate() {
                let (Some(b), false) = (m.b, m.done) else { continue };
                if m.a == 0 || b == 0 {
                    continue;
                }
                let names = self.names(ev.seats.len());
                let seed = ev.seed.wrapping_add((round * 100 + i) as i64);
                return Some((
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
                let Some((id, round, pairing, names, decks, seed)) = hub.next_pending() else {
                    hub.running.store(false, Ordering::SeqCst);
                    // a match that came in while it was ending
                    if hub.next_pending().is_some() && !hub.running.swap(true, Ordering::SeqCst) {
                        continue;
                    }
                    return;
                };
                let played = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    simulate(hub.world(), [&names[0], &names[1]], [&decks[0], &decks[1]], seed, &hub.stop)
                }));
                let wins = played.unwrap_or_else(|_| Err("the game broke".to_owned())).unwrap_or_else(|e| {
                    eprintln!("A match between computers could not be played: {e}");
                    // the better side by the draw of the seed, so that the rounds can go on
                    if seed % 2 == 0 { [2, 0] } else { [0, 2] }
                });
                if hub.stop.load(Ordering::SeqCst) {
                    break;
                }
                {
                    let _held = hub.lock.lock();
                    if let Ok(mut ev) = events::load(&hub.dir, &id)
                        && let Some(m) = ev.rounds.get_mut(round).and_then(|r| r.matches.get_mut(pairing))
                    {
                        m.wins = wins;
                        m.done = true;
                        let _ = ev.save(&hub.dir);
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
                Box::new(forge_ai::Ai::new(game_seed.wrapping_add(i)).unplanned().without_playouts()) as Box<dyn Agent>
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
