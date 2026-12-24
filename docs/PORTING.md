# Adding cards

How to make more cards playable, alone or with several people working side by side.

## Java decides

Never work out from the rules of Magic, from card text or from memory what a card does. Read what
Forge's Java does and do the same, including the order in which things happen and what is asked of
whom. If Java looks wrong, copy it anyway and say so in your report.

Where to look, under `forge-game/src/main/java/forge/game`:

| For | Read |
|---|---|
| an effect (`DB$ Surveil`) | `ability/effects/SurveilEffect.java`; the map is in `ability/ApiType.java` |
| parameters all effects share | `ability/SpellAbilityEffect.java`, `ability/AbilityUtils.java` |
| `Count$...`, `Defined$ ...` | `ability/AbilityUtils.java`, `card/CardFactoryUtil.java`, `player/PlayerProperty.java` |
| filters (`Creature.YouCtrl`) | `card/CardProperty.java`, `ForgeScript.java` |
| triggers, replacements, statics | `trigger/`, `replacement/`, `staticability/` |
| keywords | `keyword/`, `card/CardFactoryUtil.java` (most become ordinary triggers and abilities) |
| costs and mana | `cost/`, `mana/`, `spellability/`; what Forge's AI does in `forge-ai`, `ComputerUtilMana.java` and `AiCostDecision.java` |
| moving cards, state-based actions | `GameAction.java` |
| turns, combat | `phase/PhaseHandler.java`, `combat/` |

## Nothing is ignored

`lower.rs` refuses a card if any parameter was not read, or a value is not understood. Keep it that
way. Only read a parameter once the engine does what it says. If some values work and others do not,
return an error that names the value. A card that is refused is fine; one that is played wrong is not.
Parameters only Forge's AI or its UI uses belong in `is_cosmetic`, after checking in Java that nothing
else reads them.

## Where code goes

- A new effect gets its own file in `crates/forge-engine/src/effects/`, with its data, how it is read
  and what it does. `fight.rs` is the model. Related effects share a file. Add one line to
  `FAMILIES` in `effects/mod.rs`.
- Triggers are `Event` in `rules.rs`, read in `lower.rs` and matched in `events.rs`.
- A cost is a list of `Pay` parts in Forge's order, read in `lower/costs.rs` and paid in `pay.rs`.
  `cost.rs` has what changes costs, `mana.rs` finds the mana. Pay through `Game::pay` with a `Bill`
  that says what it is for; what was paid ends up in `Ctx::paid` and `Ctx::spent`.
- A keyword that Forge turns into ordinary abilities in `CardFactoryUtil` can be read from the same
  lines with `made_up` in `lower/extras.rs`.
- Filters are `Prop`, amounts are `Count`, references are `Defined`: `rules.rs`, `lower.rs`, `chars.rs`.
- `Card::whole` is a card with all its faces and `Card::printed` the face that counts now; `faces.rs`
  turns them over. Other ways to cast a card are `AltCast`, read and offered in `ways.rs`. An effect
  that lets a player cast something while it resolves goes through `effects/play.rs`.
- If a group of keywords or statics needs more than a few lines, give it a file too.
- Replacement effects are an `Occasion` (what a script waits for) and a `What` (what is about to
  happen) in `replace.rs`. Whatever can be replaced has to ask `Game::replace` first, so anything that
  moves cards, deals damage, changes life or puts counters takes `io` and returns a `Result`.
- `CantX`, `MustX` and similar statics are `Rule` in `statics.rs`.
- What a resolved spell leaves behind is a card in the command zone, made by `Game::add_effect`. How
  long that and any other change lasts is a `Duration`, and `Game::until` in `lasting.rs` says what
  ends it.
- Events go through `Game::happen`. Their triggers are found and put on the stack later, when Java
  does it: see `triggers.rs`.
- Most events are only `Happened::Watched` with a `TriggerType`: what they are about is listed in their
  `Cause` under Java's `AbilityKey` names, and a trigger asks about that with `Test`s. A new one needs a
  line in `keys` and `watched` in `watched.rs` and a call to `happen_watched`.
- What one effect or one part of a cost moves is collected in `Game::table` for "one or more cards"
  abilities, until `moves_event`.
- Counters go through `Game::put_counters`, all those of one effect at once, and come off with
  `remove_counters`.
- `Card::rules` and `Card::now` are what a card is now; `Card::printed` is what it says. Whatever
  changes that is a `What` in `layers.rs`, where `Game::refresh` applies all of them in Java's order.
  A spell or ability that resolves uses `Game::alter` with what `Game::until` says about its
  `Duration$`; static abilities say it with `Modifiers`, read in `continuous.rs`.
- Give cards abilities with `Lower::granted`, `gain_ability`, `gain_trigger` and `gain_static`. A
  keyword that can be printed can then also be given.
- Keywords that Java turns into script lines are written as those lines in `keywords.rs`.
- What a card decides as it enters (`Enters`, such as devour) is part of `Casting`, so that a keyword can give it to a
  spell that is on the stack: `choose_entries` adds what the spell has then to what is printed.
- A sub-ability that another effect runs on its own (`WinSubAbility$` of `FlipCoin`) gets no targets from anybody, as
  in Java (`SpellAbility.setupTargets` only goes through `SubAbility$`): use `Lower::nested_untargeted` for those that
  Java lets have a `ValidTgts$`, and `Lower::nested` for the rest.
- What each player chose with `ChooseCard` and `ChosenMap$` is `Chosen::by_player`, in the order of the players.
  `CopyPermanent` with `Defined$ ChosenMap` and `PutCounterAll` with `AmountByChosenMap$` read it.
- What happened before now is in `annals.rs`: in this turn, in the last one and in the whole game. Counts
  look back with `Past`, filters for players with `PlayerPastStat`.
- What only one or two cards ask for has a list of its own, so that the long ones stay readable: static
  abilities are a `Quirk` (`quirks.rs`), filters a `Look` at a card (`looks.rs`) or `PlayerIs`
  (`players.rs`), counts a `Tally` (`tallies.rs`), and effects without data are in `effects/plain.rs`.
- A parameter that Java reads nowhere on such a line goes into `UNREAD` in `lower.rs`, after a search
  through `forge-game` for both the parameter and the effect. Say there what it changes if Java is wrong
  about the card.
- Game state is plain cloneable data. Every decision of a player is a pick from a list.
- A script is translated once, before the game. An ability that runs itself again, as Java finds an SVar by name each
  time (Discord, Lord of Disharmony: its effect's ability ends in an `ImmediateTrigger` that runs the ability that made
  the effect), gets a reference that `Lower::running` fills in once the translation around it is done
  (`effects::Again`). Nothing else changes: it is only used where the translation would never end.

Others are changing the same files, so add to lists rather than reordering them, and leave code that
you do not need to change alone.

## The loop

Set these once. `FORGE` is the checkout, which nobody may change.

```
export FORGE_RES=$FORGE/forge-gui/res
target/release/forge playable --names > target/known.txt     # before you start
```

1. `forge playable -v` counts what is missing. `forge playable --for 'effect Surveil'` lists the cards
   that wait for it and what else they need. Take what unlocks the most first.
2. Read the Java, look at how real scripts use it (`grep` in `$FORGE_RES/cardsfolder`), then port it.
3. Record new games in which half of each deck is your new cards, with a seed nobody used before:
   `tools/lockstep.sh $FORGE $FORGE_JAR 300 SEED target/known.txt`
   Only one recording runs at a time on a machine, so this can wait a while. With `COMMANDER=1` in
   front everybody has a commander, and with `PLAYERS=4` there are four players. Cards about either
   are proven in such games. With `PLANECHASE=1`, or a line `# planechase` in the known list (the only way
   `pc record` can say it), everybody has a planar deck and it is a game of Planechase; the planes among the new
   cards are in those decks.
4. Each difference is a bug here until the Java source shows otherwise. Find the reason in Java; do
   not adjust until it fits. If the replay needs to know something, `tools/lockstep/Record.java` can
   write it down and `crates/forge-cli/src/lockstep.rs` read it. `AI_ODDITY` is only for Forge's AI
   breaking Forge's own rules, shown in the Java source. Never use it to hide a difference.
   Every one needs a line in [AI_BUGS.md](AI_BUGS.md) in the same commit: our own AI will be written
   from that list. Other mistakes of Forge's AI that you notice go there too. `RECORDER_FAULT` is for what only our
   recorder makes Java do. Such games are no matches, and the recorder has to be repaired.
5. The last lines say how many new cards were used in games that match. Cards that never came up are
   untested. Record more games with new seeds until new games show nothing new, and say what is left.
   Forge's AI never plays some cards and never uses others in some way. `DECIDES=random` in front of
   `tools/lockstep.sh` has Java play anything its rules allow instead, and `DECIDES=mixed` gives each
   side one kind of player. Nothing such a player does is an excuse for a difference. Unlike Forge's AI, the random
   player also uses abilities of effects in the command zone, such as the copies that Discord, Lord of Disharmony lets
   its controller cast. `OFFERS=true` compares what could have been done as well, see below.
   For what still never comes up, write a test in `crates/forge-engine/tests`, with the outcome taken
   from the Java code.
6. `forge exercised RECORDINGS...` counts the playable cards that were used in a matching game: by a
   random player, only by Forge's AI, or by nobody. Only the first have been compared in more than one
   way. With `--random`, `--only-ai`, `--used` or `--unused` it lists them. `--random` and `--used` make
   a list that can stand in for `target/known.txt`, so that the next decks are full of the other cards.

Something can be read and then make no difference, and the card still counts as playable. Two commands
find that: `forge idle` lists the parts of scripts that can be left out without changing what is made of
them, and `forge proven DIR...` replays recorded games and lists the building blocks, such as a property in
a filter, that were never seen to do anything. Most of what they list is harmless. Look at what is yours.

A card can also count as playable and never be offered, as Animate Dead was: its target was looked for in the
wrong zone. `forge offered` puts every playable card, or those in a file of names, among permanents and cards of
all kinds and lists the cards and activated abilities that nobody is ever allowed to use. What is left on that
list should need something that is not there, such as seven Officers.

Equal states and equal choices do not show what could have been chosen. With `OFFERS=true` in front of
`tools/lockstep.sh` the recorder also writes down everything that a person could play, activate, attack with or
block with in Java, and `forge lockstep` compares that both ways. "only Java can" is something that nobody can
do here, "only here one can" something illegal that is allowed here. Both are bugs until the Java source shows
otherwise, although they do not count as a difference of the game. `HAND=25` gives players more cards at once,
so that each state compares more of them. What attackers or blockers have to meet together is compared as well:
the recorder tries out some attacks and blocks each time and writes down whether a person could declare them.
Left out are mana abilities and whether a person could pay where Forge's AI finds no mana, or where what it
says cannot be trusted: such a line says `mana`, and only whether the rest is allowed is compared.

"Matches Java completely" only speaks for what is compared. Corrupt a line of a matching recording and replay it
to see whether something is. Recordings have a `version` line since version 2. Only those have types and colours,
counters outside the battlefield, phased-out cards, what is attached to a player, the state after somebody has won,
what each trigger is about, and out of how many something was chosen. Older ones match without any of that. What
cards remember is written down (`keeps`) but not compared yet.

A unit test shows that the code does what you meant, not that Java does. Paradox Haze was written down as a card
that never triggers, with a test for it, because the counter in `PhaseHandler` was read without the order in which
things happen. Five recorded games had the trigger. Record what you only know from reading.

The replayer counts lines that it does not know instead of stopping, so a new line in the recorder needs no new
version. `tools/lockstep/RecordTest.java` checks that the recorder writes down again what it has taken back.

Some rules rest on the Java source alone, because no recording can show them yet:

- Attacks on several players trigger in the order of `Combat.getDefenders` (`PhaseHandler`), whoever was
  declared first. A recording does not say which of several equal triggers is about which player, and a random
  player puts its triggers on the stack in any order. So a game in which one player has such triggers for
  several players at once can differ in `combat:` without anything being wrong here. Recordings since version 2 say
  it in their `about` lines, and their triggers are put in the same order.

After a change to attacking or blocking, `tools/combats.sh $FORGE $FORGE_JAR 5000 SEED` asks Java about some 70,000
declarations on random boards full of cards that have rules about it, without playing a game. What is allowed is
decided in `declare.rs`, which follows `AttackConstraints` and `CombatUtil.validateBlocks` step by step, so compare it
with those first. The boards have no bands, no battles and at most three players.

## Known differences

What is not yet as in Java, and what it would take to see it.

| What happens here | What Java does |
|---|---|
| Replacement effects of permanents judge a move by the battlefield before the part of the effect that moves it, as collected in `Game::table` (`Game::replacers`) | So does Java if that part has a `CardZoneTable`. A move without one falls back on `Game.getLastStateBattlefield` (`GameAction.getLastState`), which is the battlefield before the whole spell or ability resolved (`MagicStack.resolveStack`). An earlier part that took away a permanent with a replacement effect would show it |
| `setARN`, `setATQ` and `setHML` (City in a Bottle, Golgothian Sylex, Apocalypse Chime) ask for the editions of the printed card | `CardProperty` looks for the editions of the name that the card has at the moment. Something has to give it the name of a card of another edition |
| Every token has a black border (Ass Whuppin', Border Guardian, Spatula of the Ages) | `TokenInfo.getProtoType` finds an edition for it, beginning with that of the card that made it, and takes its border |
| A card has the border of its newest edition, whatever the deck list says | `Card.borderColor` takes the printing that is in the deck |
| Karn Liberated's new game gives back Attractions and Contraptions as they were, in a new order | `Player.initVariantsZones` makes new ones |
| A card is picked at random out of all cards (Rootha, Ardent Artisan; Change the Narrative), and the engine cannot play it yet: another one is picked. This shrinks with every card that becomes playable | `ChooseCardNameEffect` takes any face of any card, `CardDb.streamAllFaces` |
| The text of a card stays as it is, and the log says so, if it cannot be translated with the changed words (Magical Hack and the like). That is so for 191 of 86,050 changes that were tried on all playable cards: colours, basic land types and the creature types of each card | `AbilityUtils.applyTextChangeEffects` writes whatever comes out into the parameters, see the next table |
| A person who has no legal block at all can go on with any that breaks no restriction (`Game::allow_blocks`). It happens to a creature that has to block and cannot do so without two others, or that has to block what attacks another player | It refuses every declaration, also none at all, so nobody could go on there. This is on purpose, `tools/combats.sh` counts such boards |
| "With the same name as the targeted creature" is about the name it had when it left, also if it was a copy only for as long as something was attached to it: Eradicate on a creature with Dinosaur Headdress (seed 3111000, game 60) | What is attached comes off as the creature leaves, which ends the copy, and then the name counts that is printed on it |
| Every player is asked for the two colors of each Cryptic Spires before the game (`Game::mark_colors`), unless `Card::marked` is set already. That is something a deck can carry, so a user interface has to ask for it as the deck is built or before the game | Only computer players are asked (`GameAction.runPreOpeningHandActions`). A person's deck has the colors with the card (`PaperCard.getMarkedColors`), and without them the land makes colorless mana |
| Psychic Rebuttal copies the spell that the countered card has where it is now, without targets or X. A split card has none as a whole, so nothing is copied | `AbilityUtils.getDefinedSpellAbilities` copies every spell ability of the remembered card (`CardState.getSpellAbilities`). For cards with flashback that was one copy in each of 133 recorded resolutions (seeds 98200 and 98250); for a split card it would be both halves, which no recording has shown yet |
| A static triggered ability of a spell belongs to whoever cast it, even if the spell has left the stack before the ability runs: Approach of the Second Sun, cast with Talent of the Telepath and put into the graveyard with the other revealed cards (seed 3110000, game 168) | `TriggerHandler.runWaitingTrigger` asks who controls the card by then, and in a graveyard that is its owner |
| Each attacker that deals combat damage is asked whether something turns it face up (Illusionary Mask) before any of them assigns its damage, and then each blocker before the blockers assign theirs | `Combat.assignAttackersDamage` asks each attacker right before it assigns its damage, and `assignBlockersDamage` each blocker. That only differs if a creature that is turned face up changes how another one assigns its damage |
| A creature that Illusionary Mask turns face up as it attacks, and that dies right after attackers are declared, has its abilities for leaving the battlefield: Sadistic Augermage with a -1/-1 counter (seed 99260, game 67) | State-based actions look at the battlefield as it was when it was last copied (`Game.copyLastState`, at the end of each decision at priority and as something resolves), and declaring attackers copies nothing. There the creature was face down and had no abilities. Copying that would mean keeping such a copy of the battlefield here at the same points |
| Discord, Lord of Disharmony that is exiled to pay for the copy its effect lets somebody cast (Necrotic Fumes) is no longer imprinted, so the ability is not copied | The effect's static trigger that forgets Discord waits until the ability has resolved, and `OriginalHost.inZoneBattlefield` still finds the card that left, so the ability is copied, and the next effect imprints Discord in exile (seed 99300, game 8). Static triggers here run at once |
| Thoughtsteal Sprites offers "Vendilion Clique" from its spellbook | Its script says "Vendillion Clique", which no card has. `DraftEffect` then throws a NullPointerException one time in five and the game stops. The user decided on 2026-12-17 not to copy a crash |

Night Shift of the Living Dead and Xenosquirrels, which change a die after it was rolled, are played as their text
says, and not as `RollDiceEffect.rollDiceForPlayer` does it. Two things there are different, both from reading only:
whoever picked a die is asked again until they pay, so a game with Forge's AI never goes on, and a die that was changed
is gone from the list that `SubsForEach`, `UseDifferenceBetweenRolls` and `StoreResults` use. Here a player is asked
once for each of the cards, and the die stays. No recorded game can have these two cards.
Monitor Monitor, which rolls dice again, has neither problem, but Forge's AI and random players never pay for it.

## Booster draft and sealed

`forge_app::limited` opens the same packs as Forge for the same seed (all 201 sets, `tools/limited/compare.sh`).
Rulings that are worth knowing:

| Forge does | Here |
|---|---|
| The cards of a print sheet come in the order of Java's `ConcurrentHashMap` (the hash of a `PaperCard`), so the order of packs depends on it | `java::Chm` goes through them in that order, so a seed gives the same pack |
| A request in an edition's sheet that finds no card (a name with a space at its end) is a placeholder that is left out of the sheet but has its place in the pool | The same: it changes the order of the sheet |
| Conspiracies, planes and schemes are in a card database of their own, and boosters made from "every card" do not have them | The same (`Rec::variant`) |
| `.rnk` files that rank the same set (`one.rnk` has cards of KHM, NEO, SNC and DMU) are read in the order the system lists them, and the last wins | The file named like the set wins |
| The last packs of a cube | Forge deals the cards that are left again when there are fewer than a pack has, and puts every card back when the cube is not `Singleton`. Here a card that was dealt has left the cube (decided by the user, 2026-12-19): never more copies than it has. A cube with a few cards too few gives packs that are all a card smaller, and one with fewer lets in fewer players |
| Draft effects of cards (Cogwork Librarian, Agent of Acquisitions, Canal Dredger and the rest) | Left out; the card is a card. A draft of Conspiracy and Conspiracy: Take the Crown therefore picks differently from Forge's |
| Commander drafts (`DraftType=Commander`), fantasy blocks, blocks with a choice of premade packs (`Meta-`), import of a cube by address, Winston draft | Left out |
| The computers' picks and decks are as Forge's, but see docs/AI_BUGS.md for what is better here | |

## Cards that wait

Cards from the list of single pieces that are still refused, because each needs something of its own that no other
card here asks for. None of them is impossible.

| Cards | What it would take |
|---|---|
| Raging River | Piles of blockers, which it keeps as imprinted cards on effects it finds by name |
| Urza, Academy Headmaster | `GenericChoice` whose sixty choices have targets of their own, and one of them at random |
| Master of the Wild Hunt | `DividerOnResolution$`: damage that another player divides as if it were combat damage |
| Herald of Leshrac | A cost that is paid by gaining control (`CostGainControl`) |
| Killing Wave | `LoseLifeMap$`: several players lose life as one event for "whenever one or more" |
| Ashiok, Wicked Manipulator | Paying life replaced by exiling from the library, for part of a cost (`NotDefinedReplacedSimultaneousETB`) |
| Conundrum Sphinx | A named card for each player. Here a card has the names that were chosen for it |
| Martyrdom | `TransferActivator$`: an ability that somebody gives away but only they can use |
| Thromok the Insatiable | `Devour:X` where X is what it has devoured |
| Wall of Shadows | Asks for the words in `ValidTgts$`, which are gone once they are read |
| Gutmorn, Pactbound Servant | A trigger whose controller is named by `TriggerController$` and that has conditions as well |
| Backdraft | The damage that a spell, kept as a copy, dealt this turn |

## Java bugs we fixed

Java is the spec for everything that its code does as the rules mean it. Where its code breaks the Comprehensive Rules or
the Oracle text of a card, the engine here does what the rules say. At the place where it took the other path than Java's
code does, it sets `Game::java_bug` (`Game::java_mistake`, only where the result can differ from Java's). The replay of a
recorded game notes that, and if the game differs from Java's from there on, it is counted under "match until Forge's known
mistake" with the name of the mistake, and not compared any further. A game where that place was passed and nothing differs
keeps being compared to the end. There is no switch that brings Java's behaviour back.

An entry needs a recorded game that shows it, or a small Java test that runs the code. Reading the source is not enough: one
entry that came from reading alone turned out to be wrong. Mistakes of Forge's AI belong in [AI_BUGS.md](AI_BUGS.md).

| What Java does | What we do, and the rule | Seen |
|---|---|---|
| Any number of counters of any kind are removed, and more count as removed than there were: three +1/+1 counters can be chosen as three, then two, then one. Eventide's Shadow draws that many cards. `CountersRemoveEffect.removeAnyType`, line 255: `tgtCounters.remove(chosenType)` is called on a `Multiset` and takes away one, not all of the kind | Each counter is removed once, and a kind that was chosen is not offered again (CR 122.1; "remove any number of counters") | Seed 6103600, games 62, 68 and 107 |
| Two effects of The Moment end at once, and the second one remembers what the first one gave back. It sends that away again, for good, if Forge's AI controls them; if a person does, everything comes back. A static trigger is played with `PlaySpellAbility.playAbility` for a person, which ends with `unfreezeStack`, and with `ComputerUtil.playNoStack` for the AI, which does not | Everything comes back, whoever decides (CR 603.3: it triggers at once). Only the replay of Forge's AI (`Agent::settles_triggers`) notes where that differs | Seed 3110000, games 106 (a person) and 110 (the AI) |
| Grip of Chaos can make a triggered ability its own target. It then asks and does nothing instead of fizzling. `SpellAbility.canTargetSpellAbility` takes the ability out of its `WrappedAbility` before `this.equals(topSA)`, but `this` is still the wrapper | No ability is its own target (CR 115.5) | Seed 6104200, game 237 |
| "Battle Cry" with a capital C has no trigger. Only Syr Joshua and Syr Saxon gives it with that spelling. `CardFactoryUtil`, line 678, looks for `keyword.equals("Battle cry")` | It has battle cry (CR 702.91a). The spelling is read as the word, where the scripts are read | Seed 7370000, game 567: two of them attack together in turn 8, one with another creature in turn 10. Nothing triggers and every attacker keeps its size |
| Brazen Bluff always exiles the spell, although its controller may say no. `ChangeZoneEffect.removeFromStack` does not look at `Optional$` | Its controller is asked, and says no (Oracle text: "may exile it"). A replay answers yes, as Java acts | Seed 7380000, games 191 and 274 of the first run of 360 |
| What leaves the battlefield is turned to its front before replacement effects look at it. "If a creature would die" does nothing for a Dragon-Kami's Egg, whose front is a Saga, although the Egg is a creature. `GameAction.changeZone`, where `setState(CardStateName.Original)` comes before `ReplacementType.Moved` | The replacement effect sees what it was on the battlefield (CR 700.4) | In recordings |
| A card that is discovered and must not be cast, for example because of Drannith Magistrate, is offered anyway. Whoever says yes leaves it in exile instead of getting it into the hand. `DiscoverEffect` | It is still offered, as with Weathered Runestone: saying yes starts nothing, and a card that was not cast is put into the hand (the rule for discover) | In recordings |
| What was exiled with a card still counts after its owner has lost and it has left the game, for example for River Song's Diary. `Game.onPlayerLost` takes such cards out of what others remember, but not out of `Card.exiledCards` | It does not count (CR 800.4a: what a player owns leaves the game with them) | In a recording |
| AWOL only exiles the creature and does not remove it from the game. `RemoveFromGameEffect` is given the target as it was on the battlefield. `GameAction.changeZone` has made another `Card` for exile, and that one stays there | It is removed from the game, as the card says: "Exile target attacking creature. Then remove it from the game" | Seed 8140000, game 328 |
| A token that is a copy never finds what it has stored on itself. Bell Borca, Spectral Sergeant notes the greatest mana value that was exiled; a token copy of it has the number of the card that was copied, or 0 if that was no card in the game. The abilities of the copy keep the `CardState` of the original, as `CardState.resetOriginalHost` only changes it if they came from the prototype of the token. `CardTraitBase.getSVar` looks there first, and `StoreSVarEffect` writes to the token | The token finds what it stored (a token is its own object, CR 111.1) | Seed 6106700, game 140 |
| Subversive Acolyte has no creature type left after it "becomes a Human Cleric". Its script has `Types$ Human Cleric` with a space instead of a comma. `CardType.addAll` takes that for one type, which no list has, and forgets it | It becomes a Human Cleric, as the card says. The typo is read as two types where the scripts are read | Seed 1160000, game 100 |
| Tokens that are made together end each other's effects. As soon as one of them leaves the battlefield, everything is over that should last until one of the others does: what an ability of the other token has exiled comes back, a copy of it ends (Zygon Infiltrator), and if it was the Ring-bearer, it is not any more. `CardCopyService.copyCard` passes on the list of `getLeavesPlayCommands` itself, not a copy of it, and all these tokens are copied from one card | Each token is its own object (CR 111.1, 400.7), so only its own leaving ends what lasts until it does | Seed 6106300, games 156 and 168 |
| Replacing the creature type Bat also changes "Battlefield" in the scripts. Wingnut, Bat on the Belfry gets triggers that work in the zone "Elftlefield", which is none. `AbilityUtils.getReplacedText` only asks that a word begins there, not that it ends (although its comment says "use word boundaries") | A word is replaced where it is a word (and in a keyword such as Forestwalk or Plainscycling, as Mind Bend has it, CR 612) | Shown by calling `Card.addChangedTextTypeWord` in Java |
| A card that asks for one of several additional costs is cast without any of them if it is face down in exile. Disruption Protocol then costs only its mana. `PlaySpellAbility.playSpellAbility` turns the card up after `GameActionUtil.getAdditionalCostSpell` has asked it for its keywords | It is asked as it is cast, face up on the stack (CR 601.2b) | Seed 7400000, game 187: cast from exile with Gonti, Night Minister, with {U}{U} paid and nothing tapped |
| A creature that Illusionary Mask lets its controller cast face down still asks for its additional costs. Surtland Elementalist has to reveal a Giant or have {2} paid, and is not cast if neither can be done; the effect of the Mask stays in the command zone anyway. `PlayEffect` casts it with `CardFactoryUtil.abilityCastFaceDown` while the card is face up in the hand, and `GameActionUtil.getAdditionalCostSpell` asks that card | A face-down spell has no additional costs (CR 708.2) | Seed 99200, game 53: the face-down spell goes on the stack, {2} is asked and not paid |
| Tempt with Mayhem copies nothing if every opponent declines, although it says that you copy the spell once anyway. `AbilityUtils.playerXCount` returns 0 if there are no players, before the `/Plus.1` of the script | You copy it once (Oracle text) | Seed 7400000, game 56: the opponent says no, and the stack has only the first spell |
| Lupine Harbingers gets a +1/+1 counter for every turn that its controller has begun, and not only for those since it was foretold. `BookkeepingEffect` notes the number under `Card.getName()`, which is empty by then because the card is face down in exile. `NotedNumber` asks for Lupine Harbingers and finds 0 | The number is noted as it is foretold, and only the turns since then count (Oracle text) | Seed 7420000, games 48, 72, 91 and 162 |
| A permanent that became a copy of another gives abilities that say "ORIGINALHOST" about the card it copied. A Masterwork of Ingenuity that copied Shuriken gives its creature an ability that unattaches the other Shuriken, wherever that is attached, deals damage with it and gives it away. The copied static keeps the `CardState` of the card it was copied from (`CardTraitBase.copyHelper`), and `getOriginalHost` is that card. Only tokens get theirs back (`CardState.resetOriginalHost`, for their prototype) | It is about the permanent that gives the ability (CR 707.2) | Recordings `rec-unused2`, game 238: the creature with the Masterwork pays with the Shuriken that the opponent controls |
| Interplanar Tunnel and Pools of Becoming do not put what they find on the bottom of the planar deck. The cards that are not planes go to the top, and so do the four planes that were found and not chosen, in the opposite order of how they were found. Spatial Merging and Norn's Seedcore do put the rest on the bottom. `ChangeZoneEffect.changeHiddenOriginResolve` ends in `moveTo(destination, card, 0, ...)` for every zone but the library, the battlefield and exile, so `LibraryPosition$ -1` is not looked at. `DigUntilEffect` moves the found ones with `FoundLibraryPosition$` and puts them one by one on top | What the cards say goes on the bottom does: Interplanar Tunnel's rest in a random order, the four planes that were found and not chosen with it (its script only remembers the cards that are not planes, so these are moved by the engine), and the three cards of Pools of Becoming | Seed 97000, game 112 |
| Mount Keralia deals no damage when it is walked away from: the trigger counts the pressure counters on the plane in the planar deck, a new card that has none. `Player.leaveCurrentPlane` runs `PlaneswalkedFrom`, and `GameAction.changeZone` makes a new `Card` for the planar deck, which `CardCounters.PRESSURE` of the host finds when the trigger resolves | It deals damage for the counters that it had (CR 603.10a: it looks back in time) | Seed 97000, games 157, 165 and 183; seed 97200, game 348; rec-p6200, games 7, 15 and 61 |
| Norn's Seedcore planeswalks to every plane that it ever found, not only to the new one, and a plane that is face up already is turned up again by a new card whose owner controls it until the turn changes. Its script never clears what `DigUntil` remembers (`RememberFound$` without a `Cleanup`), and `Player.planeswalkTo` moves each card to the command zone once more. When this is copied for a test run, the next difference is who controls such a plane after a turn changes (Java's `Player.currentPlanes` keeps the old card for some of them and gives only that one to the next planar controller: The Bean stays with its owner in game 234, The Matrix of Time does not in game 261); the rule for which is not worked out, and the engine does not copy any of it | It planeswalks to the plane that it found now ("planeswalk to it") | Seed 97200, games 147 and 256; seed 97400, game 234 |

## Suspected bugs in Java

Rulings that are copied as they are, because Java is the spec, but that look like mistakes in it and that are not fixed. Fixed
ones are above.

None at the moment.

Closed on 2026-12-24: triggers of an effect whose player has lost, such as Garruk, Curse Breaker's −4 after its
controller loses. Java leaves them in `MagicStack`'s simultaneous list for ever
(`chooseOrderOfSimultaneousStackEntry` skips a player who is out), so they never go on the stack. The engine drops them.
The result is the same, and it is what the rules say: a triggered ability that would be controlled by a player who has left
the game isn't put on the stack (CR 800.4d).

## Refused for a reason

Read this before you try these again.

Left out by the user's decision on 2026-12-17, for now, together with Planechase, Archenemy, Vanguard,
Conspiracy and ante: the cards that planeswalk or roll the planar die (the five Paths, Start the TARDIS, TARDIS,
Susan Foreman, Fractured Powerstone, Ichor Elixir), which do nothing without a planar deck; the three that play a
game within the game; and the Un-cards that open boosters or come in several versions (Booster Tutor, Ersta,
Friend to All, Everythingamajig, Garbage Elemental, Sly Spy). The reasons for most of them are below. Every other
card is to be played.

- Enter the Dungeon, Shahrazad and The Countdown Is at One play a game within the game (`SubgameEffect`). It needs a
  second `Game` with libraries of the first one, all its players asked in it, and the cards back afterwards, and the
  recorder and the replayer know one game at a time. For three cards that is too much.
- Everythingamajig, Garbage Elemental and Sly Spy have several versions with other abilities under one name
  (`CardRules.getSupportedFunctionalVariants`). Which one is meant is only in the printing that a deck list names, and
  decks have no printings here.
- Booster Tutor opens a booster of any edition (`MakeCardEffect` with `Booster`), and Ersta, Friend to All can make a
  Booster Tutor. `BoosterGenerator` needs the rarities, print sheets and slots of every edition, and draws by its own
  rules.
- North Star asks whether mana may be spent as if it were of any type each time Java looks whether something can be
  paid, not once (`StaticAbilityManaConvert`, which calls `confirmStaticApplication`). How often that is depends on how
  Java looks for payments, and the planner here looks in another way. Seed 98100 shows what that means: 53,023 such
  questions in 200 games, each answered at random by a random player. Each one first makes the effect forget its card
  and then, with yes, remember the card of the spell it was asked about (`ForgetOnCast$ Card.IsRemembered` ends the
  effect when that card is cast). So which spell uses it up is whichever Java looked at last before the cast. To copy
  that, every place where Java checks whether a spell can be paid would have to ask here too, in the same order.
- Piracy lets a player tap the lands of others for spells (`GameActionUtil.getAlternativeCosts`), and Shaman's Trance
  lets one play cards from all graveyards as if they were the player's own (`SpellAbilityRestriction`, and two places in
  `StaticAbilityContinuous`). Whose land or card it is counts in many places here: the planner in `mana.rs`,
  `Game::ways`, and every permission to play something from a graveyard. That is much work for one card each.

## Done

- Bring in the newest `main` (`git merge main`) and solve the conflicts, keeping both sides' work.
- `tools/check.sh RECORDINGS` passes, where `RECORDINGS` are games that matched before. Before a push it is
  `tools/check.sh RECORDINGS full`, which also replays the older games that `tools/pack.sh` has packed. A recorded
  game that shows a fault of ours gets a line in `tools/lockstep/faults.txt`, so that it is always replayed.
- New games recorded after the merge show no difference you have not explained.
- Commit with explicit paths, never `git add -A`, `git add .` or `git commit -a`. Look at
  `git status --short` first.
