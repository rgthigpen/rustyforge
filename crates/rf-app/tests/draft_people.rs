//! Drafts and sealed pools with several people: any seats of the table, picking at their own speed, leaving, and what
//! each may see. `fixtures/old_drafts.json` holds drafts saved by the version that had one person, taken at a pick, and
//! how that version finished them. They need Forge's `res` folder (`FORGE_RES`, else the checkout next to this one);
//! without it they pass without checking anything.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use rf_app::limited::Limited;
use rf_app::limited::commander::Lead;
use rf_app::limited::draft::Draft;
use rf_app::limited::packs::Card;
use rf_app::limited::products::{PackSource, Product, Supply};
use rf_app::online::chance;
use rf_app::world::World;
use rf_engine::rng::JavaRandom;
use serde_json::Value;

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
        l.set_cubes_dir(std::env::temp_dir().join("rustyforge-draft-people-tests-no-cubes"));
        Some(l)
    })
    .as_ref()
}

fn product(l: &Limited, id: &str) -> (Product, Vec<PackSource>) {
    let p = l.product(id).expect("a product");
    let plan = p.plans(true).remove(0);
    (p, plan)
}

fn table(l: &Limited, id: &str, pod: usize, people: &[usize], seed: i64) -> Draft {
    let (p, plan) = product(l, id);
    l.start_draft_table(&p, &plan, pod, None, people, seed, &JavaRandom::new(seed)).expect("a draft")
}

/// Every card that the packs of such a draft hold.
fn opened(l: &Limited, id: &str, pod: usize, seed: i64) -> Vec<String> {
    let (p, plan) = product(l, id);
    let rng = JavaRandom::new(seed);
    // a full draft would draw its land set first; these do not
    assert!(p.id != "full");
    let mut supply = Supply::of(&plan, pod);
    let mut all = Vec::new();
    for source in &plan {
        for _ in 0..pod {
            all.extend(l.open_pack(&mut supply, source, &rng).expect("a pack").iter().map(key));
        }
    }
    all.sort();
    all
}

/// Takes each card dealt from those the cube has: none may be dealt more often than it is there.
fn within_the_cube<'a>(l: &Limited, id: &str, dealt: impl Iterator<Item = &'a Card>) {
    let cube = l.cube(id).expect("the cube");
    let mut left: Vec<(String, String, String, usize)> =
        l.cube_cards(&cube).into_iter().map(|(c, n)| (c.name, c.set, c.number, n)).collect();
    for c in dealt {
        let has = left.iter_mut().find(|h| h.0 == c.name && h.1 == c.set && h.2 == c.number && h.3 > 0);
        has.unwrap_or_else(|| panic!("one {} too many", c.name)).3 -= 1;
    }
}

fn key(c: &Card) -> String {
    format!("{}|{}|{}|{}", c.name, c.set, c.number, c.foil)
}

fn names(cards: &[Card]) -> Vec<String> {
    cards.iter().map(|c| c.name.clone()).collect()
}

fn picks(d: &Draft) -> Vec<Vec<String>> {
    (0..d.pod).map(|s| d.seat(s).expect("a seat").0.iter().map(key).collect()).collect()
}

fn all_picked(d: &Draft) -> Vec<String> {
    let mut all: Vec<String> = picks(d).concat();
    all.sort();
    all
}

/// The first of `order` who has a pack picks.
fn step(l: &Limited, d: &mut Draft, order: &[usize]) {
    let seat = order.iter().copied().find(|s| d.pack_for(*s).is_some()).expect("somebody has a pack");
    d.auto_pick_for(l, seat).expect("a pick");
}

fn finish(l: &Limited, d: &mut Draft, order: &[usize]) {
    for _ in 0..2000 {
        if d.is_over() {
            return;
        }
        step(l, d, order);
    }
    panic!("the draft does not end");
}

/// Everybody picks once in turn.
fn lockstep(l: &Limited, d: &mut Draft) {
    let people = d.people().to_vec();
    while !d.is_over() {
        for s in &people {
            if d.pack_for(*s).is_some() {
                d.auto_pick_for(l, *s).expect("a pick");
            }
        }
    }
}

#[test]
fn fast_and_slow_people_get_the_same_cards_and_every_card_is_dealt_once() {
    let Some(l) = limited() else { return };
    for (pod, people) in [(4, vec![0, 2]), (8, vec![1, 4, 5]), (3, vec![0, 1, 2]), (2, vec![0, 1])] {
        let mut even = table(l, "set:M10", pod, &people, 7);
        lockstep(l, &mut even);
        assert_eq!(all_picked(&even), opened(l, "set:M10", pod, 7), "{people:?}");
        assert!(picks(&even).iter().all(|p| p.len() == 45), "{people:?}");
        // one is always the first to pick, then another
        for turn in 0..people.len() {
            let mut order = people.clone();
            order.rotate_left(turn);
            let mut d = table(l, "set:M10", pod, &people, 7);
            finish(l, &mut d, &order);
            assert_eq!(picks(&d), picks(&even), "{people:?} from {turn}");
            assert_eq!(d.decks(l, true, false).unwrap(), even.decks(l, true, false).unwrap());
            assert_eq!(d.decks(l, true, false).unwrap().len(), pod - people.len());
        }
    }
}

#[test]
fn the_slow_persons_queue_grows_and_nobody_waits_for_the_table() {
    let Some(l) = limited() else { return };
    let mut d = table(l, "set:M10", 4, &[0, 2], 3);
    // seat 0 picks as long as it can
    let mut mine = 0;
    while d.pack_for(0).is_some() {
        d.auto_pick_for(l, 0).unwrap();
        mine += 1;
    }
    // its own pack and the one of the computer before it; the rest waits behind seat 2
    assert_eq!(mine, 2);
    // its own, the one of the computer before it, and the two that seat 0 passed on
    assert_eq!(d.waiting(2), 4);
    assert_eq!((d.waiting(1), d.waiting(3)), (0, 0));
    assert_eq!(d.pick_number_for(0), 3);
    assert_eq!(d.total_for(0), 45);
    assert!(d.pick_for(l, 0, &d.pack_for(2).unwrap()[0].clone()).is_err(), "no pack to pick from");
    assert!(!d.coming_for(0).is_empty());
    d.auto_pick_for(l, 2).unwrap();
    assert!(d.pack_for(0).is_some());
}

#[test]
fn drafts_saved_by_the_version_with_one_person_go_on_as_it_would_have() {
    let Some(l) = limited() else { return };
    let old: Vec<Value> = serde_json::from_str(include_str!("fixtures/old_drafts.json")).unwrap();
    let cases = [("set:M10", 4, 5, 6), ("set:CMR", 3, 9, 4), ("set:CMR", 3, 9, 23)];
    assert_eq!(old.len(), cases.len());
    for (case, (id, pod, seed, stop)) in old.iter().zip(cases) {
        let wanted: Vec<Vec<String>> = serde_json::from_value(case["picks"].clone()).unwrap();
        let wanted_decks: Vec<(Vec<String>, Vec<String>)> = serde_json::from_value(case["decks"].clone()).unwrap();
        let check = |mut d: Draft, what: &str| {
            while !d.is_over() {
                d.auto_pick(l).unwrap();
            }
            let got: Vec<Vec<String>> = (0..pod).map(|s| names(d.seat(s).unwrap().0)).collect();
            assert_eq!(got, wanted, "{what} {id} at {stop}");
            let decks: Vec<_> =
                d.decks(l, true, false).unwrap().iter().map(|b| (names(&b.commanders), names(&b.main))).collect();
            assert_eq!(decks, wanted_decks, "{what} {id} at {stop}: decks");
        };
        let saved: Draft = serde_json::from_value(case["saved"].clone()).expect("an old save");
        assert_eq!((saved.people(), saved.picks().len()), (&[0][..], stop));
        check(saved, "the old save");
        let (p, plan) = product(l, id);
        let mut d = l.start_draft(&p, &plan, pod, None, seed).unwrap();
        for _ in 0..stop {
            d.auto_pick(l).unwrap();
        }
        check(d, "a new draft");
    }
}

#[test]
fn double_picks_work_for_each_person() {
    let Some(l) = limited() else { return };
    let mut even = table(l, "set:CMR", 4, &[0, 1, 3], 9);
    assert!(even.is_commander());
    assert!(even.keeps_pack_after_pick_for(1));
    let first = even.pack_for(1).unwrap().to_vec();
    even.auto_pick_for(l, 1).unwrap();
    // the second card comes from the same pack
    assert_eq!(even.pack_for(1).unwrap().len(), first.len() - 1);
    assert!(!even.keeps_pack_after_pick_for(1));
    let mut slow = table(l, "set:CMR", 4, &[0, 1, 3], 9);
    finish(l, &mut slow, &[3, 1, 0]);
    lockstep(l, &mut even);
    assert_eq!(picks(&slow), picks(&even));
    assert_eq!(all_picked(&even), opened(l, "set:CMR", 4, 9));
    assert!(picks(&even).iter().all(|p| p.len() == 60));
}

#[test]
fn each_person_of_a_commander_draft_leads_with_their_own() {
    let Some(l) = limited() else { return };
    let mut d = table(l, "set:CMR", 3, &[0, 2], 4);
    for _ in 0..12 {
        d.auto_pick_for(l, 2).unwrap();
        d.auto_pick_for(l, 0).unwrap();
    }
    let free = l.free_commander_cards(d.seat(2).unwrap().0, false).remove(0);
    let lead = Lead { commander: Some(free.clone()), partner: None };
    d.set_lead_for(l, 2, lead.clone()).unwrap();
    assert_eq!(d.lead(2), Some(&lead));
    assert_eq!(d.view(2).unwrap().lead, lead);
    let mine = d.seat(0).unwrap().0.to_vec();
    let theirs = mine.into_iter().find(|c| !d.seat(2).unwrap().0.iter().any(|o| o.name == c.name)).unwrap();
    assert!(d.set_lead_for(l, 2, Lead { commander: Some(theirs), partner: None }).is_err());
    assert!(d.set_lead_for(l, 1, lead).is_err(), "a computer's seat");
}

#[test]
fn what_is_not_allowed_is_an_error() {
    let Some(l) = limited() else { return };
    let (p, plan) = product(l, "set:M10");
    for people in [&[][..], &[4], &[0, 9]] {
        assert!(l.start_draft_table(&p, &plan, 4, None, people, 1, &JavaRandom::new(1)).is_err(), "{people:?}");
    }
    let mut d = table(l, "set:M10", 4, &[0, 2], 1);
    let card = d.pack_for(0).unwrap()[0].clone();
    for seat in [1, 7] {
        assert!(d.pack_for(seat).is_none());
        assert!(d.pick_for(l, seat, &card).is_err());
        assert!(d.auto_pick_for(l, seat).is_err());
        assert!(d.view(seat).is_err());
        assert!(d.leave(l, seat).is_err());
    }
    assert!(d.pick_for(l, 2, &card).is_err(), "a card of another pack");
    d.leave(l, 2).unwrap();
    assert!(d.pick_for(l, 2, &card).is_err(), "left");
    finish(l, &mut d, &[0]);
    assert!(d.pick_for(l, 0, &card).is_err(), "over");
}

/// Leaves the seats of `leavers` once each has made so many picks, the others drafting on, and checks the outcome.
/// `shut` is how many packs stay unopened.
fn leave_and_finish(l: &Limited, id: &str, pod: usize, people: &[usize], leavers: &[(usize, usize)], shut: usize) {
    let mut d = table(l, id, pod, people, 5);
    let size = if d.is_commander() { 20 } else { 15 };
    let mut gone: Vec<(usize, usize)> = Vec::new();
    for _ in 0..2000 {
        for (seat, after) in leavers {
            if !d.has_left(*seat) && d.seat(*seat).unwrap().0.len() >= *after {
                d.leave(l, *seat).unwrap();
                gone.push((*seat, d.seat(*seat).unwrap().0.len()));
                assert_eq!(d.waiting(*seat), 0);
                assert!(d.pack_for(*seat).is_none());
            }
        }
        if d.is_over() {
            break;
        }
        let mut order = people.to_vec();
        order.reverse();
        step(l, &mut d, &order);
    }
    assert!(d.is_over(), "{people:?} {leavers:?}: does not end");
    assert_eq!(gone.len(), leavers.len(), "{leavers:?}");
    for (seat, had) in &gone {
        assert_eq!(d.seat(*seat).unwrap().0.len(), *had, "a card was taken for seat {seat}");
    }
    let all = all_picked(&d);
    if leavers.len() < people.len() {
        assert_eq!(all.len(), (pod * 3 - shut) * size, "{people:?} {leavers:?}");
        let mut rest = opened(l, id, pod, 5);
        for c in &all {
            rest.remove(rest.iter().position(|o| o == c).expect("dealt twice or never opened"));
        }
        assert_eq!(d.decks(l, true, false).unwrap().len(), pod - people.len());
    } else {
        assert!(d.decks(l, true, false).is_err());
    }
}

#[test]
fn a_person_who_leaves_is_skipped_and_the_draft_ends() {
    let Some(l) = limited() else { return };
    // in the middle of the first pack
    leave_and_finish(l, "set:M10", 4, &[0, 2], &[(2, 3)], 2);
    // as the second round starts: the third pack stays shut
    leave_and_finish(l, "set:M10", 4, &[0, 2], &[(2, 15)], 2);
    // before a single pick, and in the last round
    leave_and_finish(l, "set:M10", 4, &[1, 3], &[(3, 0)], 2);
    leave_and_finish(l, "set:M10", 4, &[1, 3], &[(3, 33)], 0);
    // several, one after the other and at once
    leave_and_finish(l, "set:M10", 8, &[0, 1, 2, 5], &[(1, 4), (2, 4), (5, 20)], 5);
    // all but one, with computers and without
    leave_and_finish(l, "set:M10", 4, &[0, 1, 2, 3], &[(0, 2), (1, 5), (2, 17)], 6);
    leave_and_finish(l, "set:M10", 2, &[0, 1], &[(0, 1)], 2);
    // the last person
    leave_and_finish(l, "set:M10", 4, &[0, 2], &[(0, 3), (2, 9)], 0);
    leave_and_finish(l, "set:M10", 3, &[0, 1, 2], &[(0, 0), (1, 0), (2, 0)], 0);
    // double picks
    leave_and_finish(l, "set:CMR", 4, &[0, 2], &[(2, 3)], 2);
    leave_and_finish(l, "set:CMR", 3, &[0, 1, 2], &[(1, 1), (2, 25)], 3);
}

#[test]
fn a_draft_of_several_is_saved_and_loaded_in_the_middle() {
    let Some(l) = limited() else { return };
    let mut d = table(l, "set:CMR", 4, &[0, 1, 3], 6);
    for n in 0..40 {
        step(l, &mut d, if n % 7 == 0 { &[0, 1, 3] } else { &[3, 1, 0] });
    }
    d.leave(l, 1).unwrap();
    let mut again: Draft = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    assert_eq!(again.view(0).unwrap(), d.view(0).unwrap());
    finish(l, &mut again, &[0, 3]);
    finish(l, &mut d, &[0, 3]);
    assert_eq!(picks(&again), picks(&d));
    assert_eq!(again.decks(l, true, false).unwrap(), d.decks(l, true, false).unwrap());
}

#[test]
fn a_seats_view_holds_nothing_of_the_others() {
    let Some(l) = limited() else { return };
    // nearly every card of this cube is there once, so that a name mostly tells whose it is
    let mut d = table(l, "cube:LSVCube", 6, &[0, 2, 4], 8);
    for n in 0..30 {
        step(l, &mut d, if n % 3 == 0 { &[0, 2, 4] } else { &[4, 2, 0] });
    }
    for seat in [0, 2, 4] {
        let view = d.view(seat).unwrap();
        assert_eq!(view.pack, d.pack_for(seat).unwrap_or_default());
        assert_eq!(view.picks, d.seat(seat).unwrap().0);
        assert_eq!(view.seats.len(), 6);
        assert_eq!(
            view.seats.iter().map(|s| s.waiting).collect::<Vec<_>>(),
            (0..6).map(|s| d.waiting(s)).collect::<Vec<_>>()
        );
        let own: HashSet<String> = view.pack.iter().chain(&view.picks).map(|c| c.name.clone()).collect();
        let mut others: Vec<String> = Vec::new();
        for other in (0..6).filter(|s| *s != seat) {
            others.extend(names(d.seat(other).unwrap().0));
            others.extend(names(d.pack_for(other).unwrap_or_default()));
        }
        assert!(others.len() > 30);
        let text = serde_json::to_string(&view).unwrap();
        for name in others.iter().filter(|n| !own.contains(*n)) {
            assert!(!text.contains(&serde_json::to_string(name).unwrap()), "seat {seat} is told of {name}");
        }
    }
}

#[test]
fn a_cube_deals_no_more_copies_than_it_has_to_several() {
    let Some(l) = limited() else { return };
    let mut d = table(l, "cube:LSVCube", 8, &[0, 3, 6], 2);
    d.leave(l, 3).unwrap();
    finish(l, &mut d, &[6, 0]);
    within_the_cube(l, "LSVCube", (0..8).flat_map(|s| d.seat(s).unwrap().0));
}

#[test]
fn packs_from_secure_chance_are_new_every_time_and_the_draft_is_saved() {
    let Some(l) = limited() else { return };
    let (p, plan) = product(l, "set:BLB");
    let start = || l.start_draft_table(&p, &plan, 4, None, &[0, 1], 1, &chance::rng()).unwrap();
    let mut d = start();
    assert_ne!(names(d.pack_for(0).unwrap()), names(start().pack_for(0).unwrap()));
    for _ in 0..10 {
        d.auto_pick_for(l, 0).ok();
        d.auto_pick_for(l, 1).unwrap();
    }
    let mut again: Draft = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    finish(l, &mut again, &[1, 0]);
    finish(l, &mut d, &[0, 1]);
    assert_eq!(picks(&again), picks(&d));
    assert_eq!(again.decks(l, true, false).unwrap(), d.decks(l, true, false).unwrap());
}

#[test]
fn sealed_gives_each_person_a_pool_and_each_computer_a_deck() {
    let Some(l) = limited() else { return };
    for id in ["set:KHM", "cube:LSVCube"] {
        let p = l.product(id).unwrap();
        let plan = p.plans(false).remove(0);
        let t = l.start_sealed_table(&p, &plan, 3, 2, true, 4, &JavaRandom::new(4)).unwrap();
        assert_eq!((t.people.len(), t.computers.len()), (3, 2), "{id}");
        assert!(t.computers.iter().all(|o| o.deck.main.len() == 40));
        assert!((0..3).all(|n| !t.pool(n).is_empty() && t.pool(n).len() == t.pool(0).len()), "{id}");
        if id.starts_with("cube:") {
            let mine: Vec<Card> = (0..3).flat_map(|n| t.pool(n)).collect();
            within_the_cube(l, "LSVCube", mine.iter().chain(t.computers.iter().flat_map(|o| &o.pool)));
        }
        // one person is the sealed event as it was
        let one = l.start_sealed(&p, &plan, 2, true, 4).unwrap();
        let same = l.start_sealed_table(&p, &plan, 1, 2, true, 4, &JavaRandom::new(4)).unwrap();
        assert_eq!((&one.packs, &one.opponents), (&same.people[0], &same.computers));
        // secure chance opens them as well
        let s = l.start_sealed_table(&p, &plan, 2, 1, true, 4, &chance::rng()).unwrap();
        assert_ne!(s.people[0], t.people[0]);
        assert!(l.start_sealed_table(&p, &plan, 0, 2, true, 4, &chance::rng()).is_err());
    }
}
