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
- Game state is plain cloneable data. Every decision of a player is a pick from a list.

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
   are proven in such games.
4. Each difference is a bug here until the Java source shows otherwise. Find the reason in Java; do
   not adjust until it fits. If the replay needs to know something, `tools/lockstep/Record.java` can
   write it down and `crates/forge-cli/src/lockstep.rs` read it. `AI_ODDITY` is only for Forge's AI
   breaking Forge's own rules, shown in the Java source. Never use it to hide a difference.
   Every one needs a line in [AI_BUGS.md](AI_BUGS.md) in the same commit: our own AI will be written
   from that list. Other mistakes of Forge's AI that you notice go there too.
5. The last lines say how many new cards were used in games that match. Cards that never came up are
   untested. Record more games with new seeds until new games show nothing new, and say what is left.
   Forge's AI never plays some cards and never uses others in some way. `DECIDES=random` in front of
   `tools/lockstep.sh` has Java play anything its rules allow instead, and `DECIDES=mixed` gives each
   side one kind of player. Nothing such a player does is an excuse for a difference. `OFFERS=true`
   compares what could have been done as well, see below.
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

## Where Java looks wrong

Copied all the same, because Java decides. Paths are under `forge-game/src/main/java/forge/game`.

- "Battle Cry" with a capital C has no trigger: `card/CardFactoryUtil.java` 678 looks for
  `keyword.equals("Battle cry")`. Only Syr Joshua and Syr Saxon gives it with that spelling.
- Brazen Bluff always exiles the spell, although its controller may say no:
  `ability/effects/ChangeZoneEffect.java`, `removeFromStack`, does not look at `Optional$`.

## Refused for a reason

Read this before you try these again.

- Pin Collection and Clandestine Chameleon have the abilities of stickers on other cards
  (`GainsStickerAbilitiesOf`). From reading the source,
  `GameAction.checkStaticAbilities` makes new `Trigger` objects for those each time
  it runs, and `TriggerHandler.registerActiveTrigger` tells triggers apart by their id. So the same
  ability is there several times, and triggers several times, until `resetActiveTriggers` starts over. How
  often depends on how many of these calls happened in between. To play it as Java does means to copy each
  place that calls either of them.
- Night Shift of the Living Dead, Xenosquirrels and Monitor Monitor change a die after it was rolled. From
  reading `RollDiceEffect.rollDiceForPlayer`: who picked a die to change for the first two is asked again until they
  pay, so Java never gets any further with a player who does not want to, and `payCostDuringRoll` of Forge's
  AI always refuses. A die that was changed is also gone from the list that `SubsForEach`,
  `UseDifferenceBetweenRolls` and `StoreResults` use, which can leave it empty. There is nothing sound to compare with.

## Done

- Bring in the newest `main` (`git merge main`) and solve the conflicts, keeping both sides' work.
- `tools/check.sh RECORDINGS` passes, where `RECORDINGS` are games that matched before.
- New games recorded after the merge show no difference you have not explained.
- Commit with explicit paths, never `git add -A`, `git add .` or `git commit -a`. Look at
  `git status --short` first.
