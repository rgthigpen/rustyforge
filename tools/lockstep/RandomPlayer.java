import java.util.ArrayList;
import java.util.Collection;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Random;
import java.util.Set;
import java.util.function.Predicate;

import com.google.common.collect.ListMultimap;

import forge.LobbyPlayer;
import forge.ai.AiCostDecision;
import forge.ai.ComputerUtilAbility;
import forge.ai.ComputerUtilCost;
import forge.ai.ComputerUtilMana;
import forge.ai.PlayerControllerAi;
import forge.card.ColorSet;
import forge.card.ICardFace;
import forge.card.MagicColor;
import forge.card.mana.ManaCost;
import forge.game.ability.AbilityUtils;
import forge.game.Game;
import forge.game.GameActionUtil;
import forge.game.GameEntity;
import forge.game.GameObject;
import forge.game.card.Card;
import forge.game.card.sticker.Sticker;
import forge.game.card.CardCollection;
import forge.game.card.CardCollectionView;
import forge.game.card.CardLists;
import forge.game.card.CardPredicates;
import forge.game.card.CardUtil;
import forge.game.card.CounterType;
import forge.game.combat.Combat;
import forge.game.combat.CombatUtil;
import forge.game.cost.Cost;
import forge.game.cost.CostAddMana;
import forge.game.cost.CostBehold;
import forge.game.cost.CostBeholdExile;
import forge.game.cost.CostBlight;
import forge.game.cost.CostChooseColor;
import forge.game.cost.CostChooseCreatureType;
import forge.game.cost.CostCollectEvidence;
import forge.game.cost.CostDamage;
import forge.game.cost.CostDecisionMakerBase;
import forge.game.cost.CostDiscard;
import forge.game.cost.CostDraw;
import forge.game.cost.CostEnlist;
import forge.game.cost.CostExert;
import forge.game.cost.CostExile;
import forge.game.cost.CostExileFromStack;
import forge.game.cost.CostExiledMoveToGrave;
import forge.game.cost.CostFlipCoin;
import forge.game.cost.CostForage;
import forge.game.cost.CostGainControl;
import forge.game.cost.CostGainLife;
import forge.game.cost.CostMill;
import forge.game.cost.CostPart;
import forge.game.cost.CostPartMana;
import forge.game.cost.CostPayEnergy;
import forge.game.cost.CostPayLife;
import forge.game.cost.CostPayShards;
import forge.game.cost.CostPayment;
import forge.game.cost.CostPromiseGift;
import forge.game.cost.CostPutCardToLib;
import forge.game.cost.CostPutCounter;
import forge.game.cost.CostPutCounterYou;
import forge.game.cost.CostRemoveAnyCounter;
import forge.game.cost.CostRemoveCounter;
import forge.game.cost.CostReturn;
import forge.game.cost.CostReveal;
import forge.game.cost.CostRevealChosen;
import forge.game.cost.CostRollDice;
import forge.game.cost.CostSacrifice;
import forge.game.cost.CostTap;
import forge.game.cost.CostTapType;
import forge.game.cost.CostUnattach;
import forge.game.cost.CostUntap;
import forge.game.cost.CostUntapType;
import forge.game.cost.PaymentDecision;
import forge.game.keyword.Keyword;
import forge.game.mana.ManaConversionMatrix;
import forge.game.phase.PhaseHandler;
import forge.game.phase.PhaseType;
import forge.game.player.DelayedReveal;
import forge.game.player.PlaySpellAbility;
import forge.game.player.Player;
import forge.game.player.PlayerActionConfirmMode;
import forge.game.replacement.ReplacementEffect;
import forge.game.spellability.AbilitySub;
import forge.game.spellability.OptionalCostValue;
import forge.game.spellability.SpellAbility;
import forge.game.spellability.SpellAbilityStackInstance;
import forge.game.spellability.TargetChoices;
import forge.game.spellability.TargetRestrictions;
import forge.game.staticability.StaticAbilityMustTarget;
import forge.game.trigger.WrappedAbility;
import forge.game.zone.ZoneType;
import forge.util.Aggregates;
import forge.util.collect.FCollectionView;
import org.apache.commons.lang3.tuple.ImmutablePair;

/**
 * A player that does anything the rules allow, whether it makes sense or not.
 *
 * <p>Without dice it is Forge's AI. With dice it casts and activates the way a person does, through
 * {@link PlaySpellAbility}, so whatever Java's own checks refuse is taken back. The choices are those that the windows
 * for people allow (InputSelectTargets, VAssignCombatDamage, ...). Paying mana is left to the AI, and so are the few
 * choices that are not overridden here.
 */
class RandomPlayer extends PlayerControllerAi {
    /** Enough to find out what happens, and an end to abilities that cost nothing. */
    private static final int MAX_ACTIONS = 25;

    /** Not the generator of the game, which goes on as if somebody else had made the choices. */
    protected final Random dice;
    /** Whether this one blocks nearly always, and rather with several creatures than alone. */
    private final boolean gangs;
    private int turn = -1;
    private int actions;
    private PhaseType phase;
    /** What turned out to be impossible in this phase. */
    private final Set<String> failed = new HashSet<>();
    /** While the AI pays mana, its own choices have to go together. */
    private int paying;
    /** The creature that this player wanted to have its damage divided in another way, when last asked. */
    private Card divides;

    RandomPlayer(Game game, Player p, LobbyPlayer lp, Random dice) {
        super(game, p, lp);
        this.dice = dice;
        this.gangs = dice != null && chance(0.33);
    }

    protected final boolean isRandom() {
        return dice != null && paying == 0;
    }

    private boolean chance(double p) {
        return dice.nextDouble() < p;
    }

    private int between(int min, int max) {
        return max <= min ? min : min + dice.nextInt(max - min + 1);
    }

    private <T> T any(List<T> list) {
        return list.get(dice.nextInt(list.size()));
    }

    /** So many of them, in any order. */
    private <T> List<T> some(Iterable<T> from, int n) {
        List<T> left = new ArrayList<>();
        from.forEach(left::add);
        java.util.Collections.shuffle(left, dice);
        return new ArrayList<>(left.subList(0, Math.min(n, left.size())));
    }

    private CardCollection cards(CardCollectionView from, int min, int max) {
        return new CardCollection(some(from, between(Math.min(min, from.size()), Math.min(max, from.size()))));
    }

    /** Some effects let people pick several cards at once, and the AI one after the other. */
    @Override
    public boolean isAI() {
        return dice == null;
    }

    // --- what to do with priority ---

    @Override
    public List<SpellAbility> chooseSpellAbilityToPlay() {
        if (!isRandom()) {
            return super.chooseSpellAbilityToPlay();
        }
        PhaseHandler ph = getGame().getPhaseHandler();
        if (turn != ph.getTurn()) {
            turn = ph.getTurn();
            actions = 0;
        }
        if (phase != ph.getPhase()) {
            phase = ph.getPhase();
            failed.clear();
        }
        // the recorder ends games that take too long
        if (actions >= MAX_ACTIONS || getGame().isGameOver()) {
            return null;
        }
        List<SpellAbility> lands = new ArrayList<>();
        List<SpellAbility> spells = new ArrayList<>();
        List<SpellAbility> abilities = new ArrayList<>();
        for (SpellAbility sa : playable()) {
            (sa.isLandAbility() ? lands : sa.isSpell() ? spells : abilities).add(sa);
        }
        // lands first, or nothing else ever happens
        if (!lands.isEmpty() && chance(0.95)) {
            return play(any(lands));
        }
        boolean main = ph.isPlayerTurn(player) && ph.getPhase().isMain();
        double eager = main ? 0.85 : getGame().getStack().isEmpty() ? 0.15 : 0.3;
        if (spells.isEmpty() && abilities.isEmpty() || !chance(eager)) {
            return null;
        }
        boolean spell = abilities.isEmpty() || !spells.isEmpty() && chance(0.7);
        return play(any(spell ? spells : abilities));
    }

    private List<SpellAbility> play(SpellAbility sa) {
        actions++;
        List<SpellAbility> chosen = new ArrayList<>();
        chosen.add(sa);
        return chosen;
    }

    private static String name(SpellAbility sa) {
        return sa.getHostCard().getId() + " " + sa;
    }

    /** Everything that Java says can be played now, paid for and aimed at something. */
    private List<SpellAbility> playable() {
        List<SpellAbility> out = new ArrayList<>();
        CardCollection cards = new CardCollection(ComputerUtilAbility.getAvailableCards(getGame(), player));
        // the AI leaves out effects in the command zone, but their abilities can be used as well: Discord, Lord of
        // Disharmony, Channel, Guardian Angel
        cards.addAll(CardLists.filter(player.getCardsIn(ZoneType.Command), c -> c.isImmutable() && !c.isEmblem()));
        for (Card c : cards) {
            for (SpellAbility sa : c.getAllPossibleAbilities(player, true)) {
                sa.setActivatingPlayer(player);
                if (!sa.isManaAbility() && !failed.contains(name(sa)) && sa.canPlay()
                        && (sa.isLandAbility() || affordable(sa) && (ComputerUtilAbility.isFullyTargetable(sa) || !possibleX(sa).isEmpty()))) {
                    out.add(sa);
                }
            }
        }
        return out;
    }

    /**
     * Everything that the rules let a person play or activate now, apart from mana abilities, and whether the AI finds
     * the mana for it. Unlike {@link #playable} this has what only lacks mana, every card that somebody could click on,
     * and what {@link PlaySpellAbility} still finds out before anything is paid.
     */
    protected final Map<SpellAbility, Boolean> allowed() {
        CardCollection cards = new CardCollection(ComputerUtilAbility.getAvailableCards(getGame(), player));
        // the AI looks at no effects in the command zone and at nothing outside the game, but people can use both
        cards.addAll(player.getCardsActivatableInExternalZones(true));
        for (Player other : getGame().getPlayers()) {
            if (other != player) {
                // a permission can be about these
                cards.addAll(other.getCardsIn(ZoneType.Graveyard));
                cards.addAll(CardLists.filter(other.getCardsIn(ZoneType.Hand), c -> !c.mayPlay(player).isEmpty()));
            }
        }
        Map<SpellAbility, Boolean> out = new java.util.IdentityHashMap<>();
        List<SpellAbility> order = new ArrayList<>();
        for (Card c : cards) {
            for (SpellAbility sa : c.getAllPossibleAbilities(player, true)) {
                sa.setActivatingPlayer(player);
                if (sa.isManaAbility() || variants(sa, out, order)) {
                    continue;
                }
                // some can only be cast with something that is paid in addition, such as retrace
                for (OptionalCostValue extra : GameActionUtil.getOptionalCostValues(sa)) {
                    SpellAbility with = GameActionUtil.addOptionalCosts(sa, List.of(extra));
                    with.setActivatingPlayer(player);
                    look(with, out, order);
                    sa.clearPipsToReduce();
                }
            }
        }
        Map<SpellAbility, Boolean> sorted = new LinkedHashMap<>();
        order.forEach(sa -> sorted.put(sa, out.get(sa)));
        return sorted;
    }

    /** The same for a spell or ability that costs one of several things. */
    private boolean variants(SpellAbility sa, Map<SpellAbility, Boolean> out, List<SpellAbility> order) {
        // what was only tried out before would still make it cheaper
        sa.clearPipsToReduce();
        List<SpellAbility> all = sa.isLandAbility() ? List.of(sa) : GameActionUtil.getAdditionalCostSpell(sa);
        if (all.size() == 1 && all.get(0) == sa) {
            return look(sa, out, order);
        }
        boolean any = false;
        boolean paid = false;
        for (SpellAbility one : all) {
            one.setActivatingPlayer(player);
            if (!sa.isSpell()) {
                any |= look(one, out, order);
                continue;
            }
            // which of them it is gets asked once the spell was chosen
            Map<SpellAbility, Boolean> found = new java.util.IdentityHashMap<>();
            if (look(one, found, new ArrayList<>())) {
                any = true;
                paid |= found.get(one);
            }
        }
        if (any && sa.isSpell()) {
            out.put(sa, paid);
            order.add(sa);
        }
        return any;
    }

    /** Adds it if it can be played. False if not, and something paid in addition may change that. */
    private boolean look(SpellAbility sa, Map<SpellAbility, Boolean> out, List<SpellAbility> order) {
        // canPlay looks at costs other than mana for spells and abilities, but not for turning something face up
        if (!sa.canPlay() || !sa.isLandAbility() && !forge.game.cost.CostPayment.canPayAdditionalCosts(sa.getPayCosts(), sa, false)) {
            return false;
        }
        Boolean paid = sa.isLandAbility() ? Boolean.TRUE : checked(sa);
        if (paid == null) {
            return false;
        }
        out.put(sa, paid);
        order.add(sa);
        return true;
    }

    /** Whether the AI finds the mana for it, or null if it has no targets or {@link PlaySpellAbility} would take it back. */
    private Boolean checked(SpellAbility sa) {
        final Card host = sa.getHostCard();
        if (!sa.isSpell()) {
            return sa.checkRestrictions(player) && sa.isLegalAfterStack() && hasOffering(sa) ? aimed(sa) : null;
        }
        // the card as it will be on the stack, as in Spell.canPlayFromHost
        Card seen = java.util.Objects.requireNonNullElse(sa.getAlternateHost(host), host);
        if (!seen.getController().equals(player)) {
            seen = seen == host ? forge.game.card.CardCopyService.getLKICopy(host) : seen;
            seen.setController(player, 0);
        }
        SpellAbility castBefore = seen.getCastSA();
        forge.game.zone.Zone fromBefore = seen.getCastFrom();
        try {
            sa.setHostCard(seen);
            // some rules only look at these, which are set once it is there
            seen.setCastSA(sa);
            seen.setCastFrom(host.getZone());
            if (seen != host) {
                // a copy keeps the mana value that it had before it became a prototype or was turned face down
                seen.setLKICMC(-1);
                seen.setLKICMC(seen.getCMC());
            }
            if (sa.checkRestrictions(player)) {
                return sa.isLegalAfterStack() && hasOffering(sa) ? aimed(sa) : null;
            }
            int x = enoughX(sa, seen);
            if (x < 0 || !hasOffering(sa)) {
                return null;
            }
            Boolean paid = aimed(sa);
            return paid == null ? null : paid && ComputerUtilCost.setMaxXValue(sa, player, false) >= x;
        } finally {
            seen.setCastSA(castBefore);
            seen.setCastFrom(fromBefore);
            sa.setHostCard(host);
        }
    }

    /**
     * The smallest X with which it may be cast, or -1. {@link PlaySpellAbility} asks about that only after X was
     * announced, and X counts for the mana value of what is on the stack.
     */
    private int enoughX(SpellAbility sa, Card seen) {
        Cost cost = sa.getPayCosts();
        int xs = cost == null || !cost.hasManaCost() || seen.getManaCost() == null ? 0 : Math.min(cost.getCostMana().getAmountOfX(), seen.getManaCost().countX());
        if (xs == 0) {
            return -1;
        }
        Card there = forge.game.card.CardCopyService.getLKICopy(seen);
        there.setController(player, 0);
        there.setCastSA(sa);
        there.setCastFrom(seen.getCastFrom());
        int without = seen.getCMC();
        Integer before = sa.getXManaCostPaid();
        Card host = sa.getHostCard();
        try {
            sa.setHostCard(there);
            var bounds = forge.game.ability.AbilityUtils.getAnnouncementBounds(sa, "X");
            for (int x = bounds.getMinimum(); x <= Math.min(20, bounds.getMaximum()); x++) {
                sa.setXManaCostPaid(x);
                there.setLKICMC(without + x * xs);
                if (sa.checkRestrictions(player) && sa.isLegalAfterStack()) {
                    return x;
                }
            }
            return -1;
        } finally {
            sa.setXManaCostPaid(before);
            sa.setHostCard(host);
        }
    }

    /**
     * Whether the AI finds the mana for it, or null if it has no targets or not enough modes. If targets depend on X,
     * the smallest X that has some is what has to be paid.
     */
    private Boolean aimed(SpellAbility sa) {
        // an X that cannot be as large as it has to be at least
        if (sa.getPayCosts() != null) {
            int least = forge.game.ability.AbilityUtils.getAnnouncementBounds(sa, "X").getMinimum();
            for (forge.game.cost.CostPart part : sa.getPayCosts().getCostParts()) {
                boolean some = !(part instanceof forge.game.cost.CostPartMana) && part.getAmount().startsWith("X");
                Integer most = some ? part.getMaxAmountX(sa, player, false) : null;
                if (most != null && most < least) {
                    return null;
                }
            }
        }
        if (sa.getApi() == forge.game.ability.ApiType.Charm && sa.isEntwine()) {
            // it has every mode, and each of them needs its targets
            for (SpellAbility mode : sa.getAdditionalAbilityList("Choices")) {
                mode.setActivatingPlayer(player);
                if (!aimable(mode)) {
                    return null;
                }
            }
            return surely(sa);
        }
        if (sa.getApi() == forge.game.ability.ApiType.Charm) {
            sa.getAdditionalAbilityList("Choices").forEach(mode -> mode.setActivatingPlayer(player));
            String least = sa.getParamOrDefault("MinCharmNum", sa.getParamOrDefault("CharmNum", "1"));
            int min = sa.hasParam("CanRepeatModes") ? 1 : forge.game.ability.AbilityUtils.calculateAmount(sa.getHostCard(), least, sa);
            long open = forge.game.ability.effects.CharmEffect.makePossibleOptions(sa).stream().filter(this::aimable).count();
            return open >= min ? surely(sa) : null;
        }
        if (aimable(sa)) {
            return surely(sa);
        }
        Cost cost = sa.getPayCosts();
        if (cost == null || !cost.hasXInAnyCostPart() || !sa.getSVar("X").equals("Count$xPaid")) {
            return null;
        }
        Integer before = sa.getXManaCostPaid();
        try {
            int most = 20;
            for (forge.game.cost.CostPart part : cost.getCostParts()) {
                boolean some = !(part instanceof forge.game.cost.CostPartMana) && part.getAmount().startsWith("X");
                Integer max = some ? part.getMaxAmountX(sa, player, false) : null;
                most = max == null ? most : Math.min(most, max);
            }
            for (int x = 0; x <= most; x++) {
                sa.setXManaCostPaid(x);
                if (aimable(sa)) {
                    sa.setXManaCostPaid(before);
                    return surely(sa) && ComputerUtilCost.setMaxXValue(sa, player, false) >= x;
                }
            }
            return null;
        } finally {
            sa.setXManaCostPaid(before);
        }
    }

    /** Whether a person could choose targets for all of it, one after the other. */
    private boolean aimable(SpellAbility sa) {
        List<SpellAbility> parts = new ArrayList<>();
        List<TargetChoices> before = new ArrayList<>();
        for (SpellAbility part = sa; part != null; part = part.getSubAbility()) {
            if (part.usesTargeting()) {
                parts.add(part);
                before.add(part.getTargets());
                part.setTargets(new TargetChoices());
            }
        }
        try {
            return aim(parts, 0, new int[] { 500 });
        } finally {
            for (int i = 0; i < parts.size(); i++) {
                parts.get(i).setTargets(before.get(i));
            }
        }
    }

    /** {@code left} is how many more targets to try. */
    private boolean aim(List<SpellAbility> parts, int at, int[] left) {
        if (at == parts.size()) {
            return true;
        }
        SpellAbility part = parts.get(at);
        if (part.getTargets().size() >= part.getMinTargets()) {
            return aim(parts, at + 1, left);
        }
        for (GameObject o : candidates(part, null)) {
            if (left[0]-- <= 0) {
                return false;
            }
            part.getTargets().add(o);
            boolean done = aim(parts, at, left);
            part.getTargets().remove(o);
            if (done) {
                return true;
            }
        }
        return false;
    }

    /**
     * Whether the AI says that it can pay for it, and that can be believed: it counts what would be tapped for mana
     * again for a cost that taps something, and knows nothing of an X that cannot be 0 or that says what else is paid.
     */
    private boolean surely(SpellAbility sa) {
        Cost cost = sa.getPayCosts();
        boolean byX = cost != null && cost.getCostParts().stream()
                .anyMatch(p -> !(p instanceof forge.game.cost.CostPartMana) && p.getType() != null && p.getType().contains("X"));
        return affordable(sa) && !byX && (cost == null || !cost.hasManaCost()
                || !cost.hasSpecificCostType(forge.game.cost.CostTapType.class) && cost.getCostMana().getXMin() == 0);
    }

    /** {@link PlaySpellAbility} gives up if nothing is sacrificed for these, and nothing looks at that before. */
    private boolean hasOffering(SpellAbility sa) {
        Card host = sa.getHostCard();
        CardCollection field = CardLists.filter(player.getCardsIn(ZoneType.Battlefield), c -> c.canBeSacrificedBy(sa, false));
        if (sa.isOffering()) {
            return host.getKeywords(Keyword.OFFERING).stream().limit(1)
                    .anyMatch(k -> field.anyMatch(c -> c.getType().hasStringType(k.getOriginal().split(":")[1])));
        }
        if (sa.isEmerge() && sa.getKeyword() instanceof forge.game.keyword.Emerge emerge) {
            return field.anyMatch(c -> c.isValid(emerge.getValidType(), player, host, sa));
        }
        return true;
    }

    protected final boolean affordable(SpellAbility sa) {
        // trying to pay tells the card where it is cast from, but not by what, and some amounts ask for both
        Card host = sa.getHostCard();
        SpellAbility before = host.getCastSA();
        if (!sa.isSpell() || before != null) {
            return ComputerUtilCost.canPayCost(sa, player, false) && !paysWithItself(sa);
        }
        try {
            host.setCastSA(sa);
            return ComputerUtilCost.canPayCost(sa, player, false) && !paysWithItself(sa);
        } finally {
            host.setCastSA(null);
        }
    }

    /**
     * Whether mana for this would come from giving up its own source, which its cost still needs: a Golden Egg for
     * "{2}, {T}, Sacrifice Golden Egg" as the Food of a Gilded Goose. Java then puts the ability on the stack although
     * only half of it was paid.
     */
    private boolean paysWithItself(SpellAbility sa) {
        Cost cost = sa.getPayCosts();
        Card source = sa.getHostCard();
        if (cost == null || !cost.hasManaCost() || !source.isInPlay() || cost.getCostParts().stream().noneMatch(p -> p.payCostFromSource()
                && (p instanceof CostSacrifice || p instanceof CostReturn || p instanceof forge.game.cost.CostExile))) {
            return false;
        }
        CardCollection payers = ComputerUtilMana.getManaSourcesToPayCost(ComputerUtilMana.calculateManaCost(cost, sa, player, true, 0, false), sa, player, false);
        if (payers == null) {
            return false;
        }
        for (Card payer : payers) {
            for (SpellAbility mana : payer.getManaAbilities()) {
                for (CostPart part : mana.getPayCosts().getCostParts()) {
                    if ((part instanceof CostSacrifice || part instanceof CostReturn || part instanceof forge.game.cost.CostExile) && !part.payCostFromSource()
                            && source.isValid(part.getType().split(";"), player, payer, mana)) {
                        return true;
                    }
                }
            }
        }
        return false;
    }

    /** Whether this put something on the stack or a land onto the battlefield. */
    protected final boolean playLikeAPerson(SpellAbility sa) {
        boolean done = PlaySpellAbility.playSpellAbility(this, player, sa);
        if (!done) {
            failed.add(name(sa));
        }
        return done;
    }

    @Override
    public List<OptionalCostValue> chooseOptionalCosts(SpellAbility chosen, List<OptionalCostValue> costs) {
        if (!isRandom()) {
            return super.chooseOptionalCosts(chosen, costs);
        }
        List<OptionalCostValue> picked = some(costs, between(0, costs.size()));
        while (!picked.isEmpty() && !affordable(GameActionUtil.addOptionalCosts(chosen, picked))) {
            picked.remove(0);
        }
        // every copy adds to the same list, also those that were only tried out
        chosen.clearPipsToReduce();
        return picked;
    }

    @Override
    public Sticker chooseSticker(List<Sticker> options, Card target, SpellAbility sa, boolean isOptional) {
        if (!isRandom()) {
            return super.chooseSticker(options, target, sa, isOptional);
        }
        int i = between(isOptional ? -1 : 0, options.size() - 1);
        return i < 0 ? null : options.get(i);
    }

    @Override
    public Card chooseCardToKeepStickers(CardCollectionView options) {
        return isRandom() ? some(options, 1).get(0) : super.chooseCardToKeepStickers(options);
    }

    @Override
    public int chooseStickerNamePosition(Sticker sticker, Card target) {
        return isRandom() && !target.stickerWouldFillBlank() ? between(0, target.getName().split(" ").length)
                : super.chooseStickerNamePosition(sticker, target);
    }

    @Override
    public int chooseSprocket(Card assignee, List<Integer> sprockets) {
        return isRandom() ? sprockets.get(between(0, sprockets.size() - 1)) : super.chooseSprocket(assignee, sprockets);
    }

    @Override
    public String chooseSector(Card assignee, String ai, List<String> sectors) {
        return isRandom() ? any(sectors) : super.chooseSector(assignee, ai, sectors);
    }

    @Override
    public List<Card> chooseContraptionsToCrank(List<Card> contraptions) {
        return isRandom() ? some(contraptions, between(0, contraptions.size())) : super.chooseContraptionsToCrank(contraptions);
    }

    @Override
    public Integer announceRequirements(SpellAbility ability, int min, int max, String announce) {
        if (!isRandom()) {
            return super.announceRequirements(ability, min, max, announce);
        }
        Cost cost = ability.getPayCosts();
        if ("X".equals(announce) && cost != null) {
            Integer other = cost.getMaxForNonManaX(ability, player, false);
            max = other == null ? max : Math.min(max, other);
            if (cost.hasManaCost()) {
                max = Math.min(max, ComputerUtilCost.setMaxXValue(ability, player, false));
            }
        }
        if ("X".equals(announce)) {
            List<Integer> open = new ArrayList<>(possibleX(ability));
            final int least = min;
            final int most = max;
            open.removeIf(x -> x < least || x > most);
            if (!open.isEmpty()) {
                return any(open);
            }
        }
        return min > max ? null : Integer.valueOf(between(min, Math.min(max, min + 12)));
    }

    /** Every X that can be paid and for which there are targets, if that depends on X. */
    private List<Integer> possibleX(SpellAbility sa) {
        List<Integer> open = new ArrayList<>();
        Cost cost = sa.getPayCosts();
        if (cost == null || !cost.hasXInAnyCostPart() || !sa.getSVar("X").equals("Count$xPaid")) {
            return open;
        }
        Integer before = sa.getXManaCostPaid();
        int most = Math.min(20, ComputerUtilCost.setMaxXValue(sa, player, false));
        for (int x = 0; x <= most; x++) {
            sa.setXManaCostPaid(x);
            if (ComputerUtilAbility.isFullyTargetable(sa)) {
                open.add(x);
            }
        }
        sa.setXManaCostPaid(before);
        return open;
    }

    @Override
    public List<AbilitySub> chooseModeForAbility(SpellAbility sa, List<AbilitySub> possible, int min, int num, boolean allowRepeat) {
        if (!isRandom()) {
            return super.chooseModeForAbility(sa, possible, min, num, allowRepeat);
        }
        List<AbilitySub> open = new ArrayList<>();
        for (AbilitySub mode : possible) {
            mode.setActivatingPlayer(sa.getActivatingPlayer());
            if (ComputerUtilAbility.isFullyTargetable(mode)) {
                open.add(mode);
            }
        }
        if (open.isEmpty() || !allowRepeat && open.size() < min) {
            // then it turns out when choosing targets that it cannot be played
            open = new ArrayList<>(possible);
        }
        if (sa.hasParam("Pawprint")) {
            return worth(sa, open, min, num, allowRepeat);
        }
        if (!allowRepeat) {
            return some(open, between(min, Math.min(num, open.size())));
        }
        List<AbilitySub> chosen = new ArrayList<>();
        for (int i = between(min, num); i > 0; i--) {
            chosen.add(any(open));
        }
        return chosen;
    }

    /** Modes that are not worth more together than the spell allows. Forge's AI would put them on it twice. */
    private List<AbilitySub> worth(SpellAbility sa, List<AbilitySub> possible, int min, int num, boolean allowRepeat) {
        int left = AbilityUtils.calculateAmount(sa.getHostCard(), sa.getParam("Pawprint"), sa);
        List<AbilitySub> open = new ArrayList<>(possible);
        List<AbilitySub> chosen = new ArrayList<>();
        while (chosen.size() < num) {
            int rest = left;
            open.removeIf(mode -> Integer.parseInt(mode.getParamOrDefault("Pawprint", "0")) > rest);
            if (open.isEmpty() || chosen.size() >= min && between(0, 5) == 0) {
                break;
            }
            AbilitySub mode = any(open);
            chosen.add(mode);
            left -= Integer.parseInt(mode.getParamOrDefault("Pawprint", "0"));
            if (!allowRepeat) {
                open.remove(mode);
            }
        }
        return chosen;
    }

    // --- targets ---

    @Override
    public boolean chooseTargetsFor(SpellAbility sa) {
        if (!isRandom()) {
            return super.chooseTargetsFor(sa);
        }
        TargetRestrictions tgt = sa.getTargetRestrictions();
        int min = sa.getMinTargets();
        int max = sa.getMaxTargets();
        if (max == 0) {
            return min == 0;
        }
        if (tgt.isRandomTarget()) {
            // the game decides, as in TargetSelection
            List<GameEntity> all = tgt.getAllCandidates(sa);
            int top = Math.min(all.size(), max);
            int n = tgt.isRandomNumTargets() ? Aggregates.randomInt(min > 0 ? min : 1, top) : min;
            for (int i = 0; i < n && !all.isEmpty(); i++) {
                GameEntity one = Aggregates.random(all);
                sa.getTargets().add(one);
                all.remove(one);
            }
            return sa.isMinTargetChosen();
        }
        int total = sa.isDividedAsYouChoose() ? sa.getStillToDivide() : 0;
        if (sa.isDividedAsYouChoose()) {
            // each of them gets at least one
            max = Math.min(max, total);
            if (max < min) {
                return false;
            }
        }
        int wanted = between(min, Math.min(max, Math.max(min, Math.max(1, candidates(sa, null).size()))));
        pick(sa, wanted, null);
        if (sa.isDividedAsYouChoose()) {
            divide(sa, total);
        }
        return sa.isTargetNumberValid();
    }

    @Override
    public TargetChoices chooseNewTargetsFor(SpellAbility ability, Predicate<GameObject> filter, boolean optional) {
        if (!isRandom()) {
            return super.chooseNewTargetsFor(ability, filter, optional);
        }
        SpellAbility sa = ability instanceof WrappedAbility w ? w.getWrappedAbility() : ability;
        // dividing again has to keep the same shares
        // and nobody can leave it as it is where it says "change the target"
        if (!sa.usesTargeting() || sa.isDividedAsYouChoose() || !sa.getTargetRestrictions().isMandatory() && chance(0.2)) {
            return null;
        }
        TargetChoices old = sa.getTargets();
        // a copy of a spell that never had targets (Psychic Rebuttal) gets as many as a person has to choose
        int n = old.isEmpty() ? sa.getMinTargets() : old.size();
        sa.clearTargets();
        pick(sa, n, filter);
        if (sa.getTargets().size() == n) {
            return sa.getTargets();
        }
        sa.setTargets(old);
        return null;
    }

    private void pick(SpellAbility sa, int n, Predicate<GameObject> filter) {
        while (sa.getTargets().size() < n) {
            List<GameObject> open = candidates(sa, filter);
            if (open.isEmpty()) {
                return;
            }
            sa.getTargets().add(any(open));
        }
    }

    /** What a person could click on next. */
    private List<GameObject> candidates(SpellAbility sa, Predicate<GameObject> filter) {
        TargetRestrictions tgt = sa.getTargetRestrictions();
        List<GameObject> out = new ArrayList<>();
        List<ZoneType> zones = tgt.getZone();
        if (zones.contains(ZoneType.Stack)) {
            for (SpellAbilityStackInstance si : getGame().getStack()) {
                SpellAbility there = si.getSpellAbility();
                if (sa.canTargetSpellAbility(there) && (zones.size() == 1 || there.isSpell())) {
                    out.add(there);
                }
            }
        }
        if (zones.size() > 1 || !zones.contains(ZoneType.Stack)) {
            List<Card> valid = CardUtil.getValidCardsToTarget(sa);
            boolean forced = filter == null && StaticAbilityMustTarget.filterMustTargetCards(player, (CardCollection) valid, sa);
            for (Card c : valid) {
                if (!c.isInZone(ZoneType.Stack) && fits(sa, tgt, c)) {
                    out.add(c);
                }
            }
            for (Player p : getGame().getPlayers()) {
                boolean enchants = !(sa.isSpell() && sa.getHostCard().isAura()) || p.canBeAttached(sa.getHostCard(), sa);
                if (!forced && sa.canTarget(p) && enchants) {
                    out.add(p);
                }
            }
        }
        out.removeIf(o -> sa.getTargets().contains(o) || filter != null && !filter.test(o));
        return out;
    }

    /** Java: {@code InputSelectTargets.onCardSelected}. */
    private static boolean fits(SpellAbility sa, TargetRestrictions tgt, Card card) {
        if (sa.isSpell() && sa.getHostCard().isAura() && card.cantBeAttachedMsg(sa.getHostCard(), sa) != null) {
            return false;
        }
        if (!card.canBeTargetedBy(sa)) {
            return false;
        }
        CardCollection before = new CardCollection(sa.getTargets().getTargetCards());
        if (sa.hasParam("MaxTotalTargetCMC")) {
            int most = tgt.getMaxTotalCMC(sa.getHostCard(), sa);
            if (most > 0 && Aggregates.sum(before, Card::getCMC) + card.getCMC() > most) {
                return false;
            }
        }
        if (sa.hasParam("MaxTotalTargetPower")) {
            int most = tgt.getMaxTotalPower(sa.getHostCard(), sa);
            if (most > 0 && Aggregates.sum(before, Card::getNetPower) + card.getNetPower() > most) {
                return false;
            }
        }
        for (Card c : before) {
            boolean together = c.getController().equals(card.getController());
            if (tgt.isWithoutSameCreatureType() && card.sharesCreatureTypeWith(c)
                    || tgt.isWithSameCreatureType() && !card.sharesCreatureTypeWith(c)
                    || tgt.isWithSameCardType() && !card.sharesCardTypeWith(c)
                    || tgt.isSameController() && !together
                    || (tgt.isDifferentControllers() || tgt.isForEachPlayer()) && together
                    || tgt.isEqualToughness() && c.getNetToughness() != card.getNetToughness()
                    || tgt.isDifferentCMC() && c.getCMC() == card.getCMC()
                    || tgt.isDifferentNames() && c.sharesNameWith(card)) {
                return false;
            }
        }
        return true;
    }

    private void divide(SpellAbility sa, int total) {
        List<GameObject> targets = new ArrayList<>();
        sa.getTargets().forEach(targets::add);
        for (int i = 0; i < targets.size(); i++) {
            int after = targets.size() - 1 - i;
            int share = after == 0 ? total : between(1, total - after);
            sa.addDividedAllocation(targets.get(i), share);
            total -= share;
        }
    }

    // --- triggered abilities and effects that use other abilities ---

    @Override
    public List<SpellAbility> orderSimultaneousSa(List<SpellAbility> sas) {
        return isRandom() ? some(sas, sas.size()) : super.orderSimultaneousSa(sas);
    }

    @Override
    public void orderAndPlaySimultaneousSa(List<SpellAbility> sas) {
        if (!isRandom()) {
            super.orderAndPlaySimultaneousSa(sas);
            return;
        }
        // as PlayerControllerHuman does it
        for (SpellAbility next : orderSimultaneousSa(sas)) {
            if (next.isTrigger() && !next.isCopied()) {
                PlaySpellAbility.playSpellAbility(this, player, next);
                continue;
            }
            if (next.isCopied()) {
                if (next.isSpell()) {
                    if (!next.getHostCard().isInZone(ZoneType.Stack)) {
                        next.setHostCard(getGame().getAction().moveToStack(next.getHostCard(), next));
                    } else {
                        getGame().getStackZone().add(next.getHostCard());
                    }
                }
                if (next.isMayChooseNewTargets()) {
                    next.setupNewTargets(player);
                }
            }
            getGame().getStack().add(next);
        }
    }

    @Override
    public boolean playTrigger(Card host, WrappedAbility ability, boolean isMandatory) {
        return isRandom() ? PlaySpellAbility.playSpellAbilityNoStack(this, player, ability, false)
                : super.playTrigger(host, ability, isMandatory);
    }

    @Override
    public void playSpellAbilityNoStack(SpellAbility sa, boolean canSetupTargets) {
        if (isRandom()) {
            PlaySpellAbility.playSpellAbilityNoStack(this, player, sa, !canSetupTargets);
        } else {
            super.playSpellAbilityNoStack(sa, canSetupTargets);
        }
    }

    @Override
    public boolean playSaFromPlayEffect(SpellAbility sa) {
        if (!isRandom()) {
            return super.playSaFromPlayEffect(sa);
        }
        // mana that is not enough would not all be given back
        sa.setActivatingPlayer(player);
        if (sa.isLandAbility() || affordable(sa)) {
            return PlaySpellAbility.playSpellAbility(this, player, sa);
        }
        // a person would put it on the stack and take it back, which ends what PlayEffect.addReplaceGraveyardEffect made
        for (Card effect : new CardCollection(player.getCardsIn(ZoneType.Command))) {
            if (effect.isImmutable() && effect.isRemembered(sa.getHostCard())) {
                getGame().getAction().exileEffect(effect);
            }
        }
        return false;
    }

    // --- paying ---

    @Override
    public CostDecisionMakerBase getCostDecisionMaker(Player p, SpellAbility ability, boolean effect, String prompt) {
        if (!isRandom()) {
            return super.getCostDecisionMaker(p, ability, effect, prompt);
        }
        RandomCosts costs = new RandomCosts(p, ability, effect);
        return costs.possible() ? costs : new Refusal(p, ability, effect);
    }

    @Override
    public boolean payManaCost(ManaCost toPay, CostPartMana part, SpellAbility sa, String prompt, ManaConversionMatrix matrix, boolean effect) {
        paying++;
        try {
            return super.payManaCost(toPay, part, sa, prompt, matrix, effect);
        } finally {
            paying--;
        }
    }

    @Override
    public boolean payCostToPreventEffect(Cost cost, SpellAbility sa, boolean alreadyPaid, FCollectionView<Player> allPayers) {
        if (!isRandom()) {
            return super.payCostToPreventEffect(cost, sa, alreadyPaid, allPayers);
        }
        return (cost.isMandatory() || chance(0.5)) && ComputerUtilCost.canPayCost(cost, sa, player, true)
                && new CostPayment(cost, sa).payComputerCosts(new RandomCosts(player, sa, true));
    }

    /** The parts of a cost for which there is something to choose. */
    private final class RandomCosts extends AiCostDecision {
        RandomCosts(Player p, SpellAbility sa, boolean effect) {
            super(p, sa, effect);
        }

        /**
         * Never what it targets, although a person may do that: {@code MagicStack.abortIllegalAddition} takes back a
         * spell without a legal target, but not what was paid for it.
         */
        private PaymentDecision of(CardCollectionView from, int n) {
            CardCollection left = new CardCollection(from);
            for (TargetChoices targets : ability.getAllTargetChoices()) {
                targets.getTargetCards().forEach(left::remove);
            }
            return left.size() < n ? null : PaymentDecision.card(new CardCollection(some(left, n)));
        }

        /** Nobody gets back what they gave up for half a cost, so the whole of it is looked at before anything. */
        private boolean possible() {
            // a trigger was never asked whether it can be paid for, and mana that is not enough would be given back
            if (ability.isTrigger() && !ComputerUtilCost.canPayCost(ability, player, isEffect())) {
                return false;
            }
            // one of its own, as the AI's part of it remembers what it has given away
            RandomCosts trial = new RandomCosts(player, ability, isEffect());
            for (CostPart part : ability.getPayCosts().getCostParts()) {
                // the whole hand is always there, and asking would put it in order twice
                boolean chosen = part instanceof CostSacrifice || part instanceof CostReturn || part instanceof CostTapType
                        || part instanceof CostReveal || part instanceof CostRemoveCounter && "OriginalHost".equals(part.getType())
                        || part instanceof CostExile && part.getType().contains("+withTotalCMCGE")
                        || part instanceof CostExileFromStack || part instanceof CostDiscard && !part.getType().equals("Hand");
                if (chosen && part.accept(trial) == null) {
                    return false;
                }
            }
            return true;
        }

        @Override
        public PaymentDecision visit(CostSacrifice cost) {
            if (cost.payCostFromSource() || cost.getType().contains("+With")) {
                return super.visit(cost);
            }
            CardCollectionView own = CardLists.getValidCards(player.getCardsIn(ZoneType.Battlefield), cost.getType().split(";"), player, source, ability);
            if ("All".equalsIgnoreCase(cost.getAmount())) {
                return PaymentDecision.card(own);
            }
            return of(CardLists.filter(own, CardPredicates.canBeSacrificedBy(ability, isEffect())), cost.getAbilityAmount(ability));
        }

        /** The AI only looks at its hand for these, also if something on the battlefield or in exile is meant. */
        @Override
        public PaymentDecision visit(CostReveal cost) {
            if (cost.payCostFromSource() || cost.getRevealFrom().size() < 3) {
                return super.visit(cost);
            }
            CardCollectionView open = CardLists.getValidCards(player.getCardsIn(cost.getRevealFrom()), cost.getType().split(";"), player, source, ability);
            return of(CardLists.filter(open, c -> c != source), cost.getAbilityAmount(ability));
        }

        /** The AI counts the counters on the source instead of those on the card that gives the ability. */
        @Override
        public PaymentDecision visit(CostRemoveCounter cost) {
            if (!cost.getType().equals("OriginalHost") || !cost.getAmount().equals("All")) {
                return super.visit(cost);
            }
            Card host = ability.getOriginalHost();
            if (host == null || host.getCounters(cost.counter) == 0) {
                return null;
            }
            forge.game.GameEntityCounterTable table = new forge.game.GameEntityCounterTable();
            table.put(null, host, cost.counter, host.getCounters(cost.counter));
            return PaymentDecision.counters(table);
        }

        /** The AI takes cards from every graveyard for these. */
        @Override
        public PaymentDecision visit(CostExile cost) {
            if (!cost.getType().contains("+withTotalCMCGE")) {
                return super.visit(cost);
            }
            String[] parts = cost.getType().split("\\+withTotalCMCGE");
            List<Card> left = new ArrayList<>(CardLists.getValidCards(player.getCardsIn(cost.getFrom()), parts[0].split(";"), player, source, ability));
            CardCollection chosen = new CardCollection();
            int total = 0;
            while (total < Integer.parseInt(parts[1])) {
                if (left.isEmpty()) {
                    return null;
                }
                Card next = any(left);
                left.remove(next);
                chosen.add(next);
                total += next.getCMC();
            }
            return PaymentDecision.card(chosen);
        }

        @Override
        public PaymentDecision visit(CostTapType cost) {
            String type = cost.getType();
            if (type.contains("+withTotalPowerGE") || type.contains("sharesCreatureTypeWith")) {
                return super.visit(cost);
            }
            CardCollection open = CardLists.filter(player.getCardsIn(ZoneType.Battlefield), CardPredicates.CAN_TAP);
            open = CardLists.getValidCards(open, type.split(";"), player, source, ability);
            if (!cost.canTapSource) {
                open.remove(source);
            }
            return of(open, cost.getAbilityAmount(ability));
        }

        /** The colours for which there is something to discard, if a colour is chosen for that: Specialize. */
        private List<String> colorsToDiscard() {
            List<String> open = new ArrayList<>();
            for (MagicColor.Color color : ColorSet.WUBRG) {
                boolean fits = true;
                for (CostPart part : ability.getPayCosts().getCostParts()) {
                    if (part instanceof CostDiscard && part.getType().contains("ChosenColor")) {
                        CardCollection hand = new CardCollection(player.getCardsIn(ZoneType.Hand));
                        hand.remove(source);
                        source.setChosenColors(List.of(color.getName()));
                        fits = !CardLists.getValidCards(hand, part.getType().split(";"), player, source, ability).isEmpty();
                        source.setChosenColors(null);
                    }
                }
                if (fits) {
                    open.add(color.getName());
                }
            }
            return open;
        }

        @Override
        public PaymentDecision visit(CostChooseColor cost) {
            int n = cost.getAbilityAmount(ability);
            List<String> open = colorsToDiscard();
            return open.size() < n ? null : PaymentDecision.colors(player.getController().chooseColors("", ability, n, n, ColorSet.fromNames(open)));
        }

        @Override
        public PaymentDecision visit(CostDiscard cost) {
            String type = cost.getType();
            if (type.contains("ChosenColor") && !source.hasChosenColor()) {
                // only whether it will be possible, before the colour is chosen
                return colorsToDiscard().isEmpty() ? null : PaymentDecision.card(new CardCollection());
            }
            if (cost.payCostFromSource() || type.equals("LastDrawn") || type.equals("Hand") || type.equals("Random") || type.contains("+")
                    || type.contains("DifferentNames")) {
                return super.visit(cost);
            }
            CardCollection hand = new CardCollection(player.getCardsIn(ZoneType.Hand));
            if (ability.isSpell() || ability.getHostCard().isInZone(ZoneType.Hand)) {
                hand.remove(ability.getHostCard());
            }
            return of(CardLists.getValidCards(hand, type.split(";"), player, source, ability), cost.getAbilityAmount(ability));
        }

        @Override
        public PaymentDecision visit(CostReturn cost) {
            if (cost.payCostFromSource()) {
                return super.visit(cost);
            }
            return of(CardLists.getValidCards(player.getCardsIn(ZoneType.Battlefield), cost.getType().split(";"), player, source, ability),
                    cost.getAbilityAmount(ability));
        }

        /** The AI gives up everything there, the sources of abilities too. */
        @Override
        public PaymentDecision visit(CostExileFromStack cost) {
            List<SpellAbility> spells = new ArrayList<>();
            for (SpellAbilityStackInstance si : player.getGame().getStack()) {
                if (si.isSpell() && si.getSourceCard().isValid(cost.getType().split(";"), player, source, ability)) {
                    spells.add(si.getSpellAbility());
                }
            }
            int n = cost.getAbilityAmount(ability);
            return spells.size() < n ? null : PaymentDecision.spellabilities(some(spells, n));
        }

        @Override
        public PaymentDecision visit(CostEnlist cost) {
            return of(CostEnlist.getCardsForEnlisting(player), 1);
        }

        @Override
        public PaymentDecision visit(CostPromiseGift cost) {
            return PaymentDecision.players(some(cost.getPotentialPlayers(player, ability), 1));
        }
    }

    /** Pays nothing at all. */
    private static final class Refusal extends AiCostDecision {
        Refusal(Player p, SpellAbility sa, boolean effect) {
            super(p, sa, effect);
        }

        @Override
        public PaymentDecision visit(CostAddMana cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostBehold cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostBeholdExile cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostBlight cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostChooseColor cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostChooseCreatureType cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostCollectEvidence cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostDamage cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostDiscard cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostDraw cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostEnlist cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostExert cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostExile cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostExileFromStack cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostExiledMoveToGrave cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostFlipCoin cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostForage cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostGainControl cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostGainLife cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostMill cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostPartMana cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostPayEnergy cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostPayLife cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostPayShards cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostPromiseGift cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostPutCardToLib cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostPutCounter cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostPutCounterYou cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostRemoveAnyCounter cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostRemoveCounter cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostReturn cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostReveal cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostRevealChosen cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostRollDice cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostSacrifice cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostTap cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostTapType cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostUnattach cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostUntap cost) {
            return null;
        }

        @Override
        public PaymentDecision visit(CostUntapType cost) {
            return null;
        }
    }

    // --- combat ---

    @Override
    public void declareAttackers(Player attacker, Combat combat) {
        if (!isRandom()) {
            super.declareAttackers(attacker, combat);
            return;
        }
        for (int tries = 0; tries < 20; tries++) {
            for (Card c : new CardCollection(combat.getAttackers())) {
                combat.removeFromCombat(c);
            }
            double bold = 0.3 + 0.7 * dice.nextDouble();
            for (Card c : CombatUtil.getPossibleAttackers(attacker)) {
                List<GameEntity> open = new ArrayList<>();
                for (GameEntity d : combat.getDefenders()) {
                    if (CombatUtil.canAttack(c, d)) {
                        open.add(d);
                    }
                }
                if (!open.isEmpty() && chance(bold)) {
                    combat.addAttacker(c, any(open));
                }
            }
            if (CombatUtil.validateAttackers(combat)) {
                return;
            }
        }
        for (Card c : new CardCollection(combat.getAttackers())) {
            combat.removeFromCombat(c);
        }
        super.declareAttackers(attacker, combat);
    }

    @Override
    public void declareBlockers(Player defender, Combat combat) {
        if (!isRandom()) {
            super.declareBlockers(defender, combat);
            return;
        }
        for (int tries = 0; tries < 40; tries++) {
            for (Card b : CardLists.filterControlledBy(combat.getAllBlockers(), defender)) {
                combat.undoBlockingAssignment(b);
            }
            // a block is not something anybody is made to do, so later tries block less, and then more
            double willing = tries >= 20 ? 1 : gangs ? 0.6 + 0.4 * dice.nextDouble() : 0.7 * dice.nextDouble();
            for (Card b : some(defender.getCreaturesInPlay(), Integer.MAX_VALUE)) {
                while (chance(willing)) {
                    List<Card> open = new ArrayList<>();
                    for (Card a : combat.getAttackers()) {
                        if (defender.equals(combat.getDefenderPlayerByAttacker(a)) && !combat.getBlockers(a).contains(b)
                                && CombatUtil.canBlock(a, b, combat) && CombatUtil.canBlockMoreCreatures(b, combat.getAttackersBlockedBy(b))) {
                            open.add(a);
                        }
                    }
                    if (open.isEmpty()) {
                        break;
                    }
                    // damage is divided and ordered only among several
                    List<Card> blocked = open.stream().filter(a -> !combat.getBlockers(a).isEmpty()).toList();
                    combat.addBlocker(any(gangs && !blocked.isEmpty() && chance(0.7) ? blocked : open), b);
                }
            }
            if (CombatUtil.validateBlocks(combat, defender) == null) {
                return;
            }
        }
        for (Card b : CardLists.filterControlledBy(combat.getAllBlockers(), defender)) {
            combat.undoBlockingAssignment(b);
        }
        super.declareBlockers(defender, combat);
    }

    @Override
    public List<Card> enlistAttackers(List<Card> attackers) {
        if (!isRandom()) {
            return super.enlistAttackers(attackers);
        }
        return some(attackers, between(0, Math.min(attackers.size(), CostEnlist.getCardsForEnlisting(player).size())));
    }

    @Override
    public List<Card> exertAttackers(List<Card> attackers) {
        return isRandom() ? some(attackers, between(0, attackers.size())) : super.exertAttackers(attackers);
    }

    /** Java: {@code VAssignCombatDamage}: only what tramples over creatures has to kill them first. */
    @Override
    public Map<Card, Integer> assignCombatDamage(Card attacker, CardCollectionView blockers, CardCollectionView remaining, int damage,
            GameEntity defender, boolean overrideOrder) {
        // `overrideOrder` is always true with the rules of today, so what was answered has to tell
        boolean asYouLike = attacker.equals(divides) && attacker.hasKeyword(
                "You may assign CARDNAME's combat damage divided as you choose among defending player and/or any number of creatures they control.");
        boolean over = attacker.hasKeyword(Keyword.TRAMPLE) && defender != null;
        if (!isRandom() || !overrideOrder || !over && blockers.size() < 2 && !asYouLike || blockers.isEmpty()) {
            return super.assignCombatDamage(attacker, blockers, remaining, damage, defender, overrideOrder);
        }
        Map<Card, Integer> shares = new LinkedHashMap<>();
        blockers.forEach(b -> shares.put(b, 0));
        int left = damage;
        if (over || asYouLike) {
            int needed = 0;
            for (Card b : blockers) {
                needed += asYouLike ? 0 : deadly(attacker, b);
            }
            if (needed < damage && chance(0.7)) {
                for (Card b : blockers) {
                    int n = asYouLike ? 0 : deadly(attacker, b);
                    shares.put(b, n);
                    left -= n;
                }
                int through = between(1, left);
                shares.put(null, through);
                left -= through;
            }
        }
        List<Card> all = new ArrayList<>();
        blockers.forEach(all::add);
        for (; left > 0; left--) {
            shares.merge(any(all), 1, Integer::sum);
        }
        return shares;
    }

    private static int deadly(Card attacker, Card blocker) {
        int n = Math.max(0, blocker.getLethalDamage());
        return attacker.hasKeyword(Keyword.DEATHTOUCH) ? Math.min(n, 1) : n;
    }

    // --- yes or no ---

    @Override
    public boolean confirmAction(SpellAbility sa, PlayerActionConfirmMode mode, String message, List<String> options, Card card, Map<String, Object> params) {
        if (isRandom()) {
            // whether to stop searching is only asked of someone who has just picked nothing
            return message != null && message.startsWith("Cancel Search?") || chance(0.6);
        }
        return super.confirmAction(sa, mode, message, options, card, params);
    }

    @Override
    public boolean confirmTrigger(WrappedAbility sa) {
        return isRandom() && !sa.isMandatory() ? chance(0.75) : super.confirmTrigger(sa);
    }

    @Override
    public boolean confirmReplacementEffect(ReplacementEffect effect, SpellAbility sa, GameEntity affected, String question) {
        return isRandom() ? chance(0.5) : super.confirmReplacementEffect(effect, sa, affected, question);
    }

    @Override
    public boolean confirmBidAction(SpellAbility sa, PlayerActionConfirmMode mode, String message, int bid, Player winner) {
        return isRandom() ? bid < player.getLife() && chance(0.4) : super.confirmBidAction(sa, mode, message, bid, winner);
    }

    @Override
    public boolean confirmStaticApplication(Card host, PlayerActionConfirmMode mode, String message, String logic) {
        boolean yes = isRandom() ? chance(0.5) : super.confirmStaticApplication(host, mode, message, logic);
        if (mode == PlayerActionConfirmMode.AlternativeDamageAssignment) {
            divides = yes ? host : null;
        }
        return yes;
    }

    @Override
    public boolean confirmPayment(CostPart part, String prompt, SpellAbility sa) {
        return isRandom() ? chance(0.7) : super.confirmPayment(part, prompt, sa);
    }

    @Override
    public boolean chooseBinary(SpellAbility sa, String question, BinaryChoiceType kind, Boolean defaultChoice) {
        return isRandom() ? chance(0.5) : super.chooseBinary(sa, question, kind, defaultChoice);
    }

    @Override
    public boolean chooseBinary(SpellAbility sa, String question, BinaryChoiceType kind, Map<String, Object> params) {
        return isRandom() ? chance(0.5) : super.chooseBinary(sa, question, kind, params);
    }

    @Override
    public boolean chooseFlipResult(SpellAbility sa, Player flipper, boolean call) {
        return isRandom() ? chance(0.5) : super.chooseFlipResult(sa, flipper, call);
    }

    // --- cards and players ---

    @Override
    public <T extends GameEntity> T chooseSingleEntityForEffect(FCollectionView<T> options, DelayedReveal delayed, SpellAbility sa, String title,
            boolean isOptional, Player related, Map<String, Object> params) {
        if (!isRandom()) {
            return super.chooseSingleEntityForEffect(options, delayed, sa, title, isOptional, related, params);
        }
        if (delayed != null) {
            reveal(delayed);
        }
        return options.isEmpty() || isOptional && chance(0.25) ? null : options.get(dice.nextInt(options.size()));
    }

    @Override
    public SpellAbility chooseSingleSpellForEffect(List<SpellAbility> spells, SpellAbility sa, String title, Map<String, Object> params) {
        return isRandom() && !spells.isEmpty() ? any(spells) : super.chooseSingleSpellForEffect(spells, sa, title, params);
    }

    @Override
    public CardCollectionView chooseCardsForEffect(CardCollectionView source, SpellAbility sa, String title, int min, int max, boolean isOptional,
            Map<String, Object> params) {
        if (!isRandom()) {
            return super.chooseCardsForEffect(source, sa, title, min, max, isOptional, params);
        }
        return isOptional && chance(0.2) ? new CardCollection() : cards(source, min, max);
    }

    @Override
    public Card chooseSingleCardForZoneChange(ZoneType destination, List<ZoneType> origin, SpellAbility sa, CardCollection fetchList,
            DelayedReveal delayed, String prompt, boolean isOptional, Player decider) {
        if (!isRandom()) {
            return super.chooseSingleCardForZoneChange(destination, origin, sa, fetchList, delayed, prompt, isOptional, decider);
        }
        if (delayed != null) {
            reveal(delayed);
        }
        return fetchList.isEmpty() || isOptional && chance(0.2) ? null : any(fetchList);
    }

    @Override
    public List<Card> chooseCardsForZoneChange(ZoneType destination, List<ZoneType> origin, SpellAbility sa, CardCollection fetchList, int min, int max,
            DelayedReveal delayed, String prompt, Player decider) {
        if (!isRandom()) {
            return super.chooseCardsForZoneChange(destination, origin, sa, fetchList, min, max, delayed, prompt, decider);
        }
        if (delayed != null) {
            reveal(delayed);
        }
        return cards(fetchList, min, max);
    }

    @Override
    public CardCollectionView choosePermanentsToSacrifice(SpellAbility sa, int min, int max, CardCollectionView valid, String message) {
        return isRandom() ? cards(valid, min, max) : super.choosePermanentsToSacrifice(sa, min, max, valid, message);
    }

    @Override
    public CardCollectionView choosePermanentsToDestroy(SpellAbility sa, int min, int max, CardCollectionView valid, String message) {
        return isRandom() ? cards(valid, min, max) : super.choosePermanentsToDestroy(sa, min, max, valid, message);
    }

    @Override
    public CardCollection chooseCardsToDiscardFrom(Player p, SpellAbility sa, CardCollection valid, int min, int max, DelayedReveal delayed) {
        if (!isRandom()) {
            return super.chooseCardsToDiscardFrom(p, sa, valid, min, max, delayed);
        }
        if (delayed != null) {
            reveal(delayed);
        }
        return cards(valid, min, max);
    }

    @Override
    public CardCollectionView chooseCardsToDiscardUnlessType(int num, CardCollectionView hand, String[] types, SpellAbility sa) {
        if (!isRandom()) {
            return super.chooseCardsToDiscardUnlessType(num, hand, types, sa);
        }
        CardCollectionView kind = CardLists.getValidCards(hand, types, sa.getActivatingPlayer(), sa.getHostCard(), sa);
        return kind.isEmpty() || chance(0.5) ? cards(hand, num, num) : cards(kind, 1, 1);
    }

    @Override
    public CardCollectionView chooseCardsToDiscardToMaximumHandSize(int n) {
        return isRandom() ? cards(player.getCardsIn(ZoneType.Hand), n, n) : super.chooseCardsToDiscardToMaximumHandSize(n);
    }

    @Override
    public CardCollectionView chooseCardsToRevealFromHand(int min, int max, CardCollectionView valid) {
        return isRandom() ? cards(valid, min, max) : super.chooseCardsToRevealFromHand(min, max, valid);
    }

    /** The cost of splicing is paid with that of the spell, so only what can be paid for. */
    @Override
    public List<Card> chooseCardsForSplice(SpellAbility sa, List<Card> cards) {
        if (!isRandom()) {
            return super.chooseCardsForSplice(sa, cards);
        }
        List<Card> chosen = new ArrayList<>();
        SpellAbility all = sa.copy();
        for (Card c : some(cards, between(0, cards.size()))) {
            SpellAbility more = all.copy();
            forge.game.ability.AbilityUtils.addSpliceEffect(more, c);
            more.setActivatingPlayer(player);
            if (affordable(more) && ComputerUtilAbility.isFullyTargetable(more)) {
                all = more;
                chosen.add(c);
            }
        }
        return chosen;
    }

    @Override
    public ImmutablePair<CardCollection, CardCollection> arrangeForScry(CardCollection top) {
        return isRandom() ? split(top) : super.arrangeForScry(top);
    }

    @Override
    public ImmutablePair<CardCollection, CardCollection> arrangeForSurveil(CardCollection top) {
        return isRandom() ? split(top) : super.arrangeForSurveil(top);
    }

    private ImmutablePair<CardCollection, CardCollection> split(CardCollection top) {
        CardCollection stay = new CardCollection();
        CardCollection go = new CardCollection();
        for (Card c : some(top, top.size())) {
            (chance(0.5) ? stay : go).add(c);
        }
        return ImmutablePair.of(stay, go);
    }

    @Override
    public boolean willPutCardOnTop(Card c) {
        return isRandom() ? chance(0.5) : super.willPutCardOnTop(c);
    }

    @Override
    public CardCollectionView orderMoveToZoneList(CardCollectionView cards, ZoneType to, SpellAbility source) {
        return isRandom() ? new CardCollection(some(cards, cards.size())) : super.orderMoveToZoneList(cards, to, source);
    }

    @Override
    public boolean chooseCardsPile(SpellAbility sa, CardCollectionView one, CardCollectionView two, String faceUp) {
        return isRandom() ? chance(0.5) : super.chooseCardsPile(sa, one, two, faceUp);
    }

    // --- numbers, names, colors and so on ---

    @Override
    public int chooseNumber(SpellAbility sa, String title, int min, int max) {
        return isRandom() ? between(min, Math.min(max, min + 12)) : super.chooseNumber(sa, title, min, max);
    }

    @Override
    public int chooseNumber(SpellAbility sa, String title, int min, int max, Map<String, Object> params) {
        return isRandom() ? chooseNumber(sa, title, min, max) : super.chooseNumber(sa, title, min, max, params);
    }

    @Override
    public int chooseNumber(SpellAbility sa, String title, List<Integer> options, Player related) {
        return isRandom() ? any(options) : super.chooseNumber(sa, title, options, related);
    }

    @Override
    public String chooseSomeType(String kind, SpellAbility sa, Collection<String> valid, boolean isOptional) {
        if (!isRandom() || valid.isEmpty()) {
            return super.chooseSomeType(kind, sa, valid, isOptional);
        }
        // mostly one that some card has, as there are hundreds
        List<String> there = new ArrayList<>();
        for (Card c : getGame().getCardsIn(List.of(ZoneType.Battlefield, ZoneType.Graveyard))) {
            there.addAll(c.getType().getSubtypes());
        }
        there.retainAll(valid);
        return any(there.isEmpty() || dice.nextInt(4) == 0 ? new ArrayList<>(valid) : there);
    }

    @Override
    public byte chooseColor(String message, SpellAbility sa, ColorSet colors) {
        return isRandom() && !colors.isColorless() ? anyColor(colors) : super.chooseColor(message, sa, colors);
    }

    @Override
    public ColorSet chooseColors(String message, SpellAbility sa, int min, int max, ColorSet options) {
        if (!isRandom()) {
            return super.chooseColors(message, sa, min, max, options);
        }
        List<String> names = new ArrayList<>();
        options.forEach(c -> names.add(c.getName()));
        return ColorSet.fromNames(some(names, between(min, Math.min(max, names.size()))));
    }

    @Override
    public byte chooseColorAllowColorless(String message, Card c, ColorSet colors) {
        if (!isRandom()) {
            return super.chooseColorAllowColorless(message, c, colors);
        }
        return colors.isColorless() || chance(0.15) ? MagicColor.COLORLESS : anyColor(colors);
    }

    private byte anyColor(ColorSet colors) {
        List<Byte> open = new ArrayList<>();
        for (byte c : MagicColor.WUBRG) {
            if (colors.hasAnyColor(c)) {
                open.add(c);
            }
        }
        return any(open);
    }

    @Override
    public ICardFace chooseSingleCardFace(SpellAbility sa, List<ICardFace> faces, String message) {
        return isRandom() && !faces.isEmpty() ? any(faces) : super.chooseSingleCardFace(sa, faces, message);
    }

    @Override
    public String chooseCardName(SpellAbility sa, List<ICardFace> faces, String message) {
        return isRandom() && !faces.isEmpty() ? any(faces).getName() : super.chooseCardName(sa, faces, message);
    }

    /**
     * A card in the game, if its name is one that can be chosen, and otherwise any card that there is. Forge's AI does
     * not look at what can be, and says Morphling in the end.
     */
    @Override
    public String chooseCardName(SpellAbility sa, java.util.function.Predicate<ICardFace> cpp, String valid, String message) {
        if (!isRandom()) {
            return super.chooseCardName(sa, cpp, valid, message);
        }
        java.util.TreeSet<String> names = new java.util.TreeSet<>();
        forge.card.CardDb cards = forge.StaticData.instance().getCommonCards();
        for (Card c : getGame().getCardsInGame()) {
            // a token is no card, and its name is no card name, also where the rules of something else are a token's:
            // a person chooses from the cards there are (PlayerControllerHuman.chooseCardName), which have no
            // "Spirit Token" (game 79 of the run a17)
            if (c.getRules() != null && !c.isToken()) {
                for (ICardFace face : c.getRules().getAllFaces()) {
                    if (face != null && cpp.test(face) && cards.contains(face.getName())) {
                        names.add(face.getName());
                    }
                }
            }
        }
        if (names.isEmpty()) {
            forge.StaticData.instance().ensureAllCardsLoaded();
            forge.StaticData.instance().getCommonCards().streamAllFaces().filter(cpp).forEach(face -> names.add(face.getName()));
        }
        // the effect takes no name for an answer
        return names.isEmpty() ? "" : any(new ArrayList<>(names));
    }

    @Override
    public CounterType chooseCounterType(List<CounterType> options, SpellAbility sa, String prompt, Map<String, Object> params) {
        return isRandom() && !options.isEmpty() ? any(options) : super.chooseCounterType(options, sa, prompt, params);
    }

    @Override
    public String chooseKeywordForPump(List<String> options, SpellAbility sa, String prompt, Card card) {
        return isRandom() ? any(options) : super.chooseKeywordForPump(options, sa, prompt, card);
    }

    @Override
    public String chooseProtectionType(SpellAbility sa, List<String> choices) {
        return isRandom() ? any(choices) : super.chooseProtectionType(sa, choices);
    }

    @Override
    public Object vote(SpellAbility sa, String prompt, List<Object> options, ListMultimap<Object, Player> votes, Player forPlayer, boolean optional) {
        return isRandom() ? any(options) : super.vote(sa, prompt, options, votes, forPlayer, optional);
    }
}
