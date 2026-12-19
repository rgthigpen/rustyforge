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

    static void draft(String set, long seed) {
    }

    static void sealed(String set, long seed) {
    }
}
