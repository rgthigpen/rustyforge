import java.io.PrintWriter;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.EnumSet;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Random;
import java.util.Set;
import java.util.TreeMap;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.function.Function;
import java.util.function.Supplier;
import java.util.stream.Collectors;
import java.util.stream.IntStream;
import java.util.stream.Stream;
import java.util.stream.StreamSupport;

import com.google.common.eventbus.Subscribe;
import com.google.common.collect.ListMultimap;
import com.google.common.collect.Multiset;

import forge.GuiDesktop;
import forge.LobbyPlayer;
import forge.StaticData;
import forge.card.ICardFace;
import forge.ai.LobbyPlayerAi;
import forge.ai.PlayerControllerAi;
import forge.card.ColorSet;
import forge.deck.Deck;
import forge.deck.DeckSection;
import forge.game.Game;
import forge.game.GameActionUtil;
import forge.game.GameEndReason;
import forge.game.GameEntity;
import forge.game.PlanarDice;
import forge.game.GameObject;
import forge.game.GameRules;
import forge.game.GameType;
import forge.game.Match;
import forge.game.ability.ApiType;
import forge.game.card.Card;
import forge.game.card.sticker.Sticker;
import forge.game.card.CardCollection;
import forge.game.card.CardLists;
import forge.game.card.CardCollectionView;
import forge.game.card.CounterType;
import forge.game.combat.Combat;
import forge.game.combat.CombatUtil;
import forge.card.mana.ManaCost;
import forge.card.mana.ManaCostShard;
import forge.game.cost.Cost;
import forge.game.cost.CostPartMana;
import forge.game.event.GameEventCardChangeZone;
import forge.game.event.GameEventCardCounters;
import forge.game.event.GameEventCardTapped;
import forge.game.event.EventValueChangeType;
import forge.game.event.GameEventFlipCoin;
import forge.game.event.GameEventManaPool;
import forge.game.event.GameEventPlayerPriority;
import forge.game.ability.effects.RollDiceEffect;
import forge.game.event.GameEventRollDie;
import forge.game.event.GameEventShuffle;
import forge.game.event.GameEventSpellAbilityCast;
import forge.game.keyword.Keyword;
import forge.game.mana.Mana;
import forge.game.mana.ManaConversionMatrix;
import forge.game.phase.PhaseType;
import forge.game.player.DelayedReveal;
import forge.game.player.Player;
import forge.game.player.PlayerActionConfirmMode;
import forge.game.player.PlayerController;
import forge.game.player.RegisteredPlayer;
import forge.game.replacement.ReplacementEffect;
import forge.game.spellability.AbilityStatic;
import forge.game.spellability.AbilitySub;
import forge.game.spellability.OptionalCost;
import forge.game.spellability.SpellAbility;
import forge.game.spellability.SpellAbilityStackInstance;
import forge.game.trigger.WrappedAbility;
import forge.game.zone.ZoneType;
import forge.gui.GuiBase;
import forge.item.PaperCard;
import forge.localinstance.properties.ForgePreferences.FPref;
import forge.model.FModel;
import forge.util.MyRandom;
import forge.util.collect.FCollectionView;
import org.apache.commons.lang3.tuple.ImmutablePair;

/**
 * Plays Forge's AI against itself and writes down everything needed to replay the games elsewhere:
 * the whole state each time a player gets priority, and every choice in between.
 *
 * <p>Usage: Record DECKS OUT GAMES SEED PART PARTS [PLAYERS [commander]]. Records every game i with i % PARTS == PART.
 * It uses the decks DECKS/i-0.dck, DECKS/i-1.dck and so on, and is written to OUT/i.txt. There are two players and no
 * commanders by default. Run it in forge-gui-desktop with user.home set to a scratch folder. The property decides is ai
 * for players of Forge's AI, random for {@link RandomPlayer}s, or mixed for every other one of them. With the property
 * offers it also writes down what each player could have done, and hand is how many cards they start with.
 *
 * <p>Lines are tab-separated. Cards are written as their Forge id, players as p0 and p1.
 * The reader is crates/forge-cli/src/lockstep.rs.
 */
public final class Record {
    private static final int MAX_TURNS = 20;
    private static final int MAX_SECONDS = 30;
    /** Whether to write down what could be done each time. It makes recordings several times as large. */
    private static final boolean OFFERS = Boolean.getBoolean("offers");
    /** How many attacks and blocks to try out each time, to write down whether they would be allowed. */
    private static final int TRIES = 8;
    /** How many cards players start with and can keep, if not 7. With more of them more is compared. */
    private static final int HAND = Integer.getInteger("hand", 0);
    private static final List<Keyword> KEYWORDS = List.of(Keyword.FLYING, Keyword.REACH, Keyword.TRAMPLE, Keyword.HASTE,
            Keyword.VIGILANCE, Keyword.FIRST_STRIKE, Keyword.DOUBLE_STRIKE, Keyword.DEATHTOUCH, Keyword.LIFELINK,
            Keyword.DEFENDER, Keyword.MENACE, Keyword.FLASH, Keyword.HEXPROOF, Keyword.SHROUD, Keyword.INDESTRUCTIBLE,
            Keyword.FEAR, Keyword.INTIMIDATE, Keyword.SKULK, Keyword.SHADOW, Keyword.HORSEMANSHIP, Keyword.INFECT,
            Keyword.BANDING, Keyword.WITHER, Keyword.TOXIC);

    public static void main(String[] args) throws Exception {
        Path decks = Path.of(args[0]).toAbsolutePath();
        Path out = Path.of(args[1]).toAbsolutePath();
        int games = Integer.parseInt(args[2]);
        long seed = Long.parseLong(args[3]);
        int part = Integer.parseInt(args[4]);
        int parts = Integer.parseInt(args[5]);
        int players = args.length > 6 ? Integer.parseInt(args[6]) : 2;
        String decides = System.getProperty("decides", "ai");
        Files.createDirectories(out);

        GuiBase.setInterface(new GuiDesktop());
        FModel.initialize(null, preferences -> {
            preferences.setPref(FPref.LOAD_CARD_SCRIPTS_LAZILY, false);
            preferences.setPref(FPref.UI_LANGUAGE, "en-US");
            return null;
        });
        // only possible once Forge knows its language
        GameType type = args.length > 7 && args[7].equals("commander") ? GameType.Commander : GameType.Constructed;

        ExecutorService pool = Executors.newSingleThreadExecutor(r -> {
            Thread t = new Thread(r, "Game");
            t.setDaemon(true);
            return t;
        });
        int failed = 0;
        for (int i = part; i < games; i += parts) {
            Path file = out.resolve(i + ".txt");
            final int n = i;
            Recorder recorder = new Recorder();
            List<Deck> all = IntStream.range(0, players).mapToObj(p -> deck(decks, n, p)).toList();
            Future<?> job = pool.submit(() -> play(recorder, all, type, seed + n, decides));
            String end = "done";
            try {
                job.get((OFFERS ? 3L : 1L) * MAX_SECONDS * players, TimeUnit.SECONDS);
            } catch (Exception e) {
                failed++;
                Throwable cause = e.getCause() == null ? e : e.getCause();
                end = "failed " + cause;
                if (e instanceof ExecutionException) {
                    // Java itself broke in the middle of something, which nobody can follow
                    cause.printStackTrace(System.out);
                    recorder.forget(recorder.asked);
                }
                job.cancel(true);
                if (recorder.game != null) {
                    recorder.game.setGameOver(GameEndReason.Draw);
                }
                pool.shutdownNow();
                pool = Executors.newSingleThreadExecutor(r -> {
                    Thread t = new Thread(r, "Game");
                    t.setDaemon(true);
                    return t;
                });
            }
            if (recorder.draws != null) {
                recorder.draws.watcher = null;
            }
            // in megabytes, with this game still in it; it should not grow from game to game
            System.gc();
            recorder.line("heap", (Runtime.getRuntime().totalMemory() - Runtime.getRuntime().freeMemory()) >> 20);
            recorder.line("end", end);
            try (PrintWriter w = new PrintWriter(Files.newBufferedWriter(file))) {
                synchronized (recorder.lines) {
                    recorder.lines.forEach(l -> w.print(l + "\n"));
                }
            }
        }
        System.out.println(failed + " games were cut short");
        System.exit(0);
    }

    private static Deck deck(Path decks, int game, int player) {
        Deck deck = new Deck("p" + player);
        try {
            DeckSection section = null;
            for (String line : Files.readAllLines(decks.resolve(game + "-" + player + ".dck"))) {
                if (line.startsWith("[")) {
                    section = line.equalsIgnoreCase("[Main]") ? DeckSection.Main
                            : line.equalsIgnoreCase("[Commander]") ? DeckSection.Commander
                            : line.equalsIgnoreCase("[Attractions]") ? DeckSection.Attractions
                            : line.equalsIgnoreCase("[Contraptions]") ? DeckSection.Contraptions
                            : line.equalsIgnoreCase("[Planes]") ? DeckSection.Planes
                            : line.equalsIgnoreCase("[Sideboard]") ? DeckSection.Sideboard
                            : line.equalsIgnoreCase("[Stickers]") ? DeckSection.Stickers : null;
                } else if (section != null && !line.isBlank()) {
                    int space = line.indexOf(' ');
                    String name = line.substring(space + 1);
                    PaperCard card = section == DeckSection.Main || section == DeckSection.Commander || section == DeckSection.Sideboard ? StaticData.instance().getCommonCards().getCard(name)
                            : printing(name, game + deck.getOrCreate(section).countAll());
                    // cards without a printing cannot be in a deck; the recording lists what was used
                    if (card != null) {
                        deck.getOrCreate(section).add(card, Integer.parseInt(line.substring(0, space)));
                    }
                }
            }
        } catch (java.io.IOException e) {
            throw new java.io.UncheckedIOException(e);
        }
        return deck;
    }

    /** One of the printings of an Attraction, which are visited for different results, or of a Contraption. */
    private static PaperCard printing(String name, int n) {
        List<PaperCard> all = StaticData.instance().getVariantCards().getAllCards(name);
        return all.isEmpty() ? null : all.get(n % all.size());
    }

    /**
     * Random numbers that the recorder gets to see. Every thread that starts during a game keeps them
     * ({@code MyRandom} hands them on), so they have to let go of the game once it is over.
     */
    private static final class Draws extends Random {
        private volatile Recorder watcher;

        Draws(long seed, Recorder watcher) {
            super(seed);
            this.watcher = watcher;
        }

        @Override
        public int nextInt() {
            int drawn = super.nextInt();
            Recorder w = watcher;
            if (w != null) {
                w.drew(drawn);
            }
            return drawn;
        }
    }

    private static void play(Recorder recorder, List<Deck> decks, GameType type, long seed, String decides) {
        recorder.draws = new Draws(seed, recorder);
        MyRandom.setRandom(recorder.draws);
        GameRules rules = new GameRules(type);
        // a deck with planes is one of Planechase
        boolean planechase = decks.stream().anyMatch(d -> d.has(DeckSection.Planes));
        EnumSet<GameType> variants = EnumSet.of(type);
        if (planechase) {
            variants.add(GameType.Planechase);
        }
        rules.setAppliedVariants(variants);
        List<RegisteredPlayer> players = new ArrayList<>();
        for (int i = 0; i < decks.size(); i++) {
            // in mixed games they take turns at being the random one
            boolean random = decides.equals("random") || decides.equals("mixed") && (seed + i) % 2 == 0;
            Random dice = random ? new Random(seed * 31 + i) : null;
            RegisteredPlayer player = planechase
                    ? RegisteredPlayer.forVariants(decks.size(), variants, decks.get(i), null, false,
                            decks.get(i).has(DeckSection.Planes) ? decks.get(i).get(DeckSection.Planes).toFlatList() : List.of(), null)
                    : type == GameType.Commander ? RegisteredPlayer.forCommander(decks.get(i)) : new RegisteredPlayer(decks.get(i));
            if (HAND > 0) {
                player.setStartingHand(HAND);
            }
            players.add(player.setPlayer(new RecordingPlayer("p" + i, recorder, dice)));
        }
        Match match = new Match(rules, players, "Lockstep");
        Game game = match.createGame();
        recorder.game = game;
        game.setNoGUIUser();
        game.subscribeToEvents(recorder);
        match.startGame(game);
        // how it all was when somebody had won
        recorder.line("final");
        recorder.state();
        recorder.check();
        recorder.line("over", game.getOutcome().isDraw() ? "draw" : game.getOutcome().getWinningLobbyPlayer().getName());
    }

    private static final class RecordingPlayer extends LobbyPlayerAi {
        private final Recorder recorder;
        /** Set for a {@link RandomPlayer}. */
        private final Random dice;

        RecordingPlayer(String name, Recorder recorder, Random dice) {
            super(name, null);
            this.recorder = recorder;
            this.dice = dice;
        }

        @Override
        public Player createIngamePlayer(Game game, int id) {
            Player p = new Player(getName(), game, id);
            p.setFirstController(new RecordingController(game, p, this, recorder, dice));
            return p;
        }

        @Override
        public PlayerController createMindSlaveController(Player master, Player slave) {
            return new RecordingController(slave.getGame(), slave, this, recorder, dice);
        }
    }

    /** Receives events. Must be public for the event bus. */
    public static final class Recorder {
        final List<String> lines = java.util.Collections.synchronizedList(new ArrayList<>());
        volatile Game game;
        volatile Draws draws;
        private boolean started;
        /** Where the last state starts that somebody had priority in. */
        private int asked;
        /** Mana that was seen in a pool. Mana that is given back is the same object again. */
        private final Set<Mana> seen = java.util.Collections.newSetFromMap(new java.util.IdentityHashMap<>());

        void line(Object... fields) {
            lines.add(Arrays.stream(fields).map(String::valueOf).collect(Collectors.joining("\t")));
        }

        /** Writes down random numbers that effects use, but not those for what the AI thinks about. */
        void drew(int number) {
            List<String> callers = StackWalker.getInstance().walk(frames -> frames.limit(40).map(StackWalker.StackFrame::getClassName)
                    .filter(c -> c.startsWith("forge.") && !c.startsWith("forge.util.")).toList());
            String by = effect(callers);
            if (by != null) {
                line("draw", by, number);
            } else if (started && !callers.isEmpty() && callers.get(0).startsWith("forge.game.") && callers.stream().noneMatch(c -> c.startsWith("forge.ai."))) {
                // and who wanted it, if that is somebody else
                String next = callers.stream().filter(c -> !c.equals(callers.get(0))).findFirst().orElse("");
                line("undrawn", callers.get(0) + " for " + next);
            }
        }

        /** The effect that wants a random number, if it is one. */
        private static String effect(List<String> callers) {
            var names = callers.iterator();
            if (!names.hasNext()) {
                return null;
            }
            String first = names.next();
            if (first.equals("forge.game.ability.AbilityUtils")) {
                String caller = first;
                // the size of a token is asked for by `TokenInfo`, on behalf of an effect or of the AI
                while ((caller.equals(first) || caller.equals("forge.game.card.token.TokenInfo")) && names.hasNext()) {
                    caller = names.next();
                }
                return caller.startsWith("forge.game.ability.effects.") ? "Count" : null;
            }
            // Camouflage shuffles the attackers with `CardLists.shuffle`, which the other effects that do so are not
            // asked for yet
            if (first.equals("forge.game.card.CardLists") && names.hasNext()) {
                String caller = names.next();
                return caller.equals("forge.game.ability.effects.CamouflageEffect") ? "CamouflageEffect" : null;
            }
            return first.startsWith("forge.game.ability.effects.") ? first.substring(first.lastIndexOf('.') + 1) : null;
        }

        /**
         * The lines of {@link #state}, without writing them down, and as if nothing had been written before. So two of
         * them are equal if the game is. What cards remember is left out: that can stay behind when something is taken
         * back, and no state said so before version 2.
         */
        List<String> snapshot() {
            int mark = lines.size();
            var before = known;
            known = new HashMap<>();
            state();
            List<String> state = lines.subList(mark, lines.size()).stream().filter(l -> !l.startsWith("keeps\t")).toList();
            forget(mark);
            known = before;
            return state;
        }

        private static final Set<String> LATER = Set.of("Buyback", "Entwine", "MayFlash");

        /**
         * Says how the last spell was really cast. A person decides about buyback, entwine and the like only after
         * picking the spell, and the AI before that.
         */
        void correct(int card) {
            String way = null;
            for (int i = lines.size() - 1; i >= 0; i--) {
                String[] f = lines.get(i).split("\t", -1);
                if (f[0].equals("stack") && f[1].equals("spell") && f[2].equals(String.valueOf(card))) {
                    way = f[10];
                } else if (f[0].equals("act")) {
                    if (LATER.contains(String.valueOf(way)) && f[3].equals(String.valueOf(card)) && f[8].equals("-")) {
                        f[8] = way;
                        lines.set(i, String.join("\t", f));
                    }
                    return;
                }
            }
        }

        void forget(int mark) {
            // what was only written down on trial was never written
            while (!written.isEmpty() && written.peek().line() >= mark) {
                Written w = written.pop();
                if (w.before() == null) {
                    known.remove(w.key());
                } else {
                    known.put(w.key(), w.before());
                }
            }
            lines.subList(mark, lines.size()).clear();
        }

        /** What the lines say so far about something that is only written down when it changes. */
        private Map<String, String> known = new HashMap<>();
        /** For {@link #forget}: which line said something new, about what, and what was known before. */
        private final java.util.ArrayDeque<Written> written = new java.util.ArrayDeque<>();

        private record Written(int line, String key, String before) {
        }

        /**
         * Whether the lines that are left say all that was written down. If something was taken back but not forgotten,
         * a change would be missing in the recording, and that would look like a mistake in what is compared with it.
         */
        void check() {
            Map<String, String> said = new HashMap<>();
            for (String l : lines) {
                String[] f = l.split("\t", -1);
                if (f[0].equals("is") || f[0].equals("keeps") || f[0].equals("token")) {
                    said.put(f[0] + f[1], f[2]);
                }
            }
            if (!said.equals(known)) {
                throw new IllegalStateException("the lines do not say what was written down about " + known.entrySet().stream()
                        .filter(e -> !e.getValue().equals(said.get(e.getKey()))).limit(5).toList());
            }
        }

        /** Writes a line only if it says something else than the last of its kind about this card. */
        private void changed(String kind, Card c, String usual, String now) {
            String key = kind + c.getId();
            if (now.equals(known.getOrDefault(key, usual))) {
                return;
            }
            written.push(new Written(lines.size(), key, known.put(key, now)));
            line(kind, c.getId(), now);
        }

        /** The types and colours: {@code Basic,Land|Forest|16}, with {@code *} for every creature type. */
        private static String types(forge.card.CardTypeView t, ColorSet colors) {
            String types = java.util.stream.Stream.concat(t.getSupertypes().stream(), t.getCoreTypes().stream()).map(Enum::name).sorted()
                    .collect(Collectors.joining(","));
            java.util.stream.Stream<String> every = t.hasAllCreatureTypes() ? java.util.stream.Stream.of("*") : java.util.stream.Stream.empty();
            String subtypes = java.util.stream.Stream.concat(every, t.getSubtypes().stream()).sorted().distinct().collect(Collectors.joining(","));
            return types + "|" + subtypes + "|" + colors.getColor();
        }

        /** Cards, players, numbers and the like, or nothing for what has no name that stays the same. */
        private static String things(Object o) {
            if (o instanceof Card || o instanceof Player || o instanceof SpellAbility sa && sa.getHostCard() != null) {
                return target((GameObject) o);
            } else if (o instanceof Number || o instanceof Boolean) {
                // not to be taken for the id of a card
                return "#" + o;
            } else if (o instanceof String text) {
                return text.replaceAll("[\\t\\n,;=]", " ");
            } else if (o instanceof Iterable<?> all) {
                return StreamSupport.stream(all.spliterator(), false).map(Recorder::things).filter(t -> !t.isEmpty()).collect(Collectors.joining(","));
            }
            return "";
        }

        /** What a card remembers: {@code R=12,p1;T=Elf}. */
        private static String memory(Card c) {
            Map<String, Object> all = new LinkedHashMap<>();
            all.put("R", c.getRemembered());
            all.put("I", c.getImprintedCards());
            all.put("T", List.of(String.valueOf(c.getChosenType()), String.valueOf(c.getChosenType2())));
            all.put("C", c.getChosenColors());
            all.put("N", c.getNamedCards());
            all.put("#", c.getChosenNumber());
            all.put("P", c.getChosenPlayer());
            all.put("S", c.getChosenCards());
            return all.entrySet().stream().map(e -> Map.entry(e.getKey(), things(e.getValue()).replaceAll("^[ ,]+|[ ,]+$", "")))
                    .filter(e -> !e.getValue().isEmpty()).map(e -> e.getKey() + "=" + e.getValue()).collect(Collectors.joining(";"));
        }

        private static String counters(Card c) {
            return c.getCounters().entrySet().stream().map(k -> k.getElement() + "=" + k.getCount()).sorted().collect(Collectors.joining(","));
        }

        private static final List<ZoneType> ELSEWHERE = List.of(ZoneType.Stack, ZoneType.Exile, ZoneType.Graveyard, ZoneType.Hand, ZoneType.Command, ZoneType.Junkyard);

        /** What version 2 says about cards in addition. */
        private void details() {
            for (Card c : game.getCardsIncludePhasingIn(ZoneType.Battlefield)) {
                if (c.isPhasedOut()) {
                    GameEntity host = c.getEntityAttachedTo();
                    line("phased", c.getId(), c.getName(), who(c.getPhasedOut()), counters(c), host == null ? "-" : target(host));
                }
                changed("is", c, "", types(c.getType(), c.getColor()));
                changed("keeps", c, "", memory(c));
            }
            for (ZoneType z : ELSEWHERE) {
                for (Card c : game.getCardsIn(z)) {
                    if (!c.getCounters().isEmpty()) {
                        line("on", c.getId(), z, counters(c));
                    }
                    if (!c.isImmutable()) {
                        // only what is different from what its front says
                        var front = c.getState(forge.card.CardStateName.Original);
                        changed("is", c, types(front.getType(), front.getColor()), types(c.getType(), c.getColor()));
                    }
                    changed("keeps", c, "", memory(c));
                }
            }
        }

        static String who(Player p) {
            return p == null ? "-" : p.getName();
        }

        static String ids(Iterable<? extends Card> cards) {
            return StreamSupport.stream(cards.spliterator(), false).map(c -> String.valueOf(c.getId())).collect(Collectors.joining(","));
        }

        static String target(GameObject o) {
            if (o instanceof Card c) {
                return String.valueOf(c.getId());
            } else if (o instanceof Player p) {
                return who(p);
            } else if (o instanceof SpellAbility sa) {
                String host = String.valueOf(sa.getHostCard().getId());
                return sa.isSpell() ? host : host + "@" + below(sa);
            }
            return "?" + o;
        }

        /** How many spells and abilities are below this one, or {@code -} if it has left the stack. */
        static String below(SpellAbility sa) {
            forge.game.zone.MagicStack stack = sa.getHostCard().getGame().getStack();
            SpellAbilityStackInstance wanted = stack.getInstanceMatchingSpellAbilityID(sa);
            int above = 0;
            for (SpellAbilityStackInstance si : stack) {
                if (si == wanted) {
                    return String.valueOf(stack.size() - 1 - above);
                }
                above++;
            }
            return "-";
        }

        /** Targets of each targeting part in order: {@code 12,p1;7}, with {@code *n} for shares. */
        static String targets(SpellAbility sa) {
            List<String> parts = new ArrayList<>();
            for (SpellAbility s = sa; s != null; s = s.getSubAbility()) {
                if (s.usesTargeting()) {
                    final SpellAbility part = s;
                    parts.add(s.getTargets().stream().map(t -> {
                        Integer share = part.isDividedAsYouChoose() ? part.getDividedValue(t) : null;
                        // the card of a spell is not the spell
                        String card = t instanceof Card c && c.isInZone(ZoneType.Stack) ? "!" : "";
                        return target(t) + card + (share == null ? "" : "*" + share);
                    }).collect(Collectors.joining(",")));
                }
            }
            return parts.isEmpty() ? "-" : String.join(";", parts);
        }

        /** Says what a token is before the first choice about it, which can come before it enters. */
        void introduce(Card c) {
            if (c != null && c.isToken() && !known.containsKey("token" + c.getId())) {
                changed("token", c, "", c.getName());
            }
        }

        /** The monarch and the like get into the command zone without any event. */
        void named(Card source) {
            if (source.isImmutable()) {
                line("named", source.getId(), source.getName(), who(source.getController()));
            }
        }

        static String kind(SpellAbilityStackInstance si) {
            return si.isSpell() ? "spell" : si.isTrigger() ? "trigger" : "ability";
        }

        /** Lists every card with its zone, once the opening hands are settled. */
        void begin() {
            if (!started) {
                started = true;
                for (Player p : game.getPlayers()) {
                    for (ZoneType z : List.of(ZoneType.Library, ZoneType.Hand)) {
                        for (Card c : p.getCardsIn(z)) {
                            line("card", c.getId(), who(p), c.getName(), z);
                        }
                    }
                    for (Card c : p.getCardsIn(ZoneType.Command)) {
                        if (c.isCommander()) {
                            line("card", c.getId(), who(p), c.getName(), ZoneType.Command);
                        } else if (!c.isImmutable() && p.getCardsIn(ZoneType.Command).anyMatch(e -> e.isImmutable() && c.equals(e.getEffectSource()) && e.getName().endsWith("Companion Effect"))) {
                            line("card", c.getId(), who(p), c.getName(), "Companion");
                        }
                    }
                    // what their opening hands already put there
                    for (Card c : p.getCardsIn(ZoneType.Battlefield)) {
                        line("card", c.getId(), who(p), c.getName(), "Battlefield");
                    }
                    // the planar deck as it is once the first plane is face up, and that plane
                    for (Card c : p.getCardsIn(ZoneType.PlanarDeck)) {
                        line("card", c.getId(), who(p), c.getName(), "PlanarDeck");
                    }
                    for (Card c : p.getCardsIn(ZoneType.Command)) {
                        if (c.isPlane() || c.isPhenomenon()) {
                            line("card", c.getId(), who(p), c.getName(), "PlaneUp");
                        }
                    }
                    for (ZoneType z : List.of(ZoneType.ContraptionDeck, ZoneType.StickerSheets, ZoneType.Sideboard)) {
                        for (Card c : p.getCardsIn(z)) {
                            line("card", c.getId(), who(p), c.getName(), z);
                        }
                    }
                    // the printing decides which results of a die visit it
                    for (Card c : p.getCardsIn(ZoneType.AttractionDeck)) {
                        line("card", c.getId(), who(p), c.getName(), "AttractionDeck",
                                c.getAttractionLights().stream().sorted().map(String::valueOf).collect(Collectors.joining(",")));
                    }
                }
                if (game.getActivePlanes() != null) {
                    line("planechase");
                }
                line("writes", "effects");
                line("writes", "junkyard");
                line("version", 2);
                if (HAND > 0) {
                    line("hand", HAND);
                }
                for (Player p : game.getPlayers()) {
                    if (p.getController() instanceof RandomPlayer r && r.isRandom()) {
                        line("random", who(p));
                    }
                }
            }
        }

        @Subscribe
        public void priority(GameEventPlayerPriority e) {
            begin();
            if (game.getPhaseHandler().getTurn() > MAX_TURNS * game.getRegisteredPlayers().size()) {
                game.setGameOver(GameEndReason.Draw);
            }
            asked = lines.size();
            state();
        }

        void state() {
            var ph = game.getPhaseHandler();
            line("state", ph.getTurn(), ph.getPhase(), who(ph.getPlayerTurn()), who(ph.getPriorityPlayer()),
                    game.isDay() ? "day" : game.isNight() ? "night" : "-");
            for (Player p : game.getRegisteredPlayers()) {
                if (p.hasLost()) {
                    continue;
                }
                int[] pool = new int[6];
                p.getManaPool().forEach(m -> pool[forge.card.mana.ManaAtom.getIndexOfFirstManaType(m.getColor())]++);
                line("player", who(p), p.getLife(), p.getLandsPlayedThisTurn(), Arrays.toString(pool).replaceAll("[\\[\\] ]", ""),
                        ids(p.getCardsIn(ZoneType.Library)), ids(p.getCardsIn(ZoneType.Hand)),
                        ids(p.getCardsIn(ZoneType.Graveyard)), ids(p.getCardsIn(ZoneType.Exile)),
                        p.getCounters().entrySet().stream().map(k -> k.getElement() + "=" + k.getCount()).sorted().collect(Collectors.joining(",")),
                        ids(p.getCardsIn(ZoneType.AttractionDeck)), ids(p.getCardsIn(ZoneType.Junkyard)),
                        ids(p.getCardsIn(ZoneType.ContraptionDeck)), ids(p.getCardsIn(ZoneType.StickerSheets)),
                        ids(p.getCardsIn(ZoneType.Sideboard)));
            }
            if (game.getActivePlanes() != null) {
                // who has which plane face up, and what is left in each planar deck
                line("planes", ids(game.getActivePlanes()));
                for (Player p : game.getRegisteredPlayers()) {
                    if (!p.hasLost()) {
                        line("planardeck", who(p), ids(p.getCardsIn(ZoneType.PlanarDeck)));
                    }
                }
            }
            for (Player p : game.getPlayers()) {
                if (!p.getCommanders().isEmpty()) {
                    line("commander", who(p), ids(StreamSupport.stream(p.getCardsIn(ZoneType.Command).spliterator(), false).filter(Card::isCommander).toList()),
                            StreamSupport.stream(p.getCommanderDamage().spliterator(), false).map(e -> e.getKey().getId() + "=" + e.getValue()).sorted().collect(Collectors.joining(",")),
                            p.getCommanders().stream().filter(c -> p.getCommanderCast(c) > 0).map(c -> c.getId() + "=" + p.getCommanderCast(c)).sorted().collect(Collectors.joining(",")));
                }
            }
            for (Card c : game.getCardsIn(ZoneType.Battlefield)) {
                Map<String, Integer> counters = new TreeMap<>();
                for (Multiset.Entry<CounterType> k : c.getCounters().entrySet()) {
                    counters.put(k.getElement().toString(), k.getCount());
                }
                GameEntity host = c.getEntityAttachedTo();
                line("permanent", c.getId(), c.getName(), who(c.getController()), c.isToken() ? "token" : "card",
                        c.isTapped() ? "tapped" : "untapped", c.isSick() ? "sick" : "ready", c.getDamage(),
                        c.isCreature() ? c.getNetPower() + "/" + c.getNetToughness() : "-",
                        counters.isEmpty() ? "-" : counters.entrySet().stream().map(x -> x.getKey() + "=" + x.getValue()).collect(Collectors.joining(",")),
                        host == null ? "-" : target(host),
                        KEYWORDS.stream().filter(c::hasKeyword).map(Keyword::toString).collect(Collectors.joining(",")),
                        c.getCurrentStateName());
            }
            details();
            for (Player p : game.getRegisteredPlayers()) {
                for (Card c : p.getCardsIn(ZoneType.Exile)) {
                    if (c.isToken()) {
                        line("waiting", c.getId(), c.getName(), who(p));
                    }
                }
            }
            for (Card c : game.getCardsIn(ZoneType.Command)) {
                if (c.isImmutable()) {
                    line("effect", c.getId(), c.getName(), who(c.getController()));
                }
                if (c.getType().isDungeon()) {
                    line("dungeon", c.getId(), c.getName(), who(c.getController()), c.getCurrentRoom());
                }
            }
            for (SpellAbilityStackInstance si : game.getStack()) {
                line("onstack", kind(si), si.getSourceCard().getId(), who(si.getActivatingPlayer()), targets(si.getSpellAbility()));
            }
            Combat combat = ph.getCombat();
            if (combat != null) {
                for (Card a : combat.getAttackers()) {
                    line("fight", a.getId(), target(combat.getDefenderByAttacker(a)), ids(combat.getBlockers(a)));
                }
            }
        }

        @Subscribe
        public void stacked(GameEventSpellAbilityCast e) {
            SpellAbilityStackInstance si = game.getStack().peek();
            SpellAbility sa = si.getSpellAbility();
            Integer x = sa.getXManaCostPaid();
            if (sa.isSpell() && sa.isGiftPromised()) {
                line("gift", si.getSourceCard().getId(), who(sa.getHostCard().getPromisedGift()));
            }
            if (sa.isTrigger()) {
                about(sa);
            }
            line("costs", si.getSourceCard().getId(), paidCards(sa), options(sa), costParts(sa));
            line("stack", kind(si), si.getSourceCard().getId(), who(si.getActivatingPlayer()), x == null ? 0 : x,
                    sa.isKicked() ? "kicked" : "-", targets(sa), text(sa), causes(sa), si.getSourceCard().getCurrentStateName(), way(sa), modes(sa));
        }

        /** Everything in the event that triggered this, by name: {@code AttackedTarget=p1}, tab-separated. */
        private void about(SpellAbility sa) {
            List<Object> all = new ArrayList<>(List.of("about", sa.getHostCard().getId()));
            Map<String, String> named = new TreeMap<>();
            sa.getTriggeringObjects().forEach((key, o) -> named.put(key.toString(), things(o)));
            named.put("Remembered", things(sa.getTrigger().getTriggerRemembered()));
            named.forEach((key, o) -> {
                if (!o.isEmpty()) {
                    all.add(key + "=" + o);
                }
            });
            line(all.toArray());
        }

        /** The modes of a spell that were chosen before it was cast, tab-separated. */
        static String modes(SpellAbility sa) {
            List<String> modes = new ArrayList<>();
            for (SpellAbility s = sa.getApi() == ApiType.Charm ? sa.getSubAbility() : null; s != null; s = s.getSubAbility()) {
                modes.add(s.getParamOrDefault("SpellDescription", "").replace('\t', ' '));
            }
            return String.join("\t", modes);
        }

        /** The alternative cost a spell is cast for. */
        static String way(SpellAbility sa) {
            if (sa.isCastFaceDown()) {
                return "FaceDown";
            } else if (sa.getAlternativeCost() != null) {
                return sa.getAlternativeCost().toString();
            } else if (sa.isOptionalCostPaid(OptionalCost.AltCost)) {
                return "AltCost";
            } else if (sa.isBuyback()) {
                return "Buyback";
            } else if (sa.isOffering()) {
                return "Offering";
            } else if (sa.isEntwine()) {
                return "Entwine";
            } else if (sa.isJumpstart()) {
                return "JumpStart";
            } else if (sa.isOptionalCostPaid(OptionalCost.Flash)) {
                return "MayFlash";
            } else if (sa.isOptionalCostPaid(OptionalCost.Retrace)) {
                return "Retrace";
            } else if (sa.hasParam("Prototype")) {
                return "Prototype";
            } else if (sa.isTurnFaceUp()) {
                return sa.isManifestUp() || sa.isCloakUp() ? "Unmanifest" : "TurnUp";
            }
            if (sa.getApi() == ApiType.UnlockDoor) {
                return sa.getCardStateName() == forge.card.CardStateName.LeftSplit ? "UnlockLeft" : "UnlockRight";
            }
            if (sa.isSpell() && !sa.isBasicSpell() && sa.getMayPlay() == null && !sa.getOptionalCosts().iterator().hasNext()) {
                return "OtherCost";
            }
            if (sa instanceof AbilityStatic && sa.getApi() == ApiType.ChangeZone && sa.getHostCard().isInZone(ZoneType.Command)) {
                return "Companion";
            }
            return sa.isForetelling() ? "Foretell" : sa.isPlotting() ? "Plot" : sa.isKeyword(Keyword.SUSPEND) ? "Suspend" : "-";
        }

        /** What a cost was paid with: {@code Sacrificed=12,13;Tapped=7}. */
        static String paidCards(SpellAbility sa) {
            Map<String, String> paid = new TreeMap<>();
            for (var cell : sa.getPaidHash().cellSet()) {
                paid.merge(cell.getRowKey(), ids(cell.getValue()), (a, b) -> a + "," + b);
            }
            return paid.isEmpty() ? "-" : paid.entrySet().stream().map(e -> e.getKey() + "=" + e.getValue()).collect(Collectors.joining(";"));
        }

        /** The cost without its mana, as amounts and types: {@code 1/Creature/;2/Card/}. */
        static String costParts(SpellAbility sa) {
            if (sa.getPayCosts() == null) {
                return "-";
            }
            return sa.getPayCosts().getCostParts().stream().filter(p -> !(p instanceof CostPartMana))
                    .map(p -> p.getAmount() + "/" + p.getType() + "/" + (p.getTypeDescription() == null ? "" : p.getTypeDescription() + "/"))
                    .collect(Collectors.joining(";"));
        }

        /** Optional costs that were paid: {@code Kicker1,Multikicker=2}. */
        static String options(SpellAbility sa) {
            List<String> out = new ArrayList<>();
            sa.getOptionalCosts().forEach(c -> out.add(c.name()));
            for (Keyword k : Keyword.values()) {
                if (sa.hasOptionalKeywordAmount(k)) {
                    out.add(k.name() + "=" + sa.getOptionalKeywordAmount(k));
                }
            }
            return out.isEmpty() ? "-" : String.join(",", out);
        }

        /** Every card and player in the event that triggered this. */
        static String causes(SpellAbility sa) {
            if (!sa.isTrigger()) {
                return "-";
            }
            // what a delayed one remembers tells it apart from others of the same card
            return java.util.stream.Stream.concat(sa.getTriggeringObjects().values().stream(), sa.getTrigger().getTriggerRemembered().stream())
                    .filter(o -> o instanceof Card || o instanceof Player)
                    .map(o -> target((GameObject) o)).distinct().collect(Collectors.joining(","));
        }

        static String text(SpellAbility sa) {
            String text = sa.isTrigger() && sa.getTrigger() != null ? sa.getTrigger().getParamOrDefault("TriggerDescription", "")
                    : sa.getParamOrDefault("SpellDescription", "");
            return text.replace('\t', ' ').replace('\n', ' ');
        }

        @Subscribe
        public void tapped(GameEventCardTapped e) {
            if (e.tapped()) {
                line("tap", e.card().getId());
            }
        }

        static int manaKind(Mana m) {
            return forge.card.mana.ManaAtom.getIndexOfFirstManaType(m.getColor());
        }

        /** Mana as its kind and the card that made it. */
        static String mana(Iterable<Mana> mana) {
            return StreamSupport.stream(mana.spliterator(), false).map(m -> manaKind(m) + ":" + m.getSourceCard().getId()).collect(Collectors.joining(","));
        }

        /** Which ability made the mana that is new in this pool. */
        private void made(Player p) {
            Map<SpellAbility, List<String>> made = new LinkedHashMap<>();
            Set<Mana> fresh = java.util.Collections.newSetFromMap(new java.util.IdentityHashMap<>());
            for (Mana m : p.getManaPool()) {
                if (!seen.contains(m)) {
                    fresh.add(m);
                    SpellAbility sa = m.getManaAbility() == null ? null : m.getManaAbility().getSourceSA();
                    made.computeIfAbsent(sa, k -> new ArrayList<>()).add(String.valueOf(manaKind(m)));
                }
            }
            seen.addAll(fresh);
            made.forEach((sa, kinds) -> {
                SpellAbility root = sa == null ? null : sa.getRootAbility();
                String how = root == null ? "-" : root.isTrigger() ? "trigger" : root.isSpell() ? "spell" : root.isActivatedAbility() ? "ability" : "other";
                Integer x = root == null ? null : root.getXManaCostPaid();
                line("made", who(p), root == null ? "-" : root.getHostCard().getId(), how, root == null ? "" : root.getParamOrDefault("Cost", ""),
                        String.join(",", kinds), x == null ? 0 : x, root == null ? "-" : paidCards(root), root == null ? "" : text(root));
            });
        }

        @Subscribe
        public void counters(GameEventCardCounters e) {
            line("counters", e.card().getId(), e.type(), e.oldValue(), e.newValue());
        }

        @Subscribe
        public void mana(GameEventManaPool e) {
            Player p = game.getPlayer(e.player().getId());
            if (e.mode() == EventValueChangeType.Added) {
                made(p);
                line("mana", who(p), e.colors().stream()
                        .map(c -> String.valueOf(forge.card.mana.ManaAtom.getIndexOfFirstManaType(forge.card.mana.ManaAtom.fromName(c.getName()))))
                        .collect(Collectors.joining(",")));
            }
        }

        @Subscribe
        public void moved(GameEventCardChangeZone e) {
            // the name is for cards that were in no deck, and for effects
            boolean effect = e.to() != null && e.to().zoneType() == ZoneType.Command;
            // some printings have another name, which only the view shows
            String name = effect ? e.card().getName().replaceAll(" \\(\\d+\\)", "") : e.card().getCurrentState().getOracleName();
            line("move", e.card().getId(), e.from() == null ? "-" : e.from().zoneType(), e.to() == null ? "-" : e.to().zoneType(), name);
        }

        @Subscribe
        public void rolled(GameEventRollDie e) {
            if (e.planar() != null) {
                line("planar", e.planar().name());
            } else {
                line("die", e.sides(), e.result());
            }
        }

        @Subscribe
        public void flipped(GameEventFlipCoin e) {
            if (!e.startingToss()) {
                line("coin", game.getPlayer(e.flipper().getId()).getName(), e.heads() ? "heads" : "tails");
            }
        }

        @Subscribe
        public void shuffled(GameEventShuffle e) {
            if (started) {
                Player p = game.getPlayer(e.player().getId());
                line("shuffle", who(p), ids(p.getCardsIn(ZoneType.Library)));
            }
        }
    }

    /** A player, writing down what it decides. */
    private static final class RecordingController extends RandomPlayer {
        private final Recorder out;

        RecordingController(Game game, Player p, LobbyPlayer lp, Recorder out, Random dice) {
            super(game, p, lp, dice);
            this.out = out;
        }

        private boolean yes(String what, Card about, boolean answer) {
            out.introduce(about);
            out.line("confirm", Recorder.who(player), what, answer ? "yes" : "no");
            return answer;
        }

        /** Other choices. Those that a choice makes to decide itself are left out. */
        private int inside;

        /** Out of how many the last line chose, and how many it had to choose and could choose. */
        private void of(int options, int min, int max) {
            out.line("of", options, min, max);
        }

        private <T> T chose(SpellAbility sa, String kind, int[] of, Supplier<T> choice, Function<T, Object> text) {
            T made;
            inside++;
            try {
                made = choice.get();
            } finally {
                inside--;
            }
            if (inside == 0) {
                out.introduce(sa == null ? null : sa.getHostCard());
                String answer = made == null ? "" : String.valueOf(text.apply(made));
                out.line("choose", Recorder.who(player), sa == null || sa.getHostCard() == null ? 0 : sa.getHostCard().getId(), kind, answer.replace('\t', ' ').replace('\n', ' '));
                if (of != null) {
                    of(of[0], of[1], of[2]);
                }
            }
            return made;
        }

        private static String targets(Iterable<? extends GameEntity> list) {
            return StreamSupport.stream(list.spliterator(), false).map(Recorder::target).collect(Collectors.joining(","));
        }

        @Override
        public <T extends GameEntity> List<T> chooseEntitiesForEffect(FCollectionView<T> options, int min, int max, DelayedReveal reveal, SpellAbility sa, String title, Player target, Map<String, Object> params) {
            return chose(sa, "entity", new int[] { options.size(), min, max }, () -> super.chooseEntitiesForEffect(options, min, max, reveal, sa, title, target, params), RecordingController::targets);
        }

        @Override
        public List<SpellAbility> chooseSpellAbilitiesForEffect(List<SpellAbility> options, SpellAbility sa, String title, int num, Map<String, Object> params) {
            return chose(sa, "ability", new int[] { options.size(), num, num }, () -> super.chooseSpellAbilitiesForEffect(options, sa, title, num, params),
                    chosen -> chosen.stream().map(s -> String.valueOf(options.indexOf(s))).collect(Collectors.joining(",")));
        }

        @Override
        public SpellAbility chooseSingleSpellForEffect(List<SpellAbility> spells, SpellAbility sa, String title, Map<String, Object> params) {
            return chose(sa, "ability", new int[] { spells.size(), 1, 1 }, () -> super.chooseSingleSpellForEffect(spells, sa, title, params), spells::indexOf);
        }

        @Override
        public ICardFace chooseSingleCardFace(SpellAbility sa, List<ICardFace> faces, String message) {
            return chose(sa, "name", new int[] { faces.size(), 1, 1 }, () -> super.chooseSingleCardFace(sa, faces, message), ICardFace::getName);
        }

        @Override
        public String chooseSomeType(String kind, SpellAbility sa, java.util.Collection<String> valid, boolean optional) {
            return chose(sa, "type", new int[] { valid.size(), optional ? 0 : 1, 1 }, () -> super.chooseSomeType(kind, sa, valid, optional), t -> t);
        }

        @Override
        public CounterType chooseCounterType(List<CounterType> options, SpellAbility sa, String prompt, Map<String, Object> params) {
            return chose(sa, "counter", new int[] { options.size(), 1, 1 }, () -> super.chooseCounterType(options, sa, prompt, params), t -> t);
        }

        @Override
        public int chooseNumber(SpellAbility sa, String title, int min, int max, Map<String, Object> params) {
            return chose(sa, "number", new int[] { max - min + 1, 1, 1 }, () -> super.chooseNumber(sa, title, min, max, params), n -> n);
        }

        @Override
        public Sticker chooseSticker(List<Sticker> options, Card target, SpellAbility sa, boolean isOptional) {
            Sticker s = super.chooseSticker(options, target, sa, isOptional);
            out.line("choose", Recorder.who(player), target.getId(), "sticker", s == null ? "-" : s.toString().replace('\t', ' '),
                    s == null ? "-" : s.getSheet().getId());
            of(options.size(), isOptional ? 0 : 1, 1);
            return s;
        }

        @Override
        public Card chooseCardToKeepStickers(CardCollectionView options) {
            Card keeper = super.chooseCardToKeepStickers(options);
            out.line("choose", Recorder.who(player), 0, "entity", Recorder.target(keeper));
            of(options.size(), 1, 1);
            return keeper;
        }

        @Override
        public int chooseStickerNamePosition(Sticker sticker, Card target) {
            int n = super.chooseStickerNamePosition(sticker, target);
            if (!target.stickerWouldFillBlank()) {
                out.line("choose", Recorder.who(player), target.getId(), "number", n);
            }
            return n;
        }

        /** With Ichor Elixir: which of the results of the planar die is left out. Its AI takes one at random. */
        @Override
        public PlanarDice choosePDRollToIgnore(List<PlanarDice> rolls) {
            return chose(null, "name", new int[] { rolls.size(), 1, 1 }, () -> super.choosePDRollToIgnore(rolls), r -> r);
        }

        @Override
        public Integer chooseRollToIgnore(List<Integer> rolls) {
            return chose(null, "number", new int[] { rolls.size(), 1, 1 }, () -> super.chooseRollToIgnore(rolls), n -> n);
        }

        /** Which result, by its place in the list that Java was given, as two can be the same. */
        @Override
        public RollDiceEffect.DieRollResult chooseRollToSwap(List<RollDiceEffect.DieRollResult> rolls) {
            RollDiceEffect.DieRollResult r = super.chooseRollToSwap(rolls);
            if (!rolls.isEmpty()) {
                out.line("choose", Recorder.who(player), 0, "number", r == null ? "" : r.getModifiedValue(), r == null ? "" : rolls.indexOf(r));
                of(rolls.size(), 0, 1);
            }
            return r;
        }

        /** Yes is power. */
        @Override
        public String chooseRollSwapValue(List<String> swapChoices, Integer currentResult, int power, int toughness) {
            String s = super.chooseRollSwapValue(swapChoices, currentResult, power, toughness);
            out.line("choose", Recorder.who(player), 0, "binary", s == null ? "" : swapChoices.indexOf(s) == 0 ? "yes" : "no");
            of(swapChoices.size(), 0, 1);
            return s;
        }

        @Override
        public int chooseSprocket(Card assignee, List<Integer> sprockets) {
            int n = super.chooseSprocket(assignee, sprockets);
            out.line("choose", Recorder.who(player), assignee.getId(), "number", n);
            of(sprockets.size(), 1, 1);
            return n;
        }

        /** Of the creature, or of the source of an effect that asks for one sector: Space Beleren. */
        @Override
        public String chooseSector(Card assignee, String ai, List<String> sectors) {
            String sector = super.chooseSector(assignee, ai, sectors);
            out.line("choose", Recorder.who(player), assignee == null ? -1 : assignee.getId(), "sector", sector);
            of(sectors.size(), 1, 1);
            return sector;
        }

        @Override
        public List<Card> chooseContraptionsToCrank(List<Card> contraptions) {
            List<Card> cranked = super.chooseContraptionsToCrank(contraptions);
            if (!contraptions.isEmpty()) {
                out.line("choose", Recorder.who(player), 0, "entity", targets(cranked));
                of(contraptions.size(), 0, contraptions.size());
            }
            return cranked;
        }

        @Override
        public Integer announceRequirements(SpellAbility sa, int min, int max, String title) {
            if (sa.getApi() != ApiType.ChooseNumber && sa.getApi() != ApiType.BidLife) {
                Integer n = super.announceRequirements(sa, min, max, title);
                if (!"X".equals(title)) {
                    out.line("announce", Recorder.who(player), sa.getHostCard().getId(), title, n);
                }
                return n;
            }
            return chose(sa, "number", new int[] { max - min + 1, 1, 1 }, () -> super.announceRequirements(sa, min, max, title), n -> n == null ? 0 : n);
        }

        @Override
        public int chooseNumber(SpellAbility sa, String title, List<Integer> options, Player related) {
            return chose(sa, "number", new int[] { options.size(), 1, 1 }, () -> super.chooseNumber(sa, title, options, related), n -> n);
        }

        @Override
        public boolean chooseBinary(SpellAbility sa, String question, BinaryChoiceType kind, Boolean usual) {
            return chose(sa, "binary", new int[] { 2, 1, 1 }, () -> super.chooseBinary(sa, question, kind, usual), b -> b ? "yes" : "no");
        }

        @Override
        public boolean chooseBinary(SpellAbility sa, String question, BinaryChoiceType kind, Map<String, Object> params) {
            return chose(sa, "binary", new int[] { 2, 1, 1 }, () -> super.chooseBinary(sa, question, kind, params), b -> b ? "yes" : "no");
        }

        @Override
        public Object vote(SpellAbility sa, String prompt, List<Object> options, ListMultimap<Object, Player> votes, Player forPlayer, boolean optional) {
            return chose(sa, "vote", new int[] { options.size(), optional ? 0 : 1, 1 }, () -> super.vote(sa, prompt, options, votes, forPlayer, optional),
                    v -> options.indexOf(v));
        }

        @Override
        public String chooseCardName(SpellAbility sa, java.util.function.Predicate<forge.card.ICardFace> cpp, String valid, String message) {
            return chose(sa, "name", null, () -> super.chooseCardName(sa, cpp, valid, message), n -> n);
        }

        @Override
        public boolean chooseCardsPile(SpellAbility sa, CardCollectionView pile1, CardCollectionView pile2, String faceUp) {
            return chose(sa, "binary", new int[] { 2, 1, 1 }, () -> super.chooseCardsPile(sa, pile1, pile2, faceUp), first -> first ? "yes" : "no");
        }

        @Override
        public boolean willPutCardOnTop(Card c) {
            boolean top = super.willPutCardOnTop(c);
            if (inside == 0) {
                out.line("choose", Recorder.who(player), c.getId(), "binary", top ? "yes" : "no");
                of(2, 1, 1);
            }
            return top;
        }

        @Override
        public ColorSet chooseColors(String message, SpellAbility sa, int min, int max, ColorSet options) {
            return chose(sa, "colors", new int[] { options.countColors(), min, max }, () -> super.chooseColors(message, sa, min, max, options), ColorSet::getColor);
        }

        /**
         * Writes down everything that a person could do now: an {@code offers} line, and for each of them an
         * {@code offer} line with the fields of an {@code act} line. Two more say whether the AI finds the mana for it
         * ({@code yes}, or {@code mana} if not, which does not mean that nobody could pay), and what can be paid in
         * addition.
         */
        private void offers() {
            int mark = out.lines.size();
            // looking does not change the game, and that includes its dice
            Random dice = MyRandom.getRandom();
            MyRandom.setRandom(new Random(0));
            List<Object[]> found = new ArrayList<>();
            try {
                for (Map.Entry<SpellAbility, Boolean> allowed : allowed().entrySet()) {
                    SpellAbility sa = allowed.getKey();
                    String extra = sa.isSpell() ? GameActionUtil.getOptionalCostValues(sa).stream().map(o -> o.getType().name()).distinct()
                            .collect(Collectors.joining(",")) : "";
                    Object[] act = act(sa);
                    Object[] offer = Arrays.copyOf(act, act.length + 2);
                    offer[0] = "offer";
                    offer[act.length] = allowed.getValue() ? "yes" : "mana";
                    offer[act.length + 1] = extra.isEmpty() ? "-" : extra;
                    found.add(offer);
                }
            } finally {
                MyRandom.setRandom(dice);
                out.forget(mark);
            }
            out.line("offers", Recorder.who(player));
            found.forEach(out::line);
        }

        private Object[] act(SpellAbility sa) {
            String kind = sa.isLandAbility() ? "land" : sa.isSpell() ? "cast" : sa instanceof AbilityStatic ? "special" : "use";
            return new Object[] { "act", Recorder.who(player), kind, sa.getHostCard().getId(), Recorder.text(sa), sa.isManaAbility() ? "mana" : "-",
                    sa.getParamOrDefault("Cost", ""), sa.getCardStateName(), Recorder.way(sa), sa.getMayPlay() == null ? "-" : sa.getMayPlay().getHostCard().getId(),
                    sa.getMayPlay() != null && (sa.getMayPlay().hasParam("MayPlayWithoutManaCost") || sa.getMayPlay().hasParam("MayPlayAltManaCost")) ? "other" : "-" };
        }

        @Override
        public List<SpellAbility> chooseSpellAbilityToPlay() {
            if (OFFERS) {
                offers();
            }
            List<SpellAbility> chosen = super.chooseSpellAbilityToPlay();
            if (chosen == null) {
                out.line("pass", Recorder.who(player));
            }
            return chosen;
        }

        @Override
        public boolean playChosenSpellAbility(SpellAbility sa) {
            // an effect can tell somebody to use abilities, as Drain Power does, and then nobody is asked again
            int begun = getGame().getStack().isResolving() ? out.lines.size() : out.asked;
            out.line(act(sa));
            if (!isRandom()) {
                return super.playChosenSpellAbility(sa);
            }
            // what could not be finished never happened, if Java managed to take everything back, and the player is
            // asked again in the same state
            List<String> before = out.snapshot();
            ZoneType from = sa.getHostCard().getZone() == null ? null : sa.getHostCard().getZone().getZoneType();
            boolean done = playLikeAPerson(sa);
            if (done && sa.isSpell() && from != null && from != ZoneType.Stack && getGame().getCardState(sa.getHostCard()).isInZone(from)) {
                // MagicStack.abortIllegalAddition does not say so
                done = false;
            }
            if (!done) {
                List<String> after = out.snapshot();
                boolean same = before.equals(after);
                out.forget(begun);
                if (!same) {
                    List<String> more = new ArrayList<>(after);
                    before.forEach(more::remove);
                    List<String> less = new ArrayList<>(before);
                    after.forEach(less::remove);
                    String what = "left something behind: there is " + more + ", and no longer " + less + ", after taking back " + sa;
                    throw new IllegalStateException(what.replaceAll("\\s+", " "));
                }
            } else if (sa.isSpell()) {
                out.correct(sa.getHostCard().getId());
            }
            return done;
        }

        /** Every attack that is allowed by itself, and every block. What all of them have to be together is left out. */
        private void fights(String kind, Iterable<Card> creatures, Function<Card, Stream<String>> options) {
            if (OFFERS) {
                out.line(kind, Recorder.who(player), StreamSupport.stream(creatures.spliterator(), false).flatMap(options).collect(Collectors.joining(",")));
            }
        }

        @Override
        public void declareAttackers(Player attacker, Combat combat) {
            fights("mayattack", CombatUtil.getPossibleAttackers(attacker), c -> combat.getDefenders().stream()
                    .filter(d -> CombatUtil.canAttack(c, d)).map(d -> c.getId() + ">" + Recorder.target(d)));
            tryAttacks(attacker, combat);
            super.declareAttackers(attacker, combat);
            // the second list has the bands of more than one
            out.line("attack", Recorder.who(player), attacks(combat),
                    combat.getAttackingBands().stream().filter(b -> b.getAttackers().size() > 1)
                    .map(b -> Recorder.ids(b.getAttackers()).replace(',', '+')).collect(Collectors.joining(",")));
        }

        private static String attacks(Combat combat) {
            return combat.getAttackers().stream().map(a -> a.getId() + ">" + Recorder.target(combat.getDefenderByAttacker(a)))
                    .collect(Collectors.joining(","));
        }

        private static String blocks(Combat combat) {
            return combat.getAttackers().stream()
                    .map(a -> a.getId() + "<" + combat.getBlockers(a).stream().map(b -> String.valueOf(b.getId())).collect(Collectors.joining("+")))
                    .collect(Collectors.joining(","));
        }

        /**
         * Some attacks, and whether a person could declare them ({@code InputAttack.onOk}). The first is none at all, the
         * second everything that can attack.
         */
        private void tryAttacks(Player attacker, Combat combat) {
            if (!OFFERS || !combat.getAttackers().isEmpty()) {
                return;
            }
            // not the one that decides, so that the game is the same without this
            Random other = new Random(getGame().getPhaseHandler().getTurn());
            for (int i = 0; i < TRIES; i++) {
                for (Card c : CombatUtil.getPossibleAttackers(attacker)) {
                    List<GameEntity> open = combat.getDefenders().stream().filter(d -> CombatUtil.canAttack(c, d)).toList();
                    if (!open.isEmpty() && (i == 1 || i > 1 && other.nextBoolean())) {
                        combat.addAttacker(c, open.get(other.nextInt(open.size())));
                    }
                }
                out.line("tryattack", Recorder.who(attacker), attacks(combat), CombatUtil.validateAttackers(combat) ? "yes" : "no");
                for (Card c : new CardCollection(combat.getAttackers())) {
                    combat.removeFromCombat(c);
                }
            }
        }

        /** The same for blocks ({@code InputBlock.onOk}), where each one is allowed by itself. */
        private void tryBlocks(Player defender, Combat combat) {
            if (!OFFERS || CardLists.filterControlledBy(combat.getAllBlockers(), defender).size() > 0) {
                return;
            }
            Random other = new Random(getGame().getPhaseHandler().getTurn());
            for (int i = 0; i < TRIES; i++) {
                for (Card b : defender.getCreaturesInPlay()) {
                    while (i == 1 || i > 1 && other.nextBoolean()) {
                        List<Card> open = combat.getAttackers().stream().filter(x -> defender.equals(combat.getDefenderPlayerByAttacker(x))
                                && !combat.getBlockers(x).contains(b) && CombatUtil.canBlock(b, combat)
                                && CombatUtil.canBeBlocked(x, combat, defender) && CombatUtil.canBlock(x, b)
                                && CombatUtil.canBlockMoreCreatures(b, combat.getAttackersBlockedBy(b))).toList();
                        if (open.isEmpty()) {
                            break;
                        }
                        combat.addBlocker(open.get(other.nextInt(open.size())), b);
                    }
                }
                String refused = CombatUtil.validateBlocks(combat, defender);
                out.line("tryblock", Recorder.who(defender), blocks(combat), refused == null ? "yes" : "no", refused == null ? "" : refused);
                for (Card b : CardLists.filterControlledBy(combat.getAllBlockers(), defender)) {
                    combat.undoBlockingAssignment(b);
                }
            }
        }

        @Override
        public void declareBlockers(Player defender, Combat combat) {
            fights("mayblock", defender.getCreaturesInPlay(), b -> combat.getAttackers().stream()
                    .filter(x -> defender.equals(combat.getDefenderPlayerByAttacker(x)) && CombatUtil.canBlock(b, combat)
                            && CombatUtil.canBeBlocked(x, combat, defender) && CombatUtil.canBlock(x, b)
                            && CombatUtil.canBlockMoreCreatures(b, combat.getAttackersBlockedBy(b)))
                    .map(x -> x.getId() + "<" + b.getId()));
            tryBlocks(defender, combat);
            super.declareBlockers(defender, combat);
            // Forge does not check what its AI declares, so whether a person could have
            out.line("block", Recorder.who(player), blocks(combat), CombatUtil.validateBlocks(combat, defender) == null ? "legal" : "illegal");
        }

        @Override
        public Map<Card, Integer> assignCombatDamage(Card attacker, CardCollectionView blockers, CardCollectionView remaining, int damage,
                GameEntity defender, boolean overrideOrder) {
            Map<Card, Integer> map = super.assignCombatDamage(attacker, blockers, remaining, damage, defender, overrideOrder);
            if (map != null) {
                Map<String, Integer> named = new LinkedHashMap<>();
                map.forEach((c, n) -> named.put(c == null ? "rest" : String.valueOf(c.getId()), n));
                out.line("damage", attacker.getId(), named.entrySet().stream().map(e -> e.getKey() + "=" + e.getValue()).collect(Collectors.joining(",")));
            }
            return map;
        }

        @Override
        public void orderAndPlaySimultaneousSa(List<SpellAbility> pending) {
            for (SpellAbility sa : pending) {
                out.named(sa.getHostCard());
                out.line("pending", Recorder.who(player), sa.getHostCard().getId(), Recorder.text(sa));
            }
            super.orderAndPlaySimultaneousSa(pending);
        }

        @Override
        public boolean confirmTrigger(WrappedAbility sa) {
            return yes("trigger " + sa.getHostCard().getId(), sa.getHostCard(), super.confirmTrigger(sa));
        }

        @Override
        public boolean confirmBidAction(SpellAbility sa, PlayerActionConfirmMode mode, String message, int bid, Player winner) {
            return yes("action " + sa.getHostCard().getId(), sa.getHostCard(), super.confirmBidAction(sa, mode, message, bid, winner));
        }

        @Override
        public boolean confirmStaticApplication(Card host, PlayerActionConfirmMode mode, String message, String logic) {
            return yes("static " + host.getId(), host, super.confirmStaticApplication(host, mode, message, logic));
        }

        @Override
        public boolean confirmReplacementEffect(ReplacementEffect re, SpellAbility sa, GameEntity affected, String question) {
            return yes("replacement " + re.getHostCard().getId(), re.getHostCard(), super.confirmReplacementEffect(re, sa, affected, question));
        }

        @Override
        public ReplacementEffect chooseSingleReplacementEffect(List<ReplacementEffect> possible) {
            // the AI takes things out of the list while it thinks
            int options = possible.size();
            boolean several = options > 1;
            ReplacementEffect chosen = super.chooseSingleReplacementEffect(possible);
            if (several) {
                out.line("replace", Recorder.who(player), chosen.getHostCard().getId(),
                        chosen.getParamOrDefault("Description", "").replace('\t', ' ').replace('\n', ' '));
                of(options, 1, 1);
            }
            return chosen;
        }

        @Override
        public boolean confirmAction(SpellAbility sa, PlayerActionConfirmMode mode, String message, List<String> options, Card card, Map<String, Object> params) {
            boolean answer = super.confirmAction(sa, mode, message, options, card, params);
            // only asked because nothing was picked, which is recorded already
            return message != null && message.startsWith("Cancel Search?") ? answer : yes("action " + sa.getHostCard().getId(), sa.getHostCard(), answer);
        }

        /**
         * What was picked out of some cards or players: {@code one} at a time, or {@code all} at once.
         * {@code refused} is nothing at all, although the effect did not allow that.
         */
        private void picks(SpellAbility sa, String how, Iterable<? extends GameObject> picked, int... of) {
            if (inside > 0) {
                return;
            }
            out.introduce(sa == null ? null : sa.getHostCard());
            // what the rules of the game ask has no card
            out.line("picks", Recorder.who(player), sa == null || sa.getHostCard() == null ? "-" : sa.getHostCard().getId(), how,
                    StreamSupport.stream(picked.spliterator(), false).map(Recorder::target).collect(Collectors.joining(",")));
            if (of.length > 0) {
                of(of[0], of[1], of[2]);
            }
        }

        @Override
        public List<SpellAbility> chooseSaToActivateFromOpeningHand(List<SpellAbility> usable) {
            out.begin();
            List<SpellAbility> used = super.chooseSaToActivateFromOpeningHand(usable);
            out.line("opening", Recorder.who(player), used.stream().map(sa -> String.valueOf(sa.getHostCard().getId())).collect(Collectors.joining(",")));
            return used;
        }

        @Override
        public Card chooseSingleCardForZoneChange(ZoneType destination, List<ZoneType> origin, SpellAbility sa, CardCollection fetchList,
                DelayedReveal delayedReveal, String selectPrompt, boolean isOptional, Player decider) {
            Card c = super.chooseSingleCardForZoneChange(destination, origin, sa, fetchList, delayedReveal, selectPrompt, isOptional, decider);
            if (destination == ZoneType.None) {
                // none of these cards is in the game yet
                out.line("draft", Recorder.who(player), fetchList.stream().map(Card::getName).collect(Collectors.joining("|")), c.getName());
                return c;
            }
            if (!fetchList.isEmpty()) {
                picks(sa, c == null && !isOptional ? "refused" : "one", c == null ? List.of() : List.of(c), fetchList.size(), isOptional ? 0 : 1, 1);
            }
            return c;
        }

        @Override
        public <T extends GameEntity> T chooseSingleEntityForEffect(FCollectionView<T> optionList, DelayedReveal delayedReveal, SpellAbility sa,
                String title, boolean isOptional, Player targetedPlayer, Map<String, Object> params) {
            T picked = chose(sa, "entity", new int[] { optionList.size(), isOptional ? 0 : 1, 1 }, () -> super.chooseSingleEntityForEffect(optionList, delayedReveal, sa, title, isOptional, targetedPlayer, params), Recorder::target);
            if (!optionList.isEmpty()) {
                picks(sa, picked == null && !isOptional ? "refused" : "one", picked == null ? List.of() : List.of(picked),
                        optionList.size(), isOptional ? 0 : 1, 1);
            }
            return picked;
        }

        @Override
        public CardCollectionView chooseCardsForEffect(CardCollectionView sourceList, SpellAbility sa, String title, int min, int max,
                boolean isOptional, Map<String, Object> params) {
            CardCollectionView picked = chose(sa, "entity", new int[] { sourceList.size(), isOptional ? 0 : min, max }, () -> super.chooseCardsForEffect(sourceList, sa, title, min, max, isOptional, params), RecordingController::targets);
            if (picked != null && !sourceList.isEmpty()) {
                picks(sa, "all", picked, sourceList.size(), isOptional ? 0 : min, max);
            }
            return picked;
        }

        @Override
        public CardCollection chooseCardsToDiscardFrom(Player p, SpellAbility sa, CardCollection validCards, int min, int max, DelayedReveal delayedReveal) {
            CardCollection picked = super.chooseCardsToDiscardFrom(p, sa, validCards, min, max, delayedReveal);
            if (picked != null) {
                picks(sa, "all", picked, validCards.size(), min, max);
            }
            return picked;
        }

        @Override
        public CardCollectionView chooseCardsToDiscardUnlessType(int num, CardCollectionView hand, String[] types, SpellAbility sa) {
            CardCollectionView picked = super.chooseCardsToDiscardUnlessType(num, hand, types, sa);
            if (picked != null) {
                picks(sa, "unless", picked, hand.size(), 0, num);
            }
            return picked;
        }

        @Override
        public List<Card> chooseCardsForZoneChange(ZoneType destination, List<ZoneType> origin, SpellAbility sa, CardCollection fetchList, int min,
                int max, DelayedReveal delayedReveal, String selectPrompt, Player decider) {
            List<Card> picked = super.chooseCardsForZoneChange(destination, origin, sa, fetchList, min, max, delayedReveal, selectPrompt, decider);
            if (picked != null && !fetchList.isEmpty()) {
                picks(sa, "all", picked, fetchList.size(), min, max);
            }
            return picked;
        }

        /** The new targets of a spell, or {@code -} if they stay as they are. */
        @Override
        public forge.game.spellability.TargetChoices chooseNewTargetsFor(SpellAbility sa, java.util.function.Predicate<GameObject> filter, boolean optional) {
            forge.game.spellability.TargetChoices picked = super.chooseNewTargetsFor(sa, filter, optional);
            out.line("retarget", Recorder.who(player), sa.getHostCard().getId(), picked == null ? "-"
                    : picked.stream().map(Recorder::target).collect(Collectors.joining(",")));
            return picked;
        }

        @Override
        public CardCollectionView choosePermanentsToSacrifice(SpellAbility sa, int min, int max, CardCollectionView validTargets, String message) {
            CardCollectionView picked = super.choosePermanentsToSacrifice(sa, min, max, validTargets, message);
            if (picked != null && !validTargets.isEmpty()) {
                out.line("sacrifice", Recorder.who(player), sa.getHostCard().getId(), Recorder.ids(picked));
                of(validTargets.size(), min, max);
            }
            return picked;
        }

        /** A triggered ability with a cost does nothing unless it can be paid, and then it is. */
        @Override
        public void playSpellAbilityNoStack(SpellAbility sa, boolean canSetupTargets) {
            if (sa.isTrigger() && sa.hasParam("Cost") && !sa.getParam("Cost").equals("0")) {
                out.line("cost", Recorder.who(player), sa.getHostCard().getId(), forge.ai.ComputerUtilCost.canPayCost(sa, player, true) ? "yes" : "no");
            }
            super.playSpellAbilityNoStack(sa, canSetupTargets);
        }

        @Override
        public List<Card> chooseCardsForSplice(SpellAbility sa, List<Card> cards) {
            List<Card> picked = super.chooseCardsForSplice(sa, cards);
            out.line("splice", Recorder.who(player), sa.getHostCard().getId(), Recorder.ids(picked));
            of(cards.size(), 0, cards.size());
            return picked;
        }

        @Override
        public boolean payCombatCost(Card c, Cost cost, SpellAbility sa, String prompt) {
            boolean paid = super.payCombatCost(c, cost, sa, prompt);
            out.line("attackcost", Recorder.who(player), c.getId(), paid ? "yes" : "no", Recorder.ids(sa.getPaidList("EnlistedCards")));
            return paid;
        }

        @Override
        public CardCollectionView chooseCardsToRevealFromHand(int min, int max, CardCollectionView valid) {
            CardCollectionView picked = super.chooseCardsToRevealFromHand(min, max, valid);
            if (picked != null) {
                picks(null, "all", picked, valid.size(), min, max);
            }
            return picked;
        }

        @Override
        public CardCollection chooseCardsForEffectMultiple(Map<String, CardCollection> validMap, SpellAbility sa, String title, boolean isOptional) {
            CardCollection picked = super.chooseCardsForEffectMultiple(validMap, sa, title, isOptional);
            // one for each kind that still had any, in this order
            Map<String, Card> kinds = new LinkedHashMap<>();
            int i = 0;
            for (Map.Entry<String, CardCollection> e : validMap.entrySet()) {
                if (!e.getValue().isEmpty() && i < picked.size()) {
                    kinds.put(e.getKey(), picked.get(i++));
                }
            }
            for (String kind : sa.getParam("ChangeValid").split(",")) {
                if (kinds.containsKey(kind)) {
                    picks(sa, "one", List.of(kinds.get(kind)));
                }
            }
            return picked;
        }

        @Override
        public String chooseCardName(SpellAbility sa, List<ICardFace> faces, String message) {
            String name = chose(sa, "name", new int[] { faces.size(), 1, 1 }, () -> super.chooseCardName(sa, faces, message), n -> n);
            out.line("cardname", Recorder.who(player), name);
            return name;
        }

        @Override
        public CardCollectionView orderMoveToZoneList(CardCollectionView cards, ZoneType destinationZone, SpellAbility source) {
            CardCollectionView order = super.orderMoveToZoneList(cards, destinationZone, source);
            out.line("order", Recorder.who(player), destinationZone, Recorder.ids(order));
            of(cards.size(), cards.size(), cards.size());
            return order;
        }

        @Override
        public void reveal(CardCollectionView cards, ZoneType zone, Player owner, String messagePrefix, boolean addSuffix) {
            out.line("reveal", Recorder.who(player), Recorder.ids(cards));
            super.reveal(cards, zone, owner, messagePrefix, addSuffix);
        }

        @Override
        public int chooseNumber(SpellAbility sa, String title, int min, int max) {
            int n = chose(sa, "number", new int[] { max - min + 1, 1, 1 }, () -> super.chooseNumber(sa, title, min, max), i -> i);
            out.line("number", Recorder.who(player), sa.getHostCard().getId(), n);
            of(max - min + 1, 1, 1);
            return n;
        }

        @Override
        public ImmutablePair<CardCollection, CardCollection> arrangeForSurveil(CardCollection topN) {
            ImmutablePair<CardCollection, CardCollection> r = super.arrangeForSurveil(topN);
            out.line("scry", Recorder.who(player), r.left == null ? "" : Recorder.ids(r.left), r.right == null ? "" : Recorder.ids(r.right));
            return r;
        }

        @Override
        public boolean payCostToPreventEffect(Cost cost, SpellAbility sa, boolean alreadyPaid, FCollectionView<Player> allPayers) {
            // nobody is asked about one that has to be paid
            return yes((cost.isMandatory() ? "must " : "unless ") + sa.getHostCard().getId(), sa.getHostCard(), super.payCostToPreventEffect(cost, sa, alreadyPaid, allPayers));
        }

        @Override
        public List<Card> exertAttackers(List<Card> attackers) {
            List<Card> exerted = super.exertAttackers(attackers);
            out.line("exert", Recorder.who(player), Recorder.ids(exerted));
            return exerted;
        }

        /** How deep in payments for mana abilities this is. Mana is also paid to find out whether that is possible. */
        private int paying;

        @Override
        public boolean payManaCost(ManaCost toPay, CostPartMana part, SpellAbility sa, String prompt, ManaConversionMatrix matrix, boolean effect) {
            out.line("paying", Recorder.who(player), sa.getHostCard().getId(), toPay);
            paying++;
            boolean paid = super.payManaCost(toPay, part, sa, prompt, matrix, effect);
            paying--;
            out.line("paid", Recorder.who(player), sa.getHostCard().getId(), paid ? "yes" : "no", Recorder.mana(sa.getPayingMana()));
            return paid;
        }

        @Override
        public Map<Card, ManaCostShard> chooseCardsForConvokeOrImprovise(SpellAbility sa, ManaCost cost, CardCollectionView untapped,
                boolean artifacts, boolean creatures, Integer most) {
            Map<Card, ManaCostShard> chosen = super.chooseCardsForConvokeOrImprovise(sa, cost, untapped, artifacts, creatures, most);
            if (paying > 0) {
                out.line("help", Recorder.who(player), chosen.entrySet().stream().map(e -> e.getKey().getId() + "=" + e.getValue()).collect(Collectors.joining(",")));
            }
            return chosen;
        }

        @Override
        public CardCollectionView chooseCardsToDelve(int generic, CardCollection grave) {
            CardCollectionView chosen = super.chooseCardsToDelve(generic, grave);
            if (paying > 0) {
                out.line("help", Recorder.who(player), StreamSupport.stream(chosen.spliterator(), false).map(c -> c.getId() + "=1").collect(Collectors.joining(",")));
            }
            return chosen;
        }

        @Override
        public ImmutablePair<CardCollection, CardCollection> arrangeForScry(CardCollection topN) {
            ImmutablePair<CardCollection, CardCollection> r = super.arrangeForScry(topN);
            out.line("scry", Recorder.who(player), r.left == null ? "" : Recorder.ids(r.left), r.right == null ? "" : Recorder.ids(r.right));
            return r;
        }

        @Override
        public List<AbilitySub> chooseModeForAbility(SpellAbility sa, List<AbilitySub> possible, int min, int num, boolean allowRepeat) {
            int options = possible.size();
            List<AbilitySub> chosen = super.chooseModeForAbility(sa, possible, min, num, allowRepeat);
            if (chosen != null) {
                // a mode without a description goes by the name that its ability has in the script
                List<AbilitySub> all = sa.getAdditionalAbilityList("Choices");
                String[] names = sa.getParamOrDefault("Choices", "").split(",");
                out.line("modes", sa.getHostCard().getId(), chosen.stream().map(s -> {
                    int i = all == null ? -1 : all.indexOf(s);
                    String name = i >= 0 && i < names.length ? names[i].trim() : "";
                    return s.getParamOrDefault("SpellDescription", name).replace('\t', ' ');
                }).collect(Collectors.joining("\t")));
                of(options, min, num);
            }
            return chosen;
        }

        @Override
        public String chooseKeywordForPump(List<String> options, SpellAbility sa, String prompt, Card card) {
            String chosen = super.chooseKeywordForPump(options, sa, prompt, card);
            out.line("keyword", Recorder.who(player), chosen);
            of(options.size(), 1, 1);
            return chosen;
        }

        @Override
        public String chooseProtectionType(SpellAbility sa, List<String> choices) {
            String chosen = super.chooseProtectionType(sa, choices);
            out.line("protection", Recorder.who(player), chosen);
            of(choices.size(), 1, 1);
            return chosen;
        }

        @Override
        public byte chooseColor(String message, SpellAbility sa, forge.card.ColorSet colors) {
            byte c = super.chooseColor(message, sa, colors);
            out.line("color", Recorder.who(player), c);
            of(colors.countColors(), 1, 1);
            return c;
        }
    }
}
