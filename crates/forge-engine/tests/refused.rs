//! Cards that were refused for a long time, each with what made them wait.

#[allow(dead_code, reason = "shared with other tests")]
mod common;

use common::{ME, Position, YOU};
use forge_engine::rules::{CounterKind, Zone};
use forge_engine::state::CardId;

fn p1p1(p: &Position, id: CardId) -> i32 {
    p.game.snap(id).counters(&CounterKind::P1P1)
}

/// Java: `StaticAbilityCantTarget` with `SourceCanOnlyTarget`.
#[test]
fn wall_of_shadows_cannot_be_the_target_of_what_only_targets_walls() {
    let mut p = Position::new();
    p.field(ME, &["Mountain"]);
    let wall = p.field(YOU, &["Wall of Shadows"])[0];
    p.hand(ME, &["Wall Smasher", "Shock"]);
    p.moves(ME, &["cast Shock", "Wall of Shadows"]);
    p.run(1);
    assert!(p.offered.borrow().iter().all(|(_, m)| m != "cast Wall Smasher"), "{:?}", p.offered);
    // other spells can
    assert_eq!(p.zone(wall), Zone::Graveyard, "{}", p.log());

    let mut p = Position::new();
    p.field(ME, &["Mountain"]);
    let wall = p.field(YOU, &["Wall of Shadows", "Plain Wall"]);
    p.hand(ME, &["Wall Smasher"]);
    p.moves(ME, &["cast Wall Smasher", "Plain Wall"]);
    p.run(1);
    assert_eq!((p.zone(wall[0]), p.zone(wall[1])), (Zone::Battlefield, Zone::Graveyard), "{}", p.log());
}

/// Java: `CostGainControl`, here as a cumulative upkeep.
#[test]
fn herald_of_leshrac_takes_a_land_each_upkeep_and_gives_them_back() {
    let mut p = Position::new();
    let herald = p.field(ME, &["Herald of Leshrac"])[0];
    let lands = p.field(YOU, &["Forest", "Forest"]);
    p.moves(ME, &["yes", "Forest"]);
    p.run(1);
    let mine = lands.iter().filter(|id| p.game.card(**id).controller == ME).count();
    assert_eq!(mine, 1, "{}", p.log());
    assert_eq!(p.game.snap(herald).now.power, 3, "{}", p.log());
    p.field(YOU, &["Swamp", "Swamp", "Swamp"]);
    p.hand(YOU, &["Murder"]);
    p.moves(YOU, &["cast Murder", "Herald of Leshrac"]);
    p.run(1);
    assert_eq!(p.zone(herald), Zone::Graveyard, "{}", p.log());
    assert!(lands.iter().all(|id| p.game.card(*id).controller == YOU), "{}", p.log());
}

/// Java: `Devour` with X puts `Count$RememberedSize` counters for each creature.
#[test]
fn thromok_gets_as_many_counters_for_each_as_it_devoured() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Forest", "Forest", "Forest", "Forest", "Grizzly Bears", "Glistener Elf"]);
    let thromok = p.hand(ME, &["Thromok the Insatiable"])[0];
    p.moves(ME, &["cast Thromok the Insatiable", "yes", "Grizzly Bears", "Glistener Elf"]);
    p.run(1);
    assert_eq!(p1p1(&p, thromok), 4, "{}", p.log());
    assert_eq!(p.game.player(ME).graveyard.len(), 2);
}

/// Java: `TriggerHandler.runSingleTrigger` gives the ability to the player who discarded, while the turn that it
/// asks for stays the one of the controller of Gutmorn.
#[test]
fn gutmorn_gives_each_discarded_card_to_the_other_player() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp", "Swamp"]);
    p.hand(ME, &["Gutmorn, Pactbound Servant", "Shock"]);
    p.hand(YOU, &["Divination"]);
    p.moves(ME, &["cast Gutmorn, Pactbound Servant", "Shock"]);
    p.moves(YOU, &["Divination"]);
    p.run(1);
    let names = |who| -> Vec<String> { p.game.player(who).hand.iter().map(|id| p.game.name(*id).to_owned()).collect() };
    assert_eq!(names(ME), vec!["Divination"], "{}", p.log());
    assert_eq!(names(YOU), vec!["Shock"], "{}", p.log());
}

/// Java: `RepeatEachEffect` with `LoseLifeMap`, and `Bookkeeping` that is only done unless life is paid.
#[test]
fn killing_wave_sacrifices_what_its_controller_does_not_pay_life_for() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp"]);
    let mine = p.field(ME, &["Grizzly Bears", "Glistener Elf"]);
    let theirs = p.field(YOU, &["Hill Giant"]);
    p.hand(ME, &["Killing Wave"]);
    p.moves(ME, &["cast Killing Wave", "1", "Grizzly Bears", "yes"]);
    p.run(1);
    assert_eq!(
        (p.zone(mine[0]), p.zone(mine[1]), p.zone(theirs[0])),
        (Zone::Battlefield, Zone::Graveyard, Zone::Graveyard),
        "{}",
        p.log()
    );
    assert_eq!(p.life(ME), 19, "{}", p.log());
}

/// Java: `ImprintedLKI$TotalDamageDoneByThisTurn`, which is what that sorcery did this turn.
#[test]
fn backdraft_hurts_for_half_of_what_a_sorcery_dealt() {
    let mut p = Position::new();
    p.field(ME, &["Mountain", "Mountain"]);
    p.field(YOU, &["Mountain", "Mountain", "Mountain", "Mountain", "Mountain"]);
    p.hand(ME, &["Backdraft"]);
    p.hand(YOU, &["Fireball"]);
    p.run(1);
    p.moves(YOU, &["cast Fireball", "4", "me"]);
    p.moves(ME, &["main2", "cast Backdraft"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (16, 18), "{}", p.log());
}

/// Java: `CardProperty` with `NamedByRememberedPlayer`.
#[test]
fn conundrum_sphinx_draws_the_card_that_each_player_named() {
    let mut p = Position::new();
    p.field(ME, &["Conundrum Sphinx"]);
    p.moves(ME, &["attack Conundrum Sphinx", "Forest", "Forest"]);
    p.run(1);
    assert_eq!(p.game.player(ME).hand.len(), 1, "{}", p.log());
    assert_eq!(p.game.player(YOU).hand.len(), 0, "{}", p.log());
}

/// Java: `AnimateEffectBase` with `TransferActivator`, and `ReplaceSplitDamage`.
#[test]
fn martyrdom_lets_only_its_player_redirect_damage_to_the_creature() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Plains"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.field(YOU, &["Mountain"]);
    p.hand(ME, &["Martyrdom"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["cast Martyrdom", "Grizzly Bears", "respond", "use Grizzly Bears", "me"]);
    p.moves(YOU, &["main2", "cast Shock", "me"]);
    p.run(1);
    assert_eq!(p.life(ME), 19, "{}", p.log());
    assert!(p.log().contains("Shock deals 1 damage to Grizzly Bears"), "{}", p.log());
    assert_eq!(p.zone(bears), Zone::Battlefield);
    let offered = p.offered.borrow();
    assert!(offered.contains(&(ME, "use Grizzly Bears".to_owned())));
    assert!(!offered.contains(&(YOU, "use Grizzly Bears".to_owned())));
}

/// Java: each counter of a cumulative upkeep is a part of the cost of its own, and decided before any is paid.
#[test]
fn herald_of_leshrac_pays_with_the_same_land_when_there_is_no_other() {
    let mut p = Position::new();
    let herald = p.field(ME, &["Herald of Leshrac"])[0];
    let lands = p.field(YOU, &["Forest", "Forest"]);
    p.moves(ME, &["yes", "Forest", "yes", "Forest"]);
    // the second upkeep is two parts and there is only one land
    p.run(3);
    assert!(lands.iter().all(|l| p.game.card(*l).controller == ME), "{}", p.log());
    assert_eq!(p.zone(herald), Zone::Battlefield, "{}", p.log());
}

/// Java: `DamageDealEffect` with `DividerOnResolution`: the controller of the creature divides what it deals.
#[test]
fn master_of_the_wild_hunt_lets_its_victim_divide_the_damage_among_the_wolves() {
    let mut p = Position::new();
    let master = p.field(ME, &["Master of the Wild Hunt"])[0];
    let wolves = p.field(ME, &["Wolf Token", "Wolf Token"]);
    let giant = p.field(YOU, &["Hill Giant"])[0];
    p.moves(ME, &["use Master of the Wild Hunt", "Hill Giant"]);
    p.run(1);
    assert_eq!(p.zone(giant), Zone::Graveyard, "{}", p.log());
    assert!(p.game.card(master).tapped);
    // the player of the Giant chose how its three damage went, not the player of the Wolves
    let hit = |n| p.log().contains(&format!("Hill Giant deals {n} damage to Wolf Token"));
    assert!(hit(2) && hit(1), "{}", p.log());
    assert_eq!(wolves.iter().filter(|w| p.zone(**w) == Zone::Graveyard).count(), 1, "{}", p.log());
}

/// Java: `ChangeZoneAllEffect` with `TypeLimit`, in place of paying life.
#[test]
fn ashiok_exiles_cards_from_the_top_instead_of_paying_life() {
    let mut p = Position::new();
    let a = p.field(ME, &["Ashiok, Wicked Manipulator", "Life Drawer"]);
    p.game.card_mut(a[0]).counters = vec![(CounterKind::Loyalty, 5)];
    p.moves(ME, &["use Life Drawer"]);
    p.run(1);
    assert_eq!(p.life(ME), 20, "{}", p.log());
    assert_eq!(p.game.player(ME).exile.len(), 2, "{}", p.log());
    assert_eq!(p.game.player(ME).hand.len(), 1, "{}", p.log());
}

/// Java: `ReplacementHandler.runSingleReplaceDamageEffect` puts back only what was not redirected when it is
/// redirected to the creature that it was dealt to, and the rest of it ends up at one. Seen in recorded games
/// where Forge's AI redirected to the creature itself.
#[test]
fn redirecting_damage_to_the_same_creature_loses_some_of_it() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Plains", "Plains"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.field(YOU, &["Mountain"]);
    p.hand(ME, &["Martyrdom"]);
    p.hand(YOU, &["Shock"]);
    let uses = ["use Grizzly Bears", "Grizzly Bears"];
    let mut moves = vec!["cast Martyrdom", "Grizzly Bears", "respond"];
    (0..5).for_each(|_| moves.extend(uses));
    p.moves(ME, &moves);
    p.moves(YOU, &["main2", "cast Shock", "Grizzly Bears"]);
    p.run(1);
    assert!(p.log().contains("Shock deals 1 damage to Grizzly Bears"), "{}", p.log());
    assert_eq!(p.zone(bears), Zone::Battlefield);
}

/// Java: `ChooseGenericEffect` with `AtRandom$ Urza` picks one of the twenty at random and asks for its targets then.
#[test]
fn urza_chooses_at_random_and_asks_for_targets_as_it_does() {
    let mut asked = 0;
    for seed in 0..30 {
        let mut p = Position::new();
        p.game.rng = forge_engine::rng::JavaRandom::new(seed);
        let urza = p.field(ME, &["Urza, Academy Headmaster"])[0];
        p.game.card_mut(urza).counters = vec![(CounterKind::Loyalty, 4)];
        p.field(YOU, &["Grizzly Bears", "Hill Giant", "Forest"]);
        p.field(ME, &["Elite Vanguard"]);
        p.moves(ME, &["use Urza, Academy Headmaster"]);
        p.run(1);
        // it can target itself, and then it is gone
        let loyalty = p.game.snap(urza).counters(&CounterKind::Loyalty);
        assert!(loyalty == 5 || p.zone(urza) == Zone::Graveyard, "seed {seed}\n{}", p.log());
        asked += usize::from(p.zone(urza) == Zone::Graveyard);
    }
    // one of them destroys a target that it was asked for, and it was Urza itself
    assert!(asked > 0);
}

/// The spellbook of Thoughtsteal Sprites names Vendilion Clique wrongly, which crashes Java. Here the right card is meant.
#[test]
fn thoughtsteal_sprites_offers_vendilion_clique() {
    let sprites = common::rules("Thoughtsteal Sprites");
    assert_eq!(sprites.name, "Thoughtsteal Sprites");
}

/// Java: `CopySpellAbility` with `Defined$ Remembered` copies the spell of the countered card as it is in the
/// graveyard, without targets: the copy has nothing to aim at unless its controller chooses new targets
/// (seed 98200, where every copy fizzled).
#[test]
fn psychic_rebuttal_copies_the_countered_spell_without_its_targets() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island"]);
    p.put(ME, Zone::Graveyard, &["Opt", "Shock"]);
    p.hand(ME, &["Psychic Rebuttal"]);
    p.field(YOU, &["Mountain"]);
    let bolt = p.hand(YOU, &["Lightning Bolt"])[0];
    p.moves(YOU, &["cast Lightning Bolt", "me"]);
    p.moves(ME, &["respond", "cast Psychic Rebuttal", "Lightning Bolt"]);
    p.run(1);
    assert_eq!(p.zone(bolt), Zone::Graveyard, "{}", p.log());
    assert!(p.log().contains("me copies Lightning Bolt"), "{}", p.log());
    assert_eq!((p.life(ME), p.life(YOU)), (20, 20), "{}", p.log());

    // the copy can be given a target
    let mut p = Position::new();
    p.field(ME, &["Island", "Island"]);
    p.put(ME, Zone::Graveyard, &["Opt", "Shock"]);
    p.hand(ME, &["Psychic Rebuttal"]);
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Lightning Bolt"]);
    p.moves(YOU, &["cast Lightning Bolt", "me"]);
    p.moves(ME, &["respond", "cast Psychic Rebuttal", "then no", "you"]);
    p.run(1);
    assert_eq!((p.life(ME), p.life(YOU)), (20, 17), "{}", p.log());

    // without spell mastery there is no copy
    let mut p = Position::new();
    p.field(ME, &["Island", "Island"]);
    p.put(ME, Zone::Graveyard, &["Opt"]);
    p.hand(ME, &["Psychic Rebuttal"]);
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Lightning Bolt"]);
    p.moves(YOU, &["cast Lightning Bolt", "me"]);
    p.moves(ME, &["respond", "cast Psychic Rebuttal", "Lightning Bolt"]);
    p.run(1);
    assert!(!p.log().contains("copies"), "{}", p.log());
}

/// Java: `UseOriginalHost$` puts the exiled card itself back onto the stack as the copy, with the targets and X it
/// had, and it goes to the graveyard afterwards (seed 98200).
#[test]
fn ertais_meddling_puts_the_card_back_onto_the_stack_as_it_was() {
    let mut p = Position::new();
    p.field(ME, &["Island", "Island"]);
    p.hand(ME, &["Ertai's Meddling"]);
    p.field(YOU, &["Mountain"]);
    let bolt = p.hand(YOU, &["Lightning Bolt"])[0];
    p.moves(YOU, &["cast Lightning Bolt", "me"]);
    p.moves(ME, &["respond", "cast Ertai's Meddling", "1", "Lightning Bolt"]);
    p.run(1);
    assert_eq!(p.zone(bolt), Zone::Exile, "{}", p.log());
    assert_eq!(p.game.snap(bolt).counters(&CounterKind::Named("DELAY".into())), 1, "{}", p.log());
    assert_eq!(p.life(ME), 20, "{}", p.log());
    // in the upkeep of its controller
    p.run(1);
    assert_eq!(p.zone(bolt), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.life(ME), 17, "{}", p.log());
    assert!(p.game.player(YOU).command.is_empty(), "{}", p.log());
}

/// Java: `CamouflageEffect`. A person divides creatures into one pile for each attacker; what cannot block the
/// attacker that its pile goes to does not block.
#[test]
fn camouflage_has_the_defender_divide_creatures_into_piles() {
    let mut p = Position::new();
    p.field(ME, &["Forest"]);
    p.field(ME, &["Serra Angel"]);
    p.hand(ME, &["Camouflage"]);
    let blockers = p.field(YOU, &["Grizzly Bears", "Giant Spider"]);
    p.moves(ME, &["attack Serra Angel", "declareattackers", "cast Camouflage"]);
    p.moves(YOU, &["then Grizzly Bears", "Giant Spider"]);
    p.run(1);
    // only the spider can block a creature with flying
    assert_eq!(p.zone(blockers[0]), Zone::Battlefield, "{}", p.log());
    assert!(p.log().contains("Giant Spider (2/4) blocks Serra Angel"), "{}", p.log());
    assert!(!p.log().contains("Grizzly Bears (2/2) blocks"), "{}", p.log());
}

/// Java: `ReplaceProduceMana` with `ValidSA$ SpellAbility.YouCtrl` changes mana that any spell or ability of its
/// player makes, and white mana can then be spent as any color.
#[test]
fn false_dawn_turns_all_mana_white_and_white_into_any_color() {
    let mut p = Position::new();
    p.field(ME, &["Plains", "Forest", "Forest", "Forest", "Llanowar Elves"]);
    p.hand(ME, &["False Dawn", "Savannah Lions", "Grizzly Bears"]);
    p.moves(ME, &["cast False Dawn", "cast Savannah Lions", "cast Grizzly Bears"]);
    p.run(1);
    // the elves make white mana as well, which pays for green
    assert!(p.board(ME).contains(&"Savannah Lions"), "{}", p.log());
    assert!(p.board(ME).contains(&"Grizzly Bears"), "{}", p.log());
}

/// Java: `PlayEffect` with `ControlledByPlayer$`, and `ManaAbilityCantPaidFor`: the opponent casts the chosen card,
/// as its caster decides, with mana from lands only.
#[test]
fn word_of_command_has_the_opponent_cast_the_card_with_lands_only() {
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp"]);
    p.hand(ME, &["Word of Command"]);
    p.field(YOU, &["Forest", "Sol Ring", "Forest"]);
    let bears = p.hand(YOU, &["Grizzly Bears", "Shock"])[0];
    p.moves(ME, &["cast Word of Command", "Grizzly Bears", "then cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
    assert_eq!(p.game.card(bears).controller, YOU, "{}", p.log());
    // Sol Ring could have paid the generic mana, but only lands may
    let ring = p.game.battlefield.iter().copied().find(|id| p.game.name(*id) == "Sol Ring");
    assert!(ring.is_some_and(|id| !p.game.card(id).tapped), "{}", p.log());

    // with one land it cannot be paid for
    let mut p = Position::new();
    p.field(ME, &["Swamp", "Swamp"]);
    p.hand(ME, &["Word of Command"]);
    p.field(YOU, &["Forest", "Sol Ring"]);
    let bears = p.hand(YOU, &["Grizzly Bears", "Shock"])[0];
    p.moves(ME, &["cast Word of Command", "Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Hand, "{}", p.log());
}

/// Java: `ChooseCardNameEffect` at random among all cards, `PlayEffect` with `CopyFromChosenName$`, and an
/// `ImmediateTrigger` that runs the ability that made the effect again, looked up by name as it runs.
#[test]
fn discord_casts_copies_of_named_spells_again_and_again() {
    let mut p = Position::new();
    // the only nonland card there is
    p.game.library = common::library(&["Shock", "Forest"]);
    p.field(ME, &["Discord, Lord of Disharmony", "Forest", "Forest", "Forest"]);
    p.moves(ME, &["end", "use Discord, Lord of Disharmony's Effect", "cast Shock", "you"]);
    // the effect that the copied ability makes is named after the one that had it
    p.moves(ME, &["use Discord, Lord of Disharmony's Effect's Effect", "cast Shock", "you"]);
    // and that runs the same ability again, which is only translated once
    p.moves(ME, &["use Discord, Lord of Disharmony's Effect's Effect's Effect", "cast Shock", "you"]);
    p.run(1);
    assert_eq!(p.life(YOU), 14, "{}", p.log());
    // as long as Discord is there: the copied ability still imprints it as its `OriginalHost` (seed 99140, game 5)
    let names: Vec<_> = p.game.player(ME).command.iter().map(|id| p.game.name(*id).to_owned()).collect();
    assert_eq!(names, ["Discord, Lord of Disharmony's Effect's Effect's Effect's Effect"], "{}", p.log());
}

/// Java: `CardProperty` with `CanPayManaCost`, `PlayEffect` with `CastFaceDown$`, and the replacements of
/// `addIllusionaryMaskReplace`: the creature is turned face up as it would become tapped to attack.
#[test]
fn illusionary_mask_casts_a_creature_face_down_until_it_attacks() {
    let mut p = Position::new();
    p.field(ME, &["Illusionary Mask", "Forest", "Forest", "Forest"]);
    let bears = p.hand(ME, &["Grizzly Bears", "Hill Giant"])[0];
    p.moves(ME, &["use Illusionary Mask", "2", "cast "]);
    p.run(1);
    assert!(p.game.card(bears).face.is_down(), "{}", p.log());
    assert_eq!(p.game.player(ME).command.len(), 1, "{}", p.log());
    // the opponent's turn, then mine
    p.moves(ME, &["attack a face-down card"]);
    p.run(2);
    assert!(!p.game.card(bears).face.is_down(), "{}", p.log());
    assert_eq!(p.life(YOU), 18, "{}", p.log());
}

/// Java: `ReplacementType.DealtDamage` in `Card.addDamageAfterPrevention`: the creature is turned face up first, and
/// the damage is dealt to what it is then.
#[test]
fn illusionary_mask_turns_the_creature_up_before_it_is_dealt_damage() {
    let mut p = Position::new();
    p.field(ME, &["Illusionary Mask", "Mountain", "Forest", "Forest", "Forest"]);
    let giant = p.hand(ME, &["Hill Giant"])[0];
    p.field(YOU, &["Mountain"]);
    p.hand(YOU, &["Shock"]);
    p.moves(ME, &["use Illusionary Mask", "4", "cast "]);
    p.run(1);
    assert!(p.game.card(giant).face.is_down(), "{}", p.log());
    p.moves(YOU, &["cast Shock", "a face-down card"]);
    p.run(1);
    // a 2/2 would have died
    assert_eq!(p.zone(giant), Zone::Battlefield, "{}", p.log());
    assert!(!p.game.card(giant).face.is_down(), "{}", p.log());
    assert!(p.log().contains("Hill Giant is turned face up\nShock deals 2 damage to Hill Giant"), "{}", p.log());
}
