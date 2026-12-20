//! The person's own cubes: saved, listed, opened again, renamed, copied from a built-in cube, dealt in drafts and sealed
//! pools, and filled from a CubeCobra list. Every test has a folder of its own in the temp folder, never the real one.
//! They need Forge's `res` folder (`FORGE_RES`, else the checkout next to this one); without it they pass without
//! checking anything.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use forge_app::builder::Draft;
use forge_app::deckio;
use forge_app::decks::Line;
use forge_app::limited::Limited;
use forge_app::limited::hub::Hub;
use forge_app::limited::products::{Kind, Supply};
use forge_app::world::World;
use forge_engine::rng::JavaRandom;

fn res() -> Option<PathBuf> {
    let res = std::env::var_os("FORGE_RES").map(PathBuf::from).unwrap_or_else(|| {
        let above = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors();
        above.map(|d| d.join("forge/forge-gui/res")).find(|p| p.is_dir()).unwrap_or_default()
    });
    if res.join("cardsfolder").is_dir() {
        Some(res)
    } else {
        eprintln!("no Forge res at {}: nothing checked", res.display());
        None
    }
}

fn world() -> Option<Arc<World>> {
    static W: OnceLock<Option<Arc<World>>> = OnceLock::new();
    W.get_or_init(|| Some(Arc::new(World::load(&res()?).expect("Forge's cards")))).clone()
}

/// A Limited of its own, whose cubes are in a new folder of the temp folder.
fn fresh(name: &str) -> Option<(Arc<Limited>, PathBuf)> {
    let l = Arc::new(Limited::load(world()?, &res()?));
    let dir = std::env::temp_dir().join(format!("rustyforge-cubes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    l.set_cubes_dir(dir.join("cubes"));
    Some((l, dir))
}

/// The names of the cards of a built-in cube.
fn names_of(l: &Limited, id: &str) -> Vec<String> {
    l.cube_draft(Some(id), true).expect("a copy").main.into_iter().map(|c| c.name).collect()
}

fn lines(names: &[String], copies: usize) -> Vec<Line> {
    names.iter().map(|n| Line::new(copies, n)).collect()
}

fn count(d: &Draft) -> usize {
    d.main.iter().map(|l| l.count).sum()
}

fn meta<'a>(d: &'a Draft, key: &str) -> Option<&'a str> {
    d.meta.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn own_ids(l: &Limited) -> Vec<String> {
    l.own_products().into_iter().map(|p| p.id).collect()
}

#[test]
fn a_cube_is_saved_listed_and_opened_again() {
    let Some((l, dir)) = fresh("save") else { return };
    assert!(own_ids(&l).is_empty());
    // the folder is made when a cube is first saved
    assert!(!dir.join("cubes").exists());
    let mut d = l.cube_draft(None, false).expect("a new cube");
    assert_eq!((d.name.as_str(), d.id.clone(), count(&d)), ("New cube", None, 0));
    assert_eq!((meta(&d, "Packs"), meta(&d, "Cards")), (Some("3"), Some("15")));
    d.name = "Pauper night".into();
    d.main = lines(&names_of(&l, "cube:Cube Tutor 360 Pauper")[..120], 1);
    let id = l.save_cube(&d).expect("saved");
    assert_eq!(id, "cube:own/Pauper night");
    assert!(dir.join("cubes/Pauper night.dck").is_file());
    // no half-written file is left
    assert!(
        std::fs::read_dir(dir.join("cubes"))
            .expect("folder")
            .flatten()
            .all(|e| e.path().extension().is_some_and(|x| x == "dck"))
    );
    assert_eq!(own_ids(&l), std::slice::from_ref(&id));
    let back = l.cube_draft(Some(&id), false).expect("opened");
    assert_eq!((back.id.as_deref(), back.name.as_str(), count(&back)), (Some(id.as_str()), "Pauper night", 120));
    assert_eq!(back.main, d.main);
    // a new Limited that reads the same folder finds it too
    let again = Limited::load(world().expect("cards"), &res().expect("res"));
    again.set_cubes_dir(dir.join("cubes"));
    assert_eq!(own_ids(&again), [id]);
}

#[test]
fn the_newest_saved_is_first_and_then_the_built_in_ones() {
    let Some((l, dir)) = fresh("order") else { return };
    let names = names_of(&l, "cube:Cube Tutor 360 Pauper");
    let mut ids = Vec::new();
    for (i, name) in ["Old", "Middle", "New"].into_iter().enumerate() {
        let mut d = l.cube_draft(None, false).expect("new");
        d.name = name.into();
        d.main = lines(&names[..40], 1);
        ids.push(l.save_cube(&d).expect("saved"));
        // a file is as old as the clock says
        let file =
            std::fs::File::options().write(true).open(dir.join("cubes").join(format!("{name}.dck"))).expect("file");
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + 1000 * i as u64)).expect("time");
    }
    // saved again, so changed last
    let mut d = l.cube_draft(Some(&ids[0]), false).expect("open");
    d.main.push(Line::new(1, &names[41]));
    l.save_cube(&d).expect("saved");
    let order: Vec<String> = l.products().into_iter().filter(|p| p.kind == Kind::Cube).map(|p| p.id).collect();
    assert_eq!(order[..3], [ids[0].clone(), ids[2].clone(), ids[1].clone()]);
    assert!(order[3..].iter().all(|id| !id.starts_with("cube:own/")));
    assert!(order.len() > 10);
}

#[test]
fn renaming_keeps_the_file_and_the_id() {
    let Some((l, dir)) = fresh("rename") else { return };
    let mut d = l.cube_draft(None, false).expect("new");
    d.name = "First name".into();
    d.main = lines(&names_of(&l, "cube:Cube Tutor 360 Pauper")[..30], 1);
    let id = l.save_cube(&d).expect("saved");
    let mut d = l.cube_draft(Some(&id), false).expect("open");
    d.name = "Second name".into();
    assert_eq!(l.save_cube(&d).expect("saved again"), id);
    assert!(dir.join("cubes/First name.dck").is_file());
    assert!(!dir.join("cubes/Second name.dck").exists());
    assert_eq!(l.product(&id).expect("still there").name, "Second name");
    assert_eq!(l.own_products().len(), 1);
    assert_eq!(std::fs::read_dir(dir.join("cubes")).expect("folder").count(), 1);
}

#[test]
fn two_cubes_of_one_name_keep_to_their_own_files() {
    let Some((l, dir)) = fresh("twins") else { return };
    let names = names_of(&l, "cube:Cube Tutor 360 Pauper");
    let mut ids = Vec::new();
    for n in [10, 20, 30] {
        let mut d = l.cube_draft(None, false).expect("new");
        d.main = lines(&names[..n], 1);
        ids.push(l.save_cube(&d).expect("saved"));
    }
    assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), 3);
    for (id, n) in ids.iter().zip([10, 20, 30]) {
        let d = l.cube_draft(Some(id), false).expect("open");
        assert_eq!((d.name.as_str(), count(&d)), ("New cube", n));
    }
    assert_eq!(std::fs::read_dir(dir.join("cubes")).expect("folder").count(), 3);
}

#[test]
fn odd_names_stay_in_the_folder() {
    let Some((l, dir)) = fresh("odd") else { return };
    let names = names_of(&l, "cube:Cube Tutor 360 Pauper");
    for name in ["../x", "a/b", "", "   ", "..", "a\\b", "x\ny", "con.dck/../../up", "\u{e9}t\u{e9} \u{1f525}"] {
        let mut d = l.cube_draft(None, false).expect("new");
        d.name = name.into();
        d.main = lines(&names[..6], 1);
        let id = l.save_cube(&d).unwrap_or_else(|e| panic!("{name:?}: {e}"));
        let stem = id.strip_prefix("cube:own/").expect("an own id");
        assert!(!stem.is_empty() && !stem.contains(['/', '\\']) && !stem.contains(".."), "{name:?}: {id}");
        assert!(dir.join("cubes").join(format!("{stem}.dck")).is_file(), "{name:?}");
        // it opens, with the name as it was written (a line break is a space)
        let back = l.cube_draft(Some(&id), false).expect("open");
        let want = name.replace('\n', " ");
        assert_eq!(back.name, if want.trim().is_empty() { "New cube" } else { want.trim() });
    }
    // nothing was written outside the folder of the cubes
    let outside: Vec<_> = std::fs::read_dir(&dir).expect("folder").flatten().map(|e| e.file_name()).collect();
    assert_eq!(outside, ["cubes"]);
    assert!(std::fs::read_dir(dir.join("cubes")).expect("folder").flatten().all(|e| e.path().is_file()));
    // an id that climbs out of the folder is no cube, and saving over it makes a new file inside
    assert!(l.cube_draft(Some("cube:own/../cubes/x"), false).is_err());
    let mut d = l.cube_draft(None, false).expect("new");
    d.id = Some("cube:own/../escaped".into());
    d.name = "Climber".into();
    let id = l.save_cube(&d).expect("saved");
    assert_eq!(id, "cube:own/Climber");
    assert!(!dir.join("escaped.dck").exists());
}

#[test]
fn a_copy_of_a_built_in_cube_is_as_large_and_leaves_it_alone() {
    let Some((l, dir)) = fresh("copy") else { return };
    let id = "cube:Cube Tutor 360 Pauper";
    let before = l.cube("Cube Tutor 360 Pauper").expect("the cube");
    let cards_before: Vec<_> = l.cube_cards(&before).into_iter().map(|(c, n)| (c.name, n)).collect();
    let product_before = l.product(id).expect("product");
    let mut d = l.cube_draft(Some(id), true).expect("a copy");
    assert_eq!(d.id, None);
    assert_eq!(count(&d), 360);
    assert_eq!(d.name, "Cube Tutor 360 Pauper");
    // saved as it is, it is a cube of its own that is dealt like the cube
    let own = l.save_cube(&d).expect("saved");
    assert!(own.starts_with("cube:own/"));
    let copy = l.cube(own.trim_start_matches("cube:")).expect("the copy");
    assert_eq!(l.cube_count(&copy), l.cube_count(&before));
    let (a, b) = (l.product(&own).expect("product"), product_before);
    assert_eq!(
        (a.draft_packs, a.sealed_packs, a.max_pod, a.max_sealed),
        (b.draft_packs, b.sealed_packs, b.max_pod, b.max_sealed)
    );
    // the built-in cube is as it was, and nothing was written but the copy
    let after = l.cube("Cube Tutor 360 Pauper").expect("the cube");
    assert_eq!(l.cube_cards(&after).into_iter().map(|(c, n)| (c.name, n)).collect::<Vec<_>>(), cards_before);
    assert_eq!(l.product(id).expect("product").draft_packs, 3);
    assert_eq!(std::fs::read_dir(dir.join("cubes")).expect("folder").count(), 1);
    // saving it again is the same cube, not a third
    d = l.cube_draft(Some(&own), false).expect("open the copy");
    assert_eq!(d.id.as_deref(), Some(own.as_str()));
    l.save_cube(&d).expect("saved");
    assert_eq!(l.own_products().len(), 1);
    // a copy of an own cube, asked for as a copy, has no id either
    assert_eq!(l.cube_draft(Some(&own), true).expect("copy").id, None);
}

#[test]
fn changing_the_cards_of_a_pack_drops_the_booster() {
    let Some((l, dir)) = fresh("booster") else { return };
    // a cube whose packs have slots of their own
    let slotted = l
        .built_in_cubes()
        .iter()
        .find(|c| c.template.slots.iter().any(|(s, _)| !s.eq_ignore_ascii_case("any")))
        .map(|c| format!("cube:{}", c.id));
    let Some(id) = slotted else { return };
    let mut d = l.cube_draft(Some(&id), true).expect("copy");
    let booster = meta(&d, "Booster").expect("it keeps the slots").to_owned();
    assert!(meta(&d, "Cards").is_some() && meta(&d, "Rankings").is_some());
    let own = l.save_cube(&d).expect("saved");
    let file = |own: &str| {
        std::fs::read_to_string(dir.join("cubes").join(format!("{}.dck", own.trim_start_matches("cube:own/"))))
            .expect("file")
    };
    assert!(file(&own).contains(&format!("Booster={booster}")));
    // the same size of a pack keeps them; another does not, and the packs are cards of any kind
    let mut again = l.cube_draft(Some(&own), false).expect("open");
    assert_eq!(meta(&again, "Booster"), Some(booster.as_str()));
    let cards: usize = meta(&again, "Cards").and_then(|c| c.parse().ok()).expect("a number");
    let other = if cards > 5 { cards - 1 } else { cards + 1 };
    again.meta.iter_mut().filter(|(k, _)| k == "Cards").for_each(|(_, v)| *v = other.to_string());
    assert_eq!(l.check_cube(&again).count, count(&again));
    l.save_cube(&again).expect("saved");
    let text = file(&own);
    assert!(!text.contains("Booster="), "{text}");
    assert!(text.contains(&format!("Cards={other}")));
    assert_eq!(l.cube(own.trim_start_matches("cube:")).expect("cube").template.cards() as usize, other);
    d = l.cube_draft(Some(&own), false).expect("open");
    assert_eq!(meta(&d, "Booster"), None);
    // a cube that was never a copy has no booster to keep, whatever is in its metadata
    d.meta.push(("Booster".into(), "5 Rare".into()));
    l.save_cube(&d).expect("saved");
    assert!(!file(&own).contains("Booster="));
}

/// Opens every pack of a draft or a sealed pool of a cube and counts what came out, by name.
fn dealt(l: &Limited, id: &str, draft: bool, pod: usize) -> HashMap<String, usize> {
    let product = l.product(id).expect("a product");
    let plan = product.plans(draft).remove(0);
    let mut supply = Supply::of(&plan, pod);
    let rng = JavaRandom::new(3);
    let mut out: HashMap<String, usize> = HashMap::new();
    for source in plan.iter().cycle().take(plan.len() * pod) {
        for c in l.open_pack(&mut supply, source, &rng).expect("a pack") {
            *out.entry(c.name).or_default() += 1;
        }
    }
    out
}

#[test]
fn a_cube_with_several_copies_never_deals_more_than_it_has() {
    let Some((l, _)) = fresh("copies") else { return };
    let names = names_of(&l, "cube:Cube Tutor 360 Pauper");
    let mut d = l.cube_draft(None, false).expect("new");
    // 120 cards, three of each, and a pair and a single of more
    d.main = lines(&names[..120], 3);
    d.main.extend(lines(&names[120..140], 2));
    d.main.extend(lines(&names[140..150], 1));
    let want: HashMap<String, usize> = d.main.iter().map(|l| (l.name.clone(), l.count)).collect();
    let id = l.save_cube(&d).expect("saved");
    let p = l.product(&id).expect("product");
    assert!(p.draft_packs > 0 && p.sealed_packs > 0);
    let checked = l.check_cube(&d);
    assert_eq!(checked.count, 360 + 40 + 10);
    for (draft, pod) in [(true, checked.draft), (false, checked.sealed)] {
        assert!(pod >= 2, "{pod} seats");
        for players in [pod, 2] {
            let got = dealt(&l, &id, draft, players);
            assert!(!got.is_empty());
            for (name, n) in got {
                assert!(
                    n <= want[&name],
                    "{} for {players}: {n} {name}, the cube has {}",
                    if draft { "draft" } else { "sealed" },
                    want[&name]
                );
            }
        }
    }
    // eight players of a draft, when so many can sit down
    let eight = l.cube_players(&l.cube(id.trim_start_matches("cube:")).expect("cube"), 3);
    assert_eq!(eight, 8.min(checked.draft));
}

#[test]
fn the_seats_are_the_products() {
    let Some((l, _)) = fresh("seats") else { return };
    let names = names_of(&l, "cube:Cube Tutor 360 Pauper");
    for n in [0usize, 1, 40, 90, 150, 360] {
        let mut d = l.cube_draft(None, false).expect("new");
        d.main = lines(&names[..n], 1);
        let c = l.check_cube(&d);
        let id = l.save_cube(&d).expect("saved");
        let p = l.product(&id).expect("product");
        // the seats the editor shows are those the product lets in
        assert_eq!(c.draft, if p.draft_packs > 0 { p.max_pod } else { 0 }, "{n} cards");
        assert_eq!(c.sealed, if p.sealed_packs > 0 { p.max_sealed } else { 0 }, "{n} cards");
        assert_eq!(c.count, n);
        std::fs::remove_dir_all(l.cubes_dir()).expect("clean");
        l.set_cubes_dir(l.cubes_dir());
    }
    // 360 cards of 15 for 3 packs: eight players need 336
    let mut d = l.cube_draft(None, false).expect("new");
    d.main = lines(&names[..336], 1);
    assert_eq!(l.check_cube(&d).draft, 8);
    d.main = lines(&names[..335], 1);
    assert_eq!(l.check_cube(&d).draft, 7);
    // six packs of sealed take twice as many
    assert_eq!(l.check_cube(&d).sealed, 3);
    // an unknown card is told, and is not dealt
    d.main.push(Line::new(1, "Not A Card At All"));
    assert_eq!(l.check_cube(&d).unknown, ["Not A Card At All"]);
    assert_eq!(l.check_cube(&d).count, 336);
}

fn hub_in(l: &Arc<Limited>, dir: &Path, told: Arc<AtomicBool>) -> Arc<Hub> {
    Hub::new(Arc::clone(l), dir.join("events"), Box::new(move || told.store(true, Ordering::SeqCst)))
}

#[test]
fn a_saved_change_shows_in_the_next_draft_without_a_restart() {
    let Some((l, dir)) = fresh("live") else { return };
    let hub = hub_in(&l, &dir, Arc::default());
    let names = names_of(&l, "cube:Cube Tutor 360 Pauper");
    let find = |hub: &Hub, id: &str| {
        let home = hub.home();
        home["products"].as_array().expect("products").iter().find(|p| p["id"] == id).cloned()
    };
    // the built-in cubes are there before and after
    let builtin = hub.home()["products"].as_array().expect("products").iter().filter(|p| p["kind"] == "cube").count();
    assert!(builtin > 10);
    let mut d = l.cube_draft(None, false).expect("new");
    d.name = "Growing".into();
    d.main = lines(&names[..60], 1);
    let id = l.save_cube(&d).expect("saved");
    // listed, though a draft cannot be opened yet
    let p = find(&hub, &id).expect("listed");
    assert_eq!((p["draft"].clone(), p["sealed"].clone(), p["own"].clone()), (false.into(), false.into(), true.into()));
    assert!(hub.start(true, &id, None, 4, 1).is_err());
    // more cards: the next draft is of them, with no restart
    d.id = Some(id.clone());
    d.main = lines(&names[..200], 1);
    l.save_cube(&d).expect("saved again");
    let p = find(&hub, &id).expect("listed");
    assert_eq!((p["draft"].clone(), p["draftPacks"].clone()), (true.into(), 3.into()));
    assert!(p["maxPod"].as_u64().expect("a number") >= 4);
    let view = hub.start(true, &id, None, 4, 1).expect("a draft");
    assert_eq!(view["phase"], "draft");
    assert_eq!(view["pack"].as_array().map(Vec::len), Some(15));
    // fewer packs
    d.meta.iter_mut().filter(|(k, _)| k == "Packs").for_each(|(_, v)| *v = "2".into());
    l.save_cube(&d).expect("saved");
    assert_eq!(find(&hub, &id).expect("listed")["draftPacks"], 2);
    // renamed: the same product, the new name
    d.name = "Grown".into();
    l.save_cube(&d).expect("saved");
    assert_eq!(find(&hub, &id).expect("listed")["name"], "Grown");
    // the own ones come first among the cubes, and the built-in ones are all still there
    let cubes: Vec<Value> =
        hub.home()["products"].as_array().expect("products").iter().filter(|p| p["kind"] == "cube").cloned().collect();
    assert_eq!(cubes.len(), builtin + 1);
    assert_eq!(cubes[0]["id"], id.as_str());
    // a cube shows the art of one of its cards, and an own cube has no code
    assert!(cubes[0]["art"].as_str().is_some_and(|a| a.starts_with("a|")));
    assert_eq!(cubes[0]["code"], Value::Null);
    assert!(cubes[1]["art"].is_string());
}

use serde_json::Value;

#[test]
fn a_cube_of_too_few_cards_is_listed_and_cannot_be_opened() {
    let Some((l, dir)) = fresh("small") else { return };
    let hub = hub_in(&l, &dir, Arc::default());
    for n in [0usize, 1, 25] {
        let mut d = l.cube_draft(None, false).expect("new");
        d.name = format!("Tiny {n}");
        d.main = lines(&names_of(&l, "cube:Cube Tutor 360 Pauper")[..n], 1);
        let id = l.save_cube(&d).expect("saved");
        let home = hub.home();
        let p = home["products"]
            .as_array()
            .expect("products")
            .iter()
            .find(|p| p["id"] == id.as_str())
            .cloned()
            .expect("listed");
        assert_eq!((p["draft"].clone(), p["sealed"].clone()), (false.into(), false.into()), "{n} cards");
        assert!(hub.start(true, &id, None, 2, 1).is_err(), "{n} cards");
        assert!(hub.start(false, &id, None, 2, 1).is_err(), "{n} cards");
        // and it opens in the editor
        assert_eq!(count(&l.cube_draft(Some(&id), false).expect("open")), n);
        assert_eq!(l.check_cube(&l.cube_draft(Some(&id), false).expect("open")).draft, 0);
    }
}

#[test]
fn a_cubecobra_csv_and_a_plain_list_are_read() {
    let Some(w) = world() else { return };
    let ix = w.index();
    let csv = "Name,CMC,Type,Color,Set,Collector Number,Rarity,Color Category,status,Finish,maybeboard,image URL,image Back URL,tags,Notes,MTGO ID\r\n\
        \"Lightning Bolt\",1,Instant,R,2x2,117,common,r,Owned,Non-foil,false,,,,,\r\n\
        \"Gideon, Ally of Zendikar\",4,Legendary Planeswalker \u{2014} Gideon,W,bfz,29,mythic,w,Owned,Non-foil,false,,,,\"a \"\"note\"\", with a comma\",\r\n\
        Counterspell,2,Instant,U,mh2,267,uncommon,u,Owned,Non-foil,true,,,,,\r\n\
        Fire/Ice,2,Instant,M,,,,m,Owned,Non-foil,false,,,,,\r\n\
        Lightning Bolt,1,Instant,R,,,,r,Owned,Non-foil,false,,,,,\r\n\
        Fake Cardname,1,Instant,R,,,,r,Owned,Non-foil,false,,,,,\r\n";
    let r = deckio::import_cube(csv, ix);
    assert_eq!(r.style, deckio::Style::Csv);
    let main: Vec<(usize, &str)> = r.deck.main.iter().map(|l| (l.count, l.name.as_str())).collect();
    // a card twice is two; the maybeboard is left out; a split card with one slash is found
    assert!(main.contains(&(1, "Gideon, Ally of Zendikar")), "{main:?}");
    assert!(main.iter().any(|(n, name)| *name == "Lightning Bolt" && *n >= 1));
    assert_eq!(r.deck.main.iter().filter(|l| l.name == "Lightning Bolt").map(|l| l.count).sum::<usize>(), 2);
    assert!(!main.iter().any(|(_, n)| *n == "Counterspell"));
    assert!(main.iter().any(|(_, n)| n.starts_with("Fire")), "{main:?}");
    assert!(r.deck.sideboard.is_empty() && r.deck.commander.is_empty());
    let kinds: Vec<&str> = r.lines.iter().map(|l| l.what).collect();
    assert_eq!(kinds[0], "header");
    assert!(kinds.contains(&"skipped") && kinds.contains(&"unknown"), "{kinds:?}");
    assert_eq!(r.lines.iter().find(|l| l.what == "unknown").and_then(|l| l.card.clone()), None);
    // the printing that a row names is kept, where there is one
    let bolt = r.deck.main.iter().find(|l| l.name == "Lightning Bolt" && l.set.is_some());
    assert!(bolt.is_none_or(|l| l.set.as_deref() == Some("2X2")));

    // one name a line, a blank line between groups, a heading that leaves the rest out
    let list = "Lightning Bolt\nGiant Growth\n\nCounterspell\nDark Ritual\n\nSideboard\nDuress\nMaybeboard\nTerror\n";
    let r = deckio::import_cube(list, ix);
    let names: Vec<&str> = r.deck.main.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Lightning Bolt", "Giant Growth", "Counterspell", "Dark Ritual"]);
    assert!(r.deck.sideboard.is_empty());
    // the same text as a deck has a sideboard: only a cube puts it all in one
    let d = deckio::import("Lightning Bolt\nGiant Growth\n\nDuress\n", ix, false);
    assert_eq!(d.deck.sideboard.len(), 1);
    let c = deckio::import_cube("2 Lightning Bolt\n1 Giant Growth\n\n1 Duress\n", ix);
    assert_eq!((c.deck.main.len(), c.deck.main[0].count), (3, 2));
}

#[test]
fn a_big_cube_is_checked_in_a_blink() {
    let Some((l, _)) = fresh("big") else { return };
    let Some(cube) = l.cube("Old School 93-94 (540 Cards, Cube Cobra)") else { return };
    let d = l.cube_draft(Some(&format!("cube:{}", cube.id)), true).expect("copy");
    let started = std::time::Instant::now();
    let c = l.check_cube(&d);
    let ms = started.elapsed().as_millis();
    eprintln!("{} cards checked in {ms} ms", c.count);
    assert!(c.count > 500);
    // the editor asks after every click; even a test build must answer in well under a second
    assert!(ms < 1500, "{ms} ms");
}

/// A "Trash" that is a folder of the temp folder.
fn bin(dir: &Path) -> impl Fn(&Path) -> Result<(), String> {
    let to = dir.join("bin");
    move |file: &Path| {
        std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
        std::fs::rename(file, to.join(file.file_name().unwrap())).map_err(|e| e.to_string())
    }
}

#[test]
fn a_cube_is_deleted_alone_and_is_gone_from_the_lists() {
    let Some((l, dir)) = fresh("delete") else { return };
    let hub = hub_in(&l, &dir, Arc::default());
    let gone = bin(&dir);
    let names = names_of(&l, "cube:Cube Tutor 360 Pauper");
    let mut ids = Vec::new();
    for (n, name) in ["One", "Two"].into_iter().enumerate() {
        let mut d = l.cube_draft(None, false).expect("new");
        d.name = name.into();
        d.main = lines(&names[..60 + n], 1);
        ids.push(l.save_cube(&d).expect("saved"));
    }
    assert_eq!(own_ids(&l).len(), 2);
    // the built-in ones, odd ids and other files are refused; nothing moves
    let builtin = "cube:Cube Tutor 360 Pauper";
    for id in
        [builtin, "own/One", "cube:own/../x", "cube:own/", "cube:own/a/b", "cube:own//etc/passwd", "cube:own/Nope"]
    {
        assert!(l.delete_cube(id, &gone).is_err(), "{id}");
    }
    assert!(!dir.join("bin").exists() && own_ids(&l).len() == 2);
    // a Trash that cannot take it leaves the cube where it is
    assert!(l.delete_cube(&ids[0], &|_: &Path| Err("no Trash".to_owned())).is_err());
    assert_eq!(own_ids(&l).len(), 2);
    // the one goes, from the folder, the products and the home; the other stays
    assert!(own_ids(&l).contains(&ids[0]));
    l.delete_cube(&ids[0], &gone).expect("deleted");
    assert!(!dir.join("cubes/One.dck").exists() && dir.join("cubes/Two.dck").is_file());
    assert!(dir.join("bin/One.dck").is_file());
    assert_eq!(own_ids(&l), [ids[1].clone()]);
    let home = hub.home();
    let listed: Vec<&str> =
        home["products"].as_array().expect("products").iter().filter_map(|p| p["id"].as_str()).collect();
    assert!(!listed.contains(&ids[0].as_str()) && listed.contains(&ids[1].as_str()));
    // opening or editing it is told, not a panic
    assert!(l.cube_draft(Some(&ids[0]), false).is_err() && l.cube_draft(Some(&ids[0]), true).is_err());
    assert!(hub.start(true, &ids[0], None, 4, 1).is_err());
    assert!(l.delete_cube(&ids[0], &gone).is_err());
}

#[test]
fn a_draft_of_a_deleted_cube_goes_on() {
    let Some((l, dir)) = fresh("delete-draft") else { return };
    let hub = hub_in(&l, &dir, Arc::default());
    let mut d = l.cube_draft(None, false).expect("new");
    d.name = "Short lived".into();
    d.main = lines(&names_of(&l, "cube:Cube Tutor 360 Pauper")[..200], 1);
    let id = l.save_cube(&d).expect("saved");
    let view = hub.start(true, &id, None, 4, 7).expect("a draft");
    let event = view["id"].as_str().expect("an id").to_owned();
    let first = view["pack"][0]["name"].as_str().expect("a card").to_owned();
    hub.pick(&event, 0).expect("a pick");
    l.delete_cube(&id, &bin(&dir)).expect("deleted");
    // the event is read again from its file, and the drafting goes on to the end
    let reopened = hub.open(&event).expect("the event opens");
    assert_eq!(reopened["phase"], "draft");
    assert_eq!(reopened["picks"][0]["name"], first.as_str());
    let mut view = reopened;
    while view["phase"] == "draft" {
        view = hub.pick(&event, 0).expect("a pick");
    }
    let build = hub.build(&event).expect("to build");
    let pool: u64 =
        build["draft"]["side"].as_array().expect("a pool").iter().map(|l| l["count"].as_u64().unwrap_or(0)).sum();
    assert_eq!(pool, 45);
    // sealed as well: the pool is kept, and the deck is built from it
    let mut d2 = d.clone();
    d2.name = "Sealed one".into();
    let id2 = l.save_cube(&d2).expect("saved");
    let view = hub.start(false, &id2, None, 4, 9).expect("a pool");
    let event2 = view["id"].as_str().expect("an id").to_owned();
    l.delete_cube(&id2, &bin(&dir)).expect("deleted");
    assert!(hub.open(&event2).is_ok());
    assert!(hub.build(&event2).is_ok());
    assert!(hub.suggest(&event2).is_ok());
}
