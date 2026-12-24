//! What the tests of games over the internet share: the cards, decks, rooms and bots.
#![allow(dead_code)]

pub mod watchdog;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use forge_app::deckgen::{self, Pool};
use forge_app::decks::Deck;
use forge_app::formats::Kind;
use forge_app::online::bot::{self, Options, Report};
use forge_app::online::net::Link;
use forge_app::online::room::{Config, Server};
use forge_app::online::table::Spy;
use forge_app::setup::Settings;
use forge_app::world::World;
use forge_engine::rng::JavaRandom;

/// Where Forge's cards are, if they are here.
pub fn res() -> Option<PathBuf> {
    let from_env = std::env::var_os("FORGE_RES").map(PathBuf::from);
    let above = || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|d| d.join("forge/forge-gui/res"));
    from_env
        .or_else(|| above().find(|p| p.is_dir()))
        .filter(|p| p.join("cardsfolder").exists() || p.join("cardsfolder.pack").exists())
}

pub fn world() -> Option<Arc<World>> {
    static WORLD: OnceLock<Option<Arc<World>>> = OnceLock::new();
    WORLD
        .get_or_init(|| {
            let res = res()?;
            let world = Arc::new(World::load(&res).ok()?);
            world.playable();
            Some(world)
        })
        .clone()
}

/// A deck of the sort of game, made from a seed: different seeds give decks that share hardly a card.
pub fn deck(world: &World, kind: Kind, seed: i64) -> Deck {
    let rng = JavaRandom::new(seed);
    let playable = |name: &str| world.can_play(name);
    let pool = Pool { cards: &world.cards, formats: &world.formats, playable: &playable, for_ai: false };
    if kind.commander() {
        let empty = deckgen::Matrix::new();
        deckgen::commander_deck(&pool, kind, deckgen::Leading::Random, &empty, &world.brackets, 5, &rng)
            .expect("a deck")
    } else {
        deckgen::color_deck(&pool, None, &rng)
    }
}

/// The text of a deck that the room will take: the next seed is tried until the world has nothing against it.
pub fn deck_text(world: &World, kind: Kind, seed: i64) -> String {
    (0..50)
        .map(|k| deck(world, kind, seed + k * 1_000_003))
        .find(|d| world.problem(kind, None, d).is_none())
        .expect("a deck that fits")
        .text()
}

pub fn config(kind: Kind, people: usize, computers: &[&str], games: u32, spy: Option<Arc<dyn Spy>>) -> Config {
    let settings = Settings { pace: "at once".into(), ..Settings::default() };
    Config {
        kind,
        format: "Any".into(),
        games,
        planechase: false.into(),
        people,
        computers: computers.iter().map(|s| (*s).to_owned()).collect(),
        settings,
        spy,
        key: None,
    }
}

/// A room in memory with these people, each a bot with its own deck. Returns what each bot reported.
pub fn play(
    world: &Arc<World>,
    cfg: Config,
    names: &[&str],
    seed: i64,
    tweak: impl Fn(usize, &mut Options),
    host: impl FnOnce(&Server, &[Arc<dyn Link>]),
) -> (Vec<Report>, Server) {
    let kind = cfg.kind;
    let server = Server::start(Arc::clone(world), None, cfg, None).expect("a room");
    server.lock().auto = true;
    let links: Vec<Arc<dyn Link>> =
        names.iter().map(|n| Arc::new(server.gateway.memory.join(n)) as Arc<dyn Link>).collect();
    host(&server, &links);
    let mut handles = Vec::new();
    for (i, link) in links.iter().enumerate() {
        let deck = deck_text(world, kind, seed * 100 + i as i64);
        let mut o = Options::new(names[i], &deck, (seed * 7 + i as i64) as u64);
        o.patience = Duration::from_secs(90);
        o.reads_log = true;
        tweak(i, &mut o);
        let link = Arc::clone(link);
        handles.push(std::thread::spawn(move || bot::run(link, o)));
    }
    let reports = handles.into_iter().map(|h| h.join().expect("a bot")).collect();
    (reports, server)
}

pub fn shared<T>(v: T) -> Arc<Mutex<T>> {
    Arc::new(Mutex::new(v))
}

/// What decks can be heavy on, for the situations in which something hidden might leak: what to find in the cards'
/// text, and a name for the count.
pub const THEMES: [(&str, &[&str]); 13] = [
    ("morph", &["Morph", "Megamorph"]),
    ("manifest", &["manifest"]),
    ("disguise", &["Disguise", "Cloak"]),
    ("foretell", &["Foretell"]),
    ("facedown-exile", &["face down"]),
    ("scry", &["Scry", "Surveil"]),
    ("tutor", &["Search your library"]),
    ("hand", &["opponent's hand", "reveal your hand", "reveals their hand", "Reveal a card"]),
    ("look-top", &["Look at the top", "look at the top"]),
    ("their-library", &["opponent's library", "target player's library"]),
    ("bounce", &["to its owner's hand", "to their owner's hand", "owner's hand"]),
    ("clone", &["copy of", "becomes a copy"]),
    ("top-revealed", &["top card of your library revealed", "top card of their library", "Play with the top card"]),
];

/// A deck of two colors and some themes: its non-land cards are those that fit the themes first, two of each.
pub fn themed_deck(world: &World, seed: u64) -> String {
    use forge_cards::CoreType;
    let rng = JavaRandom::new(seed as i64);
    let colors: Vec<u8> = {
        let a = rng.below(5);
        let mut b = rng.below(5);
        if b == a {
            b = (a + 1 + rng.below(4)) % 5;
        }
        vec![a as u8, b as u8]
    };
    let mask: u8 = colors.iter().fold(0, |m, c| m | (1 << c));
    let themes = [THEMES[seed as usize % THEMES.len()], THEMES[(seed as usize / 3 + 5) % THEMES.len()]];
    let mut pool: Vec<(usize, &str)> = world
        .cards
        .all
        .iter()
        .filter(|c| !c.core.contains(&CoreType::Land) && c.identity.0 & !mask == 0 && world.can_play(&c.name))
        .filter(|c| !c.no_random)
        .map(|c| {
            let hits = themes
                .iter()
                .filter(|(_, words)| {
                    words.iter().any(|w| c.oracle.contains(w) || c.keywords.iter().any(|k| k.contains(w)))
                })
                .count();
            (hits, c.name.as_str())
        })
        .collect();
    // a stable order, then by theme, with chance among those that fit equally well
    pool.sort_by(|a, b| a.1.cmp(b.1));
    let mut shuffled: Vec<(usize, &str)> = Vec::new();
    while !pool.is_empty() {
        shuffled.push(pool.swap_remove(rng.below(pool.len())));
    }
    shuffled.sort_by_key(|(hits, _)| std::cmp::Reverse(*hits));
    let basics = ["Plains", "Island", "Swamp", "Mountain", "Forest"];
    let mut text = String::from("[metadata]\nName=Themed\n[Main]\n");
    for (_, name) in shuffled.iter().take(18) {
        text += &format!("2 {name}\n");
    }
    text += &format!("12 {}\n12 {}\n", basics[colors[0] as usize], basics[colors[1] as usize]);
    text
}

/// A room in memory, with its people not yet playing.
pub struct Rig {
    pub server: Server,
    pub links: Vec<Arc<forge_app::online::net::MemLink>>,
    pub kind: Kind,
    pub world: Arc<World>,
}

impl Rig {
    pub fn new(world: &Arc<World>, cfg: Config, names: &[&str]) -> Self {
        let kind = cfg.kind;
        let server = Server::start(Arc::clone(world), None, cfg, None).expect("a room");
        server.lock().auto = true;
        let links = names.iter().map(|n| Arc::new(server.gateway.memory.join(n))).collect();
        Self { server, links, kind, world: Arc::clone(world) }
    }

    /// Starts a bot for each person; `tweak` changes its options.
    pub fn bots(&self, seed: i64, tweak: impl Fn(usize, &mut Options)) -> Vec<std::thread::JoinHandle<Report>> {
        self.links
            .iter()
            .enumerate()
            .map(|(i, link)| {
                let deck = deck_text(&self.world, self.kind, seed * 100 + i as i64);
                let mut o = Options::new(&format!("bot{i}"), &deck, (seed * 7 + i as i64) as u64);
                o.patience = Duration::from_secs(90);
                o.reads_log = true;
                tweak(i, &mut o);
                let link: Arc<dyn Link> = link.clone();
                std::thread::spawn(move || bot::run(link, o))
            })
            .collect()
    }
}

pub fn finish(handles: Vec<std::thread::JoinHandle<Report>>) -> Vec<Report> {
    handles.into_iter().map(|h| h.join().expect("a bot")).collect()
}

/// A person that is not a bot: its events come on a channel, and it sends what it likes.
pub struct Raw {
    pub client: forge_app::online::client::Client,
    pub events: std::sync::mpsc::Receiver<forge_app::online::client::Event>,
    pub link: Arc<forge_app::online::net::MemLink>,
}

pub fn raw(server: &Server, name: &str) -> Raw {
    raw_as(server, name, None)
}

/// A person who says it was here before, with the token it had then.
pub fn raw_as(server: &Server, name: &str, token: Option<String>) -> Raw {
    let link = Arc::new(server.gateway.memory.join(name));
    let (tx, events) = std::sync::mpsc::channel();
    let client = forge_app::online::client::Client::start_as(link.clone() as Arc<dyn Link>, token, move |ev, _| {
        let _ = tx.send(ev);
    })
    .expect("a client");
    Raw { client, events, link }
}

/// What a driven person saw.
#[derive(Default)]
pub struct Seen {
    pub asks: u32,
    pub away_watches: u32,
    pub token: Option<String>,
    pub overs: Vec<serde_json::Value>,
    pub ended: String,
    pub room: Option<forge_app::online::proto::RoomView>,
}

/// A person played by a brain: sends its deck, says it is ready, answers every question. Ends when the match is over or
/// it is out of the room. `with` sees every event first.
pub fn drive(
    raw: Raw,
    deck: String,
    seed: u64,
    with: impl Fn(&forge_app::online::client::Event) + Send + 'static,
) -> (Arc<Mutex<Seen>>, std::thread::JoinHandle<Raw>) {
    drive_with(raw, deck, seed, move |ev, _| with(ev))
}

/// [`drive`], where `with` also gets the person's client, to send what it likes, and is called every tenth of a second
/// when nothing comes.
pub fn drive_with(
    raw: Raw,
    deck: String,
    seed: u64,
    with: impl Fn(&forge_app::online::client::Event, &forge_app::online::client::Client) + Send + 'static,
) -> (Arc<Mutex<Seen>>, std::thread::JoinHandle<Raw>) {
    use forge_app::online::client::Event;
    let seen = shared(Seen::default());
    let mine = Arc::clone(&seen);
    let handle = std::thread::spawn(move || {
        let mut brain = forge_app::online::robot::Brain::new(seed);
        let mut last_q = 0;
        loop {
            let mut waited = 0;
            let ev = loop {
                match raw.events.recv_timeout(Duration::from_millis(100)) {
                    Ok(ev) => break Some(ev),
                    Err(_) if waited < 600 => {
                        waited += 1;
                        with(&Event::Back, &raw.client);
                    }
                    Err(_) => break None,
                }
            };
            let Some(ev) = ev else {
                mine.lock().unwrap().ended = "nothing came".into();
                break;
            };
            with(&ev, &raw.client);
            let mut s = mine.lock().unwrap();
            match ev {
                Event::Welcome { token, .. } => {
                    s.token = Some(token);
                    drop(s);
                    raw.client.deck(&deck);
                }
                Event::Verdict { ok, .. } => {
                    drop(s);
                    if ok {
                        raw.client.ready(true);
                    }
                }
                Event::Room(r) => {
                    let mine_seat = r.you.and_then(|i| r.seats.get(i));
                    let again = matches!(r.phase.as_str(), "between" | "lobby")
                        && mine_seat.is_some_and(|x| !x.ready && x.deck_ok);
                    let over = r.phase == "over";
                    s.room = Some(r);
                    if over {
                        s.ended = "the match is over".into();
                        break;
                    }
                    drop(s);
                    if again {
                        raw.client.ready(true);
                    }
                }
                Event::Ask(ask) => {
                    let q = ask["q"].as_u64().unwrap_or(0);
                    if q != last_q {
                        last_q = q;
                        s.asks += 1;
                        drop(s);
                        raw.client.answer(q, brain.answer(&ask));
                    }
                }
                Event::Watch(w) => {
                    if w["away"].as_array().is_some_and(|a| !a.is_empty()) {
                        s.away_watches += 1;
                    }
                }
                Event::Over(o) => s.overs.push(o),
                Event::Gone(why) => {
                    s.ended = format!("gone: {why}");
                    break;
                }
                Event::Closed(why) => {
                    s.ended = format!("closed: {why}");
                    break;
                }
                _ => {}
            }
        }
        raw
    });
    (seen, handle)
}

/// Waits until `ok` holds of what was seen, or `secs` pass.
pub fn until(seen: &Arc<Mutex<Seen>>, secs: u64, ok: impl Fn(&Seen) -> bool) -> bool {
    let end = std::time::Instant::now() + Duration::from_secs(secs);
    while std::time::Instant::now() < end {
        if ok(&seen.lock().unwrap()) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    false
}

impl Raw {
    /// The next event that `pick` is interested in, within ten seconds.
    pub fn wait<T>(&self, mut pick: impl FnMut(&forge_app::online::client::Event) -> Option<T>) -> Option<T> {
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
            match self.events.recv_timeout(left) {
                Ok(ev) => {
                    if let Some(t) = pick(&ev) {
                        return Some(t);
                    }
                }
                Err(_) => return None,
            }
        }
        None
    }
}
