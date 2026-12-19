import java.io.PrintStream;
import java.util.ArrayList;
import java.util.List;
import java.util.Random;

import forge.StaticData;
import forge.card.CardEdition;
import forge.gamemodes.limited.BoosterDraft;
import forge.gamemodes.limited.LimitedPlayer;
import forge.gamemodes.limited.LimitedPlayerAI;
import forge.gamemodes.limited.SealedDeckBuilder;
import forge.deck.Deck;
import forge.deck.DeckSection;
import forge.gui.GuiBase;
import forge.GuiDesktop;
import forge.item.PaperCard;
import forge.item.SealedTemplate;
import forge.item.generation.UnOpenedProduct;
import forge.localinstance.properties.ForgePreferences.FPref;
import forge.model.CardBlock;
import forge.model.FModel;
import forge.util.MyRandom;
import forge.gamemodes.limited.IBoosterDraft;
import forge.gamemodes.limited.LimitedPoolType;

/**
 * Prints what Forge's own classes make of boosters, drafts and sealed pools, for the Rust port to be compared with.
 *
 * <p>Usage: Limited packs SET N SEED | draft SET SEED | sealed SET SEED. Run with user.home set to a scratch folder.
 * Cards are written as {@code Name|SET|number|foil}; the output is what `forge limited` prints in the same form.
 */
public final class Limited {
    public static void main(String[] args) throws Exception {
        GuiBase.setInterface(new GuiDesktop());
        FModel.initialize(null, preferences -> {
            preferences.setPref(FPref.LOAD_CARD_SCRIPTS_LAZILY, false);
            preferences.setPref(FPref.UI_LANGUAGE, "en-US");
            // the computer players of RustyForge do not play Flat Monte Carlo, so the cards that only it plays stay out
            preferences.setPref(FPref.MATCH_AI_FLAT_MONTE_CARLO, false);
            return null;
        });
        System.setOut(new java.io.PrintStream(new java.io.FileOutputStream(java.io.FileDescriptor.out), true, "UTF-8") {
            @Override public void println(String x) { if (!x.startsWith("[") || x.startsWith("[S]")) super.println(x); }
        });
        String mode = args[0];
        for (String set : args[1].split(",")) {
            try {
                switch (mode) {
                    case "packs" -> packs(set, Integer.parseInt(args[2]), Long.parseLong(args[3]));
                    case "draft" -> draft(set, Long.parseLong(args[2]));
                    case "sealed" -> sealed(set, Long.parseLong(args[2]));
                    case "pool" -> pool(set);
                    case "sheet" -> sheet(set, true);
                    case "make" -> sheet(set, false);
                    default -> throw new IllegalArgumentException(mode);
                }
            } catch (Exception e) {
                System.out.println("[S] error " + set + ": " + e);
            }
        }
    }

    static String card(PaperCard c) {
        return c.getName() + "|" + c.getEdition() + "|" + c.getCollectorNumber() + "|" + (c.isFoil() ? "foil" : "");
    }

    static void packs(String set, int n, long seed) {
        MyRandom.setRandom(new Random(seed));
        SealedTemplate tpl = FModel.getMagicDb().getBoosters().get(set);
        UnOpenedProduct product = new UnOpenedProduct(tpl);
        for (int i = 0; i < n; i++) {
            List<PaperCard> pack = product.get();
            StringBuilder sb = new StringBuilder("[S] pack " + set + " " + seed + " " + i + ":");
            for (PaperCard c : pack) sb.append(' ').append(card(c).replace(' ', '_')).append(';');
            System.out.println(sb);
        }
    }

    /** The cards of a print sheet in the order Forge goes through them, with the hash code that orders them. */
    static void sheet(String key, boolean ready) {
        forge.card.PrintSheet ps = ready
                ? forge.item.generation.BoosterGenerator.tryGetStaticSheet(key)
                : forge.item.generation.BoosterGenerator.makeSheet(key, StaticData.instance().getCommonCards().getAllCards());
        StringBuilder sb = new StringBuilder("[S] sheet " + key.replace(' ', '_') + ":");
        for (PaperCard c : ps.toFlatList()) sb.append(' ').append(card(c).replace(' ', '_')).append(c.hashCode()).append(';');
        System.out.println(sb);
    }

    /** What a section of an edition file makes as a card pool, to see in which order the cards are. */
    static void pool(String arg) throws Exception {
        int cut = arg.lastIndexOf('/');
        String[] a = { arg.substring(0, cut), arg.substring(cut + 1) };
        java.util.List<String> lines = new ArrayList<>();
        boolean in = false;
        for (String l : java.nio.file.Files.readAllLines(java.nio.file.Path.of(a[0]))) {
            l = l.trim();
            if (l.startsWith("[")) in = l.equals("[" + a[1] + "]");
            else if (in && !l.isEmpty() && !l.startsWith("#")) lines.add(l);
        }
        forge.deck.CardPool pool = forge.deck.CardPool.fromCardList(lines);
        StringBuilder sb = new StringBuilder("[S] pool " + arg.replace(' ', '_') + ":");
        for (java.util.Map.Entry<PaperCard, Integer> e : pool) sb.append(' ').append(card(e.getKey()).replace(' ', '_')).append(e.getKey().hashCode()).append('x').append(e.getValue()).append(';');
        System.out.println(sb);
    }

    /** A computer drafter that writes down what it picks, in order. */
    static final class Tracing extends LimitedPlayerAI {
        final List<String> picks = new ArrayList<>();
        Tracing(int seat, BoosterDraft draft) { super(seat, draft); }
        @Override public PaperCard chooseCard() {
            if (System.getProperty("scores") != null && packQueue.peek() != null && order == 0 && picks.size() == Integer.getInteger("scores")) {
                try {
                    java.lang.reflect.Field dc = LimitedPlayerAI.class.getDeclaredField("deckCols");
                    dc.setAccessible(true);
                    forge.gamemodes.limited.DeckColors cols = (forge.gamemodes.limited.DeckColors) dc.get(this);
                    java.lang.reflect.Method m = forge.gamemodes.limited.CardRanker.class.getDeclaredMethod("getScoresForPack", Iterable.class, List.class, forge.card.ColorSet.class, boolean.class);
                    m.setAccessible(true);
                    @SuppressWarnings("unchecked") List<org.apache.commons.lang3.tuple.Pair<Double, PaperCard>> sc = (List<org.apache.commons.lang3.tuple.Pair<Double, PaperCard>>) m.invoke(null, packQueue.peek(), getDeck().getOrCreate(DeckSection.Sideboard).toFlatList(), cols.getChosenColors(), cols.canChoseMoreColors());
                    for (org.apache.commons.lang3.tuple.Pair<Double, PaperCard> p : sc) System.err.println("score " + p.getRight().getName() + " " + p.getLeft());
                    System.err.println("colors " + letters(cols.getChosenColors()) + " " + cols.canChoseMoreColors());
                } catch (Exception e) { e.printStackTrace(); }
            }
            return super.chooseCard();
        }
        @Override public Boolean draftCard(PaperCard card, DeckSection section) {
            if (card != null) picks.add(card(card).replace(' ', '_'));
            return super.draftCard(card, section);
        }
    }

    static String letters(forge.card.ColorSet c) {
        StringBuilder sb = new StringBuilder();
        String[] l = { "W", "U", "B", "R", "G" };
        for (int i = 0; i < 5; i++) if ((c.getColor() & (1 << i)) != 0) sb.append(l[i]);
        return sb.toString();
    }

    /** One line with the cards of a pool, each with how many, sorted, so that the order of the pool does not matter. */
    static String sorted(Iterable<PaperCard> cards) {
        java.util.TreeMap<String, Integer> counts = new java.util.TreeMap<>();
        for (PaperCard c : cards) counts.merge(card(c).replace(' ', '_'), 1, Integer::sum);
        StringBuilder sb = new StringBuilder();
        counts.forEach((k, v) -> sb.append(' ').append(k).append('x').append(v).append(';'));
        return sb.toString();
    }

    static void deck(String tag, String set, long seed, int seat, Deck deck, String colors) {
        System.out.println("[S] seat " + tag + " " + set + " " + seed + " " + seat + " colors=" + colors);
        System.out.println("[S] main " + tag + " " + set + " " + seed + " " + seat + ":" + sorted(deck.getMain().toFlatList()));
        System.out.println("[S] side " + tag + " " + set + " " + seed + " " + seat + ":"
                + sorted(deck.has(DeckSection.Sideboard) ? deck.get(DeckSection.Sideboard).toFlatList() : new ArrayList<PaperCard>()));
    }

    /**
     * Forge's deck hints look at the tokens that cards make, and the first time it asks for a token it draws a random
     * number to pick its art (`TokenDb.getToken`), which shifts every number after it. Which tokens that is depends on
     * what was asked before in the same run, so the first run of a draft or a sealed pool is only for warming that up.
     */
    static void draft(String set, long seed) throws Exception {
        settled(() -> drafted(set, seed));
    }

    static void sealed(String set, long seed) throws Exception {
        settled(() -> sealedPools(set, seed));
    }

    interface Run { void run() throws Exception; }

    /** Runs until two runs in a row print the same, that is, until no token is asked for the first time any more. */
    static void settled(Run run) throws Exception {
        PrintStream out = System.out;
        String last = null;
        for (int i = 0; i < 10; i++) {
            java.io.ByteArrayOutputStream bytes = new java.io.ByteArrayOutputStream();
            System.setOut(new PrintStream(bytes, true, "UTF-8"));
            try { run.run(); } finally { System.setOut(out); }
            String now = bytes.toString("UTF-8");
            if (now.equals(last)) break;
            last = now;
        }
        out.print(last);
    }

    /** A draft of eight computers: seat 0 is one too, which `setHumanSeats` makes it. */
    static void drafted(String set, long seed) throws Exception {
        MyRandom.setRandom(new Random(seed));
        CardEdition edition = FModel.getMagicDb().getEditions().get(set);
        CardBlock block = null;
        for (CardBlock b : FModel.getBlocks()) if (b.getSets().size() == 1 && b.getSets().get(0).getCode().equals(set)) { block = b; break; }
        CardBlock landBlock = block;
        if (landBlock == null) for (CardBlock b : FModel.getBlocks()) if (b.getSets().contains(edition) && b.getMetaSetNames().iterator().hasNext() == false) { landBlock = b; break; }
        int packs = block == null ? 3 : block.getCntBoostersDraft();
        java.lang.reflect.Constructor<BoosterDraft> ctor = BoosterDraft.class.getDeclaredConstructor(LimitedPoolType.class, int.class);
        ctor.setAccessible(true);
        BoosterDraft draft = ctor.newInstance(LimitedPoolType.Block, 8);
        draft.setHumanSeats(java.util.Set.of());
        java.lang.reflect.Field seats = BoosterDraft.class.getDeclaredField("players");
        seats.setAccessible(true);
        @SuppressWarnings("unchecked") List<forge.gamemodes.limited.LimitedPlayer> table = (List<forge.gamemodes.limited.LimitedPlayer>) seats.get(draft);
        for (int i = 0; i < table.size(); i++) table.set(i, new Tracing(i, draft));
        java.lang.reflect.Field me0 = BoosterDraft.class.getDeclaredField("localPlayer");
        me0.setAccessible(true);
        me0.set(draft, table.get(0));
        java.lang.reflect.Field f = BoosterDraft.class.getDeclaredField("product");
        f.setAccessible(true);
        @SuppressWarnings("unchecked") List<forge.item.generation.IUnOpenedProduct> product = (List<forge.item.generation.IUnOpenedProduct>) f.get(draft);
        for (int i = 0; i < packs; i++) product.add(new UnOpenedProduct(FModel.getMagicDb().getBoosters().get(set)));
        draft.setDoublePick(edition.getDraftOptions().getDoublePick());
        CardEdition land = landBlock != null ? landBlock.getLandSet() : edition;
        IBoosterDraft.LAND_SET_CODE[0] = land;
        IBoosterDraft.CUSTOM_RANKINGS_FILE[0] = null;
        draft.initializeBoosters();
        while (draft.nextChoice() != null) {
            PaperCard pick = ((LimitedPlayerAI) draft.getHumanPlayer()).chooseCard();
            draft.setChoice(pick);
        }
        Deck[] decks = draft.getComputerDecks();
        java.lang.reflect.Field cols = LimitedPlayerAI.class.getDeclaredField("deckCols");
        cols.setAccessible(true);
        for (int i = 0; i < 9 - 1 && i < decks.length; i++) {
            LimitedPlayerAI p = (LimitedPlayerAI) draft.getAllPlayers().get(i + 1);
            String colors = letters(((forge.gamemodes.limited.DeckColors) cols.get(p)).getChosenColors());
            System.out.println("[S] picks draft " + set + " " + seed + " " + (i + 1) + ": " + String.join("; ", ((Tracing) p).picks) + ";");
            System.out.println("[S] pool draft " + set + " " + seed + " " + (i + 1) + ":" + sorted(p.getDeck().get(DeckSection.Sideboard).toFlatList()));
            deck("draft", set, seed, i + 1, decks[i], colors);
        }
        LimitedPlayerAI me = (LimitedPlayerAI) draft.getHumanPlayer();
        Deck mine = me.buildDeck(land.getCode());
        System.out.println("[S] picks draft " + set + " " + seed + " 0: " + String.join("; ", ((Tracing) me).picks) + ";");
        System.out.println("[S] pool draft " + set + " " + seed + " 0:" + sorted(me.getDeck().get(DeckSection.Sideboard).toFlatList()));
        deck("draft", set, seed, 0, mine, letters(((forge.gamemodes.limited.DeckColors) cols.get(me)).getChosenColors()));
    }

    /** What `SealedCardPoolGenerator.generateSealedDeck` does, without the questions. */
    static void sealedPools(String set, long seed) throws Exception {
        MyRandom.setRandom(new Random(seed));
        CardEdition edition = FModel.getMagicDb().getEditions().get(set);
        CardBlock block = null;
        for (CardBlock b : FModel.getBlocks()) if (b.getSets().size() == 1 && b.getSets().get(0).getCode().equals(set)) { block = b; break; }
        CardBlock landBlock = block;
        if (landBlock == null) for (CardBlock b : FModel.getBlocks()) if (b.getSets().contains(edition) && b.getMetaSetNames().iterator().hasNext() == false) { landBlock = b; break; }
        int packs = block == null ? 6 : block.getCntBoostersSealed();
        CardEdition land = landBlock != null ? landBlock.getLandSet() : edition;
        sun.reflect.ReflectionFactory rf = sun.reflect.ReflectionFactory.getReflectionFactory();
        java.lang.reflect.Constructor<?> c = rf.newConstructorForSerialization(forge.gamemodes.limited.SealedCardPoolGenerator.class, Object.class.getDeclaredConstructor());
        forge.gamemodes.limited.SealedCardPoolGenerator sd = (forge.gamemodes.limited.SealedCardPoolGenerator) c.newInstance();
        java.lang.reflect.Field pf = forge.gamemodes.limited.SealedCardPoolGenerator.class.getDeclaredField("product");
        pf.setAccessible(true);
        List<forge.item.generation.IUnOpenedProduct> product = new ArrayList<>();
        UnOpenedProduct prod = new UnOpenedProduct(FModel.getMagicDb().getBoosters().get(set));
        for (int i = 0; i < packs; i++) product.add(prod);
        pf.set(sd, product);
        forge.deck.CardPool human = sd.getCardPool(true);
        System.out.println("[S] pool sealed " + set + " " + seed + " 0:" + sorted(human.toFlatList()));
        MyRandom.getRandom().nextBoolean();
        for (int i = 0; i < 7; i++) {
            forge.deck.CardPool ai = sd.getCardPool(false);
            System.out.println("[S] pool sealed " + set + " " + seed + " " + (i + 1) + ":" + sorted(ai.toFlatList()));
            Deck d = new SealedDeckBuilder(ai.toFlatList()).buildDeck(land.getCode());
            deck("sealed", set, seed, i + 1, d, "");
        }
    }
}
