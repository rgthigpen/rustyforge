//! Better cards for a deck, from strictly-better.com. The builder's "Upgrade" asks the site, once, when the person
//! clicks it: the whole deck goes to `POST /api/decks/upgrades` (the site stores nothing), and for the card the person
//! looks at, `GET /api/cards/:id` says row by row what changes.
//!
//! The site is not the judge of what may be played here: whatever it answers is cut down to the cards the engine can
//! play and the deck's format allows by RustyForge's own rules (`ours`), and in a Commander deck to the commander's
//! colours. The site has been seen to call Command Tower legal in Modern.
//!
//! Every write to the site needs a CSRF token (`GET /api/auth/csrf`, which also sets the session cookie that goes back
//! with it). The cookie is kept by hand for the one request that needs it: nothing else here uses cookies.

use std::time::Duration;

use serde_json::{Value, json};

use crate::builder::Draft;
use crate::decks::Line;
use crate::formats::Kind;
use crate::world::World;

/// Where the site is.
pub const SITE: &str = "https://strictly-better.com";
/// How long the site has to answer one request: it takes about 15 seconds for a Commander deck.
const WAIT: Duration = Duration::from_secs(60);
/// The most the site's answers may be, in bytes: far more than a deck of 250 cards makes.
const MOST: u64 = 8 << 20;
/// What the site shows for a card at most, as it does.
const MOST_UPGRADES: usize = 6;

/// Talks to the site (or, in the tests, to a server of the test's own).
pub struct Client {
    agent: ureq::Agent,
    base: String,
}

impl Client {
    /// The site itself, saying only which program asks.
    pub fn site() -> Self {
        Self::at(SITE, concat!("RustyForge/", env!("CARGO_PKG_VERSION")))
    }

    pub fn at(base: &str, user_agent: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .user_agent(user_agent)
            .http_status_as_error(false)
            .timeout_global(Some(WAIT))
            .build();
        Self { agent: config.into(), base: base.trim_end_matches('/').to_owned() }
    }

    fn read(response: ureq::http::Response<ureq::Body>) -> Result<Value, String> {
        let status = response.status().as_u16();
        let mut text = String::new();
        let body = response.into_body().with_config().limit(MOST).read_to_string();
        if let Ok(t) = body {
            text = t;
        }
        if status != 200 {
            return Err(format!("strictly-better.com answered {status}"));
        }
        serde_json::from_str(&text).map_err(|_| "strictly-better.com answered with something else".to_owned())
    }

    /// The session's cookie and the token that goes with it.
    fn session(&self) -> Result<(String, String), String> {
        let response = self
            .agent
            .get(&format!("{}/api/auth/csrf", self.base))
            .header("Accept", "application/json")
            .call()
            .map_err(|e| e.to_string())?;
        let cookie = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok()?.split(';').next().map(|c| c.trim().to_owned()))
            .filter(|c| c.contains('='))
            .collect::<Vec<_>>()
            .join("; ");
        let token = Self::read(response)?.get("token").and_then(Value::as_str).map(str::to_owned);
        Ok((cookie, token.ok_or("strictly-better.com gave no token")?))
    }

    /// The better cards of every card of a decklist (MTGO text) in a format of the site's. Returns the site's answer.
    pub fn upgrades(&self, decklist: &str, format: &str) -> Result<Value, String> {
        let (cookie, token) = self.session()?;
        let body = json!({ "decklist": decklist, "format": format }).to_string();
        let response = self
            .agent
            .post(&format!("{}/api/decks/upgrades", self.base))
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .header("Cookie", &cookie)
            .header("X-CSRF-Token", &token)
            .send(body.as_str())
            .map_err(|e| e.to_string())?;
        Self::read(response)
    }

    /// A card with the cards that are better than it, and what each changes. `id` is the site's.
    pub fn card(&self, id: &str, format: &str) -> Result<Value, String> {
        // an id goes into the address: only what an id is made of
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("not a card of the site".into());
        }
        let response = self
            .agent
            .get(&format!("{}/api/cards/{id}?format={format}", self.base))
            .header("Accept", "application/json")
            .call()
            .map_err(|e| e.to_string())?;
        Self::read(response)
    }
}

/// The site's name for the format a deck is played in, or `None` if there is none that suits: a deck for any format,
/// or one made of a draft, a sealed pool or a cube. Tiny Leaders has no format there and asks as Commander (the
/// mana value rule is ours to check); Duel Commander is the site's `duel`.
pub fn site_format(d: &Draft) -> Option<&'static str> {
    if d.limited || d.cube {
        return None;
    }
    Some(match d.kind() {
        Kind::Duel | Kind::FreeForAll => {
            return ["standard", "pioneer", "modern", "legacy", "vintage", "pauper", "historic"]
                .into_iter()
                .find(|f| f.eq_ignore_ascii_case(&d.format));
        }
        Kind::Commander | Kind::TinyLeaders => "commander",
        Kind::Brawl => "brawl",
        Kind::Oathbreaker => "oathbreaker",
        Kind::DuelCommander => "duel",
    })
}

/// The deck as the site reads a list: main, then the sideboard and the commanders under their words.
pub fn decklist(d: &Draft) -> String {
    let mut out = String::new();
    let mut part = |title: Option<&str>, lines: &[Line]| {
        let lines: Vec<&Line> = lines.iter().filter(|l| l.count > 0).collect();
        if lines.is_empty() {
            return;
        }
        if let Some(t) = title {
            out += &format!("\n{t}\n");
        }
        for l in lines {
            out += &format!("{} {}\n", l.count, l.name);
        }
    };
    part(None, &d.main);
    part(Some("Sideboard"), &d.side);
    if d.kind().commander() {
        part(Some("Commander"), &d.commander);
    }
    out
}

/// A card of the deck that has better cards: the deck's name for it, the site's id of it, and its better cards
/// (names as RustyForge has them) with the tier of each, `s` for strictly better and `c` for better in some decks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub base: String,
    pub id: String,
    pub ups: Vec<(String, char)>,
}

fn front(name: &str) -> String {
    name.split(" // ").next().unwrap_or(name).trim().to_lowercase()
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || front(a) == front(b)
}

fn tier(t: &str) -> Option<char> {
    match t {
        "strictly_better" => Some('s'),
        "conditionally_better" => Some('c'),
        _ => None,
    }
}

/// What the site answered for a deck, cut down to what may be offered. `deck` is every name in it; `ours` says what a
/// name of the site is here, if it is a card RustyForge plays and the deck's rules allow, and `None` if not.
pub fn pick(reply: &Value, deck: &[String], ours: &dyn Fn(&str) -> Option<String>) -> Vec<Found> {
    let mut out = Vec::new();
    for r in reply.get("results").and_then(Value::as_array).into_iter().flatten() {
        let (Some(name), Some(id)) = (r["card"]["name"].as_str(), r["card"]["id"].as_str()) else { continue };
        let Some(base) = deck.iter().find(|n| same(n, name)) else { continue };
        let mut ups: Vec<(String, char)> = Vec::new();
        for u in r["upgrades"].as_array().into_iter().flatten() {
            let (Some(n), Some(t)) = (u["name"].as_str(), u["tier"].as_str().and_then(tier)) else { continue };
            let Some(mine) = ours(n) else { continue };
            if deck.iter().any(|d| same(d, &mine)) || ups.iter().any(|(u, _)| same(u, &mine)) {
                continue;
            }
            if ups.len() < MOST_UPGRADES {
                ups.push((mine, t));
            }
        }
        if !ups.is_empty() {
            out.push(Found { base: base.clone(), id: id.to_owned(), ups });
        }
    }
    out
}

/// What a card's page says changes with each better card, by RustyForge's name for it: its tier and its rows, each
/// `[direction, field, old, new]` with `up` for better and `down` for worse.
pub fn rows(reply: &Value, ours: &dyn Fn(&str) -> Option<String>) -> Value {
    let mut out = serde_json::Map::new();
    for (key, t) in [("strictlyBetter", 's'), ("conditionallyBetter", 'c')] {
        for e in reply.get(key).and_then(Value::as_array).into_iter().flatten() {
            let Some(name) = e["card"]["name"].as_str().and_then(ours) else { continue };
            let text = |v: &Value| match v {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            let list: Vec<Value> = e["diffRows"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| {
                    let dir = r["dir"].as_str().filter(|d| matches!(*d, "up" | "down"))?;
                    Some(json!([dir, text(&r["field"]), text(&r["old"]), text(&r["new"])]))
                })
                .collect();
            out.entry(name).or_insert_with(|| json!({ "tier": t.to_string(), "rows": list }));
        }
    }
    Value::Object(out)
}

/// What a name of the site is here, if the deck may have it: a card the engine plays, that the deck's format allows,
/// and in a Commander deck that sits inside the commander's colours.
pub fn ours<'a>(world: &'a World, d: &'a Draft) -> impl Fn(&str) -> Option<String> + 'a {
    let ix = world.index();
    let kind = d.kind();
    let rules = kind.rules();
    let format = world.format(&d.format);
    // Oathbreaker's colours are the oathbreaker's, which is the first of its two
    let leaders = if kind == Kind::Oathbreaker { &d.commander[..d.commander.len().min(1)] } else { &d.commander[..] };
    let identity = (kind.commander() && !leaders.is_empty())
        .then(|| leaders.iter().filter_map(|l| ix.get(&l.name)).fold(0u8, |c, it| c | it.identity));
    move |name| {
        let item = ix.get(name)?;
        if !item.playable {
            return None;
        }
        let card = world.cards.get(&item.name).or_else(|| world.cards.get(&front(&item.name)))?;
        if kind.commander() {
            if !rules.legal_card(card, &world.cards, &world.formats) {
                return None;
            }
            if identity.is_some_and(|id| item.identity & !id != 0) {
                return None;
            }
        } else {
            let f = format?;
            if f.banned.contains(&card.name) || !f.allows(&world.cards, &card.name) {
                return None;
            }
        }
        Some(item.name.clone())
    }
}

/// The names of a deck's cards, every place.
fn names(d: &Draft) -> Vec<String> {
    let commanders = if d.kind().commander() { &d.commander[..] } else { &[] };
    d.main.iter().chain(&d.side).chain(commanders).map(|l| l.name.clone()).collect()
}

/// Asks the site for the better cards of a deck: `{ found: [{ name, id, ups: [{ name, tier }] }], cards }` where
/// `cards` shows every card named, as the search does. The commanders have none of their own.
pub fn ask(world: &World, d: &Draft, client: &Client) -> Result<Value, String> {
    let format = site_format(d).ok_or("This deck has no format")?;
    let reply = client.upgrades(&decklist(d), format)?;
    let found = pick(&reply, &names(d), &ours(world, d));
    let ix = world.index();
    let mut cards = serde_json::Map::new();
    for name in found.iter().flat_map(|f| std::iter::once(&f.base).chain(f.ups.iter().map(|(n, _)| n))) {
        if let Some(item) = ix.get(name) {
            cards.entry(name.clone()).or_insert_with(|| ix.card_json(item, None));
        }
    }
    let found: Vec<Value> = found
        .iter()
        .filter(|f| !d.commander.iter().any(|l| l.name == f.base))
        .map(|f| {
            let ups: Vec<Value> = f.ups.iter().map(|(n, t)| json!({ "name": n, "tier": t.to_string() })).collect();
            json!({ "name": f.base, "id": f.id, "ups": ups })
        })
        .collect();
    Ok(json!({ "found": found, "cards": cards }))
}

/// What changes with each better card of one card of the deck (`id` as `ask` gave it).
pub fn explain(world: &World, d: &Draft, id: &str, client: &Client) -> Result<Value, String> {
    let format = site_format(d).ok_or("This deck has no format")?;
    let reply = client.card(id, format)?;
    Ok(rows(&reply, &ours(world, d)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    fn line(count: usize, name: &str) -> Line {
        Line::new(count, name)
    }

    fn burn() -> Draft {
        Draft {
            name: "Burn".into(),
            kind: "duel".into(),
            format: "Modern".into(),
            main: vec![line(4, "Lightning Bolt"), line(4, "Monastery Swiftspear")],
            side: vec![line(3, "Path to Exile")],
            ..Draft::default()
        }
    }

    #[test]
    fn the_site_names_the_format() {
        let mut d = burn();
        assert_eq!(site_format(&d), Some("modern"));
        d.format = "Any".into();
        assert_eq!(site_format(&d), None);
        d.format = "Historic".into();
        assert_eq!(site_format(&d), Some("historic"));
        d.limited = true;
        assert_eq!(site_format(&d), None);
        let named = |kind: &str| Draft { kind: kind.into(), ..Draft::default() };
        assert_eq!(site_format(&named("commander")), Some("commander"));
        assert_eq!(site_format(&named("tiny")), Some("commander"));
        assert_eq!(site_format(&named("duelcmd")), Some("duel"));
        assert_eq!(site_format(&named("brawl")), Some("brawl"));
        assert_eq!(site_format(&named("oathbreaker")), Some("oathbreaker"));
        let cube = Draft { cube: true, ..burn() };
        assert_eq!(site_format(&cube), None);
    }

    #[test]
    fn the_decklist_has_its_sections() {
        let mut d = burn();
        assert_eq!(decklist(&d), "4 Lightning Bolt\n4 Monastery Swiftspear\n\nSideboard\n3 Path to Exile\n");
        // a constructed deck has no commander section, a Commander deck has
        d.commander = vec![line(1, "Edgar Markov")];
        assert!(!decklist(&d).contains("Commander"));
        d.kind = "commander".into();
        assert!(decklist(&d).ends_with("\nCommander\n1 Edgar Markov\n"));
    }

    fn reply() -> Value {
        json!({
            "source": "mtgo", "format": "modern", "colorIdentity": null,
            "results": [
                { "card": { "id": "b1", "name": "Monastery Swiftspear" }, "upgrades": [
                    { "id": "u1", "name": "Rabbit Battery", "tier": "strictly_better", "source": "algorithm" },
                    { "id": "u2", "name": "Command Tower", "tier": "conditionally_better", "source": "community" },
                    { "id": "u3", "name": "Lightning Bolt", "tier": "strictly_better", "source": "algorithm" },
                    { "id": "u4", "name": "Rabbit Battery", "tier": "conditionally_better", "source": "community" },
                    { "id": "u5", "name": "Some Card", "tier": "odd", "source": "community" } ] },
                { "card": { "id": "b2", "name": "Fire // Ice" }, "upgrades": [
                    { "id": "u6", "name": "Command Tower", "tier": "strictly_better", "source": "community" } ] },
                { "card": { "id": "b3", "name": "Not In The Deck" }, "upgrades": [
                    { "id": "u7", "name": "Rabbit Battery", "tier": "strictly_better", "source": "community" } ] },
            ],
            "unresolved": [], "unreadable": [], "truncated": 0
        })
    }

    /// What a Modern deck of RustyForge allows, as far as these cards go: everything but Command Tower, which the
    /// site wrongly calls legal there (the real rule is tested against the cards in tests/upgrade.rs).
    fn modern(name: &str) -> Option<String> {
        (name != "Command Tower").then(|| name.to_owned())
    }

    #[test]
    fn only_what_is_ours_and_new_is_offered() {
        let deck: Vec<String> =
            ["Lightning Bolt", "Monastery Swiftspear", "Fire", "Path to Exile"].map(String::from).into();
        let found = pick(&reply(), &deck, &modern);
        // Command Tower is cut, so is a card the deck has, a repeat, an unknown tier and a card that is not in the deck
        assert_eq!(
            found,
            vec![Found {
                base: "Monastery Swiftspear".into(),
                id: "b1".into(),
                ups: vec![("Rabbit Battery".into(), 's')]
            }]
        );
        // the half of a split card the deck names is found by its front
        let loose = pick(&reply(), &deck, &|n: &str| Some(n.to_owned()));
        assert_eq!(loose.len(), 2);
        assert_eq!(loose[1].base, "Fire");
        assert_eq!(loose[1].ups, vec![("Command Tower".to_owned(), 's')]);
        // never more than six
        let many: Vec<Value> =
            (0..9).map(|i| json!({ "name": format!("Card {i}"), "tier": "strictly_better" })).collect();
        let big = json!({ "results": [{ "card": { "id": "x", "name": "Lightning Bolt" }, "upgrades": many }] });
        assert_eq!(pick(&big, &deck, &|n: &str| Some(n.to_owned()))[0].ups.len(), 6);
        // an answer that is not what was expected offers nothing
        assert!(pick(&json!({ "error": "no" }), &deck, &modern).is_empty());
    }

    #[test]
    fn the_rows_of_a_card_page() {
        let page = json!({
            "card": { "name": "Monastery Swiftspear" },
            "strictlyBetter": [
                { "card": { "name": "Rabbit Battery" }, "diffRows": [
                    { "dir": "down", "field": "TOUGHNESS", "old": "2", "new": "1" },
                    { "dir": "up", "field": "ADDS", "old": null, "new": "haste" },
                    { "dir": "sideways", "field": "X", "old": "", "new": "" } ] },
                { "card": { "name": "Command Tower" }, "diffRows": [] } ],
            "conditionallyBetter": [ { "card": { "name": "Soul-Scar Mage" }, "diffRows": [
                { "dir": "up", "field": "MANA VALUE", "old": 2, "new": 1 } ] } ],
            "upgradeOver": []
        });
        let r = rows(&page, &modern);
        assert_eq!(
            r["Rabbit Battery"],
            json!({ "tier": "s", "rows": [["down", "TOUGHNESS", "2", "1"], ["up", "ADDS", "", "haste"]] })
        );
        assert_eq!(r["Soul-Scar Mage"], json!({ "tier": "c", "rows": [["up", "MANA VALUE", "2", "1"]] }));
        assert!(r.get("Command Tower").is_none());
    }

    /// A site of the test's own: it hands out a token and a session cookie, and answers the deck only to a request
    /// that sends both back. What it was asked is kept.
    /// A request: its first line, its headers and its body.
    type Seen = (String, HashMap<String, String>, String);

    struct Site {
        base: String,
        seen: Arc<Mutex<Vec<Seen>>>,
    }

    fn site(answer: fn(&str) -> (u16, String)) -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                // until the head and as much body as it says
                let (head, body) = loop {
                    let n = stream.read(&mut chunk).unwrap_or(0);
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).into_owned();
                    if let Some((h, b)) = text.split_once("\r\n\r\n") {
                        let want = h
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if b.len() >= want || n == 0 {
                            break (h.to_owned(), b.to_owned());
                        }
                    } else if n == 0 {
                        return;
                    }
                };
                let mut lines = head.lines();
                let request = lines.next().unwrap_or("").to_owned();
                let headers: HashMap<String, String> = lines
                    .filter_map(|l| l.split_once(':').map(|(k, v)| (k.to_lowercase(), v.trim().to_owned())))
                    .collect();
                log.lock().unwrap().push((request.clone(), headers.clone(), body.clone()));
                let path = request.split(' ').nth(1).unwrap_or("").to_owned();
                let (status, text, cookie) = if path == "/api/auth/csrf" {
                    (
                        200,
                        json!({ "token": "t0k3n" }).to_string(),
                        "Set-Cookie: sb.sid=s%3Aabc; Path=/; HttpOnly; SameSite=Lax\r\nSet-Cookie: other=1; Path=/\r\n",
                    )
                } else if request.starts_with("POST")
                    && (headers.get("x-csrf-token").map(String::as_str) != Some("t0k3n")
                        || headers.get("cookie").is_none_or(|c| !c.contains("sb.sid=s%3Aabc")))
                {
                    (403, json!({ "code": "csrf" }).to_string(), "")
                } else {
                    let (s, t) = answer(&path);
                    (s, t, "")
                };
                let out = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{cookie}\r\n{text}",
                    text.len()
                );
                let _ = stream.write_all(out.as_bytes());
            }
        });
        Site { base, seen }
    }

    fn client(site: &Site) -> Client {
        Client::at(&site.base, "RustyForge/test")
    }

    #[test]
    fn the_deck_goes_with_the_token_and_the_cookie() {
        let s = site(|_| (200, reply().to_string()));
        let answer = client(&s).upgrades("4 Lightning Bolt\n", "modern").unwrap();
        assert_eq!(answer["results"].as_array().unwrap().len(), 3);
        let seen = s.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert!(seen[0].0.starts_with("GET /api/auth/csrf"));
        let (request, headers, body) = &seen[1];
        assert!(request.starts_with("POST /api/decks/upgrades"));
        assert_eq!(headers["x-csrf-token"], "t0k3n");
        // the cookies the site set go back, and nothing else is sent of the person
        assert_eq!(headers["cookie"], "sb.sid=s%3Aabc; other=1");
        assert_eq!(headers["user-agent"], "RustyForge/test");
        assert!(headers["content-type"].starts_with("application/json"));
        assert_eq!(
            serde_json::from_str::<Value>(body).unwrap(),
            json!({ "decklist": "4 Lightning Bolt\n", "format": "modern" })
        );
    }

    #[test]
    fn a_site_that_fails_is_an_error() {
        let s = site(|_| (500, "{}".into()));
        assert!(client(&s).upgrades("1 Island\n", "modern").unwrap_err().contains("500"));
        let odd = site(|_| (200, "not json".into()));
        assert!(client(&odd).upgrades("1 Island\n", "modern").is_err());
        // nobody there at all
        let gone = Client::at("http://127.0.0.1:1", "RustyForge/test");
        assert!(gone.upgrades("1 Island\n", "modern").is_err());
        assert!(gone.card("abc", "modern").is_err());
    }

    #[test]
    fn a_card_page_is_asked_by_its_id_only() {
        let s = site(|_| (200, json!({ "strictlyBetter": [] }).to_string()));
        client(&s).card("0a1b-2c", "pauper").unwrap();
        assert!(s.seen.lock().unwrap()[0].0.starts_with("GET /api/cards/0a1b-2c?format=pauper"));
        // an id that is not one never reaches the address
        for bad in ["", "a/b", "a?b", "../x", "a b"] {
            assert!(client(&s).card(bad, "modern").is_err(), "{bad}");
        }
        assert_eq!(s.seen.lock().unwrap().len(), 1);
    }
}
