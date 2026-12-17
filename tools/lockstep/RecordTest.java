import java.util.ArrayList;
import java.util.List;
import java.util.Set;

import forge.GuiDesktop;
import forge.StaticData;
import forge.card.CardType;
import forge.deck.Deck;
import forge.game.Game;
import forge.game.GameRules;
import forge.game.GameType;
import forge.game.Match;
import forge.game.card.Card;
import forge.game.player.Player;
import forge.game.player.RegisteredPlayer;
import forge.game.zone.ZoneType;
import forge.gui.GuiBase;
import forge.ai.LobbyPlayerAi;
import forge.localinstance.properties.ForgePreferences.FPref;
import forge.model.FModel;

/**
 * Types are only written down when they change. So what is written down on trial and then taken back must be written
 * again, and what went back to what it was must not.
 *
 * <p>Usage, with the same folder and class path as Record: RecordTest
 */
public final class RecordTest {
    private static Record.Recorder recorder;

    /** What another state says about types. */
    private static List<String> state() {
        int from = recorder.lines.size();
        recorder.state();
        return new ArrayList<>(recorder.lines.subList(from, recorder.lines.size())).stream().filter(l -> l.startsWith("is\t")).toList();
    }

    /** The spells that the recorder says could be cast. */
    private static List<String> offered(RandomPlayer p) {
        return p.allowed().keySet().stream().filter(forge.game.spellability.SpellAbility::isSpell).map(sa -> sa.getHostCard().getName()).sorted().toList();
    }

    private static void expect(String what, boolean right, Object said) {
        System.out.println((right ? "right: " : "WRONG: ") + what + " " + said);
        if (!right) {
            System.exit(1);
        }
    }

    public static void main(String[] args) {
        GuiBase.setInterface(new GuiDesktop());
        FModel.initialize(null, preferences -> {
            preferences.setPref(FPref.LOAD_CARD_SCRIPTS_LAZILY, false);
            preferences.setPref(FPref.UI_LANGUAGE, "en-US");
            return null;
        });
        List<RegisteredPlayer> players = new ArrayList<>();
        for (String name : List.of("p0", "p1")) {
            players.add(new RegisteredPlayer(new Deck(name)).setPlayer(new LobbyPlayerAi(name, null)));
        }
        Game game = new Match(new GameRules(GameType.Constructed), players, "Test").createGame();
        recorder = new Record.Recorder();
        recorder.game = game;
        Player p = game.getPlayers().get(0);
        Card forest = Card.fromPaperCard(StaticData.instance().getCommonCards().getCard("Forest"), p);
        p.getZone(ZoneType.Battlefield).add(forest);
        game.getPhaseHandler().devModeSet(forge.game.phase.PhaseType.MAIN1, p);
        CardType creature = CardType.parse("Creature Elemental", true);

        expect("a new permanent is written down", state().size() == 1, recorder.lines.size());
        expect("it is not written down again", state().isEmpty(), "");
        // it becomes a creature while something is tried out, and stays one
        int mark = recorder.lines.size();
        forest.addChangedCardTypes(creature, null, false, Set.of(), 1, 0, true, false);
        List<String> tried = state();
        expect("a change is written down", tried.size() == 1 && tried.get(0).contains("Creature"), tried);
        recorder.forget(mark);
        List<String> again = state();
        expect("what was taken back is written down again", again.equals(tried), again);
        // now it stops being one, and that is taken back together with the line about it
        mark = recorder.lines.size();
        forest.removeChangedCardTypes(1, 0);
        expect("so is the end of it", state().size() == 1, "");
        recorder.forget(mark);
        forest.addChangedCardTypes(creature, null, false, Set.of(), 2, 0, true, false);
        expect("nothing is written down if it is as it was", state().isEmpty(), "");
        // two looks at the same game are equal, whatever has been written down between them
        List<String> before = recorder.snapshot();
        state();
        expect("a snapshot does not depend on what was written", before.equals(recorder.snapshot()), "");
        expect("it has all types", before.stream().anyMatch(l -> l.startsWith("is\t")), "");
        recorder.check();

        // a Gilded Goose can make mana of a Golden Egg, but not for the ability that the Egg is sacrificed for
        LobbyPlayerAi lobby = (LobbyPlayerAi) p.getLobbyPlayer();
        RandomPlayer random = new RandomPlayer(game, p, lobby, new java.util.Random(1));
        p.dangerouslySetController(random);
        forest.removeChangedCardTypes(2, 0);
        List<Card> there = new ArrayList<>();
        for (String name : List.of("Golden Egg", "Gilded Goose")) {
            Card c = Card.fromPaperCard(StaticData.instance().getCommonCards().getCard(name), p);
            p.getZone(ZoneType.Battlefield).add(c);
            c.setSickness(false);
            there.add(c);
        }
        forge.game.spellability.SpellAbility life = there.get(0).getSpellAbilities().stream()
                .filter(sa -> sa.getApi() == forge.game.ability.ApiType.GainLife).findFirst().orElseThrow();
        life.setActivatingPlayer(p);
        expect("Forge's AI would pay with the Egg", forge.ai.ComputerUtilCost.canPayCost(life, p, false), life.getPayCosts());
        expect("the random player does not", !random.affordable(life), "");
        p.getZone(ZoneType.Battlefield).add(Card.fromPaperCard(StaticData.instance().getCommonCards().getCard("Forest"), p));
        expect("it does with two lands", random.affordable(life), "");

        // what may be cast depends on the mana value that it will have
        for (String name : List.of("Blaze", "Shock", "Iron-Craw Crusher")) {
            p.getZone(ZoneType.Hand).add(Card.fromPaperCard(StaticData.instance().getCommonCards().getCard(name), p));
        }
        Card law = Card.fromPaperCard(StaticData.instance().getCommonCards().getCard("Plains"), game.getPlayers().get(1));
        game.getPlayers().get(1).getZone(ZoneType.Battlefield).add(law);
        expect("three cards in four ways", offered(random).equals(List.of("Blaze", "Iron-Craw Crusher", "Iron-Craw Crusher", "Shock")), offered(random));
        var small = law.addStaticAbility("Mode$ CantBeCast | ValidCard$ Card.cmcLE3 | Caster$ Opponent | Description$ Nothing small.");
        expect("X can be large enough", offered(random).equals(List.of("Blaze", "Iron-Craw Crusher", "Iron-Craw Crusher")), offered(random));
        law.getCurrentState().removeStaticAbility(small);
        law.addStaticAbility("Mode$ CantBeCast | ValidCard$ Card.cmcGE5 | Caster$ Opponent | Description$ Nothing large.");
        expect("a prototype is smaller", offered(random).equals(List.of("Blaze", "Iron-Craw Crusher", "Shock")), offered(random));
        System.out.println("the recorder forgets what it takes back");
        System.exit(0);
    }
}
