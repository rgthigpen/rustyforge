//! Booster draft and sealed against Forge's own data: every set opens, packs have the shape of their sets, a draft goes
//! to the end with every card picked once, it can be saved and taken up again at any pick, the computers' decks are
//! 40 cards of cards the engine can play, and the drafters take what is good in their colours. They need Forge's `res`
//! folder (`FORGE_RES`, else the checkout next to this one); without it they pass without checking anything.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use forge_app::limited::Limited;
use forge_app::limited::draft::Draft;
use forge_app::limited::events::{self, Event};
use forge_app::limited::packs::Card;
use forge_app::limited::products::{Kind, Supply};
use forge_app::world::World;
use forge_engine::rng::JavaRandom;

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
        // the person's own cubes are not read here, whatever is in the home folder
        l.set_cubes_dir(std::env::temp_dir().join("rustyforge-limited-tests-no-cubes"));
        Some(l)
    })
    .as_ref()
}

fn pack_of(l: &Limited, set: &str, seed: i64) -> Vec<Card> {
    let tpl = l.template(set).expect("a booster");
    l.open(&tpl, &JavaRandom::new(seed)).expect("a pack")
}

fn count(cards: &[Card], rarity: char) -> usize {
    cards.iter().filter(|c| c.rarity == rarity).count()
}

#[test]
fn every_set_with_a_booster_opens() {
    let Some(l) = limited() else { return };
    let sets: Vec<_> = l.products().into_iter().filter(|p| p.kind == Kind::Set).collect();
    assert!(sets.len() >= 201, "{} sets", sets.len());
    for p in &sets {
        let code = p.code.as_deref().expect("a code");
        for seed in 0..3 {
            let pack = pack_of(l, code, seed);
            assert!(pack.len() >= 5, "{code}: {} cards", pack.len());
        }
    }
    // newest first
    assert!(sets.windows(2).all(|w| w[0].date >= w[1].date));
}

#[test]
fn packs_have_the_shape_of_their_sets() {
    let Some(l) = limited() else { return };
    // a play booster: 14 cards, one of them a foil
    let blb = pack_of(l, "BLB", 1);
    assert_eq!(blb.len(), 14);
    assert!(blb.iter().filter(|c| c.foil).count() >= 1);
    // a draft booster with a basic land
    let dom = pack_of(l, "DOM", 2);
    assert_eq!(dom.len(), 15);
    assert!(count(&dom, 'L') <= 1);
    assert!(count(&dom, 'C') >= 7 && count(&dom, 'U') >= 2);
    // Innistrad has a slot for a double-faced card, of whatever rarity
    let mut dfc = 0;
    for seed in 0..20 {
        let isd = pack_of(l, "ISD", seed);
        assert_eq!(isd.len(), 15);
        dfc += isd.iter().filter(|c| l.rule(c).is_some_and(|r| r.dfc)).count();
    }
    assert!(dfc >= 20, "{dfc} double-faced cards in 20 packs");
    let mh3 = pack_of(l, "MH3", 3);
    assert!(mh3.len() >= 14);
    // an old set
    let ice = pack_of(l, "ICE", 4);
    assert_eq!(ice.len(), 15);
    assert!(count(&ice, 'R') + count(&ice, 'M') >= 1);
}

#[test]
fn a_cube_gives_packs_of_cards_that_are_not_repeated() {
    let Some(l) = limited() else { return };
    let cube = l.cube("LSVCube").expect("the cube");
    assert!(cube.singleton);
    let mut supply = Supply::default();
    let rng = JavaRandom::new(5);
    let mut seen = std::collections::HashSet::new();
    for _ in 0..24 {
        let pack =
            l.open_pack(&mut supply, &forge_app::limited::products::PackSource::Cube("LSVCube".into()), &rng).unwrap();
        assert_eq!(pack.len(), 15);
        for c in pack {
            assert!(seen.insert(c.name.clone()), "{} twice", c.name);
        }
    }
}

/// No cube gives out more copies of a card than it has, whoever opens them, with as many players as are let in; and the
/// packs of one draft are all as big.
#[test]
fn no_cube_deals_more_copies_than_it_has() {
    let Some(l) = limited() else { return };
    let mut smaller = Vec::new();
    for p in l.products().into_iter().filter(|p| p.id.starts_with("cube:")) {
        let cube = l.cube(p.id.trim_start_matches("cube:")).expect("the cube");
        let mut has: HashMap<(String, String, String), usize> = HashMap::new();
        for (c, n) in l.cube_cards(&cube) {
            *has.entry((c.name, c.set, c.number)).or_default() += n;
        }
        for (draft, pod) in [(true, p.max_pod), (false, p.max_sealed)] {
            let Some(plan) = p.plans(draft).into_iter().next().filter(|plan| !plan.is_empty()) else { continue };
            let mut supply = Supply::of(&plan, pod);
            let rng = JavaRandom::new(11);
            let mut left = has.clone();
            let mut sizes = std::collections::BTreeSet::new();
            for source in plan.iter().cycle().take(plan.len() * pod) {
                let pack = l.open_pack(&mut supply, source, &rng).unwrap_or_else(|e| panic!("{}: {e}", p.name));
                sizes.insert(pack.len());
                for c in pack {
                    let n = left.get_mut(&(c.name.clone(), c.set.clone(), c.number.clone())).expect("of the cube");
                    assert!(*n > 0, "{}: one {} too many", p.name, c.name);
                    *n -= 1;
                }
            }
            assert_eq!(sizes.len(), 1, "{} for {pod}: packs of {sizes:?}", p.name);
            if pod < 8 || sizes.first() != Some(&(cube.template.cards() as usize)) {
                smaller.push(format!(
                    "{} {} {pod} players, packs of {sizes:?}",
                    p.name,
                    if draft { "draft" } else { "sealed" }
                ));
            }
        }
    }
    eprintln!("{} with fewer players or cards:\n{}", smaller.len(), smaller.join("\n"));
}

fn run(l: &Limited, id: &str, pod: usize, seed: i64) -> Draft {
    let product = l.product(id).expect("a product");
    let plan = product.plans(true).remove(0);
    let mut d = l.start_draft(&product, &plan, pod, None, seed).unwrap();
    while !d.is_over() {
        d.auto_pick(l).unwrap();
    }
    d
}

#[test]
fn a_draft_goes_to_the_end_and_every_card_is_picked_once() {
    let Some(l) = limited() else { return };
    for (id, pod) in [("set:DOM", 8), ("set:M10", 4), ("set:ISD", 2), ("cube:LSVCube", 6)] {
        let product = l.product(id).unwrap();
        let plan = product.plans(true).remove(0);
        let mut supply = Supply::default();
        let rng = JavaRandom::new(7);
        // the packs the draft opens, which are the same for the same seed
        let mut all: Vec<Card> = Vec::new();
        for source in &plan {
            for _ in 0..pod {
                all.extend(l.open_pack(&mut supply, source, &rng).unwrap());
            }
        }
        let d = run(l, id, pod, 7);
        let mut picked: Vec<Card> = (0..pod).flat_map(|s| d.seat(s).unwrap().0.to_vec()).collect();
        let key = |c: &Card| format!("{}|{}|{}|{}", c.name, c.set, c.number, c.foil);
        let (mut a, mut b): (Vec<_>, Vec<_>) = (all.iter().map(key).collect(), picked.iter().map(key).collect());
        a.sort();
        b.sort();
        assert_eq!(a, b, "{id}");
        picked.clear();
    }
}

#[test]
fn a_draft_can_be_saved_and_taken_up_at_any_pick() {
    let Some(l) = limited() else { return };
    let product = l.product("set:BLB").unwrap();
    let plan = product.plans(true).remove(0);
    let straight = run(l, "set:BLB", 8, 3);
    for stop in [0, 1, 13, 14, 20, 41] {
        let mut d = l.start_draft(&product, &plan, 8, None, 3).unwrap();
        for _ in 0..stop {
            d.auto_pick(l).unwrap();
        }
        let text = serde_json::to_string(&d).unwrap();
        let mut again: Draft = serde_json::from_str(&text).unwrap();
        assert_eq!(again.pack(), d.pack());
        while !again.is_over() {
            again.auto_pick(l).unwrap();
        }
        assert_eq!(again.picks(), straight.picks(), "stopped at pick {stop}");
        let (a, b) = (again.decks(l, true, false).unwrap(), straight.decks(l, true, false).unwrap());
        assert_eq!(a, b);
    }
}

#[test]
fn the_computers_decks_have_forty_playable_cards() {
    let Some(l) = limited() else { return };
    let t = Instant::now();
    let d = run(l, "set:DMU", 8, 11);
    eprintln!("a draft with decks: {:?}", t.elapsed());
    let decks = d.decks(l, true, false).unwrap();
    assert_eq!(decks.len(), 7);
    for deck in decks {
        assert_eq!(deck.main.len(), 40);
        assert!(deck.main.iter().all(|c| l.world.can_play(&c.name)), "an unplayable card in a deck");
        let st = l.deck_stats(&deck.main);
        // more only where the pool has too few cards that the engine plays
        assert!(st.lands >= 16 && (st.lands <= 18 || st.cards - st.lands < 22), "{} lands", st.lands);
    }
    let mine = d.suggest_deck(l, true).unwrap();
    assert_eq!(mine.main.len(), 40);
}

#[test]
fn a_draft_with_decks_takes_well_under_a_second() {
    let Some(l) = limited() else { return };
    run(l, "set:BLB", 8, 1);
    let t = Instant::now();
    let d = run(l, "set:BLB", 8, 2);
    d.decks(l, true, true).unwrap();
    let took = t.elapsed();
    eprintln!("{took:?}");
    // a build without optimisation, with other tests running, is allowed ten times that
    let limit = if cfg!(debug_assertions) { 10_000 } else { 1000 };
    assert!(took.as_millis() < limit, "{took:?}");
}

fn m10(name: &str, rarity: char) -> Card {
    Card { name: name.to_owned(), set: "M10".to_owned(), number: String::new(), foil: false, rarity, art: 1 }
}

#[test]
fn a_drafter_takes_the_stronger_card_in_its_colours_and_keeps_to_them() {
    let Some(l) = limited() else { return };
    use forge_cards::mana::Colors;
    let red = Colors(8);
    let pack = [m10("Spellbook", 'U'), m10("Shivan Dragon", 'R'), m10("Cancel", 'C')];
    let deck = [m10("Fireball", 'U')];
    let ranked = l.rank_in_pack(&pack, &deck, red, true, None);
    assert_eq!(ranked[0].name, "Shivan Dragon");
    // red and green are chosen: a blue card that ranks higher still loses to a green one that ranks lower
    let pack = [m10("Mind Control", 'U'), m10("Elvish Archdruid", 'R')];
    let ranked = l.rank_in_pack(&pack, &deck, Colors(8 | 16), false, None);
    assert_eq!(ranked[0].name, "Elvish Archdruid");
    // while there is room for a colour, the better card wins
    let ranked = l.rank_in_pack(&pack, &deck, red, true, None);
    assert_eq!(ranked[0].name, "Mind Control");
    // and over a whole draft the decks are two colours
    let d = run(l, "set:M10", 8, 21);
    for deck in d.decks(l, true, false).unwrap() {
        let st = l.deck_stats(&deck.main);
        assert!(st.colored_cards.iter().filter(|c| **c >= 5).count() <= 2, "{:?}", st.colored_cards);
    }
}

#[test]
fn sealed_pools_make_decks_and_events_are_kept() {
    let Some(l) = limited() else { return };
    let product = l.product("set:KHM").unwrap();
    let plan = product.plans(false).remove(0);
    let s = l.start_sealed(&product, &plan, 7, true, 4).unwrap();
    assert_eq!(s.pool().len(), 6 * 15);
    assert_eq!(s.opponents.len(), 7);
    assert!(s.opponents.iter().all(|o| o.deck.main.len() == 40));
    let mine = l.suggest_deck(&s.pool(), s.land_set.as_deref(), true, 1).unwrap();
    assert_eq!(mine.main.len(), 40);
    let dir = std::env::temp_dir().join(format!("rustyforge-limited-{}", std::process::id()));
    let event = Event::of_sealed(&product, &s, mine);
    event.save(&dir).unwrap();
    let draft = l
        .start_draft(&l.product("set:BLB").unwrap(), &l.product("set:BLB").unwrap().plans(true).remove(0), 8, None, 2)
        .unwrap();
    let unfinished = Event::of_draft(l, &l.product("set:BLB").unwrap(), &draft, true).unwrap();
    unfinished.save(&dir).unwrap();
    let listed = events::list(&dir);
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().any(|e| e.unfinished));
    let back = events::load(&dir, &event.id).unwrap();
    assert_eq!(back.seats.len(), 8);
    assert!(back.rounds.is_empty());
    events::delete(&dir, &event.id).unwrap();
    assert_eq!(events::list(&dir).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
