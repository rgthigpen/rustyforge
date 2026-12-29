//! Checks what is sent to each person against what is true in the game at that moment, without view.rs's ideas of what is
//! hidden: names that the person may not know, and numbers of cards that they could follow although they lost track.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;

use regex::Regex;
use rf_app::online::table::Spy;
use rf_app::view::NOBODY;
use rf_app::world::World;
use rf_engine::log::Part;
use rf_engine::rules::Zone;
use rf_engine::state::CardId;
use rf_engine::{Game, PlayerId};
use serde_json::Value;

#[derive(Default)]
struct Track {
    last: Option<u32>,
    flagged: bool,
    identified: bool,
    history: Vec<String>,
    seen: Option<(Zone, bool, bool)>,
}

#[derive(Default)]
struct State {
    /// Names of cards that were ever in a public zone face up, for everybody.
    public: HashSet<String>,
    /// By seat: names that this person identified at some time.
    known: Vec<HashSet<String>>,
    track: HashMap<(usize, u32), Track>,
    /// By seat: which card a number was given for.
    numbers: Vec<HashMap<u32, u32>>,
    names: Option<(Regex, usize)>,
    /// Names of faces of cards (the halves of a split card, an Adventure) that are no card's name, as it is called.
    halves: HashSet<String>,
    pub bad: Vec<String>,
    pub count: BTreeMap<&'static str, u64>,
    pub messages: BTreeMap<String, (u64, u64)>,
    identified_before: HashMap<(usize, u32), bool>,
    /// By card: the zones it was seen in, with the turn.
    zones: HashMap<u32, Vec<String>>,
}

pub struct Watchdog {
    seats: Vec<bool>,
    /// Also checks what those who watch are sent, as one more who owns nothing: its seat is the number of players.
    watched: bool,
    oracle: HashMap<String, String>,
    keywords: HashMap<String, String>,
    state: Mutex<State>,
}

/// Whether this person can tell what the card is, by the rules and by what the engine says they have seen.
fn identified(g: &Game, p: PlayerId, id: CardId, shown: &[CardId]) -> bool {
    let c = g.card(id);
    let down = c.face.is_down() || c.rules.name.is_empty();
    let sh = shown.binary_search(&id).is_ok();
    match c.zone {
        Zone::Hand => c.owner == p || sh || g.knows_card(p, id),
        Zone::Library => sh,
        Zone::Exile => !down || sh,
        Zone::Battlefield | Zone::Stack | Zone::PhasedOut => !down || c.controller == p || sh,
        Zone::Graveyard | Zone::Command => true,
        _ => false,
    }
}

impl Watchdog {
    pub fn new(world: &World, persons: Vec<bool>) -> Self {
        // the scripts write the end of a line as a backslash and an n, which would hide the word after it ("Lure the
        // Unwary", which is not the card Lure)
        let oracle = world.cards.all.iter().map(|c| (c.name.clone(), c.oracle.replace("\\n", "\n"))).collect();
        let keywords = world.cards.all.iter().map(|c| (c.name.clone(), c.keywords.join(" "))).collect();
        let n = persons.len() + 1;
        let state = State { known: vec![HashSet::new(); n], numbers: vec![HashMap::new(); n], ..State::default() };
        Self { seats: persons, watched: false, oracle, keywords, state: Mutex::new(state) }
    }

    /// The same for a match that somebody watches.
    pub fn watched(world: &World, persons: Vec<bool>) -> Self {
        Self { watched: true, ..Self::new(world, persons) }
    }

    fn who(&self, seat: usize) -> PlayerId {
        if seat == self.seats.len() { NOBODY } else { PlayerId(seat as u8) }
    }

    /// What no name in a board could show: a hand, or anything told apart for one player, or a face that is down.
    fn outsiders(&self, g: &Game, board: &Value) -> Vec<String> {
        let mut bad = Vec::new();
        let shown = g.shown_to(NOBODY);
        if !board["me"].is_null() {
            bad.push("an outsider is somebody".to_owned());
        }
        for (i, p) in board["players"].as_array().into_iter().flatten().enumerate() {
            let q = PlayerId(i as u8);
            if p["me"] != false {
                bad.push("a player is the outsider".to_owned());
            }
            for list in ["hand_cards", "seen"] {
                if !p[list].as_array().is_some_and(Vec::is_empty) {
                    bad.push(format!("an outsider got {list}: {}", p[list]));
                }
            }
            let in_hand = g.player(q).hand.iter().filter(|id| shown.binary_search(id).is_ok()).count();
            if p["shown"].as_array().map_or(0, Vec::len) != in_hand {
                bad.push(format!("an outsider got cards of a hand: {}", p["shown"]));
            }
            if !p["top"].is_null() && !g.player(q).library.first().is_some_and(|id| shown.binary_search(id).is_ok()) {
                bad.push(format!("an outsider got the top of a library: {}", p["top"]));
            }
            let battlefield: Vec<CardId> =
                g.battlefield.iter().copied().filter(|id| g.card(*id).controller == q).collect();
            let exile = g.player(q).exile.clone();
            for (list, ids) in [("battlefield", battlefield), ("exile", exile)] {
                for (card, id) in p[list].as_array().into_iter().flatten().zip(ids) {
                    let down = g.card(id).face.is_down();
                    if down && shown.binary_search(&id).is_err() && (card["hidden"] != true || !card["name"].is_null())
                    {
                        bad.push(format!("an outsider got a face-down card: {card}"));
                    }
                }
            }
        }
        bad
    }

    pub fn bad(&self) -> Vec<String> {
        self.state.lock().unwrap().bad.clone()
    }

    pub fn counts(&self) -> BTreeMap<&'static str, u64> {
        self.state.lock().unwrap().count.clone()
    }

    pub fn messages(&self) -> BTreeMap<String, (u64, u64)> {
        self.state.lock().unwrap().messages.clone()
    }

    fn bump(st: &mut State, what: &'static str) {
        *st.count.entry(what).or_default() += 1;
    }
}

/// Type lines and keywords are no names of cards, although a card may be called "Scarecrow" or "Flash".
fn strip(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.remove("types");
            m.remove("kws");
            m.values_mut().for_each(strip);
        }
        Value::Array(a) => a.iter_mut().for_each(strip),
        _ => {}
    }
}

/// Whether `name` stands in `text` as a word of its own.
fn stands_in(text: &str, name: &str) -> bool {
    let mut from = 0;
    while let Some(at) = text[from..].find(name) {
        let start = from + at;
        let end = start + name.len();
        let before = text[..start].chars().last().is_none_or(|c| !c.is_alphanumeric());
        let after = text[end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        if before && after {
            return true;
        }
        from = start + 1;
        while !text.is_char_boundary(from) {
            from += 1;
        }
    }
    false
}

/// The numbers a board gives to cards, with the cards they are for, in the order that the lists of a board are in.
fn numbered(g: &Game, p: PlayerId, board: &Value) -> Result<Vec<(u32, CardId)>, String> {
    let mut out = Vec::new();
    let players = board["players"].as_array().ok_or("no players")?;
    let mut take = |list: &Value, ids: Vec<CardId>, what: &str, zone: Option<Zone>| -> Result<(), String> {
        let cards = list.as_array().ok_or_else(|| format!("no {what}"))?;
        if cards.len() != ids.len() {
            return Err(format!("{what}: {} cards sent, {} there", cards.len(), ids.len()));
        }
        for (c, id) in cards.iter().zip(ids) {
            // a list can hold a card that has gone elsewhere (the engine does not always take it out): no number to follow
            if zone.is_some_and(|z| g.card(id).zone != z) {
                continue;
            }
            out.push((c["id"].as_u64().ok_or("a card without a number")? as u32, id));
        }
        Ok(())
    };
    for (i, pv) in players.iter().enumerate() {
        let q = PlayerId(i as u8);
        let player = g.player(q);
        take(
            &pv["battlefield"],
            g.battlefield.iter().copied().filter(|id| g.card(*id).controller == q).collect(),
            "battlefield",
            Some(Zone::Battlefield),
        )?;
        take(&pv["graveyard"], player.graveyard.clone(), "graveyard", Some(Zone::Graveyard))?;
        take(&pv["exile"], player.exile.clone(), "exile", Some(Zone::Exile))?;
        let command: Vec<CardId> = player
            .command
            .iter()
            .copied()
            .filter(|id| g.card(*id).rules.name != "Commander Effect")
            // the planes lie on everybody's table and the planar die is a button: neither is in this list
            .filter(|id| !g.card(*id).rules.is_planar() && g.card(*id).rules.name != "Planar Dice")
            .collect();
        take(&pv["command"], command, "command", Some(Zone::Command))?;
        if q == p {
            take(
                &pv["hand_cards"],
                player.hand.iter().copied().filter(|id| g.card(*id).zone == Zone::Hand).collect(),
                "hand",
                Some(Zone::Hand),
            )?;
        }
    }
    let stack = board["stack"].as_array().ok_or("no stack")?;
    if stack.len() != g.stack.len() {
        return Err("the stack differs".into());
    }
    for (s, item) in stack.iter().zip(&g.stack) {
        let id = item.spell.unwrap_or(item.ctx.source.obj.id);
        out.push((s["card"]["id"].as_u64().ok_or("a stack card without a number")? as u32, id));
    }
    Ok(out)
}

/// Every number that stands for a card in a message: in objects that are cards, and in the fields that name them.
fn all_numbers(v: &Value, out: &mut Vec<(u32, String)>) {
    walk(v, out, String::new());
}

fn walk(v: &Value, out: &mut Vec<(u32, String)>, path: String) {
    match v {
        Value::Object(m) => {
            let card = m.contains_key("img") || m.contains_key("hidden");
            for (k, x) in m {
                let named =
                    matches!(k.as_str(), "from" | "to" | "blocker" | "attached_to") || (k == "card" && !x.is_object());
                let listed = matches!(k.as_str(), "attackers" | "blocked_by" | "blocking" | "used" | "tapped");
                let here = format!("{path}/{k}");
                if (card && k == "id" || named)
                    && let Some(n) = x.as_u64()
                {
                    out.push((n as u32, here.clone()));
                }
                if listed && let Some(a) = x.as_array() {
                    out.extend(a.iter().filter_map(|n| n.as_u64().map(|n| (n as u32, here.clone()))));
                }
                walk(x, out, here);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| walk(x, out, path.clone())),
        _ => {}
    }
}

impl Spy for Watchdog {
    fn look(&self, g: &Game) {
        let mut st = self.state.lock().unwrap();
        for p in 0..self.seats.len() + usize::from(self.watched) {
            if !self.seats.get(p).copied().unwrap_or(true) {
                continue;
            }
            let me = self.who(p);
            let shown = g.shown_to(me);
            for i in 0..g.cards.len() {
                let id = CardId(i as u32);
                let c = g.card(id);
                let now = identified(g, me, id, &shown);
                if now && !c.token {
                    st.known[p].insert(c.whole.name.clone());
                    st.known[p].insert(c.rules.name.clone());
                }
                let was = st.identified_before.insert((p, id.0), now).unwrap_or(false);
                if was && !now {
                    *st.count.entry("a card went out of sight").or_default() += 1;
                    if std::env::var("LEAK_DEBUG").is_ok() {
                        eprintln!(
                            "seat {p} turn {}: {} out of sight: {:?} down={} ctl={}",
                            g.turn,
                            c.whole.name,
                            c.zone,
                            c.face.is_down(),
                            c.controller.0
                        );
                    }
                }
                let t = st.track.entry((p, id.0)).or_default();
                if was && !now {
                    t.flagged = true;
                }
                t.identified = now;
                let state = (c.zone, c.face.is_down(), now);
                if t.seen != Some(state) {
                    t.seen = Some(state);
                    t.history.push(format!("t{} {:?} down={} identified={}", g.turn, c.zone, state.1, now));
                }
            }
        }
        // What the engine says to everybody is public: the cards that its words name (the engine names a card there only
        // if all players may know it), and what is said out loud (naming a card). What it says only to some (`own`) is
        // no proof: that is checked against what the person may know, like everything else.
        for entry in g.log.iter().flatten() {
            for part in &entry.parts {
                if let Part::Card(_, name) = part {
                    st.public.insert(name.clone());
                }
            }
            let line = entry.to_string();
            for verb in [" reveals ", " names "] {
                if let Some((_, what)) = line.split_once(verb) {
                    st.public.insert(what.trim().to_owned());
                }
            }
        }
        for (i, c) in g.cards.iter().enumerate() {
            let z = st.zones.entry(i as u32).or_default();
            let now = format!("{:?}{}", c.zone, if c.face.is_down() { " down" } else { "" });
            if z.last().is_none_or(|l| !l.ends_with(&now)) {
                z.push(format!("t{} {now}", g.turn));
            }
            let public =
                matches!(c.zone, Zone::Battlefield | Zone::Graveyard | Zone::Stack | Zone::Command | Zone::Exile)
                    && !c.face.is_down()
                    && !c.rules.name.is_empty();
            if public {
                st.public.insert(c.whole.name.clone());
                st.public.insert(c.rules.name.clone());
                st.public.extend(c.whole.faces.iter().map(|f| f.name.clone()));
            }
        }
    }

    fn told(&self, seat: usize, g: &Game, entries: &[Value]) {
        // the log that this person reads: the names in it are looked at like those of any other message, and it holds no
        // number of a card
        // The text of a turn is no card (a card may be called "Turn"), and the text of an ability that is said with its
        // card, which the engine only names where everybody knows it, may hold the names of keywords and the like.
        let scanned: Vec<Value> = entries
            .iter()
            .filter(|e| e["k"] != "turn")
            .map(|e| {
                let mut e = e.clone();
                let named = e["p"].as_array().is_some_and(|p| p.iter().any(|x| x.get("c").is_some()));
                if named && let Some(m) = e.as_object_mut() {
                    m.remove("d");
                }
                e
            })
            .collect();
        self.sent(seat, g, &serde_json::json!({ "log": scanned }), "log");
    }

    fn outsider(&self, g: &Game, message: &Value) {
        if !self.watched {
            return;
        }
        let bad = self.outsiders(g, &message["board"]);
        self.state.lock().unwrap().bad.extend(bad);
        self.sent(self.seats.len(), g, message, "watch");
    }

    fn outsider_told(&self, g: &Game, entries: &[Value]) {
        if self.watched {
            self.told(self.seats.len(), g, entries);
        }
    }

    fn sent(&self, seat: usize, g: &Game, message: &Value, kind: &str) {
        // while an action is tried the question is about a copy of the game, in which it is done: that is no look at
        // the game itself, and its numbers are those of the game
        let trial = !message["trying"].is_null() || message["board"]["me"].as_u64().is_some_and(|o| o as usize != seat);
        if !trial {
            self.look(g);
        }
        let me = self.who(seat);
        // a list of creature types, counters or colors is no list of cards, although a card may be called "Manticore"
        let mut scanned = message.clone();
        // and a spellbook is printed on the card that drafts from it
        let listed =
            matches!(message["wanted"].as_str(), Some("Type" | "Counter" | "Colors" | "Number" | "Sector" | "Sticker"));
        if (listed || message["asks"] == "Draft")
            && let Some(m) = scanned.as_object_mut()
        {
            m.remove("choices");
        }
        strip(&mut scanned);
        let text = scanned.to_string();
        let mut st = self.state.lock().unwrap();
        let e = st.messages.entry(kind.to_string()).or_default();
        e.0 += 1;
        e.1 += text.len() as u64;
        let shown = g.shown_to(me);
        // names of cards, and which the person may know
        if st.names.as_ref().is_none_or(|(_, n)| *n != g.cards.len()) {
            let mut all: Vec<&str> = g
                .cards
                .iter()
                .flat_map(|c| {
                    [c.whole.name.as_str(), c.rules.name.as_str()]
                        .into_iter()
                        .chain(c.whole.faces.iter().map(|f| f.name.as_str()))
                })
                .filter(|n| !n.is_empty())
                .collect();
            all.sort_unstable();
            all.dedup();
            all.sort_by_key(|n| std::cmp::Reverse(n.len()));
            let pattern = all.iter().map(|n| regex::escape(n)).collect::<Vec<_>>().join("|");
            st.names = Some((Regex::new(&pattern).unwrap(), g.cards.len()));
            let whole: HashSet<&str> =
                g.cards.iter().flat_map(|c| [c.whole.name.as_str(), c.rules.name.as_str()]).collect();
            st.halves = g
                .cards
                .iter()
                .flat_map(|c| c.whole.faces.iter().map(|f| f.name.clone()))
                .filter(|n| !whole.contains(n.as_str()))
                .collect();
        }
        let mut allowed: HashSet<&str> = HashSet::new();
        // the app's own words, which are also the names of cards ("Cancel")
        allowed.extend([rf_engine::decide::PAY_AUTO, rf_engine::decide::PAY_CANCEL, rf_engine::decide::PAY_LIFE]);
        // somebody who decides for another player (a turn that is taken over) is shown that player's side of the table
        let mut eyes = vec![me];
        let outsider = me == NOBODY;
        if let Some(other) = message["board"]["me"].as_u64().filter(|o| *o as usize != seat) {
            eyes.push(PlayerId(other as u8));
        }
        for who in eyes {
            let shown = g.shown_to(who);
            for (i, c) in g.cards.iter().enumerate() {
                let id = CardId(i as u32);
                // (what the engine calls known to an outsider is every card outside hands, libraries and exile, face
                // down or not: no measure here)
                if c.token || c.owner == who || identified(g, who, id, &shown) || !outsider && g.knows_card(who, id) {
                    allowed.insert(c.whole.name.as_str());
                    allowed.insert(c.rules.name.as_str());
                    allowed.extend(c.whole.faces.iter().map(|f| f.name.as_str()));
                }
            }
        }
        // cards that a question offers from a library or hand (a search, a look at a hand) are shown to whoever chooses,
        // as Java does: they must be there, and face up
        let mut offered: HashSet<String> = HashSet::new();
        if let Some(cs) = message["choices"].as_array() {
            for c in cs {
                // two piles to choose between: the cards of each, which the chooser is shown
                if let Some(pile) = c["pile"].as_array() {
                    for name in pile.iter().filter_map(Value::as_str).filter(|n| !n.is_empty()) {
                        let in_game = |k: &rf_engine::state::Card| {
                            k.whole.name == name || k.whole.faces.iter().any(|f| f.name == name)
                        };
                        if !g.cards.iter().any(in_game) {
                            st.bad.push(format!("seat {seat}: {name} is in a pile and in no deck"));
                        }
                        offered.insert(name.to_owned());
                    }
                }
                if matches!(c["zone"].as_str(), Some("Library" | "Hand"))
                    && let Some(name) = c["face"]["name"].as_str()
                {
                    let there = g.cards.iter().any(|k| {
                        matches!(k.zone, Zone::Library | Zone::Hand) && k.whole.name == name && !k.face.is_down()
                    });
                    if !there {
                        st.bad.push(format!(
                            "seat {seat}: {name} is offered from a library or hand, and is not there face up"
                        ));
                    }
                    offered.insert(name.to_owned());
                }
            }
        }
        let found: Vec<String> = {
            let (re, _) = st.names.as_ref().unwrap();
            re.find_iter(&text)
                .filter(|m| stands_in(&text, m.as_str()))
                // half of a split card, in words ("Order on top of your library"): only the long names of halves count,
                // which are there to make the longest name win
                .filter(|m| m.as_str().contains(' ') || !st.halves.contains(m.as_str()))
                // an ability word that is also a card's name ("Disappear — At the beginning of...")
                .filter(|m| !text[m.end()..].starts_with(" — "))
                // the shield of a permanent that regenerates is called after it ("Walking Dead's Regeneration"), and what
                // it does is called "Regeneration" where somebody chooses between two of them
                .filter(|m| {
                    let before = &text[..m.start()];
                    let shield = ["'s ", "'s Regeneration: ", "'s Regeneration: Regeneration\",\"what\":\""];
                    m.as_str() != "Regeneration" || !shield.iter().any(|s| before.ends_with(s))
                })
                // what a player chose in the open, such as a basic land type ("Cy chooses Island", "You choose Forest"); secret choices are
                // logged as "chooses in secret" for the others
                .filter(|m| !text[..m.start()].ends_with(" chooses ") && !text[..m.start()].ends_with(" choose "))
                .map(|m| m.as_str().to_owned())
                .collect()
        };
        for name in found {
            let ok = allowed.contains(name.as_str())
                || offered.contains(&name)
                || st.public.contains(&name)
                || st.known[seat].contains(&name)
                || allowed.iter().any(|a| self.oracle.get(*a).is_some_and(|o| stands_in(o, &name)))
                // a keyword that is also a card's name ("Unearth")
                || allowed.iter().any(|a| self.keywords.get(*a).is_some_and(|k| stands_in(k, &name)));
            if !ok {
                let at = text.find(&name).unwrap_or(0);
                let around: String =
                    text.chars().skip(text[..at].chars().count().saturating_sub(60)).take(160).collect();
                let there: Vec<String> = g
                    .cards
                    .iter()
                    .filter(|k| k.whole.name == name)
                    .enumerate()
                    .map(|(n, k)| {
                        format!(
                            "{:?}/owner {}/down {}/known {:b} {:?}",
                            k.zone,
                            k.owner.0,
                            k.face.is_down(),
                            k.known,
                            n
                        )
                    })
                    .collect();
                let past: Vec<String> = g
                    .cards
                    .iter()
                    .enumerate()
                    .filter(|(_, k)| k.whole.name == name)
                    .map(|(i, _)| format!("{:?}", st.zones.get(&(i as u32))))
                    .collect();
                st.bad.push(format!(
                    "seat {seat} turn {} {kind}: the name {name} {there:?} zones {past:?} in ...{around}...",
                    g.turn
                ));
            }
        }
        // numbers
        let mut every: Vec<(u32, String)> = Vec::new();
        all_numbers(message, &mut every);
        for (n, at) in &every {
            if (*n as usize) < g.cards.len() {
                st.bad.push(format!("seat {seat} {kind}: the number {n} at {at} is the engine's"));
            }
        }
        let boards: Vec<&Value> = match kind {
            "ask" => vec![&message["board"]],
            "watch" => vec![&message["board"]],
            _ => vec![&message["view"]],
        };
        for board in boards {
            if board.is_null() || trial {
                continue;
            }
            match numbered(g, me, board) {
                Ok(list) => {
                    for (n, id) in list {
                        // the number of a place is the same for whatever lies there
                        if n >= 0x8000_0000 {
                            continue;
                        }
                        if let Some(old) = st.numbers[seat].insert(n, id.0)
                            && old != id.0
                        {
                            st.bad.push(format!("seat {seat}: number {n} was card {old} and is card {}", id.0));
                        }
                        let t = st.track.entry((seat, id.0)).or_default();
                        if t.last != Some(n) {
                            t.history.push(format!("t{} message uses number {n}", g.turn));
                        }
                        if t.flagged {
                            if t.last == Some(n) {
                                let c = g.card(id);
                                let name = c.whole.name.clone();
                                let what = format!(
                                    "{:?} down={} owner={} controller={} timestamp={}",
                                    c.zone,
                                    c.face.is_down(),
                                    c.owner.0,
                                    c.controller.0,
                                    c.timestamp
                                );
                                let history = st.track[&(seat, id.0)].history.clone();
                                st.bad.push(format!("seat {seat} turn {}: number {n} of {name} kept after the card was lost sight of ({what}) history {history:?}", g.turn));
                            } else {
                                t.flagged = false;
                                Self::bump(&mut st, "number renewed after losing sight");
                            }
                        }
                        let t = st.track.entry((seat, id.0)).or_default();
                        t.last = Some(n);
                    }
                }
                Err(e) => st.bad.push(format!("seat {seat} {kind}: the board does not read: {e}")),
            }
        }
        // what came up
        for (qi, q) in g.players.iter().enumerate() {
            if qi == seat {
                continue;
            }
            if q.hand.iter().any(|id| g.card(*id).zone == Zone::Hand && !identified(g, me, *id, &shown)) {
                Self::bump(&mut st, "their hand, hidden");
            }
            if q.hand.iter().any(|id| g.card(*id).zone == Zone::Hand && identified(g, me, *id, &shown)) {
                Self::bump(&mut st, "their hand card shown or seen");
            }
            if !q.library.is_empty() {
                Self::bump(&mut st, "their library, hidden");
            }
            if q.library.iter().any(|id| shown.binary_search(id).is_ok()) {
                Self::bump(&mut st, "top of their library shown");
            }
        }
        for c in &g.cards {
            if c.zone == Zone::Battlefield && c.face.is_down() && c.controller != me {
                Self::bump(&mut st, "their face-down permanent");
            }
            if c.zone == Zone::Battlefield && c.face.is_down() && c.controller == me {
                Self::bump(&mut st, "my face-down permanent");
            }
            if c.zone == Zone::Exile && c.face.is_down() {
                Self::bump(&mut st, "face-down exile");
            }
            if c.zone == Zone::Battlefield
                && !c.token
                && c.rules.name != c.whole.name
                && !c.face.is_down()
                && !c.rules.name.is_empty()
            {
                Self::bump(&mut st, "a clone or changed card");
            }
        }
        if kind == "ask" {
            let asks = message["asks"].as_str().unwrap_or("");
            if matches!(asks, "ScryTop" | "ScryBottom" | "Surveil") {
                Self::bump(&mut st, "scry or surveil");
            }
            let from_hidden = message["choices"].as_array().is_some_and(|cs| {
                cs.iter().any(|c| matches!(c["zone"].as_str(), Some("Library" | "Hand")) && c["face"].is_object())
            });
            if from_hidden {
                Self::bump(&mut st, "cards offered from a library or hand");
            }
        }
    }
}
