//! Planechase: the planar deck, the plane that is face up, the planar die.

#[allow(dead_code)]
mod common;

use common::*;
use rf_engine::rules::{CounterKind, Kw, Zone};
use rf_engine::state::CardId;

/// Two players with planar decks, in a game of Planechase. `me` goes first.
fn table(mine: &[&str], yours: &[&str]) -> (Position, Vec<CardId>, Vec<CardId>) {
    let mut p = Position::new();
    p.game.planechase = true;
    let a = p.put(ME, Zone::PlanarDeck, mine);
    let b = p.put(YOU, Zone::PlanarDeck, yours);
    (p, a, b)
}

fn command(p: &Position, who: rf_engine::PlayerId) -> Vec<&str> {
    p.game.player(who).command.iter().map(|id| p.game.name(*id)).collect()
}

/// How many cards are left in the library of the first player after a turn in which the die is not rolled.
fn cards_left() -> usize {
    let (mut p, _, _) = table(&["Plain Plane"], &[]);
    p.run(1);
    p.game.player(ME).library.len()
}

#[test]
fn the_first_plane_is_face_up_and_everybody_has_the_planar_die() {
    let (mut p, mine, _) = table(&["Akoum", "Plain Plane"], &["Plain Plane"]);
    p.run(1);
    assert_eq!(p.zone(mine[0]), Zone::Command, "{}", p.log());
    assert_eq!(p.game.active_planes(), [mine[0]]);
    assert_eq!(p.game.player(ME).planar_deck, [mine[1]]);
    assert!(command(&p, ME).contains(&"Planar Dice"));
    assert!(command(&p, YOU).contains(&"Planar Dice"));
    assert_eq!(p.zone(p.game.player(YOU).planar_deck[0]), Zone::PlanarDeck);
}

/// In a command zone the planar die comes first, then the planes. Java: `Zone.add`.
#[test]
fn the_die_is_in_front_of_the_planes() {
    let (mut p, _, _) = table(&["Akoum", "Plain Plane"], &["Plain Plane"]);
    p.run(1);
    assert_eq!(command(&p, ME), ["Planar Dice", "Akoum"], "{}", p.log());
}

#[test]
fn phenomena_on_top_of_the_deck_go_to_the_bottom_before_the_first_plane() {
    let (mut p, mine, _) = table(&["Chaotic Aether", "Interplanar Tunnel", "Akoum"], &[]);
    p.run(1);
    assert_eq!(p.zone(mine[2]), Zone::Command, "{}", p.log());
    assert_eq!(p.game.player(ME).planar_deck, [mine[0], mine[1]]);
}

#[test]
fn nothing_is_there_in_a_game_without_planechase() {
    let mut p = Position::new();
    p.put(ME, Zone::PlanarDeck, &["Akoum"]);
    p.run(1);
    assert!(p.game.active_planes().is_empty());
    assert!(!command(&p, ME).contains(&"Planar Dice"));
}

#[test]
fn the_first_roll_of_a_turn_is_free_and_each_one_after_it_costs_one_more() {
    let (mut p, _, _) = table(&["Plain Plane", "Plain Plane", "Plain Plane", "Plain Plane"], &["Plain Plane"]);
    p.field(ME, &["Mountain"; 3]);
    // blank, blank, blank
    planar_rolls(&[2, 3, 4]);
    p.moves(ME, &["main1", "use Planar Dice", "use Planar Dice", "use Planar Dice"]);
    p.run(1);
    assert_eq!(p.game.player(ME).rolls, 3, "{}", p.log());
    // nothing for the first, one for the second and two for the third
    assert!(p.game.battlefield.iter().all(|id| p.game.card(*id).tapped), "{}", p.log());
}

#[test]
fn the_planeswalker_symbol_makes_the_roller_planeswalk_and_what_was_there_goes_to_the_bottom() {
    let (mut p, mine, _) = table(&["Akoum", "Plain Plane", "Plain Plane"], &[]);
    planar_rolls(&[0]);
    p.moves(ME, &["main1", "use Planar Dice"]);
    p.run(1);
    assert_eq!(p.zone(mine[0]), Zone::PlanarDeck, "{}", p.log());
    assert_eq!(p.zone(mine[1]), Zone::Command);
    assert_eq!(p.game.player(ME).planar_deck, [mine[2], mine[0]]);
    assert_eq!(p.game.active_planes(), [mine[1]]);
    assert_eq!(p.game.player(ME).planeswalked_to, [mine[1]]);
    // it was walked to, and left, in this turn: only the arrival gains 1 life
    assert_eq!(p.life(ME), 21, "{}", p.log());
}

#[test]
fn leaving_a_plane_triggers_its_abilities() {
    let (mut p, _, _) = table(&["Plain Plane", "Akoum"], &[]);
    planar_rolls(&[0]);
    p.moves(ME, &["main1", "use Planar Dice"]);
    p.run(1);
    assert_eq!(p.life(ME), 19, "lost 1 for leaving, gained nothing at Akoum\n{}", p.log());
}

#[test]
fn chaos_triggers_the_chaos_abilities_of_the_plane() {
    let (mut p, _, _) = table(&["Plain Plane"], &[]);
    planar_rolls(&[1]);
    p.moves(ME, &["main1", "use Planar Dice"]);
    p.run(1);
    // 3 for chaos, and a card for rolling the die
    assert_eq!(p.life(ME), 23, "{}", p.log());
    assert_eq!(p.game.player(ME).library.len(), cards_left() - 1, "{}", p.log());
}

#[test]
fn a_blank_does_nothing_but_the_die_was_rolled() {
    let (mut p, _, _) = table(&["Plain Plane", "Akoum"], &[]);
    planar_rolls(&[5]);
    p.moves(ME, &["main1", "use Planar Dice"]);
    p.run(1);
    assert_eq!(p.life(ME), 20, "{}", p.log());
    assert_eq!(p.game.player(ME).library.len(), cards_left() - 1, "drew for the roll\n{}", p.log());
}

#[test]
fn the_roll_is_a_special_action_for_the_player_who_may_cast_a_sorcery() {
    let (mut p, _, _) = table(&["Plain Plane"], &[]);
    planar_rolls(&[5]);
    p.run(1);
    // `me` did nothing and so rolled nothing
    assert_eq!(p.game.player(ME).rolls, 0);
    // never in the other player's turn, though it is offered to nobody then
    let offers: Vec<_> =
        p.offered.borrow().iter().filter(|(who, text)| *who == YOU && text.contains("Planar Dice")).cloned().collect();
    assert!(offers.is_empty(), "{offers:?}");
}

#[test]
fn a_phenomenon_is_met_and_left_again() {
    let (mut p, mine, _) = table(&["Plain Plane", "Chaotic Aether", "Akoum"], &[]);
    planar_rolls(&[0]);
    p.moves(ME, &["main1", "use Planar Dice"]);
    p.run(1);
    // Chaotic Aether's effect planeswalks away at once, to Akoum, and the phenomenon goes to the bottom
    assert_eq!(p.zone(mine[2]), Zone::Command, "{}", p.log());
    assert_eq!(p.zone(mine[1]), Zone::PlanarDeck, "{}", p.log());
}

#[test]
fn the_planeswalk_can_be_replaced_by_chaos_for_the_whole_turn_cycle_by_fixed_point_in_time() {
    let (mut p, mine, _) = table(&["Plain Plane", "Fixed Point in Time", "Akoum"], &[]);
    planar_rolls(&[0, 0]);
    p.moves(ME, &["main1", "use Planar Dice", "use Planar Dice"]);
    p.field(ME, &["Mountain"]);
    p.run(1);
    // the first roll walks to the phenomenon, which walks on to Akoum; the second is chaos instead
    assert_eq!(p.zone(mine[2]), Zone::Command, "{}", p.log());
    assert_eq!(p.zone(mine[1]), Zone::PlanarDeck, "{}", p.log());
}

#[test]
fn the_plane_belongs_to_whoever_has_the_turn() {
    let (mut p, mine, _) = table(&["Akoum"], &["Plain Plane"]);
    p.run(1);
    assert_eq!(p.game.card(mine[0]).controller, YOU, "the next turn is theirs");
    p.run(1);
    assert_eq!(p.game.card(mine[0]).controller, ME);
}

#[test]
fn a_plane_owner_who_loses_takes_the_plane_with_them() {
    let mut p = Position::with_players(3);
    p.game.planechase = true;
    let mine = p.put(ME, Zone::PlanarDeck, &["Akoum"]);
    let yours = p.put(YOU, Zone::PlanarDeck, &["Plain Plane", "Plain Plane"]);
    p.put(THIRD, Zone::PlanarDeck, &["Plain Plane"]);
    p.concedes_when(ME, |g| g.turn >= 2);
    p.run(2);
    assert_eq!(p.zone(mine[0]), Zone::Nowhere, "{}", p.log());
    // and whoever has the turn turns up the top card of their planar deck
    assert_eq!(p.zone(yours[0]), Zone::Command, "{}", p.log());
}

/// What the tokens on the table are: who has them, what they are, whether they have menace and how big they are.
fn tokens(p: &Position) -> Vec<(rf_engine::PlayerId, String, bool, i32)> {
    let mut all: Vec<_> = p
        .game
        .battlefield
        .iter()
        .filter(|id| p.game.card(**id).token)
        .map(|id| {
            (
                p.game.card(*id).controller,
                p.game.name(*id).to_owned(),
                p.game.has(*id, Kw::Menace),
                p.game.card(*id).now.power,
            )
        })
        .collect();
    all.sort();
    all
}

/// Java: `ChooseCardEffect` with `ChosenMap$` and `CopyPermanentEffect` with `Defined$ ChosenMap`.
#[test]
fn caught_in_a_parallel_universe_copies_what_the_player_to_the_left_has_with_menace() {
    let (mut p, mine, _) = table(&["Plain Plane", "Caught in a Parallel Universe", "Akoum"], &[]);
    p.field(ME, &["Grizzly Bears"]);
    p.field(YOU, &["Hill Giant"]);
    planar_rolls(&[0]);
    p.moves(ME, &["main1", "use Planar Dice"]);
    p.run(1);
    // each of them chose the only creature there was, and the tokens go to whoever chose
    let want = vec![(ME, "Hill Giant".to_owned(), true, 3), (YOU, "Grizzly Bears".to_owned(), true, 2)];
    assert_eq!(tokens(&p), want, "{}", p.log());
    // and then it planeswalked on, to Akoum
    assert_eq!(p.zone(mine[2]), Zone::Command, "{}", p.log());
    assert_eq!(p.zone(mine[1]), Zone::PlanarDeck, "{}", p.log());
}

/// Java: `ChooseCardEffect` with `ChosenMap$`, `CopyPermanentEffect` with `ChosenMapIndex$` and `CountersPutAllEffect`
/// with `AmountByChosenMap$`.
#[test]
fn human_time_lord_meta_crisis_copies_the_first_creature_and_adds_the_power_of_the_second() {
    let (mut p, mine, _) = table(&["Plain Plane", "Human-Time Lord Meta-Crisis", "Akoum"], &[]);
    let giant = p.field(ME, &["Hill Giant", "Grizzly Bears"]);
    p.field(YOU, &["Grizzly Bears"]);
    planar_rolls(&[0]);
    // the first one chosen is the one that is copied, and the second one says how many counters it gets
    p.moves(ME, &["main1", "use Planar Dice", "Hill Giant", "Grizzly Bears"]);
    p.run(1);
    let want = vec![(ME, "Hill Giant".to_owned(), false, 5), (YOU, "Grizzly Bears".to_owned(), false, 2)];
    assert_eq!(tokens(&p), want, "{}", p.log());
    let token =
        *p.game.battlefield.iter().find(|id| p.game.card(**id).token && p.game.card(**id).controller == ME).unwrap();
    assert_eq!(p.game.card(token).counters(&CounterKind::P1P1), 2, "{}", p.log());
    assert!(p.game.card(giant[0]).counters.is_empty(), "{}", p.log());
    assert_eq!(p.zone(mine[2]), Zone::Command, "{}", p.log());
}

/// Java: Jund gives devour to the spell while it is on the stack, `AnimateEffect` with `Duration$ Permanent`.
#[test]
fn jund_gives_creature_spells_devour_as_they_enter() {
    let (mut p, _, _) = table(&["Jund", "Plain Plane"], &[]);
    p.field(ME, &["Mountain"; 4]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let giant = p.hand(ME, &["Hill Giant"])[0];
    p.moves(ME, &["main1", "cast Hill Giant", "then yes", "Grizzly Bears"]);
    p.run(1);
    // five counters for the one creature that was sacrificed
    assert_eq!(p.zone(bears), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.game.card(giant).counters(&CounterKind::P1P1), 5, "{}", p.log());
    assert_eq!(p.game.card(giant).now.power, 8, "{}", p.log());
}

/// Java: `FlipCoinEffect` runs its `WinSubAbility$` as it is, and nobody ever chooses targets for it
/// (`SpellAbility.setupTargets` only goes through `SubAbility$`), so the damage has no target.
#[test]
fn kerblam_gives_artifacts_an_ability_that_flips_a_coin() {
    let (mut p, _, _) = table(&["Kerblam! Warehouse", "Plain Plane"], &[]);
    let rock = p.field(ME, &["Inert Rock"])[0];
    planar_rolls(&[1]);
    p.moves(ME, &["main1", "use Planar Dice", "use Inert Rock"]);
    p.run(1);
    assert_eq!(p.zone(rock), Zone::Graveyard, "{}", p.log());
    assert!(p.log().contains("coin"), "{}", p.log());
    assert_eq!((p.life(ME), p.life(YOU)), (20, 20), "{}", p.log());
}

/// Java: `Blitz:3:Spell.Creature+wasCastFromYourHand` from a static ability that affects the stack.
#[test]
fn the_caldaia_gives_creature_spells_from_the_hand_blitz() {
    let (mut p, _, _) = table(&["The Caldaia", "Plain Plane"], &[]);
    p.field(ME, &["Mountain"; 3]);
    let giant = p.hand(ME, &["Hill Giant"])[0];
    p.moves(ME, &["main1", "cast Hill Giant with Blitz", "attack Hill Giant"]);
    p.run(1);
    // it has haste, and it is sacrificed at the end of the turn, and then it draws although it was only given blitz
    // while it was on the stack (seed 97400, game 44)
    assert_eq!(p.life(YOU), 17, "{}", p.log());
    assert_eq!(p.zone(giant), Zone::Graveyard, "{}", p.log());
    assert_eq!(p.game.player(ME).library.len(), cards_left() - 1, "{}", p.log());
}

const GREEN: &str = "Green Anchor (You may play an additional land during each of your turns.)";
const RED: &str = "Red Waterfall (Creatures you control get +2/+0 and have haste.)";

/// Java: `Trigger.phasesCheck` with `FirstUpkeepThisGame$`, `BookkeepingEffect` with `NoteCards$` and the
/// `NotedFor` property of players.
#[test]
fn two_streams_facility_has_everybody_choose_in_the_first_upkeep() {
    let (mut p, _, _) = table(&["Two Streams Facility", "Plain Plane"], &["Plain Plane"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    p.moves(ME, &[&format!("then {RED}")]);
    p.moves(YOU, &[&format!("then {GREEN}")]);
    p.run(1);
    let noted = |who| p.game.player(who).notes.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
    assert_eq!(
        (noted(ME), noted(YOU)),
        (vec!["RedWaterfall".to_owned()], vec!["GreenAnchor".to_owned()]),
        "{}",
        p.log()
    );
    // creatures of whoever chose red get +2/+0 and haste, and whoever chose green may play two lands
    assert_eq!(p.game.card(bears).now.power, 4, "{}", p.log());
    assert!(p.game.has(bears, Kw::Haste), "{}", p.log());
    assert_eq!((p.game.player(ME).land_plays, p.game.player(YOU).land_plays), (Some(1), Some(2)), "{}", p.log());
}

/// Java: `BookkeepingEffect` with `RememberObjects$` and `ClearNotedCardsFor$` in one.
#[test]
fn chaos_at_two_streams_facility_has_everybody_choose_the_other() {
    let (mut p, _, _) = table(&["Two Streams Facility", "Plain Plane"], &["Plain Plane"]);
    planar_rolls(&[1]);
    p.moves(ME, &[&format!("then {RED}"), "main1", "use Planar Dice"]);
    p.moves(YOU, &[&format!("then {GREEN}")]);
    p.run(1);
    let noted = |who| p.game.player(who).notes.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
    assert_eq!(
        (noted(ME), noted(YOU)),
        (vec!["GreenAnchor".to_owned()], vec!["RedWaterfall".to_owned()]),
        "{}",
        p.log()
    );
    assert_eq!((p.game.player(ME).land_plays, p.game.player(YOU).land_plays), (Some(2), Some(1)), "{}", p.log());
}

/// "Put a plane card from among them on top of your planar deck, then put the rest of the revealed cards on the bottom in
/// a random order": the card says so. Java's `ChangeZoneEffect.changeHiddenOriginResolve` ends in `moveTo(destination,
/// card, 0, ...)` and leaves the four others on top, in the opposite order (seed 97000, game 112).
#[test]
fn interplanar_tunnel_lets_its_controller_pick_a_plane_and_puts_the_others_on_the_bottom() {
    let names = ["Plain Plane", "Interplanar Tunnel", "Akoum", "Plain Plane", "Plain Plane", "Plain Plane"];
    let (mut p, mine, _) =
        table(&[names[0], names[1], names[2], names[3], names[4], names[5], "Plain Plane", "Plain Plane"], &[]);
    planar_rolls(&[0]);
    p.moves(ME, &["main1", "use Planar Dice", "then Akoum"]);
    p.run(1);
    assert_eq!(p.game.active_planes(), [mine[2]], "{}", p.log());
    // what was not found is on top, then what the plane was met before and the four, then what was met goes to the bottom
    let deck = &p.game.player(ME).planar_deck;
    let mut middle = deck[2..deck.len() - 1].to_vec();
    middle.sort();
    assert_eq!((deck[0], deck[1], deck[deck.len() - 1]), (mine[7], mine[0], mine[1]), "{}", p.log());
    assert_eq!(middle, [mine[3], mine[4], mine[5], mine[6]], "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("not chosen")), "{}", p.log());
}

/// "Planeswalk to it": the plane that it found this time. Java's script never forgets what it found, so that it walks to
/// the planes of the chaos before as well, and they are new cards each time (seed 97200, games 147 and 256).
#[test]
fn norns_seedcore_walks_only_to_the_plane_that_it_found() {
    let (mut p, mine, _) = table(&["Norn's Seedcore", "Plain Plane", "Plain Plane", "Plain Plane"], &[]);
    p.field(ME, &["Mountain"]);
    planar_rolls(&[1, 1]);
    p.moves(ME, &["main1", "use Planar Dice", "use Planar Dice"]);
    p.run(1);
    assert_eq!(p.game.active_planes(), [mine[0], mine[1], mine[2]], "{}", p.log());
    assert_eq!(p.log().matches("planeswalks to").count(), 2, "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("walked to again")), "{}", p.log());
}

/// Java: the abilities that `RunChaosEffect` makes are `WrappedAbility`s whose decider is whoever ran them, who is
/// asked when each resolves (seed 97000, game 56).
#[test]
fn pools_of_becoming_asks_about_each_chaos_ability_that_it_runs() {
    let (mut p, _, _) = table(&["Pools of Becoming", "Plain Plane", "Plain Plane", "Plain Plane", "Plain Plane"], &[]);
    planar_rolls(&[1]);
    p.moves(ME, &["main1", "use Planar Dice", "then yes", "then no", "then yes"]);
    p.run(1);
    // 3 life from two of the three planes
    assert_eq!(p.life(ME), 26, "{}", p.log());
}

/// "Then put the revealed cards on the bottom of your planar deck in any order." Java puts them on top.
#[test]
fn pools_of_becoming_puts_the_planes_that_it_revealed_on_the_bottom() {
    let (mut p, mine, _) =
        table(&["Pools of Becoming", "Plain Plane", "Plain Plane", "Plain Plane", "Plain Plane"], &[]);
    planar_rolls(&[1]);
    p.moves(ME, &["main1", "use Planar Dice", "then yes", "then yes", "then yes"]);
    p.run(1);
    let deck = &p.game.player(ME).planar_deck;
    let mut revealed = deck[1..].to_vec();
    revealed.sort();
    assert_eq!((deck[0], revealed), (mine[4], vec![mine[1], mine[2], mine[3]]), "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("bottom of the planar deck")), "{}", p.log());
}

/// Java: `PlayEffect` asks whether to play the only card before it looks at what can be cast (seed 97400, game 154).
#[test]
fn quicksilver_sea_asks_whether_to_play_a_land_that_cannot_be_played() {
    let (mut p, _, _) = table(&["Quicksilver Sea", "Plain Plane"], &[]);
    p.hand(ME, &["Forest"]);
    planar_rolls(&[1]);
    p.moves(ME, &["main1", "play Forest", "use Planar Dice", "then no"]);
    p.run(1);
}

/// It deals damage for the counters that it had. Java's planar deck is a new object without counters when what the trigger
/// counts is looked at, and so Mount Keralia deals no damage (seed 97000, games 157, 165 and 183).
#[test]
fn mount_keralia_deals_damage_for_its_counters_when_it_is_left() {
    let (mut p, _, _) = table(&["Mount Keralia", "Plain Plane"], &["Plain Plane"]);
    let elves = p.field(YOU, &["Llanowar Elves"])[0];
    planar_rolls(&[0]);
    p.moves(YOU, &["main1", "use Planar Dice"]);
    p.run(2);
    assert_eq!(p.zone(elves), Zone::Graveyard, "{}", p.log());
    assert!(p.game.java_bug.get().is_some_and(|w| w.contains("no counters left")), "{}", p.log());
}

/// Java: `MayPlay$ You` is as good as `MayPlay$ True` (seed 97000, games 10 and 46).
#[test]
fn windriddle_palaces_lets_players_cast_the_top_card_of_a_library() {
    let (mut p, _, _) = table(&["Windriddle Palaces", "Plain Plane"], &[]);
    p.field(ME, &["Forest"; 2]);
    let bears = p.put(YOU, Zone::Library, &["Grizzly Bears"])[0];
    let library = &mut p.game.player_mut(YOU).library;
    library.retain(|id| *id != bears);
    library.insert(0, bears);
    p.moves(ME, &["main1", "cast Grizzly Bears"]);
    p.run(1);
    assert_eq!(p.zone(bears), Zone::Battlefield, "{}", p.log());
}

/// Java: `Count$OptionalGenericCostPaid` of `CastSA>` is 0 for a card that was not cast (rec-p6100, game 91).
#[test]
fn katara_that_was_not_cast_draws_and_does_not_discard() {
    let mut p = Position::new();
    p.field(ME, &["Katara, Seeking Revenge", "Plains"]);
    p.hand(ME, &["Cloudshift"]);
    p.moves(ME, &["main1", "cast Cloudshift"]);
    p.run(1);
    assert_eq!(p.game.player(ME).graveyard.len(), 1, "{}", p.log());
}

/// Java: `TargetOnly` and `ExchangeControl` with `ParentTarget` in the filter (rec-p6200, games 3, 34, 57 and 96).
#[test]
fn glen_elendra_exchanges_control_at_the_end_of_combat() {
    let (mut p, _, _) = table(&["Glen Elendra", "Plain Plane"], &["Plain Plane"]);
    let bears = p.field(ME, &["Grizzly Bears"])[0];
    let giant = p.field(YOU, &["Hill Giant"])[0];
    p.moves(ME, &["main1", "attack Grizzly Bears", "then yes"]);
    p.moves(YOU, &["stay back"]);
    p.run(1);
    assert_eq!(p.game.card(bears).controller, YOU, "{}", p.log());
    assert_eq!(p.game.card(giant).controller, ME, "{}", p.log());
}

/// What a player who has lost owned is forgotten by every card in the game, also what is phased out: the effect of The
/// Doctor's Childhood Barn then remembers only what is left, and ends when that phases in. Java: `Game.onPlayerLost`,
/// `Card.removeRemembered` (rec-p6200, game 22).
#[test]
fn what_a_player_who_lost_owned_is_forgotten_also_when_it_is_phased_out() {
    let mut p = Position::with_players(3);
    p.game.planechase = true;
    p.put(ME, Zone::PlanarDeck, &["The Doctor's Childhood Barn", "Plain Plane"]);
    p.put(YOU, Zone::PlanarDeck, &["Plain Plane"]);
    p.put(THIRD, Zone::PlanarDeck, &["Plain Plane"]);
    p.field(YOU, &["Grizzly Bears"]);
    let giant = p.field(THIRD, &["Hill Giant"])[0];
    planar_rolls(&[1]);
    p.moves(ME, &["main1", "use Planar Dice", "then Grizzly Bears", "then Hill Giant"]);
    p.concedes_when(YOU, |g| !g.phased.is_empty());
    p.run(1);
    assert!(p.game.player(YOU).lost, "{}", p.log());
    let effect = p.game.player(ME).command.iter().copied().find(|id| p.game.name(*id).ends_with("Effect"));
    let effect = effect.unwrap_or_else(|| panic!("{}", p.log()));
    let kept: Vec<_> = p.game.card(effect).remembered.iter().map(|t| format!("{t:?}")).collect();
    assert_eq!(kept.len(), 1, "{kept:?}\n{}", p.log());
    assert!(kept[0].contains(&format!("{:?}", giant)), "{kept:?}\n{}", p.log());
}

// ---- which planes make the planar decks (CR 901.3, 901.15) ------------------------------------------------------------

fn planes(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("Test Plane {i:02}")).collect()
}

fn phenomena(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("Test Phenomenon {i}")).collect()
}

/// A game of `n` players that knows these planes and phenomena.
fn known(n: usize, planes: usize, phenomena: usize) -> Position {
    let mut p = Position::with_players(n);
    let names: Vec<String> = self::planes(planes).into_iter().chain(self::phenomena(phenomena)).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    p.game.library = library(&names);
    p
}

fn deck_names(p: &Position, who: rf_engine::PlayerId) -> Vec<String> {
    let mut names: Vec<String> = p.game.player(who).planar_deck.iter().map(|id| p.game.name(*id).to_owned()).collect();
    names.sort();
    names
}

#[test]
fn a_chosen_planar_deck_is_the_one_the_player_has() {
    let mut p = known(2, 24, 3);
    let mine: Vec<String> = planes(12).into_iter().chain(phenomena(2)).collect();
    p.game.add_planar_decks(&[Some(mine.clone()), None], false).expect("a legal deck");
    assert!(p.game.planechase && !p.game.communal_planar);
    let mut want = mine;
    want.sort();
    assert_eq!(deck_names(&p, ME), want);
    // the other one is made at random, as it was before
    let yours = p.game.player(YOU).planar_deck.len();
    assert!((10..=27).contains(&yours), "{yours}");
    assert!(p.game.player(YOU).planar_deck.iter().all(|id| p.game.card(*id).owner == YOU));
}

#[test]
fn a_planar_deck_has_at_least_ten_cards_and_at_most_two_phenomena_each_once() {
    let mut p = known(2, 24, 3);
    let refused =
        |p: &mut Position, deck: Vec<String>| p.game.add_planar_decks(&[Some(deck), None], false).unwrap_err();
    assert!(refused(&mut p, planes(9)).contains("Too few planes: 9 of 10"));
    let three: Vec<String> = planes(10).into_iter().chain(phenomena(3)).collect();
    assert!(refused(&mut p, three).contains("Too many phenomena: 3 of 2"));
    let twice: Vec<String> = planes(10).into_iter().chain(["Test Plane 01".to_owned()]).collect();
    assert!(refused(&mut p, twice).contains("Test Plane 01 twice"));
    assert!(refused(&mut p, vec!["Forest".to_owned()]).contains("Unknown card"));
    // nothing was done by any of them
    assert!(!p.game.planechase);
    assert!(p.game.player(ME).planar_deck.is_empty());
    // ten is enough, and so are two phenomena
    let ten: Vec<String> = planes(8).into_iter().chain(phenomena(2)).collect();
    assert!(p.game.add_planar_decks(&[Some(ten), None], false).is_ok());
}

#[test]
fn a_communal_planar_deck_is_one_list_and_its_planar_controller_owns_it() {
    let mut p = known(2, 24, 3);
    // CR 901.15a: twenty cards for two players, and at most four phenomena
    assert_eq!(rf_engine::planechase::planar_limits(2, true), (20, 4));
    assert_eq!(rf_engine::planechase::planar_limits(5, true), (40, 10));
    let short: Vec<String> = planes(19);
    assert!(p.game.add_planar_decks(&[Some(short), None], true).unwrap_err().contains("Too few planes: 19 of 20"));
    // what both name is one deck, with each card once
    let both: Vec<String> = planes(14).into_iter().chain(phenomena(3)).collect();
    let more: Vec<String> = planes(24).into_iter().take(24).skip(8).collect();
    p.game.add_planar_decks(&[Some(both), Some(more)], true).expect("twenty-seven cards");
    assert!(p.game.communal_planar);
    assert_eq!(p.game.player(ME).planar_deck.len(), 27);
    assert!(p.game.player(YOU).planar_deck.is_empty());
    p.run(1);
    // whoever has the turn is its planar controller and owns what is face up and what is in the deck; after the first
    // turn that is the other one
    let face_up = p.game.active_planes()[0];
    assert_eq!(p.game.card(face_up).owner, YOU, "{}", p.log());
    assert!(p.game.player(ME).planar_deck.iter().all(|id| p.game.card(*id).owner == YOU));
    p.run(1);
    assert!(p.game.player(ME).planar_deck.iter().all(|id| p.game.card(*id).owner == ME), "{}", p.log());
    assert_eq!(p.game.card(face_up).owner, ME);
}

#[test]
fn a_communal_deck_nobody_named_is_made_at_random_to_the_size_of_the_rule() {
    let mut p = known(2, 24, 6);
    p.game.add_planar_decks(&[None, None], true).expect("made at random");
    let deck = p.game.player(ME).planar_deck.clone();
    let phenomena = deck.iter().filter(|id| p.game.card(**id).rules.is(rf_cards::CoreType::Phenomenon)).count();
    assert!(deck.len() >= 20 && phenomena <= 4, "{} cards, {phenomena} phenomena", deck.len());
    assert!(p.game.player(YOU).planar_deck.is_empty());
}

#[test]
fn an_ichor_elixir_rolls_two_planar_dice_and_one_is_left_out() {
    let (mut p, _, _) = table(&["Plain Plane"], &[]);
    p.field(ME, &["Ichor Elixir"]);
    planar_rolls(&[0, 1]);
    p.moves(ME, &["main1", "use Planar Dice", "then Planeswalk"]);
    p.run(1);
    assert!(p.log().contains("the planar die: Chaos"), "{}", p.log());
    assert_eq!(p.game.player(ME).rolls, 2, "{}", p.log());
}

#[test]
fn a_monitor_monitor_rolls_the_planar_die_again() {
    let (mut p, _, _) = table(&["Plain Plane"], &[]);
    p.field(ME, &["Monitor Monitor", "Island"]);
    planar_rolls(&[2, 1]);
    p.moves(ME, &["main1", "use Planar Dice", "then Blank"]);
    p.run(1);
    assert!(p.log().contains("the planar die: Chaos"), "{}", p.log());
    assert_eq!(p.game.player(ME).rolls, 2, "{}", p.log());
}
