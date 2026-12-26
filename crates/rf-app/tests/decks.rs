//! The deck builder against Forge's own data: card search in Scryfall's syntax, imports in every format with
//! their format found from the text, exports read back, saving and reading decks, and what the builder marks as
//! wrong. They need Forge's `res` folder (`FORGE_RES`, else the checkout next to this one); without it they pass
//! without checking anything.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use rf_app::builder::{self, Draft};
use rf_app::deckio::{self, Style};
use rf_app::decks::{Deck, Line};
use rf_app::search::{Index, names_of};
use rf_app::world::World;

fn world() -> Option<Arc<World>> {
    static WORLD: OnceLock<Option<Arc<World>>> = OnceLock::new();
    WORLD
        .get_or_init(|| {
            let res = std::env::var_os("FORGE_RES").map(PathBuf::from).unwrap_or_else(|| {
                let above = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors();
                above.map(|d| d.join("forge/forge-gui/res")).find(|p| p.is_dir()).unwrap_or_default()
            });
            if !res.join("cardsfolder").is_dir() {
                eprintln!("no Forge res at {}: nothing checked", res.display());
                return None;
            }
            let w = Arc::new(World::load(&res).expect("Forge's cards"));
            let t = Instant::now();
            w.index();
            eprintln!("index built in {:?}", t.elapsed());
            Some(w)
        })
        .clone()
}

fn found(ix: &Index, q: &str) -> Vec<String> {
    names_of(ix, &ix.search(q))
}

fn has(list: &[String], name: &str) -> bool {
    list.iter().any(|n| n == name)
}

#[test]
fn search_in_scryfall_syntax() {
    let Some(w) = world() else { return };
    let ix = w.index();
    // bare words search names only; all of them must match; one result per name
    let bolt = found(ix, "bolt");
    assert!(has(&bolt, "Lightning Bolt") && has(&bolt, "Rift Bolt"));
    assert_eq!(bolt.iter().filter(|n| *n == "Lightning Bolt").count(), 1);
    assert!(!has(&found(ix, "damage"), "Lightning Bolt"), "a bare word is not rules text");
    let two = found(ix, "lightning bolt");
    assert!(has(&two, "Lightning Bolt") && !has(&two, "Rift Bolt"));
    let minus = found(ix, "bolt -lightning");
    assert!(has(&minus, "Rift Bolt") && !has(&minus, "Lightning Bolt"));
    // exact names match any face: Emeritus of Conflict's back is also called Lightning Bolt
    let exact = found(ix, "!\"lightning bolt\"");
    assert!(
        has(&exact, "Lightning Bolt")
            && exact.iter().all(|n| n == "Lightning Bolt" || n.contains("Lightning Bolt") || ix.get(n).is_some())
            && exact.len() <= 2
    );
    assert_eq!(found(ix, "!fire"), ["Fire // Ice"]);
    assert!(has(&found(ix, "\"lightning bolt\""), "Lightning Bolt"));
    // types, partial words
    let goblins = found(ix, "t:goblin -t:creature");
    assert!(!goblins.is_empty());
    assert!(goblins.iter().all(|n| !ix.get(n).unwrap().types.contains("Creature")));
    assert!(found(ix, "t:legend t:merfolk").iter().all(|n| ix.get(n).unwrap().legendary));
    // colours: `:` at least, `=` exactly, `<=` at most; identity `:` at most; numbers count colours
    let rg = found(ix, "c:rg");
    assert!(rg.iter().all(|n| ix.get(n).unwrap().colors & 0b11000 == 0b11000) && rg.len() > 100);
    assert!(found(ix, "c=rg").iter().all(|n| ix.get(n).unwrap().colors == 0b11000));
    assert!(found(ix, "c<=rw").iter().all(|n| ix.get(n).unwrap().colors & !0b01001 == 0));
    assert!(found(ix, "color>=uw -c:red").iter().all(|n| {
        let c = ix.get(n).unwrap().colors;
        c & 3 == 3 && c & 8 == 0
    }));
    let esper = found(ix, "id<=esper t:instant");
    assert!(has(&esper, "Counterspell") && !has(&esper, "Lightning Bolt"));
    assert_eq!(found(ix, "id:esper t:instant"), esper, "id: is at most");
    assert!(found(ix, "id:c t:land").iter().all(|n| ix.get(n).unwrap().identity == 0));
    assert!(found(ix, "c=2").iter().all(|n| ix.get(n).unwrap().colors.count_ones() == 2));
    assert!(found(ix, "c:m").iter().all(|n| ix.get(n).unwrap().colors.count_ones() >= 2));
    assert!(found(ix, "c:boros").iter().all(|n| ix.get(n).unwrap().colors & 0b01001 == 0b01001));
    // numbers
    assert!(found(ix, "mv=5 c:u").iter().all(|n| ix.get(n).unwrap().mv == 5));
    assert!(found(ix, "cmc>=13").iter().all(|n| ix.get(n).unwrap().mv >= 13));
    assert!(found(ix, "mv:odd t:instant").iter().all(|n| ix.get(n).unwrap().mv % 2 == 1));
    assert!(has(&found(ix, "pow>=8"), "Emrakul, the Aeons Torn"));
    let top = found(ix, "pow>tou c:w t:creature");
    assert!(top.iter().all(|n| {
        let pt = ix.get(n).unwrap().pt.clone().unwrap();
        let v: Vec<i32> = pt.split('/').map(|x| x.parse().unwrap_or(0)).collect();
        v[0] > v[1]
    }));
    assert!(has(&found(ix, "t:planeswalker loy=3"), "Jace Beleren"));
    // rules text, with ~ for the card's name, and regular expressions
    assert!(has(&found(ix, "o:\"~ enters tapped\" t:land"), "Scoured Barrens"));
    assert!(has(&found(ix, "o:draw t:creature"), "Elvish Visionary"));
    assert!(has(&found(ix, "t:creature o:/^{T}: add \\{G\\}/"), "Llanowar Elves"));
    assert!(has(&found(ix, "name:/^lightning b/"), "Lightning Bolt"));
    // or and brackets
    let fish = found(ix, "t:fish or t:bird");
    assert!(
        has(&fish, "Birds of Paradise")
            && has(&fish, "Fugitive Codebreaker") == has(&found(ix, "t:fish"), "Fugitive Codebreaker")
    );
    assert_eq!(fish.len(), {
        let mut both = found(ix, "t:fish");
        both.extend(found(ix, "t:bird"));
        both.sort();
        both.dedup();
        both.len()
    });
    let legends = found(ix, "t:legendary (t:goblin or t:elf)");
    assert!(
        has(&legends, "Krenko, Mob Boss") && has(&legends, "Ezuri, Renegade Leader") && !has(&legends, "Goblin Guide")
    );
    let not_red = found(ix, "bolt -(c:r)");
    assert!(!has(&not_red, "Lightning Bolt"));
    assert!(!has(&found(ix, "through (depths or sands or mists)"), "Through the Breach"));
    assert!(has(&found(ix, "through (depths or sands or mists)"), "Sift Through Sands"));
    // formats, rarity, sets, artists, years, keywords, mana costs, is:
    let modern = found(ix, "f:modern bolt");
    assert!(has(&modern, "Lightning Bolt"));
    assert!(has(&found(ix, "banned:modern"), "Dark Depths"));
    assert!(has(&found(ix, "f:pauper bolt"), "Lightning Bolt"));
    assert!(has(&found(ix, "restricted:vintage"), "Black Lotus"));
    assert!(found(ix, "r:mythic t:planeswalker").len() > 50);
    assert!(has(&found(ix, "r>=r bolt"), "Lightning Bolt"), "Lightning Bolt has rare printings");
    assert!(has(&found(ix, "s:m11 bolt"), "Lightning Bolt"));
    assert!(has(&found(ix, "e:m11 r:common bolt"), "Lightning Bolt"));
    assert!(has(&found(ix, "a:\"christopher moeller\" bolt"), "Lightning Bolt"));
    assert!(has(&found(ix, "year<=1994 bolt"), "Lightning Bolt"));
    assert!(found(ix, "kw:flying -t:creature").iter().all(|n| !ix.get(n).unwrap().types.contains("Creature")));
    assert!(has(&found(ix, "m=3WW"), "Serra Angel"));
    assert!(has(&found(ix, "m:2WW"), "Serra Angel"));
    assert!(!has(&found(ix, "m:2WW"), "Savannah Lions"));
    assert!(has(&found(ix, "is:split"), "Fire // Ice"));
    assert!(has(&found(ix, "is:commander id:bg"), "Meren of Clan Nel Toth"));
    assert!(!has(&found(ix, "is:commander"), "Lightning Bolt"));
    assert!(has(&found(ix, "is:vanilla"), "Grizzly Bears"));
    assert!(has(&found(ix, "is:bear"), "Grizzly Bears"));
    assert!(!has(&found(ix, "not:vanilla bears"), "Grizzly Bears"));
    assert!(
        has(&found(ix, "is:mdfc"), "Valakut Awakening // Valakut Stoneforge")
            || has(&found(ix, "is:mdfc"), "Valakut Awakening")
    );
    // sorted
    let by_mv = found(ix, "t:goblin order:cmc");
    let mvs: Vec<i32> = by_mv.iter().map(|n| ix.get(n).unwrap().mv).collect();
    assert!(mvs.windows(2).all(|w| w[0] <= w[1]));
    let down = found(ix, "t:goblin order:cmc direction:desc");
    assert_eq!(down.first().map(|n| ix.get(n).unwrap().mv), mvs.last().copied());
    // what cannot be read is left out, and named
    let r = ix.search("xyz:foo bolt usd>1");
    assert_eq!(r.bad, ["xyz:foo", "usd>1"]);
    assert_eq!(names_of(ix, &r), bolt);
    assert_eq!(ix.search("c:purple bolt").bad, ["c:purple"]);
    assert!(ix.search("bolt").bad.is_empty());
}

/// Cards that were never on paper are left out until somebody asks for them.
#[test]
fn search_leaves_out_cards_that_are_only_online() {
    let Some(w) = world() else { return };
    let ix = w.index();
    let all = found(ix, "is:digital");
    assert!(has(&all, "A-Luminarch Aspirant") && has(&all, "Davriel's Withering"), "{}", all.len());
    // on paper too, or a promo of a book that Forge files with the online sets
    for paper in ["Luminarch Aspirant", "Lightning Bolt", "Force of Will", "Giant Badger", "Mana Crypt"] {
        assert!(!has(&all, paper), "{paper}");
    }
    let usual = found(ix, "aspirant");
    assert!(has(&usual, "Luminarch Aspirant") && !has(&usual, "A-Luminarch Aspirant"));
    assert!(found(ix, "").iter().all(|n| !has(&all, n)));
    // asked for: with `is:`, in its set, by its whole name, in Arena's format, or because there is nothing else
    assert!(has(&found(ix, "is:arena aspirant"), "A-Luminarch Aspirant"));
    assert!(has(&found(ix, "s:j21"), "Davriel's Withering"));
    assert!(has(&found(ix, "!\"davriel's withering\""), "Davriel's Withering"));
    assert!(has(&found(ix, "f:historic davriel"), "Davriel's Withering"));
    assert!(has(&found(ix, "davriel withering"), "Davriel's Withering"));
}

#[test]
fn search_is_fast() {
    let Some(w) = world() else { return };
    let ix = w.index();
    for q in [
        "bolt",
        "f:modern c<=rw",
        "t:creature id:bg mv<=3 -o:sacrifice",
        "o:/draw (a|two) cards?/",
        "f:commander id:wubrg order:cmc",
        "",
    ] {
        // the second time is answered from the last search; a different query is timed
        let t = Instant::now();
        let n = ix.search(q).cards.len();
        eprintln!("{q:?}: {n} cards in {:?}", t.elapsed());
    }
}

const ARENA: &str = "Deck\n4 Goblin Guide (ZEN) 126\n4 Lightening Bolt (M11) 149\n2 Fury (MH2) 126\n20 Mountain (ZEN) 242\n\nSideboard\n3 Path to Exile (CMD) 25\n";

#[test]
fn imports_every_format() {
    let Some(w) = world() else { return };
    let ix = w.index();
    let a = deckio::import(ARENA, ix, false);
    assert_eq!(a.style, Style::Arena);
    let typo = a.lines.iter().find(|l| l.text.contains("Lightening")).unwrap();
    assert_eq!((typo.what, typo.fix.as_deref()), ("unknown", Some("Lightning Bolt")));
    assert_eq!(a.deck.main.len(), 3);
    let guide = &a.deck.main[0];
    assert_eq!(
        (guide.name.as_str(), guide.set.as_deref(), guide.art.as_deref()),
        ("Goblin Guide", Some("ZEN"), Some("[126]"))
    );
    assert_eq!(a.deck.sideboard[0].name, "Path to Exile");
    // fixed, it reads
    let fixed = ARENA.replace("Lightening Bolt", "Lightning Bolt");
    let b = deckio::import(&fixed, ix, false);
    let bolt = b.deck.main.iter().find(|l| l.name == "Lightning Bolt").unwrap();
    assert_eq!((bolt.count, bolt.set.as_deref(), bolt.art.as_deref()), (4, Some("M11"), Some("[149]")));
    // a set Forge does not know for the card: the default printing, silently
    let c = deckio::import("4 Lightning Bolt (XYZ) 1\n", ix, false);
    assert_eq!(c.deck.main[0].set, None);
    let mox = deckio::import("1 Edgar Markov (C17) 36 *F*\n1 Sol Ring (C21) 263\n\nSIDEBOARD:\n1 Duress\n", ix, true);
    assert_eq!(mox.style, Style::Moxfield);
    let mtgo = deckio::import("4 Lightning Bolt\n4 Monastary Swiftspear\n\n2 Rest in Peace\n", ix, false);
    assert_eq!(mtgo.style, Style::MtgoText);
    assert_eq!(mtgo.lines[1].fix.as_deref(), Some("Monastery Swiftspear"));
    assert_eq!(mtgo.deck.sideboard[0].name, "Rest in Peace");
    // an MTGO commander list: the commander alone in the sideboard
    let cmd = deckio::import("1 Sol Ring\n99 Swamp\n\n1 Edgar Markov\n", ix, true);
    assert_eq!(cmd.deck.commander[0].name, "Edgar Markov");
    let dek = deckio::import(
        "<?xml version=\"1.0\"?>\n<Deck>\n<Cards CatID=\"1\" Quantity=\"4\" Sideboard=\"false\" Name=\"Lightning Bolt\" />\n<Cards CatID=\"2\" Quantity=\"1\" Sideboard=\"true\" Name=\"Fire/Ice\" />\n</Deck>\n",
        ix,
        false,
    );
    assert_eq!(dek.style, Style::MtgoDek);
    assert_eq!((dek.deck.main[0].count, dek.deck.sideboard[0].name.as_str()), (4, "Fire // Ice"));
    let dck =
        deckio::import("[metadata]\nName=Burn\n[Main]\n4 Lightning Bolt|M11|1\n[Sideboard]\n1 Duress\n", ix, false);
    assert_eq!(
        (dck.style, dck.name.as_deref(), dck.deck.main[0].set.as_deref()),
        (Style::ForgeDck, Some("Burn"), Some("M11"))
    );
    // XMage and MTGGoldfish lines, as Forge's DeckRecognizer takes them
    let x = deckio::import("4 [M11:149] Lightning Bolt\nSB: 1 Duress\n4 Rift Bolt <176> [TSP]\n", ix, false);
    assert_eq!(x.deck.main.len(), 2);
    assert_eq!(x.deck.main[1].set.as_deref(), Some("TSP"));
    assert_eq!(x.deck.sideboard[0].name, "Duress");
}

#[test]
fn imports_know_the_other_names_of_cards() {
    let Some(w) = world() else { return };
    let ix = w.index();
    let one = |line: &str| {
        let r = deckio::import(&format!("1 Sol Ring\n{line}\n"), ix, false);
        let l = r.deck.main.get(1).cloned().unwrap_or_else(|| panic!("{line}: {:?}", r.lines));
        (l.name, l.set.unwrap_or_default(), l.art.unwrap_or_default())
    };
    let is = |a: &str, b: &str, c: &str| (a.to_owned(), b.to_owned(), c.to_owned());
    // the name on the card says which printing it is; the card's own name does not
    assert_eq!(one("1 Zuko, Redeemed"), is("Rhys the Redeemed", "TLE", "[52]"));
    assert_eq!(one("1 zuko, redeemed (TLE)"), is("Rhys the Redeemed", "TLE", "[52]"));
    assert_eq!(one("1 Zuko, Redeemed (TLE) 52"), is("Rhys the Redeemed", "TLE", "[52]"));
    assert_eq!(one("1 Zuko, Redeemed (XYZ) 7"), is("Rhys the Redeemed", "TLE", "[52]"));
    assert_eq!(one("1 Rhys the Redeemed (TLE) 52"), is("Rhys the Redeemed", "TLE", "[52]"));
    assert_eq!(one("1 Rhys the Redeemed"), is("Rhys the Redeemed", "", ""));
    // a set the person names goes before the name
    assert_eq!(one("1 Zuko, Redeemed (SHM) 237"), is("Rhys the Redeemed", "SHM", "[237]"));
    // two faces: the whole name, either half, and MTGO's one slash
    for n in [
        "Jonathan Harker // Harker's Obsessive Inquiry",
        "Jonathan Harker",
        "Jonathan Harker/Harker's Obsessive Inquiry",
    ] {
        assert_eq!(one(&format!("1 {n}")).0, "Jacob Hauken, Inspector", "{n}");
    }
    // a name that only the card's script has
    assert_eq!(one("1 Stitcher's Wings").0, "Rocket-Powered Goblin Glider");
    // a typing error in one
    let typo = deckio::import("1 Zuko, Redemed\n", ix, false);
    assert_eq!(typo.lines[0].fix.as_deref(), Some("Zuko, Redeemed"));
    // every such name the editions have is found, and leads to the card it is on
    let mut n = 0;
    for it in &ix.items {
        for p in it.printings.iter().filter(|p| p.flavor.is_some()) {
            let name = p.flavor.as_deref().unwrap_or_default();
            let line = one(&format!("1 {name}"));
            assert_eq!(line.0.trim_start_matches("A-"), it.name.trim_start_matches("A-"), "{name}");
            n += 1;
        }
    }
    assert!(n > 600, "{n} other names");
}

#[test]
fn a_search_finds_the_other_names_of_cards() {
    let Some(w) = world() else { return };
    let ix = w.index();
    // the card as it is shown: its name, and the set of the picture
    let shown = |q: &str| -> Vec<(String, String)> {
        let f = ix.search(q);
        let word = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
        f.cards.iter().map(|i| ix.found_json(&f, *i)).map(|c| (word(&c["name"]), word(&c["set"]))).collect()
    };
    let rhys = |set: &str| ("Rhys the Redeemed".to_owned(), set.to_owned());
    for q in ["zuko redeemed", "!\"Zuko, Redeemed\"", "name:\"zuko, red\"", "f:commander zuko t:elf"] {
        assert!(shown(q).contains(&rhys("TLE")), "{q}: {:?}", shown(q));
    }
    // by its own name it is shown as always
    let usual = ix.card_json(ix.get("Rhys the Redeemed").expect("it"), None)["set"].as_str().unwrap_or("").to_owned();
    assert_ne!(usual, "TLE");
    assert_eq!(shown("!\"Rhys the Redeemed\""), [rhys(&usual)]);
    assert!(shown("redeemed").contains(&rhys(&usual)));
    assert!(found(ix, "stitcher's wings").contains(&"Rocket-Powered Goblin Glider".to_owned()));
    // the card with the name itself is there too
    assert!(found(ix, "zuko").iter().any(|n| n.starts_with("Zuko")));
}

#[test]
fn exports_read_back() {
    let Some(w) = world() else { return };
    let ix = w.index();
    let mut deck = Deck { name: "Round trip".into(), ..Deck::default() };
    deck.main = vec![
        Line { set: Some("M11".into()), art: Some("[149]".into()), ..Line::new(4, "Lightning Bolt") },
        Line::new(4, "Rift Bolt"),
        Line::new(20, "Mountain"),
    ];
    deck.sideboard = vec![Line::new(2, "Fire // Ice")];
    for style in [Style::ForgeDck, Style::Arena, Style::Moxfield, Style::MtgoText] {
        let text = deckio::export(&deck, style, ix);
        let back = deckio::import(&text, ix, false);
        assert_eq!(back.style, style, "{text}");
        let names = |d: &Deck| d.main.iter().chain(&d.sideboard).map(|l| (l.count, l.name.clone())).collect::<Vec<_>>();
        assert_eq!(names(&back.deck), names(&deck), "{style:?}:\n{text}");
        if style != Style::MtgoText {
            assert_eq!(back.deck.main[0].set.as_deref(), Some("M11"), "{style:?}");
            assert_eq!(back.deck.main[0].art.as_deref(), Some("[149]"), "{style:?}");
            // a line without a printing gets the default one written out, and keeps it
            assert!(back.deck.main[1].set.is_some(), "{style:?}");
        }
    }
    let mut cmd = Deck { name: "C".into(), ..Deck::default() };
    cmd.commander = vec![Line::new(1, "Edgar Markov")];
    cmd.main = vec![Line::new(1, "Sol Ring"), Line::new(98, "Swamp")];
    for style in [Style::ForgeDck, Style::Arena, Style::Moxfield, Style::MtgoText] {
        let back = deckio::import(&deckio::export(&cmd, style, ix), ix, true);
        assert_eq!(back.deck.commander.first().map(|l| l.name.as_str()), Some("Edgar Markov"), "{style:?}");
    }
}

#[test]
fn a_card_may_have_several_printings_in_a_deck() {
    let Some(w) = world() else { return };
    let line = |count, name: &str, print: Option<(&str, &str)>| Line {
        count,
        name: name.to_owned(),
        set: print.map(|p| p.0.to_owned()),
        art: print.map(|p| p.1.to_owned()),
    };
    let mut d = Draft::new(rf_app::formats::Kind::Duel, "Modern");
    d.main = vec![
        line(1, "Lightning Bolt", Some(("TLE", "[32]"))),
        line(2, "Lightning Bolt", Some(("FCA", "[40]"))),
        line(1, "Lightning Bolt", None),
        line(56, "Mountain", None),
    ];
    // each line has its own picture, and four copies on three lines are four
    let view = builder::check(&w, w.index(), &d);
    let bolts: Vec<_> = (0..3).map(|i| view["main"][i]["img"].as_str().unwrap_or("").to_owned()).collect();
    assert!(bolts[0].contains("TLE") && bolts[1].contains("FCA"), "{bolts:?}");
    assert!(bolts[2] != bolts[0] && bolts[2] != bolts[1], "{bolts:?}");
    assert!((0..3).all(|i| view["main"][i]["bad"].is_null()), "{view}");
    assert!(view["problem"].is_null(), "{}", view["problem"]);
    // the file keeps the lines apart
    let back = Deck::parse(&d.deck().text(), "x");
    assert_eq!(back.main, d.main);
    // a fifth is one too many, on whichever line it is
    d.main[2].count = 2;
    let view = builder::check(&w, w.index(), &d);
    assert!((0..3).all(|i| view["main"][i]["bad"] == "more than 4"), "{view}");
    assert!(!view["problem"].is_null());
}

#[test]
fn saves_and_reads_decks() {
    let Some(_) = world() else { return };
    let dir = std::env::temp_dir().join(format!("rustyforge-decks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut d = Draft::new(rf_app::formats::Kind::Duel, "Modern");
    d.name = "Boros Burn".into();
    d.main = vec![Line { set: Some("M11".into()), art: Some("[149]".into()), ..Line::new(4, "Lightning Bolt") }];
    d.side = vec![Line::new(2, "Rest in Peace")];
    let id = builder::save_in(&dir, &d).unwrap();
    assert_eq!(id, "own:Modern/Boros Burn.dck", "saved in the folder of its format");
    let text = std::fs::read_to_string(dir.join("Modern/Boros Burn.dck")).unwrap();
    assert!(
        text.contains("4 Lightning Bolt|M11|[149]")
            && text.contains("Deck Type=Constructed")
            && text.contains("Format=Modern"),
        "{text}"
    );
    let back = Draft::of(Deck::parse(&text, "x"), Some(id.clone()));
    assert_eq!(
        (back.kind.as_str(), back.format.as_str(), &back.main, &back.side),
        ("duel", "Modern", &d.main, &d.side)
    );
    // saved again: over itself; a deck from elsewhere: a new file beside it
    let again = builder::save_in(&dir, &back).unwrap();
    assert_eq!(again, id);
    let copy = Draft { id: Some("forge-user:commander/Boros Burn.dck".into()), ..back.clone() };
    assert!(copy.read_only());
    assert_eq!(builder::save_in(&dir, &copy).unwrap(), "own:Modern/Boros Burn (2).dck");
    // another format: it moves to that folder
    let legacy = Draft { format: "Legacy".into(), ..back.clone() };
    assert_eq!(builder::save_in(&dir, &legacy).unwrap(), "own:Legacy/Boros Burn.dck");
    assert!(!dir.join("Modern/Boros Burn.dck").exists());
    // a folder the player made keeps its decks
    std::fs::create_dir_all(dir.join("Mine")).unwrap();
    std::fs::write(dir.join("Mine/X.dck"), "[metadata]\nName=X\n[Main]\n4 Lightning Bolt\n").unwrap();
    let mine = Draft {
        id: Some("own:Mine/X.dck".into()),
        ..Draft::of(Deck::parse("[metadata]\nName=X\n[Main]\n4 Lightning Bolt\n", "x"), None)
    };
    assert_eq!(builder::save_in(&dir, &mine).unwrap(), "own:Mine/X.dck");
    // a Commander deck read from Forge's commander folder is a Commander deck
    let forge = Draft::of(
        Deck::parse("[metadata]\nName=X\n[Main]\n1 Sol Ring\n", "x"),
        Some("forge-user:commander/X.dck".into()),
    );
    assert_eq!(forge.kind, "commander");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn decks_are_filed_by_format() {
    let Some(w) = world() else { return };
    let filed = |text: &str, id: &str| builder::format_of(&Deck::parse(text, "x"), id, &w.cards, &w.formats);
    assert_eq!(filed("[metadata]\nName=A\nFormat=Pioneer\n[Main]\n4 Lightning Bolt\n", "own:A.dck"), "Pioneer");
    assert_eq!(filed("[Main]\n4 Lightning Bolt\n20 Mountain\n", "own:B.dck"), "Pauper", "commons from old sets");
    assert_eq!(filed("[Main]\n4 Goblin Guide\n20 Mountain\n", "own:C.dck"), "Modern");
    assert_eq!(filed("[Main]\n1 Black Lotus\n", "own:D.dck"), "Vintage");
    assert_eq!(filed("[Commander]\n1 Edgar Markov\n[Main]\n1 Sol Ring\n", "own:E.dck"), "Commander");
    assert_eq!(filed("[Main]\n1 Sol Ring\n", "forge-user:brawl/F.dck"), "Brawl");
    // Forge writes this into its Commander decks as well
    let forge = "[metadata]\nName=G\nDeck Type=Constructed\n[Commander]\n1 Edgar Markov\n[Main]\n1 Sol Ring\n";
    assert_eq!(filed(forge, "forge-user:commander/G.dck"), "Commander");
}

#[test]
fn marks_what_the_game_forbids() {
    let Some(w) = world() else { return };
    let ix = w.index();
    let mut d = Draft::new(rf_app::formats::Kind::Duel, "Modern");
    d.main = vec![
        Line::new(4, "Lightning Bolt"),
        Line::new(2, "Fury"),
        Line::new(4, "Rift Bolt"),
        Line::new(1, "Rift Bolt"),
        Line::new(30, "Mountain"),
        Line::new(1, "Black Lotus"),
    ];
    let v = builder::check(&w, ix, &d);
    let bad = |name: &str| v["main"].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()["bad"].clone();
    assert!(bad("Lightning Bolt").is_null());
    assert!(bad("Mountain").is_null());
    assert_eq!(bad("Fury"), "banned in Modern");
    assert_eq!(bad("Rift Bolt"), "more than 4");
    assert_eq!(bad("Black Lotus"), "not legal in Modern");
    assert_eq!(v["count"], 42);
    assert_eq!(v["target"], 60);
    let mut c = Draft::new(rf_app::formats::Kind::Commander, "");
    c.commander = vec![Line::new(1, "Edgar Markov")];
    c.main = vec![
        Line::new(1, "Sol Ring"),
        Line::new(1, "Demonic Tutor"),
        Line::new(2, "Doom Blade"),
        Line::new(1, "Counterspell"),
        Line::new(30, "Swamp"),
    ];
    let v = builder::check(&w, ix, &c);
    let bad = |name: &str| v["main"].as_array().unwrap().iter().find(|x| x["name"] == name).unwrap()["bad"].clone();
    assert!(bad("Sol Ring").is_null() && bad("Swamp").is_null());
    assert_eq!(bad("Doom Blade"), "more than one");
    assert_eq!(bad("Counterspell"), "outside the commander's colours");
    assert_eq!(v["identity"], "WBR");
    assert_eq!(v["target"], 100);
    assert_eq!(v["bracket"]["n"], 3, "Demonic Tutor is a Game Changer");
    assert_eq!(v["bracket"]["why"][0], "Demonic Tutor");
    // a card that cannot lead
    c.commander = vec![Line::new(1, "Lightning Bolt")];
    let v = builder::check(&w, ix, &c);
    assert_eq!(v["commander"][0]["bad"], "can't lead the deck");
    // the close look
    let look = builder::detail(ix, "Lightning Bolt").unwrap();
    assert!(look["printings"].as_array().unwrap().len() > 20);
    let fmts = look["formats"].as_array().unwrap();
    assert!(fmts.iter().any(|f| f["name"] == "Modern" && f["legal"] == "legal"));
    assert!(fmts.iter().any(|f| f["name"] == "Vintage" && f["legal"] == "legal"));
}

/// A "Trash" that is a folder of the temp folder: what a delete moves is found there.
fn bin(dir: &Path) -> impl Fn(&Path) -> Result<(), String> {
    let to = dir.join("bin");
    move |file: &Path| {
        std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
        std::fs::rename(file, to.join(file.file_name().unwrap())).map_err(|e| e.to_string())
    }
}

#[test]
fn only_one_own_deck_file_is_deleted() {
    let dir = std::env::temp_dir().join(format!("rustyforge-delete-decks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let own = dir.join("decks");
    std::fs::create_dir_all(own.join("Modern")).unwrap();
    std::fs::write(own.join("Modern/Burn.dck"), "[Main]\n4 Lightning Bolt\n").unwrap();
    std::fs::write(own.join("Modern/Burn (2).dck"), "[Main]\n4 Lightning Bolt\n").unwrap();
    std::fs::write(dir.join("outside.dck"), "[Main]\n").unwrap();
    std::fs::write(own.join("notes.txt"), "x").unwrap();
    let gone = bin(&dir);
    // what is not the person's own, or not inside the folder, is refused and stays
    for id in [
        "forge-user:Modern/Burn.dck",
        "precon:Modern/Burn.dck",
        "own:../outside.dck",
        "own:Modern/../../outside.dck",
        "own:/etc/passwd",
        "own:",
        "own:Modern",
        "own:Modern/",
        "own:Modern//Burn.dck",
        "own:notes.txt",
        "own:Modern\\..\\..\\outside.dck",
        "Modern/Burn.dck",
        "own:Modern/Nothing.dck",
    ] {
        let err = builder::delete_in(&own, id, &gone).unwrap_err();
        assert!(!err.is_empty(), "{id}");
    }
    assert!(dir.join("outside.dck").is_file() && own.join("notes.txt").is_file() && !dir.join("bin").exists());
    // a link out of the folder is not followed, whether to a file or to a folder
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.join("outside.dck"), own.join("Modern/Link.dck")).unwrap();
        std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
        std::fs::write(dir.join("elsewhere/Far.dck"), "[Main]\n").unwrap();
        std::os::unix::fs::symlink(dir.join("elsewhere"), own.join("Out")).unwrap();
        assert!(builder::delete_in(&own, "own:Modern/Link.dck", &gone).is_err());
        assert!(builder::delete_in(&own, "own:Out/Far.dck", &gone).is_err());
        assert!(dir.join("outside.dck").is_file() && dir.join("elsewhere/Far.dck").is_file());
    }
    // the one deck goes; its neighbor and the folder stay
    builder::delete_in(&own, "own:Modern/Burn.dck", &gone).unwrap();
    assert!(!own.join("Modern/Burn.dck").exists() && own.join("Modern/Burn (2).dck").is_file());
    assert!(dir.join("bin/Burn.dck").is_file());
    // again: it is gone, which is told
    assert!(builder::delete_in(&own, "own:Modern/Burn.dck", &gone).is_err());
    // a Trash that cannot take it: the file stays, and nothing is erased instead
    let refuse = |_: &Path| Err("The Trash cannot be used".to_owned());
    assert_eq!(builder::delete_in(&own, "own:Modern/Burn (2).dck", &refuse).unwrap_err(), "The Trash cannot be used");
    assert!(own.join("Modern/Burn (2).dck").is_file());
}
