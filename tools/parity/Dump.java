import java.io.BufferedWriter;
import java.io.IOException;
import java.io.OutputStreamWriter;
import java.io.PrintWriter;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.TreeMap;
import java.util.function.Function;
import java.util.stream.Collectors;
import java.util.stream.Stream;

import forge.card.CardRules;
import forge.card.CardType;
import forge.card.ICardFace;
import forge.card.mana.ManaCost;
import forge.game.ability.AbilityFactory.AbilityRecordType;
import forge.game.ability.ApiType;
import forge.game.cost.Cost;
import forge.game.cost.CostPart;
import forge.game.cost.CostPartMana;
import forge.game.keyword.Keyword;
import forge.game.replacement.ReplacementType;
import forge.game.staticability.StaticAbilityMode;
import forge.game.trigger.TriggerType;
import forge.util.FileSection;
import forge.util.FileUtil;
import forge.util.Lang;
import org.apache.commons.lang3.tuple.Pair;

/** Writes what Forge's own parser makes of every card script. See crates/forge-cli/src/dump.rs. */
public final class Dump {
    private static PrintWriter out;
    private static Method keywordDetails;

    public static void main(String[] args) throws Exception {
        Path res = Path.of(args[0]);
        out = new PrintWriter(new BufferedWriter(new OutputStreamWriter(System.out, StandardCharsets.UTF_8), 1 << 20));
        keywordDetails = Keyword.class.getDeclaredMethod("getKeywordDetails", String.class);
        keywordDetails.setAccessible(true);

        List<String> typeLists = Files.readAllLines(res.resolve("lists/TypeLists.txt"));
        FileSection.parseSections(typeLists).forEach(CardType.Helper::parseTypes);

        Lang.createInstance("en-US");

        CardRules.Reader reader = new CardRules.Reader();
        List<Path> files = new ArrayList<>();
        for (String folder : List.of("cardsfolder", "tokenscripts")) {
            try (Stream<Path> s = Files.walk(res.resolve(folder))) {
                s.filter(p -> p.toString().endsWith(".txt")).forEach(files::add);
            }
        }
        for (Path file : files) {
            card(res.relativize(file).toString(), reader.readCard(FileUtil.readAllLines(Files.newBufferedReader(file), true)));
        }
        out.flush();
    }

    private static void card(String file, CardRules rules) throws Exception {
        String layout = rules.getSplitType().name();
        line(file + "\t-", "layout", layout.equals("None") ? "Single" : layout);
        Object[] specialized = rules.getSpecializeParts() == null ? new Object[0]
                : Stream.of("SpecializeW", "SpecializeU", "SpecializeB", "SpecializeR", "SpecializeG")
                        .map(n -> rules.getSpecializeParts().get(forge.card.CardStateName.valueOf(n))).toArray();
        Map<Integer, String> copies = copies(rules);
        for (int slot = 0; slot < 2 + specialized.length; slot++) {
            ICardFace face = slot == 0 ? rules.getMainPart() : slot == 1 ? rules.getOtherPart() : (ICardFace) specialized[slot - 2];
            if (copies.containsKey(slot)) {
                line(file + "\t" + slot, "copy", copies.get(slot));
            } else if (face != null) {
                face(file + "\t" + slot, face);
                if (face.hasFunctionalVariants()) {
                    for (Map.Entry<String, ? extends ICardFace> v : face.getFunctionalVariants().entrySet()) {
                        face(file + "\t" + slot + "." + v.getKey(), v.getValue());
                    }
                }
            }
        }
    }

    @SuppressWarnings("unchecked")
    private static Map<Integer, String> copies(CardRules rules) throws Exception {
        var field = CardRules.class.getDeclaredField("placeholderFaces");
        field.setAccessible(true);
        var map = (Map<Integer, String>) field.get(rules);
        return map == null ? Map.of() : map;
    }

    private static void line(String at, String field, Object value) {
        out.print(at + "\t" + field + "\t" + value + "\n");
    }

    private static void face(String at, ICardFace f) throws Exception {
        ManaCost mana = f.getManaCost();
        line(at, "name", f.getName());
        line(at, "mana", mana);
        line(at, "manavalue", mana.getCMC());
        line(at, "colors", f.getColor().getColor());
        line(at, "types", names(f.getType().getSupertypes()) + ";" + names(f.getType().getCoreTypes()) + ";"
                + String.join(",", f.getType().getSubtypes()));
        if (f.getPower() != null) {
            line(at, "pt", f.getPower() + "/" + f.getToughness() + " " + f.getIntPower() + "/" + f.getIntToughness());
        }
        line(at, "loyalty", f.getInitialLoyalty());
        line(at, "defense", f.getDefense());
        line(at, "text", f.getNonAbilityText());
        if (f.getFlavorName() == null) {
            line(at, "oracle", f.getOracleText());
        }
        int i = 0;
        for (String k : f.getKeywords()) {
            Pair<?, ?> p = (Pair<?, ?>) keywordDetails.invoke(null, k);
            line(at, "K" + i++, p.getLeft() == Keyword.UNDEFINED ? "?|" + k : p.getLeft() + "|" + p.getRight());
        }
        numbered(at, "A", f.getAbilities());
        numbered(at, "T", f.getTriggers());
        numbered(at, "S", f.getStaticAbilities());
        numbered(at, "R", f.getReplacements());
        Map<String, String> svars = new TreeMap<>();
        f.getVariables().forEach(e -> svars.put(e.getKey().toLowerCase(Locale.ROOT), e.getValue()));
        svars.forEach((name, value) -> svar(at, "SVar:" + name, value == null ? "" : value));
    }

    private static void numbered(String at, String kind, Iterable<String> lines) {
        int i = 0;
        for (String l : lines) {
            String field = kind + i++;
            Map<String, String> params = params(l);
            switch (kind) {
                case "A" -> ability(at, field, params);
                case "T" -> line(at, field, "T " + name(params.get("Mode"), TriggerType::smartValueOf) + "|" + text(params));
                case "S" -> line(at, field, "S " + modes(params.get("Mode")) + "|" + text(params));
                default -> line(at, field, "R " + name(params.get("Event"), ReplacementType::smartValueOf) + "|" + text(params));
            }
        }
    }

    private static void svar(String at, String field, String value) {
        Map<String, String> params = value.contains("$") ? params(value) : Map.of();
        if (AbilityRecordType.getRecordType(params) != null) {
            ability(at, field, params);
        } else if (params.containsKey("Event")) {
            line(at, field, "R " + name(params.get("Event"), ReplacementType::smartValueOf) + "|" + text(params));
        } else if (params.containsKey("Mode") && !modes(params.get("Mode")).equals("?")) {
            line(at, field, "S " + modes(params.get("Mode")) + "|" + text(params));
        } else if (params.containsKey("Mode") && !name(params.get("Mode"), TriggerType::smartValueOf).equals("?")) {
            line(at, field, "T " + name(params.get("Mode"), TriggerType::smartValueOf) + "|" + text(params));
        } else {
            line(at, field, value);
        }
    }

    private static void ability(String at, String field, Map<String, String> params) {
        AbilityRecordType type = AbilityRecordType.getRecordType(params);
        line(at, field, type.getPrefix() + " " + name(params.get(type.getPrefix()), ApiType::smartValueOf) + "|" + text(params));
        if (type != AbilityRecordType.SubAbility && params.containsKey("Cost")) {
            line(at, field + ".cost", cost(params.get("Cost"), type == AbilityRecordType.Ability));
        }
    }

    private static Map<String, String> params(String line) {
        return FileSection.parseToMap(line, FileSection.DOLLAR_SIGN_KV_SEPARATOR);
    }

    private static String text(Map<String, String> params) {
        return params.entrySet().stream()
                .filter(e -> !e.getKey().isEmpty() || !e.getValue().isEmpty())
                .map(e -> e.getKey().toLowerCase(Locale.ROOT) + "=" + e.getValue())
                .sorted(Dump::byCodePoint).collect(Collectors.joining("|"));
    }

    private static String cost(String text, boolean ability) {
        Cost cost;
        try {
            cost = new Cost(text, ability);
        } catch (RuntimeException e) {
            return "error " + e;
        }
        List<String> parts = new ArrayList<>();
        for (CostPart p : cost.getCostParts()) {
            parts.add(p instanceof CostPartMana m ? "mana " + m.getMana()
                    : p.getClass().getSimpleName().substring("Cost".length()) + "/" + p.getAmount() + "/" + p.getType()
                            + "/" + p.getTypeDescription());
        }
        if (cost.isMandatory()) {
            parts.add("mandatory");
        }
        parts.sort(Dump::byCodePoint);
        return String.join(" ; ", parts);
    }

    private static String modes(String text) {
        return name(text, t -> {
            List<String> names = StaticAbilityMode.setValueOf(t).stream().map(Enum::name).sorted().toList();
            return String.join(",", names);
        });
    }

    private static <T> String name(String text, Function<String, T> lookup) {
        try {
            return String.valueOf(lookup.apply(text));
        } catch (RuntimeException e) {
            return "?";
        }
    }

    private static String names(Iterable<? extends Enum<?>> values) {
        List<String> names = new ArrayList<>();
        values.forEach(v -> names.add(v.name()));
        return String.join(",", names);
    }

    /** UTF-8 byte order, which is how Rust compares strings. */
    private static int byCodePoint(String a, String b) {
        return java.util.Arrays.compareUnsigned(a.getBytes(StandardCharsets.UTF_8), b.getBytes(StandardCharsets.UTF_8));
    }
}
