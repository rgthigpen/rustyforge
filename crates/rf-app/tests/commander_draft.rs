//! Commander draft against Forge's own data: the packs of the four sets that say `DraftType=Commander`, what makes a
//! draft one, who may lead a deck from a pool (single commanders, partners, a Background, Commander Masters' implied
//! partnership, the free commander), what the deck rules say, computers that draft and build legal decks of 59 cards
//! or fewer around their commanders, and a game of four of those decks. They need Forge's `res` folder (`FORGE_RES`,
//! else the checkout next to this one); without it they pass without checking anything.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

use rf_app::limited::Limited;
use rf_app::limited::build::Plan;
use rf_app::limited::commander::{self, Lead};
use rf_app::limited::draft::Draft;
use rf_app::limited::packs::Card;
use rf_app::limited::products::{DoublePick, Kind};
use rf_app::world::World;
use rf_engine::rng::JavaRandom;

const SETS: [&str; 4] = ["CMR", "CLB", "CMM", "MBC"];

fn limited() -> Option<&'static Limited> {
    static L: OnceLock<Option<Limited>> = OnceLock::new();
    L.get_or_init(|| {
        let res = std::env::var_os("FORGE_RES").map(PathBuf::from).unwrap_or_else(|| {
            let above = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors();
            above.map(|d| d.join("forge/forge-gui/res")).find(|p| p.is_dir()).unwrap_or_default()
        });
        if !res.join("cardsfolder").is_dir() {
            eprintln!("no Forge res at {}: nothing checked", res.display());
            return None;
        }
        let world = Arc::new(World::load(&res).expect("Forge's cards"));
        let l = Limited::load(world, &res);
        l.set_cubes_dir(std::env::temp_dir().join("rustyforge-commander-tests-no-cubes"));
        Some(l)
    })
    .as_ref()
}

fn card(name: &str, set: &str) -> Card {
    Card { name: name.to_owned(), set: set.to_owned(), number: String::new(), foil: false, rarity: 'R', art: 1 }
}

fn pack_of(l: &Limited, set: &str, seed: i64) -> Vec<Card> {
    let tpl = l.template(set).expect("a booster");
    l.open(&tpl, &JavaRandom::new(seed)).expect("a pack")
}

fn run(l: &Limited, set: &str, pod: usize, seed: i64) -> Draft {
    let product = l.product(&format!("set:{set}")).expect("a product");
    let plan = product.plans(true).remove(0);
    let mut d = l.start_draft(&product, &plan, pod, None, seed).expect("a draft");
    while !d.is_over() {
        d.auto_pick(l).expect("a pick");
    }
    d
}

fn names(cards: &[Card]) -> Vec<&str> {
    cards.iter().map(|c| c.name.as_str()).collect()
}

#[test]
fn the_four_sets_are_commander_drafts_of_three_packs_picked_twice_from() {
    let Some(l) = limited() else { return };
    for set in SETS {
        let p = l.product(&format!("set:{set}")).expect("a product");
        assert!(p.commander, "{set}");
        assert_eq!((p.draft_packs, p.match_players, p.double_pick), (3, 4, DoublePick::Always), "{set}");
        assert_eq!(p.kind, Kind::Set);
        let o = l.commander_options(set).expect("options");
        assert_eq!(o.match_players, 4);
    }
    // the others are not
    for set in ["M10", "DOM", "BLB"] {
        assert!(!l.product(&format!("set:{set}")).expect("a product").commander, "{set}");
        assert!(l.commander_options(set).is_none());
    }
    // the lands of Mystery Booster Commander Edition are from Fallen Empires, as blocks.txt has it
    assert_eq!(l.product("set:MBC").expect("a product").land_set.as_deref(), Some("FRA"));
    assert_eq!(l.product("set:CLB").expect("a product").land_set.as_deref(), Some("CLB"));
    // what each says
    assert_eq!(l.commander_options("CMR").expect("options").free_commander.as_deref(), Some("The Prismatic Piper"));
    assert_eq!(l.commander_options("CLB").expect("options").free_commander.as_deref(), Some("Faceless One"));
    assert_eq!(l.commander_options("CMM").expect("options").free_commander.as_deref(), Some("The Prismatic Piper"));
    assert_eq!(l.commander_options("MBC").expect("options").free_commander, None);
    let implied: Vec<bool> =
        SETS.iter().map(|s| l.commander_options(s).expect("options").implied_partnership).collect();
    // Forge reads only `SingleIdentity` (Commander Masters); Mystery Booster's `MissingIdentity` implies nothing
    assert_eq!(implied, [false, false, true, false]);
}

#[test]
fn packs_of_the_four_sets_have_twenty_cards_and_commanders() {
    let Some(l) = limited() else { return };
    for set in SETS {
        for seed in 0..6 {
            let pack = pack_of(l, set, seed);
            assert_eq!(pack.len(), 20, "{set}");
            // Forge's test, which asks each card: Mystery Booster's are printings of The List and of Mystery Booster 2
            assert_eq!(l.is_commander_draft(&pack), set != "MBC", "{set}");
            let leaders = l.commander_choices(&pack).leaders.into_iter().filter(|l| !l.free).count();
            // every pack has legends: two from their own sheet at least
            assert!(leaders >= 2, "{set} seed {seed}: {leaders} cards that may lead");
        }
    }
    // the sheets: Battle for Baldur's Gate has a Background in every pack, Commander Legends two legendaries
    for seed in 0..6 {
        let pack = pack_of(l, "CLB", seed);
        let has = |c: &Card| l.rule(c).is_some_and(|r| r.types.iter().any(|t| t.contains("Background")));
        assert!(pack.iter().any(has), "CLB seed {seed}: no Background");
    }
    // the same seed opens the same pack
    assert_eq!(pack_of(l, "CMM", 4), pack_of(l, "CMM", 4));
}

#[test]
fn only_a_draft_of_commander_sets_is_a_commander_draft() {
    let Some(l) = limited() else { return };
    let sol = |set: &str| card("Sol Ring", set);
    assert!(l.is_commander_draft(&[sol("CMR"), sol("CLB")]));
    assert!(!l.is_commander_draft(&[sol("C21"), sol("CLB")]));
    assert!(!l.is_commander_draft(&[]));
    // basic lands do not count
    let forest = Card { rarity: 'L', ..card("Forest", "M10") };
    assert!(l.is_commander_draft(&[sol("CMR"), forest.clone()]));
    assert!(!l.is_commander_draft(&[forest]));
    // the free commanders follow the sets drafted from, once each
    assert_eq!(l.free_commanders(&[sol("CMR")]), ["The Prismatic Piper"]);
    assert_eq!(l.free_commanders(&[sol("CMR"), card("Forest", "CLB")]), ["The Prismatic Piper"]);
    assert_eq!(l.free_commanders(&[sol("CMR"), sol("CLB")]), ["The Prismatic Piper", "Faceless One"]);
    assert_eq!(l.free_commanders(&[sol("CMR"), sol("CMM")]), ["The Prismatic Piper"]);
    assert!(l.free_commanders(&[sol("MBC")]).is_empty());
    assert!(l.has_implied_partnership(&[sol("CMM")]));
    assert!(l.has_implied_partnership(&[sol("CMR"), sol("CMM")]));
    assert!(!l.has_implied_partnership(&[sol("CMR"), sol("CLB"), sol("MBC")]));
    let free = l.free_commander_cards(&[sol("CMR"), sol("CLB")], false);
    assert_eq!(names(&free), ["The Prismatic Piper", "Faceless One"]);
    assert_eq!((free[0].set.as_str(), free[1].set.as_str()), ("CMR", "CLB"));
}

fn partners_of<'a>(c: &'a commander::Choices, name: &str) -> Vec<(&'a str, &'a str)> {
    let leader = c.leaders.iter().find(|l| l.card.name == name).unwrap_or_else(|| panic!("{name} cannot lead"));
    leader.partners.iter().map(|p| (p.card.name.as_str(), p.how)).collect()
}

#[test]
fn the_choices_of_a_pool_are_single_commanders_and_the_pairs_that_may_lead_together() {
    let Some(l) = limited() else { return };
    let pool = [
        card("Sol Ring", "CMR"),
        card("Kydele, Chosen of Kruphix", "CMR"),
        card("Thrasios, Triton Hero", "CMR"),
        card("Atraxa, Praetors' Voice", "CMR"),
        card("Counterspell", "CMR"),
    ];
    let c = l.commander_choices(&pool);
    assert!(!c.implied_partnership);
    let leaders: Vec<&str> = c.leaders.iter().map(|l| l.card.name.as_str()).collect();
    // a legend leads; the free commander of the set is there too; a card that cannot lead is not
    assert_eq!(
        leaders,
        ["Kydele, Chosen of Kruphix", "Thrasios, Triton Hero", "Atraxa, Praetors' Voice", "The Prismatic Piper"]
    );
    assert!(c.leaders.iter().find(|l| l.card.name == "The Prismatic Piper").is_some_and(|l| l.free));
    // Partner with Partner, and nobody else
    assert_eq!(
        partners_of(&c, "Kydele, Chosen of Kruphix"),
        [("Thrasios, Triton Hero", "partner"), ("The Prismatic Piper", "partner")]
    );
    assert!(partners_of(&c, "Atraxa, Praetors' Voice").is_empty());
    // every pair once
    assert_eq!(c.pairs().len(), 3);
    // a card does not lead with itself, unless there are two
    let two = [card("Thrasios, Triton Hero", "CMR"), card("Thrasios, Triton Hero", "CMR")];
    let c = l.commander_choices(&two);
    assert_eq!(
        partners_of(&c, "Thrasios, Triton Hero"),
        [("Thrasios, Triton Hero", "partner"), ("The Prismatic Piper", "partner")]
    );
    let one = [card("Thrasios, Triton Hero", "CMR")];
    assert_eq!(partners_of(&l.commander_choices(&one), "Thrasios, Triton Hero"), [("The Prismatic Piper", "partner")]);
}

#[test]
fn a_background_leads_with_a_commander_that_chooses_one() {
    let Some(l) = limited() else { return };
    let pool = [
        card("Abdel Adrian, Gorion's Ward", "CLB"),
        card("Acolyte of Bahamut", "CLB"),
        card("Cultist of the Absolute", "CLB"),
        card("Sol Ring", "CLB"),
    ];
    let c = l.commander_choices(&pool);
    let partners = partners_of(&c, "Abdel Adrian, Gorion's Ward");
    assert!(partners.contains(&("Acolyte of Bahamut", "background")), "{partners:?}");
    // the free commander of Battle for Baldur's Gate is a Background itself, so that it leads with a commander that
    // chooses one
    assert!(partners.contains(&("Faceless One", "background")), "{partners:?}");
    // two Backgrounds do not lead together
    assert!(!partners_of(&c, "Acolyte of Bahamut").iter().any(|(n, _)| *n == "Cultist of the Absolute"));
}

#[test]
fn commander_masters_implies_a_partnership_of_commanders_of_one_colour() {
    let Some(l) = limited() else { return };
    let pool = |set: &str| {
        vec![
            card("Kemba, Kha Regent", set),
            card("Azami, Lady of Scrolls", set),
            card("Atraxa, Praetors' Voice", set),
            card("Kydele, Chosen of Kruphix", set),
        ]
    };
    let cmm = l.commander_choices(&pool("CMM"));
    assert!(cmm.implied_partnership);
    assert_eq!(partners_of(&cmm, "Kemba, Kha Regent")[0], ("Azami, Lady of Scrolls", "implied"));
    // one colour, or Partner; not four colours without it
    let atraxa = partners_of(&cmm, "Atraxa, Praetors' Voice");
    assert!(!atraxa.iter().any(|(n, _)| *n == "Kemba, Kha Regent"), "{atraxa:?}");
    // Kydele has Partner and two colours: Kemba may lead with it, as a Partner of one colour does
    assert!(partners_of(&cmm, "Kemba, Kha Regent").iter().any(|(n, _)| *n == "Kydele, Chosen of Kruphix"));
    // the same cards from another set do not
    for set in ["CMR", "MBC"] {
        let c = l.commander_choices(&pool(set));
        assert!(!c.implied_partnership, "{set}");
        assert!(!partners_of(&c, "Kemba, Kha Regent").iter().any(|(n, _)| *n == "Azami, Lady of Scrolls"), "{set}");
    }
    // the free commander is a Partner, so it leads with every one of one colour, too
    assert!(partners_of(&cmm, "Kemba, Kha Regent").iter().any(|(n, _)| *n == "The Prismatic Piper"));
}

fn problem(l: &Limited, pool: &[Card], commanders: &[Card], main: &[Card]) -> Option<String> {
    l.commander_problem(pool, commanders, main)
}

fn lands(name: &str, n: usize) -> Vec<Card> {
    vec![Card { rarity: 'L', ..card(name, "FRA") }; n]
}

#[test]
fn a_deck_needs_59_cards_and_commanders_whose_colours_it_keeps_to() {
    let Some(l) = limited() else { return };
    let kemba = card("Kemba, Kha Regent", "CMM");
    let azami = card("Azami, Lady of Scrolls", "CMM");
    let sol = card("Sol Ring", "CMM");
    let pool = vec![kemba.clone(), azami.clone(), sol.clone(), sol.clone(), card("Counterspell", "CMM")];
    let deck = |n: usize| [vec![sol.clone()], lands("Plains", n - 1)].concat();
    // 59 and a commander: fine, and 99 at most; fewer or more is not
    assert_eq!(problem(l, &pool, std::slice::from_ref(&kemba), &deck(59)), None);
    assert_eq!(problem(l, &pool, std::slice::from_ref(&kemba), &deck(99)), None);
    assert_eq!(
        problem(l, &pool, std::slice::from_ref(&kemba), &deck(58)).as_deref(),
        Some("should have at least 59 cards")
    );
    assert_eq!(
        problem(l, &pool, std::slice::from_ref(&kemba), &deck(100)).as_deref(),
        Some("should have no more than 99 cards")
    );
    // two commanders lower both by one (CMM implies the partnership of these)
    let two = [kemba.clone(), azami.clone()];
    let blue_white = |n: usize| [vec![sol.clone()], lands("Plains", n / 2), lands("Island", n - 1 - n / 2)].concat();
    assert_eq!(problem(l, &pool, &two, &blue_white(58)), None);
    assert_eq!(problem(l, &pool, &two, &blue_white(57)).as_deref(), Some("should have at least 58 cards"));
    // no commander, too many, and one that cannot lead
    assert_eq!(problem(l, &pool, &[], &deck(59)).as_deref(), Some("has no commander"));
    let many = [kemba.clone(), azami.clone(), card("Sol Ring", "CMM")];
    assert_eq!(problem(l, &pool, &many, &deck(59)).as_deref(), Some("has too many commanders"));
    assert_eq!(problem(l, &pool, std::slice::from_ref(&sol), &deck(59)).as_deref(), Some("has an illegal commander"));
    // a card outside the colours of the commanders
    let off = [vec![sol.clone(), card("Counterspell", "CMM")], lands("Plains", 57)].concat();
    let why = problem(l, &pool, std::slice::from_ref(&kemba), &off).expect("a problem");
    assert!(why.contains("do not match the commanders color identity") && why.contains("Counterspell"), "{why}");
    // many copies of a card are fine, but only of the cards that were drafted
    let again = [vec![sol.clone(); 5], lands("Plains", 54)].concat();
    assert_eq!(problem(l, &pool, std::slice::from_ref(&kemba), &again).as_deref(), Some("Sol Ring was not drafted"));
    let outside = [vec![card("Mana Crypt", "CMM")], lands("Plains", 58)].concat();
    assert_eq!(
        problem(l, &pool, std::slice::from_ref(&kemba), &outside).as_deref(),
        Some("Mana Crypt was not drafted")
    );
    // a commander that was not drafted is not one, but a free commander is
    let stranger = card("Akroma, Vision of Ixidor", "CMM");
    assert_eq!(problem(l, &pool, &[stranger], &deck(59)).as_deref(), Some("Akroma, Vision of Ixidor was not drafted"));
}

#[test]
fn partners_must_be_partners_and_commander_masters_implies_them_for_its_own_deck_only() {
    let Some(l) = limited() else { return };
    let (kemba, azami) = (card("Kemba, Kha Regent", "CMM"), card("Azami, Lady of Scrolls", "CMM"));
    let mut cmm = vec![kemba.clone(), azami.clone(), card("Sol Ring", "CMM")];
    let blue_white = [vec![card("Sol Ring", "CMM")], lands("Plains", 28), lands("Island", 29)].concat();
    let two = [kemba.clone(), azami.clone()];
    assert_eq!(problem(l, &cmm, &two, &blue_white), None);
    // the same two from Commander Legends do not partner
    let (kemba, azami) = (card("Kemba, Kha Regent", "CMR"), card("Azami, Lady of Scrolls", "CMR"));
    let mut cmr = vec![kemba.clone(), azami.clone(), card("Sol Ring", "CMR")];
    let blue_white = [vec![card("Sol Ring", "CMR")], lands("Plains", 28), lands("Island", 29)].concat();
    assert_eq!(problem(l, &cmr, &[kemba, azami], &blue_white).as_deref(), Some("has an illegal commander partnership"));
    cmm.clear();
    cmr.clear();
    // a Background and a commander that chooses one are a pair, whatever the colours of the cards
    let (abdel, acolyte) = (card("Abdel Adrian, Gorion's Ward", "CLB"), card("Acolyte of Bahamut", "CLB"));
    let pool = vec![abdel.clone(), acolyte.clone(), card("Sol Ring", "CLB")];
    let deck = [vec![card("Sol Ring", "CLB")], lands("Plains", 57)].concat();
    let why = problem(l, &pool, &[abdel, acolyte], &deck);
    assert!(why.as_deref().is_none_or(|w| !w.contains("partnership")), "{why:?}");
}

#[test]
fn a_computer_without_a_commander_takes_the_free_one() {
    let Some(l) = limited() else { return };
    let plan = Plan { land_set: Some("CMR"), only_playable: false, custom: None };
    let pool = vec![card("Sol Ring", "CMR"), card("Counterspell", "CMR"), card("Swords to Plowshares", "CMR")];
    let lead = l.choose_lead(&pool, &Lead::default(), &plan);
    assert_eq!(names(&lead), ["The Prismatic Piper"]);
    // what it drafted comes first, and a partner for it if the pool has one
    let pool =
        vec![card("Kydele, Chosen of Kruphix", "CMR"), card("Thrasios, Triton Hero", "CMR"), card("Sol Ring", "CMR")];
    let drafted = Lead { commander: Some(pool[0].clone()), partner: None };
    let lead = l.choose_lead(&pool, &drafted, &plan);
    // a partner is added, Thrasios or the free commander, which is a Partner too
    assert_eq!(lead.len(), 2);
    assert_eq!(lead[0].name, "Kydele, Chosen of Kruphix");
    let built = l.build_commander_ai(&pool, &drafted, &plan, &JavaRandom::new(1)).expect("a deck");
    assert_eq!(built.commanders.len(), 2);
    assert_eq!(built.main.len(), 58);
    assert!(!built.sideboard.iter().any(|c| c.name == "Kydele, Chosen of Kruphix"));
    assert_eq!(problem(l, &pool, &built.commanders, &built.main), None);
}

/// The pool a seat drafted, and the deck a computer built from it.
fn check_decks(l: &Limited, d: &Draft, set: &str, pod: usize) {
    let decks = d.decks(l, true, false).expect("decks");
    assert_eq!(decks.len(), pod - 1);
    for (i, deck) in decks.iter().enumerate() {
        let seat = i + 1;
        let pool = d.seat(seat).expect("a seat").0;
        assert_eq!(pool.len(), 60, "{set}: seat {seat} picked 60 cards, two from each of 30 packs");
        let (commanders, main) = (&deck.commanders, &deck.main);
        assert!((1..=2).contains(&commanders.len()), "{set} seat {seat}: {} commanders", commanders.len());
        assert_eq!(main.len(), if commanders.len() == 2 { 58 } else { 59 }, "{set} seat {seat}");
        assert_eq!(problem(l, pool, commanders, main), None, "{set} seat {seat}: {:?}", names(commanders));
        assert!(main.iter().chain(commanders).all(|c| l.world.can_play(&c.name)), "{set}: an unplayable card");
        let st = l.deck_stats(main);
        eprintln!("{set} seat {seat}: {:?} {} lands, {} creatures", names(commanders), st.lands, st.creatures);
        assert!((17..=40).contains(&st.lands), "{set} seat {seat}: {} lands of {} cards", st.lands, st.cards);
        assert!(st.creatures >= 4, "{set} seat {seat}: {} creatures", st.creatures);
        // the commanders are not in the deck, nor in what is left over
        assert!(commanders.iter().all(|c| !main.contains(c) || pool.iter().filter(|p| p.name == c.name).count() > 1));
    }
}

#[test]
fn computers_draft_and_build_legal_commander_decks_in_all_four_sets() {
    let Some(l) = limited() else { return };
    for (set, pod, seed) in [("CMR", 8, 3), ("CLB", 4, 5), ("CMM", 6, 7), ("MBC", 8, 9)] {
        let d = run(l, set, pod, seed);
        assert!(d.is_commander());
        assert_eq!(d.double_pick, DoublePick::Always);
        for seat in 0..pod {
            assert_eq!(d.seat(seat).expect("a seat").0.len(), 60, "{set}: seat {seat}");
        }
        check_decks(l, &d, set, pod);
        // the first pick of a computer is a commander, and it is in the colours the seat shows
        for seat in 1..pod {
            let lead = d.lead(seat).expect("a lead");
            let cmd = lead.commander.as_ref().expect("a commander was drafted");
            assert_eq!(d.seat(seat).expect("a seat").0[0].name, cmd.name, "{set}");
            let letters = d.seat(seat).expect("a seat").1;
            assert_eq!(letters.len() as u32, l.lead_colors(lead).0.count_ones(), "{set}");
        }
    }
}

#[test]
fn a_person_gets_a_deck_built_for_them_and_an_old_save_is_read() {
    let Some(l) = limited() else { return };
    let d = run(l, "CLB", 4, 2);
    let mine = d.suggest_deck(l, true).expect("a deck");
    let pool = d.picks().to_vec();
    assert!((1..=2).contains(&mine.commanders.len()));
    assert_eq!(problem(l, &pool, &mine.commanders, &mine.main), None);
    // a draft of an ordinary set is not a commander draft, and a save from before has no word of it
    let plain = run(l, "M10", 4, 2);
    assert!(!plain.is_commander());
    let mut json: serde_json::Value = serde_json::to_value(&plain).expect("json");
    json.as_object_mut().expect("an object").remove("commander");
    for seat in json["seats"].as_array_mut().expect("seats") {
        seat.as_object_mut().expect("an object").remove("lead");
    }
    let back: Draft = serde_json::from_value(json).expect("an old draft");
    assert!(!back.is_commander());
    assert_eq!(back.picks(), plain.picks());
}

#[test]
fn a_commander_draft_is_saved_and_taken_up_at_any_pick() {
    let Some(l) = limited() else { return };
    let product = l.product("set:CMM").expect("a product");
    let plan = product.plans(true).remove(0);
    let straight = run(l, "CMM", 4, 3);
    for stop in [0, 1, 2, 31, 50] {
        let mut d = l.start_draft(&product, &plan, 4, None, 3).expect("a draft");
        for _ in 0..stop {
            d.auto_pick(l).expect("a pick");
        }
        let text = serde_json::to_string(&d).expect("json");
        let mut again: Draft = serde_json::from_str(&text).expect("a draft");
        assert_eq!(again.pack(), d.pack());
        while !again.is_over() {
            again.auto_pick(l).expect("a pick");
        }
        assert_eq!(again.picks(), straight.picks(), "stopped at pick {stop}");
        assert_eq!(again.decks(l, true, false).expect("decks"), straight.decks(l, true, false).expect("decks"));
    }
}

#[test]
fn four_computer_decks_play_a_game_of_commander_to_its_end() {
    let Some(l) = limited() else { return };
    let mut finished = 0;
    let mut games = 0;
    for (set, seed) in [("CMR", 11), ("CLB", 12), ("CMM", 13)] {
        let d = run(l, set, 4, seed);
        // seat 0 as a computer would build it, too
        let decks = d.decks(l, true, true).expect("decks");
        assert_eq!(decks.len(), 4);
        let players: Vec<(String, &_)> = decks.iter().enumerate().map(|(i, b)| (format!("P{i}"), b)).collect();
        let stop = AtomicBool::new(false);
        let game = commander::play_pod(&l.world, &players, seed, 400, &stop).expect("a game").expect("not stopped");
        games += 1;
        finished += usize::from(game.winner.is_some());
        eprintln!("{set}: {game:?}");
        // each player has a point for each one they outlast: four players share 0 + 1 + 2 + 3 at most
        assert_eq!(game.points.len(), 4);
        assert!(game.points.iter().all(|p| *p <= 3));
        if let Some(w) = game.winner {
            assert_eq!(game.points[w], 3, "the winner outlasts the other three");
        }
    }
    // a game goes to the end (a winner) in most; none may fail to start
    assert!(finished >= 2, "{finished} of {games} games had a winner");
}
