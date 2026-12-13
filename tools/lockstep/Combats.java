import java.io.PrintStream;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.EnumSet;
import java.util.List;
import java.util.Objects;
import java.util.Random;
import java.util.Set;
import java.util.stream.Collectors;

import forge.GuiDesktop;
import forge.StaticData;
import forge.ai.LobbyPlayerAi;
import forge.ai.PlayerControllerAi;
import forge.deck.Deck;
import forge.game.Game;
import forge.game.GameEntity;
import forge.game.GameRules;
import forge.game.GameType;
import forge.game.Match;
import forge.game.card.Card;
import forge.game.card.CardLists;
import forge.game.combat.Combat;
import forge.game.combat.CombatUtil;
import forge.game.keyword.Keyword;
import forge.game.keyword.KeywordInterface;
import forge.game.phase.PhaseHandler;
import forge.game.phase.PhaseType;
import forge.game.player.Player;
import forge.game.player.RegisteredPlayer;
import forge.game.staticability.StaticAbility;
import forge.game.staticability.StaticAbilityMode;
import forge.game.zone.ZoneType;
import forge.gui.GuiBase;
import forge.item.PaperCard;
import forge.localinstance.properties.ForgePreferences.FPref;
import forge.model.FModel;

/**
 * Asks Forge which attacks and blocks a person could declare, on small random boards full of cards that force, forbid,
 * limit or tax them. No game is played.
 *
 * <p>Usage: Combats NAMES POSITIONS SEED OUT. NAMES is a list of playable cards, from {@code forge playable --names}.
 * tools/combats.sh runs it. The reader is crates/forge-cli/src/combats.rs.
 */
public final class Combats {
    /** How many declarations to try in a position, each for attacks and blocks. All of them, if there are fewer. */
    private static final int TRIES = 64;
    private static final Set<StaticAbilityMode> MODES = EnumSet.of(StaticAbilityMode.CantAttackUnless, StaticAbilityMode.CantBlockUnless,
            StaticAbilityMode.CantAttack, StaticAbilityMode.CanAttackDefender, StaticAbilityMode.CantBlock, StaticAbilityMode.CantBlockBy,
            StaticAbilityMode.CanAttackIfHaste, StaticAbilityMode.CanBlockIfReach, StaticAbilityMode.CanBlockIfShadow,
            StaticAbilityMode.MinMaxBlocker, StaticAbilityMode.BlockTapped, StaticAbilityMode.AttackVigilance, StaticAbilityMode.MustAttack,
            StaticAbilityMode.PlayerMustAttack, StaticAbilityMode.MustBlock, StaticAbilityMode.BlockRestrict, StaticAbilityMode.AttackRestrict);
    private static final List<String> PLAIN = List.of("Grizzly Bears", "Hill Giant", "Craw Wurm", "Storm Crow", "Serra Angel",
            "Elite Vanguard", "Walking Corpse", "Llanowar Elves", "Ornithopter", "Giant Spider");

    private final Random random;
    private final PrintStream out;
    private Game game;
    private List<Player> players;
    private final List<Card> cards = new ArrayList<>();

    private Combats(long seed, PrintStream out) {
        this.random = new Random(seed);
        this.out = out;
    }

    public static void main(String[] args) throws Exception {
        GuiBase.setInterface(new GuiDesktop());
        FModel.initialize(null, preferences -> {
            preferences.setPref(FPref.LOAD_CARD_SCRIPTS_LAZILY, false);
            preferences.setPref(FPref.UI_LANGUAGE, "en-US");
            return null;
        });
        try (PrintStream out = new PrintStream(Files.newOutputStream(Path.of(args[3])), false, "UTF-8")) {
            Combats all = new Combats(Long.parseLong(args[2]), out);
            all.run(Files.readAllLines(Path.of(args[0])), Integer.parseInt(args[1]));
        }
        System.exit(0);
    }

    private void run(List<String> names, int positions) {
        setUp(2);
        List<PaperCard> creatures = new ArrayList<>();
        List<PaperCard> worn = new ArrayList<>();
        List<PaperCard> others = new ArrayList<>();
        for (String name : names) {
            PaperCard paper = StaticData.instance().getCommonCards().getCard(name);
            if (paper == null) {
                continue;
            }
            Card c = Card.fromPaperCard(paper, players.get(0));
            if (!c.isPermanent() || c.isLand() || c.isPlaneswalker() || c.isBattle() || !aboutCombat(c)) {
                continue;
            }
            (c.isCreature() ? creatures : c.isAura() || c.isEquipment() ? worn : others).add(paper);
        }
        out.println("cards\t" + creatures.size() + "\t" + worn.size() + "\t" + others.size());
        for (int n = 0; n < positions; n++) {
            setUp(random.nextInt(3) == 0 ? 3 : 2);
            out.println("position\t" + n + "\t" + players.size());
            try {
                position(creatures, worn, others);
            } catch (RuntimeException e) {
                out.println("broken\t" + e.toString().replace('\n', ' '));
            }
        }
    }

    private static boolean aboutCombat(Card c) {
        for (StaticAbility s : c.getStaticAbilities()) {
            // flying and its like are on every other creature
            if (s.getKeyword() != null && !s.isKeyword(Keyword.MENACE)) {
                continue;
            }
            if (MODES.stream().anyMatch(s::checkMode) || s.hasParam("Goad") || s.hasParam("CanBlockAny") || s.hasParam("CanBlockAmount")
                    || s.getMapParams().values().stream().anyMatch(Combats::aboutCombat)) {
                return true;
            }
        }
        return c.getKeywords().stream().map(KeywordInterface::getOriginal).anyMatch(Combats::aboutCombat);
    }

    private static boolean aboutCombat(String text) {
        return text.matches("(?s)(Menace|.*MustBeBlocked).*") || text.matches("(?s).*(can't attack|can't block|must be blocked|able to block|can block|can attack|attacks? each|blocks? each).*");
    }

    private void setUp(int n) {
        GameRules rules = new GameRules(GameType.Constructed);
        rules.setAppliedVariants(EnumSet.of(GameType.Constructed));
        List<RegisteredPlayer> all = new ArrayList<>();
        for (int i = 0; i < n; i++) {
            all.add(new RegisteredPlayer(new Deck()).setPlayer(new Declaring("p" + i)));
        }
        game = new Match(rules, all, "Combats").createGame();
        game.setNoGUIUser();
        players = new ArrayList<>(game.getPlayers());
        cards.clear();
    }

    private Card put(Player p, PaperCard paper) {
        Card c = Card.fromPaperCard(paper, p);
        c.setGameTimestamp(game.getNextTimestamp());
        p.getZone(ZoneType.Battlefield).add(c);
        c.setSickness(false);
        cards.add(c);
        return c;
    }

    private <T> T any(List<T> list) {
        return list.get(random.nextInt(list.size()));
    }

    private void position(List<PaperCard> creatures, List<PaperCard> worn, List<PaperCard> others) {
        for (Player p : players) {
            int n = p == players.get(0) ? 1 + random.nextInt(4) : random.nextInt(5);
            for (int i = 0; i < n; i++) {
                Card c = put(p, random.nextBoolean() ? any(creatures) : StaticData.instance().getCommonCards().getCard(any(PLAIN)));
                c.setTapped(random.nextInt(10) == 0);
                c.setSickness(random.nextInt(10) == 0);
            }
        }
        for (int i = random.nextInt(3); i > 0; i--) {
            put(any(players), any(others));
        }
        if (random.nextInt(4) == 0) {
            put(any(players.subList(1, players.size())), StaticData.instance().getCommonCards().getCard("Jace Beleren"));
        }
        game.getPhaseHandler().devModeSet(PhaseType.COMBAT_DECLARE_ATTACKERS, players.get(0), false, 5);
        game.getAction().checkStaticAbilities();
        for (int i = random.nextInt(3); i > 0; i--) {
            Card host = any(cards.stream().filter(c -> !c.isAura() && !c.isEquipment()).toList());
            Card item = put(any(players), any(worn));
            if (host.isCreature() && host.canBeAttached(item, null)) {
                item.attachToEntity(host, null, true);
            } else {
                item.getController().getZone(ZoneType.Battlefield).remove(item);
                cards.remove(item);
            }
        }
        game.getAction().checkStaticAbilities();
        for (Card c : cards) {
            Card on = c.getAttachedTo();
            out.println(String.join("\t", "card", "" + c.getId(), c.getName(), who(c.getOwner()), c.isTapped() ? "tapped" : "untapped",
                    c.isSick() ? "sick" : "ready", on == null ? "-" : "" + on.getId(),
                    c.isCreature() ? c.getNetPower() + "/" + c.getNetToughness() : "-"));
        }
        attacks();
    }

    private String who(GameEntity e) {
        return e instanceof Player p ? "p" + players.indexOf(p) : "" + e.getId();
    }

    private void attacks() {
        Player attacking = players.get(0);
        Combat combat = new Combat(attacking);
        game.getPhaseHandler().setCombat(combat);
        combat.initConstraints();
        List<Card> able = CombatUtil.getPossibleAttackers(attacking).stream().toList();
        List<List<GameEntity>> open = able.stream()
                .map(c -> combat.getDefenders().stream().filter(d -> CombatUtil.canAttack(c, d)).map(d -> (GameEntity) d).toList()).toList();
        StringBuilder may = new StringBuilder();
        long all = 1;
        for (int i = 0; i < able.size(); i++) {
            for (GameEntity d : open.get(i)) {
                may.append(may.isEmpty() ? "" : ",").append(able.get(i).getId()).append('>').append(who(d));
            }
            all *= 1 + open.get(i).size();
        }
        out.println("mayattack\t" + may);
        String last = null;
        for (int n = 0; n < Math.min(all, TRIES); n++) {
            long code = all <= TRIES ? n : n == 0 ? 0 : (long) (random.nextDouble() * all);
            for (int i = 0; i < able.size(); i++) {
                int choice = (int) (code % (1 + open.get(i).size()));
                code /= 1 + open.get(i).size();
                if (choice > 0) {
                    combat.addAttacker(able.get(i), open.get(i).get(choice - 1));
                }
            }
            boolean allowed = CombatUtil.validateAttackers(combat);
            String attack = attack(combat);
            out.println("attack\t" + attack + "\t" + (allowed ? "yes" : "no"));
            if (allowed && !attack.isEmpty() && (last == null || random.nextBoolean())) {
                last = attack;
            }
            for (Card c : new ArrayList<>(combat.getAttackers())) {
                combat.removeFromCombat(c);
            }
        }
        if (last != null) {
            blocks(combat, last);
        }
    }

    private String attack(Combat combat) {
        return combat.getAttackers().stream().map(c -> c.getId() + ">" + who(combat.getDefenderByAttacker(c))).collect(Collectors.joining(","));
    }

    private Card card(String id) {
        return cards.stream().filter(c -> id.equals("" + c.getId())).findFirst().orElseThrow();
    }

    private void blocks(Combat combat, String attack) {
        for (String a : attack.split(",")) {
            String[] part = a.split(">");
            Card attacker = card(part[0]);
            combat.addAttacker(attacker, part[1].startsWith("p") ? players.get(Integer.parseInt(part[1].substring(1))) : card(part[1]));
            if (!attacker.attackVigilance()) {
                attacker.setTapped(true);
            }
        }
        game.getAction().checkStaticAbilities();
        // nobody else is asked
        Player defending = any(players.stream().filter(combat::isPlayerAttacked).toList());
        out.println("fight\t" + attack + "\t" + combat.getAttackers().stream().filter(Card::isTapped).map(c -> "" + c.getId())
                .collect(Collectors.joining(",")) + "\t" + who(defending));
        List<Card> own = new ArrayList<>(defending.getCreaturesInPlay());
        if (own.isEmpty()) {
            return;
        }
        for (int i = random.nextInt(4) - 1; i > 0; i--) {
            Card blocker = any(own);
            Card attacker = any(new ArrayList<>(combat.getAttackers()));
            blocker.addMustBlockCard(game.getNextTimestamp(), attacker);
        }
        // in the order in which Forge goes through them: that of a HashMap with timestamps, which means nothing
        for (Card blocker : own) {
            blocker.getMustBlockCards().forEach(attacker -> out.println("must\t" + blocker.getId() + "\t" + attacker.getId()));
        }
        List<Card[]> open = new ArrayList<>();
        for (Card b : own) {
            for (Card a : combat.getAttackers()) {
                if (CombatUtil.canBlock(b, combat)
                        && CombatUtil.canBeBlocked(a, combat, defending) && CombatUtil.canBlock(a, b)) {
                    open.add(new Card[] {a, b});
                }
            }
        }
        out.println("mayblock\t" + open.stream().map(o -> o[0].getId() + "<" + o[1].getId()).collect(Collectors.joining(",")));
        long all = 1L << Math.min(open.size(), 40);
        for (int n = 0; n < Math.min(all, TRIES); n++) {
            long code = all <= TRIES ? n : n == 0 ? 0 : (long) (random.nextDouble() * all);
            for (int i = 0; i < open.size(); i++) {
                Card a = open.get(i)[0];
                Card b = open.get(i)[1];
                if ((code >> i & 1) == 1 && CombatUtil.canBlock(b, combat) && CombatUtil.canBlockMoreCreatures(b, combat.getAttackersBlockedBy(b))) {
                    combat.addBlocker(a, b);
                }
            }
            String no = CombatUtil.validateBlocks(combat, defending);
            out.println("block\t" + combat.getAttackers().stream()
                    .flatMap(a -> combat.getBlockers(a).stream().map(b -> a.getId() + "<" + b.getId())).collect(Collectors.joining(","))
                    + "\t" + (no == null ? "yes" : "no") + "\t" + Objects.requireNonNullElse(no, ""));
            for (Card b : CardLists.filterControlledBy(combat.getAllBlockers(), defending)) {
                combat.undoBlockingAssignment(b);
            }
        }
        byAi(combat);
    }

    /** What Forge's AI declares for everybody who is attacked, and what Forge leaves of that. */
    private void byAi(Combat combat) {
        try {
            Method step = PhaseHandler.class.getDeclaredMethod("declareBlockersTurnBasedAction");
            step.setAccessible(true);
            step.invoke(game.getPhaseHandler());
        } catch (ReflectiveOperationException e) {
            Throwable why = e.getCause() == null ? e : e.getCause();
            out.println("broken\t" + why.toString().replace('\n', ' '));
            return;
        }
        for (Player p : players) {
            out.println("ends\t" + who(p) + "\t" + pairs(combat, p));
        }
    }

    /** Forge's AI, which also says what it blocks. */
    private final class Declaring extends LobbyPlayerAi {
        private Declaring(String name) {
            super(name, null);
        }

        @Override
        public Player createIngamePlayer(Game in, int id) {
            Player p = new Player(getName(), in, id);
            p.setFirstController(new PlayerControllerAi(in, p, this) {
                @Override
                public void declareBlockers(Player defender, Combat now) {
                    super.declareBlockers(defender, now);
                    out.println("aiblock\t" + who(defender) + "\t" + pairs(now, defender) + "\t"
                            + (CombatUtil.validateBlocks(now, defender) == null ? "legal" : "illegal"));
                }
            });
            return p;
        }
    }

    private static String pairs(Combat combat, Player blocking) {
        return combat.getAttackers().stream().flatMap(a -> combat.getBlockers(a).stream().filter(b -> blocking.equals(b.getController()))
                .map(b -> a.getId() + "<" + b.getId())).collect(Collectors.joining(","));
    }
}
