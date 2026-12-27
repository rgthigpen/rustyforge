import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.EnumSet;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;
import java.util.stream.Collectors;
import java.util.stream.Stream;
import java.util.stream.StreamSupport;

import com.google.common.collect.Multiset;

import forge.GuiDesktop;
import forge.LobbyPlayer;
import forge.ai.LobbyPlayerAi;
import forge.ai.PlayerControllerAi;
import forge.deck.Deck;
import forge.game.Game;
import forge.game.GameEndReason;
import forge.game.GameEntity;
import forge.game.GameRules;
import forge.game.GameType;
import forge.game.Match;
import forge.game.card.Card;
import forge.game.card.CounterEnumType;
import forge.game.card.CounterType;
import forge.game.combat.Combat;
import forge.game.player.Player;
import forge.game.player.PlayerController;
import forge.game.player.RegisteredPlayer;
import forge.game.spellability.SpellAbility;
import forge.game.spellability.SpellAbilityStackInstance;
import forge.game.zone.ZoneType;
import forge.gamemodes.puzzle.Puzzle;
import forge.gui.GuiBase;
import forge.localinstance.properties.ForgePreferences.FPref;
import forge.model.FModel;
import forge.util.FileSection;

/**
 * Sets up every puzzle of a folder as Forge does and writes how it is then, one file for each:
 * {@code Puzzles PUZZLE_DIR OUT_DIR [NAME]}. {@code rf puzzles --java OUT_DIR} compares its own with them
 * ({@code describe} in {@code rf-engine}'s {@code position.rs} writes the same lines). Nothing is played.
 */
public final class Puzzles {
    public static void main(String[] args) throws Exception {
        Path from = Path.of(args[0]).toAbsolutePath();
        Path out = Path.of(args[1]).toAbsolutePath();
        String only = args.length > 2 ? args[2] : null;
        Files.createDirectories(out);
        GuiBase.setInterface(new GuiDesktop());
        FModel.initialize(null, preferences -> {
            preferences.setPref(FPref.LOAD_CARD_SCRIPTS_LAZILY, false);
            preferences.setPref(FPref.UI_LANGUAGE, "en-US");
            return null;
        });
        List<Path> files;
        try (Stream<Path> all = Files.list(from)) {
            files = all.filter(f -> f.toString().endsWith(".pzl")).sorted().toList();
        }
        int failed = 0;
        for (Path file : files) {
            String name = file.getFileName().toString().replaceFirst("\\.pzl$", "");
            if (only != null && !only.equals(name)) {
                continue;
            }
            ExecutorService pool = Executors.newSingleThreadExecutor(r -> {
                Thread t = new Thread(r, "Game");
                t.setDaemon(true);
                return t;
            });
            try {
                String state = pool.submit(() -> setUp(Files.readAllLines(file), name)).get(60, TimeUnit.SECONDS);
                Files.writeString(out.resolve(name + ".txt"), state);
            } catch (Exception e) {
                failed++;
                System.out.println(name + ": " + (e.getCause() == null ? e : e.getCause()));
                (e.getCause() == null ? e : e.getCause()).printStackTrace(System.out);
            }
            pool.shutdownNow();
        }
        System.out.println(failed + " puzzles could not be set up");
        System.exit(0);
    }

    private static String setUp(List<String> lines, String name) {
        Puzzle puzzle = new Puzzle(FileSection.parseSections(lines), name, false);
        GameRules rules = new GameRules(GameType.Puzzle);
        rules.setAppliedVariants(EnumSet.of(GameType.Puzzle));
        List<RegisteredPlayer> players = new ArrayList<>();
        for (int i = 0; i < 2; i++) {
            RegisteredPlayer player = new RegisteredPlayer(new Deck()).setPlayer(new Lobby("p" + i, i == 0));
            // an empty deck has nothing to draw (as `CSubmenuPuzzleSolve` does it)
            player.setStartingHand(0);
            players.add(player);
        }
        Match match = new Match(rules, players, "Puzzles");
        Game game = match.createGame();
        String[] state = new String[1];
        RuntimeException[] broken = new RuntimeException[1];
        match.startGame(game, () -> {
            try {
                puzzle.applyToGame(game);
                state[0] = describe(game);
            } catch (RuntimeException e) {
                broken[0] = e;
            }
            game.setGameOver(GameEndReason.Draw);
        });
        if (broken[0] != null) {
            throw broken[0];
        }
        if (state[0] == null) {
            throw new IllegalStateException("never set up");
        }
        return state[0];
    }

    private static final class Lobby extends LobbyPlayerAi {
        /** The one who solves the puzzle, to whom the goal goes. */
        private final boolean person;

        Lobby(String name, boolean person) {
            super(name, null);
            this.person = person;
        }

        @Override
        public Player createIngamePlayer(Game game, int id) {
            Player p = new Player(getName(), game, id);
            p.setFirstController(new Still(game, p, this, person));
            return p;
        }

        @Override
        public PlayerController createMindSlaveController(Player master, Player slave) {
            return new Still(slave.getGame(), slave, this, person);
        }
    }

    /** Forge's AI, which neither attacks nor blocks, so that a combat of the set-up is the file's alone. */
    private static final class Still extends PlayerControllerAi {
        private final boolean person;

        Still(Game game, Player p, LobbyPlayer lobby, boolean person) {
            super(game, p, lobby);
            this.person = person;
        }

        @Override
        public boolean isGuiPlayer() {
            return person;
        }

        @Override
        public void declareAttackers(Player attacker, Combat combat) {
        }

        @Override
        public void declareBlockers(Player defender, Combat combat) {
        }
    }

    private static String who(Game game, Player p) {
        return "p" + game.getRegisteredPlayers().indexOf(p);
    }

    private static String said(Game game, Object o) {
        if (o instanceof Player p) {
            return who(game, p);
        }
        if (o instanceof SpellAbility sa) {
            return sa.getHostCard().getName();
        }
        return o instanceof Card c ? c.getName() : String.valueOf(o);
    }

    private static <T> String sorted(Game game, Iterable<T> all) {
        return StreamSupport.stream(all.spliterator(), false).map(o -> said(game, o)).sorted().collect(Collectors.joining(","));
    }

    private static String counted(Multiset<CounterType> counters) {
        return counters.entrySet().stream().map(e -> {
            CounterType type = e.getElement();
            String kind = type instanceof CounterEnumType known ? known.name() : type.getName();
            return kind.toUpperCase() + "=" + e.getCount();
        }).sorted().collect(Collectors.joining(","));
    }

    private static String describe(Game game) {
        var ph = game.getPhaseHandler();
        List<String> out = new ArrayList<>();
        out.add("turn " + ph.getTurn() + " " + ph.getPhase().name() + " active " + who(game, ph.getPlayerTurn()));
        for (SpellAbilityStackInstance si : game.getStack()) {
            List<String> targets = new ArrayList<>();
            for (SpellAbility sa = si.getSpellAbility(); sa != null; sa = sa.getSubAbility()) {
                if (sa.usesTargeting()) {
                    sa.getTargets().forEach(t -> targets.add(said(game, t)));
                }
            }
            out.add("stack " + who(game, si.getActivatingPlayer()) + " " + si.getSourceCard().getName() + " ["
                    + String.join(",", targets) + "]");
        }
        boolean goal = false;
        for (Player p : game.getRegisteredPlayers()) {
            int[] pool = new int[6];
            p.getManaPool().forEach(m -> pool[forge.card.mana.ManaAtom.getIndexOfFirstManaType(m.getColor())]++);
            String mana = java.util.Arrays.stream(pool).mapToObj(String::valueOf).collect(Collectors.joining(","));
            out.add("player " + who(game, p) + " life " + p.getLife() + " lands " + p.getLandsPlayedThisTurn() + " ring "
                    + p.getNumRingTemptedYou() + " speed " + p.getSpeed() + " pool " + mana + " counters "
                    + counted(p.getCounters()));
            for (ZoneType zone : List.of(ZoneType.Hand, ZoneType.Library, ZoneType.Graveyard, ZoneType.Exile,
                    ZoneType.Sideboard)) {
                String cards = StreamSupport.stream(p.getCardsIn(zone).spliterator(), false).map(c -> {
                    String said = c.isFaceDown() ? "(down)" : c.getName();
                    if (zone == ZoneType.Exile && c.getExiledWith() != null) {
                        said += "<" + c.getExiledWith().getName();
                    }
                    return said;
                }).collect(Collectors.joining("|"));
                out.add(zone.name().toLowerCase() + " " + who(game, p) + " " + cards);
            }
            goal |= StreamSupport.stream(p.getCardsIn(ZoneType.Command).spliterator(), false)
                    .anyMatch(c -> c.getName().equals("Puzzle Goal"));
        }
        List<String> permanents = new ArrayList<>();
        for (Card c : game.getCardsIn(ZoneType.Battlefield)) {
            GameEntity host = c.getEntityAttachedTo();
            List<String> colors = new ArrayList<>();
            c.getChosenColors().forEach(colors::add);
            String letters = Stream.of("white", "blue", "black", "red", "green")
                    .filter(color -> colors.stream().anyMatch(color::equalsIgnoreCase))
                    .map(color -> color.equals("blue") ? "U" : color.substring(0, 1).toUpperCase())
                    .collect(Collectors.joining());
            permanents.add("permanent " + who(game, c.getController()) + " owner " + who(game, c.getOwner()) + " \""
                    + c.getName() + "\" " + c.getCurrentStateName().name() + " " + (c.isToken() ? "token" : "card") + " "
                    + (c.isTapped() ? "tapped" : "untapped") + " " + (c.isSick() ? "sick" : "ready") + " damage "
                    + c.getDamage() + " pt " + (c.isCreature() ? c.getNetPower() + "/" + c.getNetToughness() : "-")
                    + " counters " + counted(c.getCounters()) + " host " + (host == null ? "-" : said(game, host))
                    + " color " + letters + " type " + c.getChosenType() + " named " + sorted(game, c.getNamedCards())
                    + " chosen " + sorted(game, c.getChosenCards()) + " remembered " + sorted(game, c.getRemembered())
                    + " imprinted " + sorted(game, c.getImprintedCards()) + " with "
                    + (c.getExiledWith() == null ? "" : c.getExiledWith().getName()) + " merged "
                    + (c.hasMergedCard() ? c.getMergedCards().size() : 0));
        }
        Collections.sort(permanents);
        out.addAll(permanents);
        Combat combat = ph.getCombat();
        if (combat != null) {
            List<String> attacks = new ArrayList<>();
            for (Card a : combat.getAttackers()) {
                attacks.add("attack " + a.getName() + " -> " + said(game, combat.getDefenderByAttacker(a)) + " blocked by "
                        + sorted(game, combat.getBlockers(a)));
            }
            Collections.sort(attacks);
            out.addAll(attacks);
        }
        out.add("goal " + (goal ? "yes" : "no"));
        return String.join("\n", out) + "\n";
    }
}
