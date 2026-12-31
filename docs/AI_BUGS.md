# What Forge's AI does wrong

A list for when the AI is rewritten in Rust. It has every case found so far where Forge's AI (the
Java one, in `rf-ai`) breaks the rules of its own game, gives up halfway, or plays badly. The
Rust AI must not copy these.

They were found by replaying games that Forge's AI played against itself. Where the AI does one of
these things the replay stops with `Forge's AI broke the rules: ...` (`AI_ODDITY` in
`crates/rf-cli/src/lockstep.rs`), because no legal game goes on from there.

This is about the AI's decisions only. What Java's *rules* do is the specification, even where it
looks odd (see [PORTING.md](PORTING.md)).

**Read in Java** means that the Java code was read and does what is described. **Traced** means that
whoever found it followed it in recorded games, and names the method, but it was not checked a
second time.

## How often

Of 9,376 recorded games, 241 end with one of these. That is the least there can be: a replay stops at
the first mistake, recordings that could not be explained were left out, and section 7 is not counted.

| Games | What | Section |
|---|---|---|
| 187 | Pays part of a cost and gives up | 2 |
| 25 | Chooses nothing although it has to | 5 |
| 21 | Uses an ability of a doomed blocker that is not allowed | 3 |
| 3 | Chooses a target for another X than it pays | 4 |
| 3 | Sacrifices something twice | 1 |
| 1 | Enlists a creature that it tapped for mana | 1 |
| 1 | Leaves out a creature that has to block | 6 |

The other lines in sections 1 to 6 were found by work that is not in these recordings yet.

## 1. It spends the same thing twice

`CostPayment.payComputerCosts` asks the AI how it wants to pay *every* part of a cost, and only then
pays them. Nothing checks in between whether what was chosen is still there. `AiCostDecision` keeps
some lists against this (`sacrificed`, `discarded`), but mana is not part of them.

| What happens | Java | Status |
|---|---|---|
| Sacrifices a permanent for mana, and the same one again for the cost: a Treasure for Shrapnel Blast | `AiCostDecision.visit(CostSacrifice)` | Read in Java |
| Taps a creature for mana to pay what attacking costs, then taps it again to enlist it | `CostEnlist.doPayment` does not mind that it is tapped | Read in Java |
| Pays two parts of one cost with the same cards. The second time nothing moves: the cumulative upkeep of Jötun Grunt, where the cards for every age counter are chosen before any of them has moved. Lamplight Phoenix is exiled for its trigger, and then again as evidence | `CostPayment.payComputerCosts` decides every part before it pays any | Read in Java |
| Taps something for mana after it was sacrificed for other mana: Blightsoil Druid or Centaur Nurturer, sacrificed to Phyrexian Tower | mana payment | Traced |
| Taps an artifact for mana and counts the same one for "tap another artifact": Network Terminal with a Talisman | mana payment | Traced |
| Breaks off the game when it pays for Station and its creatures have no power: those are taken away only after they were counted | `ComputerUtil.chooseTapType` | Traced, with a random player that paid with the AI's code |
| Exiles a card from its graveyard for mana, and the same one again for the cost that the mana is for: Molt Tender with Great Arashin City | mana payment | Traced |
| Pays the life for a spell twice, 6 instead of 3: Krovikan Rot, cast from the library with Gwenom, Remorseless | `ComputerUtilAbility.getSpellAbilities` keeps the ways to cast a card if the usual one is not possible, and `getOriginalAndAltCostAbilities` then applies the same permission to them once more | Read in Java |
| Pays 2 life so that a spell costs one colored mana less, and then all of the mana: Defiler of Instinct, if there is another way to cast the spell (Dream Halls) | all copies of a spell share `SpellAbility.pipsToReduce`, and `getOriginalAndAltCostAbilities` empties it when it looks at the next way | Read in Java |
| Exiles every spell on the stack, and the permanents that abilities there come from, for a cost that wants one spell: Synthesis Pod | `AiCostDecision.visit(CostExileFromStack)` takes whatever on the stack matches, without counting and without asking whether it is a spell | Read in Java |
| Pays a cumulative upkeep of gaining control of lands with the same land for each age counter: Herald of Leshrac with two counters takes one land, not two | `Cost.mergeTo` makes one `CostGainControl` part for each counter, and `AiCostDecision.visit(CostGainControl)` chooses the lowest-power land for every part before any is paid | Seen in recorded games 2, 31 of seed 97000 |

**In Rust:** choose and pay one part at a time, or take what is already chosen out of every later
choice, mana included.

## 2. It starts what it cannot pay for

| What happens | Java | Status |
|---|---|---|
| Taps its lands or makes mana, finds that the rest of the cost cannot be paid, and takes it all back | `ComputerUtil.handlePlayingSpellAbility`, "AI failed to play" and `abandonCast` | Read in Java |
| When it takes back a payment, it also gets back mana that an earlier use of the same ability had spent | `ComputerUtil.abandonCast`, `CostPayment.refundPayment` and `ManaRefundService.refundManaPaid`, which returns whatever `getPayingMana` still holds | The method is read in Java. That it still holds the mana of an earlier use is traced |
| Leaves out what a mana ability costs in addition when the mana is for an effect, such as "sacrifice it unless you pay": Thran Portal for Extraplanar Lens, without the 1 life | `ComputerUtilMana.payManaCost` gives the mana ability an `AiCostDecision` with the `effect` of what is paid for, and `CostAdjustment.adjust` adds nothing to the cost of an effect | Read in Java |
| Discards fewer cards than a cost asks for, if it has fewer | `AiController.chooseCardsToDiscard` returns whatever there is | Read in Java |
| Removes fewer counters than a cost asks for: only those it does not mind losing. Lieutenant Commander Data | `AiCostDecision.visit(CostRemoveAnyCounter)` returns whatever it has collected, unless that is nothing | Read in Java |
| Pays "exile any number of black cards with fifteen or more black mana symbols among them" with no card at all: Baron Helmut Zemo | `CostExile.canPay` looks for cards that each have `withTotalManaSymbols_Black_GE15`, finds none, and takes the `1+` in front for zero. Only `HumanCostDecision` knows what both mean | Read in Java |
| Casts a spell without paying the additional cost that it always has, when an effect lets it cast the spell: Morkrut Behemoth ("sacrifice a creature or pay {1}{B}") cast for free because of Crabomination, Silvergill Adept because of Omen Machine, Bogslither's Embrace because of Brain in a Jar | `PlayerControllerAi.playSaFromPlayEffect` calls `ComputerUtil.playStack` with the spell as it is. Only `GameActionUtil.getAdditionalCostSpell` adds such a cost, and nobody calls that here. A person's way, `PlaySpellAbility`, does | Read in Java |
| Pays less for X than the card allows (`XMin`): Mind Grind | `PlayerControllerAi.payManaCost` pays `new Cost(toPay, effect)`, which has lost the `CostPartMana` with the `XMin`. So the check in `ComputerUtilMana.calculateManaCost` never applies to a real payment | Read in Java |
| Taps a creature for its mana ability while it pays for a spell, then does not pay the rest of that ability's cost and leaves it tapped: Apprentice Wizard ({U}, {T}: add {C}{C}{C}) for a copy that Discord, Lord of Disharmony lets it cast with mana of any type. Players that choose at random pay for mana like the AI | `ComputerUtilMana.payManaCost`; the recording has the tap, then `paid ... no` for the ability, and the spell paid with lands | Seen in a recording: seed 99300, game 29 (a random player) |
| Exiles cards with delve without anything noticing that they left a graveyard: On Wings of Gold does not trigger for the cards that Soulflayer exiles. It does for a person | `CostAdjustment.adjust` makes a `CardZoneTable` without the battlefield as it was, and `TriggerChangesZoneAll.performTest` wants to find the permanent there if its trigger is about cards from a graveyard. People pay in `PlaySpellAbility.handleOfferingConvokeAndDelve`, which fills it in | Read in Java, and seen in three recordings with players that choose at random, who pay for mana like the AI: seed 2250000, game 34 |

**In Rust:** whether a cost can be paid is a question for the engine (`Game::can_pay`), before
anything is tapped.

## 3. It does not ask whether it may

| What happens | Java | Status |
|---|---|---|
| With a blocker that is about to die, it uses any ability the blocker has: although its conditions are not met ("activate only during your turn": Goblin Firestarter, Wu Longbowman; without a Desert: Wall of Forgotten Pharaohs), it can only be used once and was (Exhaust: Selfless Germinator, Trackhand Trainer), or the discard it costs cannot be paid (Tonic Peddler; Borborygmos Enraged with no land in the hand, recordings `rec-unused3`, game 95) | `AiController.choosePostBlockValueAbility` only calls `canPlaySa`, never `SpellAbility.canPlay`, as every other way to play something does | Read in Java |
| Names a card of another kind than it may: Kaldra Compleat, which is an Equipment, for Psychic Paper ("a creature card name") | `PlayerControllerAi.chooseCardName` looks at `ValidCards` only if the script has an `AILogic`. Otherwise it takes a card that is not a land out of the opponents' decks | Traced in a recording (seed 8180000, game 267) |
| Chooses all modes of Season of the Bold and the like, worth six pawprints with a limit of five | `CharmAi.chooseOptionsAi` counts the pawprints while it looks for good modes, and not when it goes through the others once more for as many as it may have | Read in Java |
| Pays for a trigger more often than that allows, as often as it has mana for, up to nine times: Hawkeye, Master Marksman ("up to three times") for {5} | `ComputerUtilMana.calculateManaCost` sets `NumTimes` itself and does not look at `AnnounceMax$` | Read in Java, and seen in recordings: seed 2235000, nine games of 150 |
| Chooses more modes than it may, if it may choose none: Bumi, King of Three Trials without a Lesson in the graveyard | `CharmAi.chooseOptionsAi` stops once it has as many as it may, and looks only after it has taken one | Read in Java |
| Circles one color on Cryptic Spires instead of two, so that it makes {U} for "either of the circled colors" and nothing else | `ComputerUtilCard.chooseColor` adds only one color for the logic `MostProminentInComputerDeck` (`GameAction.runPreOpeningHandActions` asks for two) | Read in Java |
| Casts a card that a play effect offers although the player may not cast spells at all (Epic of Neverending Torment, then Invasion of Lorwyn defeated: its back is cast) | `PlayEffect` (`getSpellsFromPlayEffect`) and `PlayerControllerAi.playSaFromPlayEffect` never ask `StaticAbilityCantBeCast` | Read in Java |
| Targets a creature in an opponent's graveyard with an ability that only allows its own: Lazotep Quarry ("Creature.YouOwn+cmcEQX") | `SpecialCardAi.TheScarabGod.consider` puts the best creature of the opponents' graveyards into the targets for every card with `AILogic$ TheScarabGod`, and nothing looks at the card's own restriction or at X afterwards | Read in Java |
| Casts a spell from a zone that nothing can be cast from, because of a card like Grafdigger's Cage | `StaticAbilityCantBeCast` asks `Card.getCastFrom`, which `AiController.canPlaySa` sets for it. Other places in the AI ask without setting it | Read in Java |
| Casts a spell for free because one effect lets it, with the permission of another one that says nothing about the cost. The first allows that once a turn, but this is not counted: Grenzo, Crooked Jailer with a card he heisted, Dragon's Smile | `Card.getAllPossibleAbilities` lists every other cost already, and `ComputerUtilAbility.getOriginalAndAltCostAbilities` then applies every permission to those again | Read in Java |
| Names a card of the wrong kind: Psychic Paper asks for a creature card, and the AI says Serpentine Spike or Cultural Exchange. The creature then has that name (seed 3112000, games 6 and 39) | `PlayerControllerAi.chooseCardName` without `AILogic$` picks among all nonland cards of its opponents and never looks at `valid` | Read in Java |
| Uses Caller of the Untamed although there is no card that it could reveal for it, and nothing is made: "reveal a card you exiled with cards named Caller of the Untamed" is a cost, and outside of a draft there are no such cards (seed 3114000, game 203). Here the ability is not offered | `CostReveal.canPay` would say no. Which way the AI takes past it was not found | Seen |
| Targets something else although an opponent has a Flagbearer that could be a target (Standard Bearer, Coalition Honor Guard): with a modal or entwined spell, Flourishing Strike or Unbounded Potential | `AiController.canPlaySa` asks `StaticAbilityMustTarget.meetsMustTargetRestriction` only `if (sa.usesTargeting())`, and a modal spell itself has no targets, only its modes do | Read in Java, and seen in recordings |
| Not Forge's AI but the recorder's random player: divides the damage of Butcher Orgg among blockers and player after it has said no to dividing it (seed 3114000, games 109, 133 and 175) | `RandomPlayer.assignCombatDamage` looks at the keyword and not at the answer | Read |
| Never uses an ability that rolls a die again or changes a result: Monitor Monitor, Night Shift of the Living Dead, Xenosquirrels. The AI here declines too, for now | `PlayerControllerAi.chooseAbilityToModifyWith` returns `null` | Read in Java |
| Names Morphling if no card can be named, for example no planeswalker with the mana value that it paid for. Svega, the Unconventional then makes a copy of Morphling and casts it for free | `PlayerControllerAi.chooseCardName` ends with that name and never looks whether it fits | Seed 6106300, game 16 |
| Gains no life from Soul Burn, whatever mana it spends on X | `ComputerUtilMana.payManaCost` never calls `Card.setXManaCostPaidByColor`, as `PlaySpellAbility` does when a person pays. `DamageDealAi.doXLifeDrainLogic` sets it from what it guesses before it pays | Seed 7420000, games 24, 100, 277 and 415 |
| Chooses all modes of Season of the Bold and the like, worth six pawprints with a limit of five | `CharmAi.chooseOptionsAi` counts the pawprints while it looks for good modes, and not when it goes through the others once more for as many as it may have | Read in Java |

**In Rust:** only ever choose from what the engine offers. Cashing in a dying blocker is a good idea
and worth keeping.

## 4. Its targets do not fit what it then does

| What happens | Java | Status |
|---|---|---|
| Chooses a target and never looks at it again: the permanent can leave and return, and is another one by then. Aetheric Amplifier doubles nothing on M.O.D.O.K., who died and came back | `CountersMultiplyAi.setTargets` adds targets without clearing those that it chose the last time it thought about it | Read in Java |
| Chooses a target "with mana value X" without ever choosing X, which is then paid as 0: Chthonian Nightmare, in all 13 games with it | `ChangeZoneAi.doSacAndReturnFromGraveLogic` takes the best creature card in the graveyard | Read in Java |
| Chooses a target "with power X" or "with mana value X" for one X and pays another, with other cards | X and targets are chosen separately | Traced |
| Chooses X again for a triggered ability that has its X already | | Traced |
| Chooses X again for the copy of its own spell, from what is lethal for the target that it then picks: Choco-Comet's demonstrate copy has X = 1 against a 2/1, where the spell was cast with X = 2 and a copy has the X of the spell | `PlayerControllerAi.chooseNewTargetsForCopy` calls `DamageDealAi.doTriggerNoCost`, which ends in `setXManaCostPaid(lethalX)` (`minimalX`) | Read in Java; seed 97200, game 350 |
| The same when the trigger mills X cards, which then mills what it could still pay for instead of what was paid for the spell, usually nothing: The Cyber-Controller | `MillAi.doTriggerNoCost` always calls `setXManaCostPaid` | Read in Java |
| Targets something protected from spells with a certain mana value before X counts towards that | `AiController.canPlaySa` has the targets chosen (`canPlayWithSubs`) while the card is still in the hand, where `Card.getCMC` leaves X out. `ComputerUtil.handlePlayingSpellAbility` then checks them once more, also before the card is on the stack | Read in Java |
| Chooses one target for several modes that each need a different one: Chaos Balor | `DamageAllAi.doTriggerNoCost`: if it has to choose and `SpellAbility.canTarget` does not allow the opponent, it leaves the target there that an earlier try without the other modes had set, and says yes | Read in Java |
| Keeps the target that a mode had the last time the ability was used, or only thought about, even if that has left the battlefield since: Aetheric Amplifier | `CountersMultiplyAi.setTargets` never calls `resetTargets` before it looks for others, finds that it cannot add one and is content. The mode itself is kept from one use to the next, because `CharmEffect.chainAbilities` only copies it | Read in Java |
| Chooses a second target for a trigger that is on the stack already, while it thinks about paying for Ward: Cryptoplasm | `CounterAi.willPayUnlessCost` asks `doTriggerNoCostWithSubs` about the trigger itself. `CloneAi.cloneTgtAI` then adds a target to those it has. Only the way to activate an ability (`CloneAi.checkApiLogic`) calls `resetTargets` first | Read in Java |
| Keeps a target from an earlier use, or from an earlier thought about it, that has left the graveyard since: Conduit of Worlds, seed of `fresh6a`, game 628 | `PlayAi.checkApiLogic` says yes to an ability with targets and no `AILogic` without choosing or resetting any | Read in Java; where the first target comes from is not |
| Divides less damage among its targets than the spell deals, if it finds no other target for the rest: Mythos of Vadrok deals 4 of its 5 damage | `DamageDealAi.damageChoosingTargets` gives each target just enough to kill it, and nothing hands out what is left | Read in Java |
| Casts a spell for free that has no legal target. The spell goes back to where it was cast from, but counts as played, so what was meant for a card that was not cast does not happen: with Chaos Wand it stays in exile instead of going to the bottom of the library | `ComputerUtil.playStack` returns true whatever `MagicStack.add` did; `abortIllegalAddition` takes the spell back | Read in Java |
| Targets a land with "target creature you control explores", if that land is the only permanent it has: Enter the Unknown on turn 1. The spell is cancelled, and the card is lost | `ExploreAi.canPlay` gives all its permanents to `ComputerUtilCard.getBestCreatureAI`, which returns the only card of a list without looking whether it is a creature, and targets it without asking `canTarget` | Read in Java |
| Explores with a creature that it cannot target, because it has shroud or protection from the card: Twists and Turns on a Retriever Phoenix with protection from green from Sanctuary Blade, Map Token on an Insect with shroud (seed 3111000, games 12 and 221) | `ExploreAi.canPlay` and `doTriggerNoCost` give `ComputerUtilCard.getBestCreatureAI` what is on the battlefield, or what `CardLists.getValidCards` says, and target it without asking `SpellAbility.canTarget` | Read in Java |
| Casts a spell from its graveyard with a target that stops being legal as the card leaves it: Nibelheim Aflame on The Warring Triad, which is only a creature with eight cards in the graveyard, and had exactly eight | `ComputerUtil.handlePlayingSpellAbility` moves the card to the stack with the targets that were chosen before, and does not look at them again. People choose them after that (`PlaySpellAbility`) | Read in Java |
| Targets the card of a spell instead of the spell, so whatever asks for the mana value of the targeted spell gets 0: Gale's Redirection on Concentrate (seed 6103000, game 210). The recorder marks such a target with `!`, and the replay stops there | `ChangeZoneAi.doExileSpellLogic` only targets the spell if its effect is one of a few dangerous ones. Anything else is left to `isPreferredTarget`, which adds a `Card`, and `TargetChoices.getTargetSpells` leaves that out | Read in Java |
| The same with "choose target spell" (`TargetOnly`), so that what follows does nothing to the spell: Undersimplify counters nothing although nobody paid {2} (recordings `rec-unused2`, game 159), Denied! counters nothing although the hand has the named card (`rec-unused3`, game 232). A person always gets the spell: `TargetSelection.chooseCardFromStack` turns the card into its spell | `TargetOnlyAi.generic` chooses from `TargetRestrictions.getAllCandidates`, which lists the cards in the zone of the target, here the stack, and no spells. `getDefinedSpellAbilities` with `Targeted` then finds no spell | Read in Java, and seen in both games |
| Lets a card haunt a creature that the card cannot target, such as a white creature with protection from white for Benediction of Moons | `HauntAi.doTriggerNoCost` takes the worst creature of all, without `canTarget` | Read in Java, and seen in a recording: seed 2235000, game 28 |

**In Rust:** choose X, then modes, then targets, in the order the rules ask for them, and keep none of
it afterwards.

## 5. It answers nothing when it has to choose

| What happens | Java | Status |
|---|---|---|
| Equip resolves, but its target is tapped by now and will not untap. The only target has to be chosen, and it chooses nothing, so the Equipment stays where it was. It can be tapped in response (Team Pennant, with Chill of the Grave), but the AI also does it to itself, by tapping and exerting the target for the mana that equip costs (Gorgon Flail on Oasis Ritualist) | `AttachAi.isUsefulAttachAction`, called from `AttachEffect`, asks `ComputerUtilCard.isUselessCreature` | Read in Java |
| Told to return, find or choose a permanent or card, it does nothing because it likes none of them: Aviary Mechanic, Ambrosia Whiteheart. Also as it decides for an opponent that Word of Command has to play the chosen card: it chooses none, and the card stays in the hand | the AI returns `null` from a choice that is not optional; for Word of Command `PlayEffect` asks `chooseSingleEntityForEffect` of the controller that `createMindSlaveController` made | Read in recordings; seed 98600, games 100 and 123 (in 123 the AI decides for a player who controls the other one at that time) |
| Casts a modal spell without choosing any of its modes, so the spell does nothing: Confusticate and Bebother and Pinecone Strike, both cast for free because of Omen Machine | `PlayerControllerAi.chooseModeForAbility` can return no mode at all, and `CharmEffect.makeChoices` only gives up on that for triggered abilities | Read in Java |
| Loses the mode of a triggered ability that it copied with new targets, so the copy does nothing: High Fae Prankster, copied by Aboleth Spawn (seed 6103600, game 147) | `PlayerControllerAi.chooseNewTargetsForCopy` ends up in `CharmAi.checkApiLogic`, which takes the mode away with `setSubAbility(null)` and only puts one back `if (sa.isSpell())` | Read in Java |
| Chooses no targets for a spell that it has to cast, although there are some, so the spell goes back to where it was: Rise of the Eldrazi, Brittle Blast, Acolyte's Reward and Unnatural Aggression, all cast for free because of Omen Machine | `PlayerControllerAi.playSaFromPlayEffect` goes on if the cast is mandatory, even when `AiController.canPlayFromEffectAI` has just said `TargetingFailed`. `MagicStack.add` then aborts the spell (`abortIllegalAddition`). A person has to choose targets | Read in Java |
| Animates one artifact and gives counters to others as well: Rise and Shine also put four +1/+1 counters on Mox Sapphire, Didgeridoo and Trinisphere | `AnimateAi.animateTgtAI` tries the effect out on a copy of each possible target. `becomeAnimated` calls `AnimateEffectBase.doAnimate`, which adds the copy to what the real spell remembers (`RememberAnimated$`), and a copy is equal to its card | Read in Java |
| Never chooses a target for the second part of an ability if nobody wrote down how, so that a trigger that has to have one falls off the stack: Axavar, Fate Thief and Impetuous Lootmonger discard nothing and heist nobody | `SpellAbilityAi.chkDrawback`, which `AlwaysPlayAi` inherits, answers `CantPlayAi` for anything that targets. `doTriggerNoCostWithSubs` goes on regardless if the trigger is mandatory, and `MagicStack.add` then finds that `hasLegalTargeting` is false | Read in Java |
| Leaves out a triggered ability that has to go on the stack, because it wants none of the targets: "up to two target creatures" of Deadly Designs. It triggers on a state, so it triggers again at once, and the game hangs | `PlayerControllerAi.orderAndPlaySimultaneousSa` only puts it on the stack if `prepareSingleSa` says yes, although it calls it mandatory | Read in Java |
| Copies a Spark Double with another Spark Double, and that one with the next, for ever. This is the simple test player of the Rust engine, not Forge's AI. Rules and Java allow it, because each copy may copy another one as it enters, but a player has to stop at some point, so the Rust AI must not do that | `K:ETBReplacement:Copy:DBCopy:Optional` of Spark Double: `Choices$ Creature.Other+YouCtrl` includes a Spark Double that is already a copy. Nothing in Java ends a player who says yes every time | Seen in a test game of the engine |
| Casts Close Encounter without choosing a creature for its cost, so the spell deals no damage | `AiCostDecision.visit(CostReveal)` only looks in the hand, and the creatures are on the battlefield or in exile. `PaymentDecision.card` of nothing pays the cost | Read in Java, and seen 24 times in recordings with players that choose at random, who used the same method: seed 2250000 |
| Uses "remove all aim counters from Hankyu" without removing any, for no damage | `AiCostDecision.visit(CostRemoveCounter)` counts the counters on the creature that has the ability, not those on the Equipment that gives it | Read in Java, and seen in the same recordings |
| Pays for The Capitoline Triad with cards from the graveyards of others | `AiCostDecision.visit(CostExile)` takes `getGame().getCardsIn` for `withTotalCMCGE`, where `CostExile.canPay` only counts its own | Read in Java, and seen in the same recordings, game 17 |
| Chooses none of the one card that a play effect offers, although it was told to choose: Quicksilver Sea with Branch of Vitu-Ghazi on top of the library. In two other games it takes the card and then says no, because it cannot be played (seed 97400, games 154 and 164) | `PlayEffect` asks `chooseSingleEntityForEffect` for the only card before it asks whether to play it, and the AI answers `null` for some cards | Recorded, seed 97000 game 25 |
| Keeps the old target of a spell that it has to change ("choose new targets", where that is not optional): Misdirection, Meddle, Divert, Spectral Shift. The random player of the recorder said no as well until it was told not to | `PlayerControllerAi.chooseNewTargetsFor` always returns `null` | Read in Java, and seen in many recordings |
| Copies nothing although it has to choose a creature, if only its own side has one: Wall of Stolen Identity then enters as a 0/0 and dies (seed 1160000, games 12 and 41) | `CloneAi.chooseSingleCard` with `AiChoiceLogic$ BestOppCtrl` only looks at creatures of opponents and answers null if there are none; `CloneEffect.resolve` then does nothing | Recorded |

**In Rust:** "none of them is worth it" belongs in the decision to play the card. After that, the least
bad choice has to be made.

## 6. Combat

| What happens | Java | Status |
|---|---|---|
| Leaves out a creature that has to block. It is put alone in front of an attacker with menace, then removed as an illegal block, and not tried in front of another attacker | `AiBlockController.makeRequiredBlocks`, `removeIllegalBlocks` | Read in Java |
| Blocks with nothing although a creature has to block, if the attacker takes two blockers and another creature could help: Liberated Dwarf against Rohirrim Lancer because of Grappling Hook, and Razorgrass Screen against Satoru, the Infiltrator (seed 6103000, game 188). It is the same for "blocks each combat if able" and "must be blocked if able". A person is refused; the replay goes on with the AI's block | `AiBlockController.makeRequiredBlocks` adds single blockers, `removeIllegalBlocks` takes them away. `PhaseHandler.declareBlockersFor` never asks `CombatUtil.validateBlocks`, which only `InputBlock.onOk` does | Read in Java, and `validateBlocks` run on that position |
| Ignores what has to block in other cases too, as nothing checks its blocks: with Dueling Grounds it lets a creature block that does not have to, and then the one that has to cannot; a creature that can block two attackers leaves out the second one it has to block. Of 1,773 declarations on random boards a person could not have made 110. Recordings say which (`illegal` on the `block` line), and the replay goes on with the AI's blocks | `PhaseHandler.declareBlockersFor` takes them without `CombatUtil.validateBlocks` | `tools/combats.sh` |
| Plays a land that can be played in two ways twice, for example both sides of Branchloft Pathway one after the other. The second time nothing happens, as it is on the battlefield by then | `AiController.chooseSpellAbilityToPlay` returns all land abilities of the card instead of one, and `PhaseHandler` plays each of them | Read in Java, and seen in about 700 recordings |
| Assigns less than lethal damage to a blocker and the rest past it, when something makes its damage larger. Lethal damage does not depend on that. With Furnace of Rath, Colossus of Sardia gave 1 and 2 to a 2/2 and a 3/4, 6 went past them, and that won the game | `ComputerUtilCombat.getEnoughDamageToKill` counts the increase. A person is held to `Card.getLethalDamage`, which does not | Read in Java, and seen in a recording |
| Assigns a negative amount to a blocker that others have already assigned more than enough damage to, and that much more to the player: Urza's Engine with 1 power, banded with a creature that has trample, dealt 3 damage past two blockers | `ComputerUtilCombat.distributeAIDamage` takes `Card.getLethalDamage` for a blocker that it cannot kill with what is left, and that is less than 0 then | Read in Java |
| Does the same with a blocker that any damage would destroy, because of Mortal Wound, Hot Soup or Death Pits of Rath | `ComputerUtilCombat.getDamageToKill` takes 1 for whatever has the SVar `DestroyWhenDamaged` | Read in Java |

## 7. Legal, but bad play

| What happens | Java | Status |
|---|---|---|
| Never chooses new targets, so cards that change targets do nothing for it | `PlayerControllerAi.chooseNewTargetsFor` always returns `null` | Read in Java |
| Keeps a copy from Psychic Rebuttal without targets, so it fizzles. Java copies the spell of the countered card as it is in the graveyard, which has none, and a person would choose some | `PlayerControllerAi.chooseNewTargetsFor` returns `null` again | Seed 98200: every copy that the AI made does nothing |
| Gives nobody any of a shield that has to be divided, so it prevents nothing: Divine Deflection, Refraction Trap, Harm's Way and Shining Shoal, when more damage than that would be dealt to it and its creatures at once. Not seen in a game yet | `PlayerControllerAi.divideShield` returns an empty map, with a TODO that says so | Read in Java |
| When two replacement effects could apply, mostly takes the first. An Adventure that another effect let it cast is therefore exiled without a way to cast the creature, and an Omen is exiled instead of shuffled into the library | `AiController.chooseSingleReplacementEffect` has no case for cards that change zones | Read in Java |
| Leaves most of the 2,423 cards whose scripts say `AI:RemoveDeck:All` out of the decks it builds, because it cannot play them well | `CardAiHints` | Counted |
| Never activates an ability of an effect in the command zone: Discord, Lord of Disharmony never casts a copy, and the same is so for Channel and Guardian Angel. The random player of the recorder uses them since Discord was added | `ComputerUtilAbility.getAvailableCards` takes command zone cards only if they are not immutable or are emblems | Read in Java; seed 98100, 325 end steps with Discord and no copy |
| Repeats actions only because they are free: moves a free equipment such as Lightning Greaves back and forth between two creatures, over and over, which gains nothing and slows the game. Seen by the user in Forge and XMage | Not traced in Java yet | Seen in play |
| Votes against itself. For a card to exile or destroy (Council's Judgment) it takes the best one offered, its own as well, or joins the first vote, even one for its own card. It gives an opponent the extra turn of Plea for Power. Asked by an opponent's Capital Punishment first, it always votes for death, because no votes yet count as enough of them | `ComputerUtil.vote`: `Judgment`, `Always`, `DeathOrTaxes` (`tokens >= 0`) | Read in Java |
| Blows up the table with Coercive Portal whenever there are a few opponents: it weighs its own creatures against the permanents of all opponents together, not of one | `ComputerUtil.vote`, `CarnageOrHomage` | Read in Java |
| Pays for Plague of Vermin until 5 life are left, whatever its opponents' creatures could do next. (The Rust AI named the largest number whatever it was for, and paid all its life: a user saw it. Now it keeps half of what it started with, and more than one opponent's creatures could take; `rf_ai::number` goes by the script's `AILogic` for every such number) | `AiController.chooseNumber`, `Vermin` | Read in Java |
| Has no number to name for Goblin Game with less than 3 life: it draws one below a third of its life, which is 0, and that throws | `AiController.chooseNumber`, `LowestLoseLife` | Read in Java |

## 8. Not explained yet

- It casts Megaton's Fate at an artifact that went to the graveyard the turn before, and the spell does
  nothing. Perhaps `PlayerControllerAi.chooseModeForAbility` uses a list of modes and targets from an
  earlier turn, which would belong to section 4. Seeds 7130000, game 354. `DestroyAi` itself is not to
  blame: both its ways to decide clear the targets first. So the list of modes would have to be an old
  one, which `PlayerControllerAi.chooseModeForAbility` returns without looking at it again.

## Speed: do not ask every card on the table

Not a broken rule, but something the Rust AI has to do better from the start.

To find out whether something may be cast, activated, attacked with or targeted, Java goes through everything
on the battlefield, in graveyards, in exile, on the stack and in the command zone, and through all static
abilities of each, every single time (`StaticAbilityCantBeCast.cantBeCastAbility` and some 60 classes like it).
Forge's AI asks this for every card and ability that it considers, and again for each line that it plays out in its
head. It works against a time limit (`Game.getAITimeout`), so on a full board it has less time left to think.

Our rules engine had the same weakness, and worse: it made a copy of each permanent with a static ability before it
looked at what that ability was about. In a game with about 150 Troubling Tribbles (which can't block, so each has one)
a turn took seconds. Of the time, 62% went into "what may this player do now", and 41% into those copies. The game is
`rf stress 1 1797209854` at 94250d5. A game with 50 and more tokens is normal in Commander.

For the AI this means:

- Ask the index of static abilities by kind ("is there anything that forbids casting?"), never all cards.
- Equal tokens are one question, not fifty: evaluate, attack and block by groups of the same creature.
- Work out what a player may do once for each state of the game and keep it, instead of asking again for each idea.
- When it plays ahead, it must not copy the whole game for each step.
- Measure it on boards with 50, 200 and 500 tokens before calling it done, and let it think longer on such boards
  rather than worse.

## Yes, then no: one answer per question

Not a broken rule either, but a habit the Rust AI must not have.

When an effect lets a player cast a card from exile, Java first asks "do you want to cast it?" and only then how
(`PlayEffect`, `PlayerControllerAi.playSaFromPlayEffect`). Forge's AI can say yes to the first question and then
decline in the second (`canPlayFromEffectAI`). Nothing is cast, and a face-down card that the effect turned up stays
face up, for everybody to see. Seen with Dragon-Kami's Egg and Voice of Many (seed 94400, game 106). A player who says
yes and then changes their mind has shown a hidden card for nothing.

Our rules engine asks this as one question (`PlayAs`): cast it in one of these ways, or not at all. So it cannot do
what Forge's AI does there, and the replayer only excuses that difference
(`crates/rf-cli/src/lockstep/details.rs`) instead of playing it.

For the AI this means:

- Decide once, with everything known, and answer each question the engine asks with that decision. Never agree to
  something it has not checked it can and wants to do.
- Keep the engine's single question. Splitting it to copy Java would only make room for the same mistake.

Traced from the recorded game, with the Java methods named; not read a second time.

## The Rust AI: what the user asked for (2026-12-18)

Not bugs of Forge, but requirements for the Rust AI, in the user's words where they matter.

- **Plan ahead while others play.** "I don't want to have the real players sitting and waiting for the AI to make up its
  mind on its own turn." At the end of its turn the AI already knows what it will do next turn if nothing changes. When
  the game changes (a spell, an attack…) it re-checks that plan; when it draws, it weighs only the new options against
  the plan it has. This must not stop the game or cost much: one background thread at low priority, on a copy of
  the game, given up when it is out of date, and only if it does not bog the game down ("I don't want to force this
  behavior if it's going to bog down the game").
- **No peeking.** Planning on a copy must use only what the AI may know: other players' hands and every library are
  hidden from it (Forge's `HiddenInfoShuffler` does this for its simulations).
- **Only what can really be done.** When deciding whether to respond, look only at cards and abilities that have a real,
  legal option now, never at everything on its board: "the larger their board is, the longer the AI takes, even if 99% of
  their board has nothing on it." See the speed section above.
- **No action only because it is possible.** A free action is taken only if it makes the AI's position better; the same
  action on the same thing is not repeated without a gain (the Lightning Greaves swap in section 7).

## What "best" means (decided with the user, 2026-12-18)

A fixed score of the position, judged right after one action, cannot decide when to hold a counterspell, how to
order triggers, or a card that pays off later against one that pays off now: those depend on what happens next.
So "best" is not a formula:

**The best play is the one most likely to win the game.** For each option, the AI takes a copy of the game, fills in
what it cannot see (other players' hands, the order of libraries) with a plausible guess while keeping every card it
knows where it is, and plays the game forward quickly, every player played by a fast version of the AI, for some
turns or to the end. It does this many times with different guesses and luck. The option that wins the most of those
futures is the best one (Monte Carlo search over sampled hidden information; Forge has an experimental
`FlatMonteCarloPicker`).

- Holding or casting a counterspell, the order of triggers, short against long gain: each is an option played forward;
  no special rule.
- Cost: a time budget per decision; decisions with one sensible option skip the search; planning in the background
  becomes useful because play-outs can run while people think.
- No peeking, ever (the user's rule): in every play-out all hidden information is randomized anew. Cards in any
  hand and the order of every library are never copied from the real game. What may be used is what a person could
  know: each player's decklist (public, or can be), so the hidden cards are drawn from what is left of that deck after
  the public zones; and the cards this AI has actually seen (a revealed hand, the top it looked at), kept where they
  are until a shuffle. The AI's own library order is random too, except what it has looked at. The other players in a
  play-out decide under the same rule: they don't see the AI's hand either.
- Play-outs stop after a few turns. There an estimate of who is winning takes over. That estimate is a formula, but
  its weights are fitted to who actually went on to win in many thousands of games played on the PC, never set by
  hand. It is only a stand-in where play-outs stop, never the definition of best.

### The life scoring (the default measure of a position; `--eval forge` is the ported one)

`crates/rf-ai/src/life.rs` values everything in life points: life (double below 10), cards in hand by mana value,
creatures by the damage they would deal and soak up, mana, other permanents; the one-ply look, its margin (0.5) and the
chance to win where play-outs stop (a logistic of the value, scale 14) all use the same unit. Nothing is scored for a
card by name. Two known mistakes showed what the units hide:

- **Lightning Greaves** (equip for nothing, then swap): the scoring knew nothing of shroud, so equipping changed
  nothing, which is right for a free action that only moves something. Shroud now counts like hexproof (1 point).
- **A Bolt kept in hand** (thrown at a player with 20 life): a card in hand was only worth 0.4 x mana value (plus 1 if it
  can be held), less than 3 damage. A burn spell is now worth at least its damage, at face value: at a healthy player it
  waits for a better use, and it goes to the face once the player is low, where each point of life counts double (two
  Bolts at 6 life win). The same worth of a card keeps a Bolt or a Doom Blade from a 0/2 that is worth less than it.

No claim of strength: this has not been through the benchmark.

## How a change to the AI is judged (the benchmark)

Every change is kept only if it passes, against the last accepted version (a frozen copy of it):

| Set | What | Size |
|---|---|---|
| A. Head-to-head, two players | 20 fixed decks from Forge's collections (5 aggro, 5 midrange, 5 control, 5 combo), every pair, both seats, fixed seeds | 2,000 games |
| B. Commander, four players | the new AI in one seat, the accepted one in three; 4 fixed precons, seats rotating | 400 games |
| C. Known-mistake tests | one scripted position per mistake on this page and per fix | all must pass |
| D. Speed | time per decision in A and B, plus boards with 50, 200 and 500 tokens | limits below |
| E. Puzzles (later) | Forge's "win this turn" puzzles | count solved |

The rule: C all pass, nothing broken or too slow, the tests pass; speed (the budget for play-outs, which are on at 3
turns and 300 ms a decision): median decision <= 5 ms on normal games, 95% <= 350 ms, slowest <= 1 s, crowded boards
<= 2 s, and not more than 20% slower than the accepted version unless clearly stronger; strength: in A more than 50%
with the whole 95% range above 50% (about 52.3% at 2,000 games), else 4,000 more games once; still unclear is rejected
unless the change is only a fix or a speedup and stays at least 48%; B must not drop beyond its margin. A sequential
test may stop early when the result is already clear. Each accepted version gets a rating relative to version 1.

The candidate and the accepted version play with the same play-outs (the AI's default, or what `--horizon`, `--budget`,
`--cap`, `--options`, `--alloc` or `--no-playouts` say). The limit on a whole game (60 s, to catch games that never
end) grows with the budget: 60 s times budget/50 ms, so 6 minutes at 300 ms.

How it is run: `rf bench [--set A|B|C|D|all] [--games N] [--seed S] [--sprt]`, in the repository's folder, on the PC
(`pc forge COMMIT bench --set all`). The decks, seeds and the list of known-mistake tests are in `bench/`; the accepted
version is the crate `rf-ai-base`, which `tools/accept-ai.sh` re-copies from `rf-ai` when a change is accepted.
The decks were judged by the numbers at the top of `bench/decks-two.txt`. `--sprt` stops A early (H0 50%, H1 53%,
errors 5%). Planning is off in the benchmark unless `--planning on|wait` is given.

### Accepted changes

- Play-outs (3 turns, 300 ms and at most 48 play-outs a decision, equal allocation): A 52.7% (50.5-54.9) against the
  version before, B 31.6% (27.0-36.1), C 75/75. On by default.
- The crowded-board speedup: identical decisions, a table of 500 tokens went from 17 s to 7 ms.
- Play-outs for attacks and blocks (whole plans, the usual one left only if another wins 3% more often): A 50.8%
  (49.8-51.9, 8,424 games of both margins) and 49.6% (45.3-53.9, 520) after the merge, so a small edge at
  best; B 29.5% (25.0-34.0); C 84/84; 64.3% against the simple player where the version before had 61.8%. The mean
  decision takes as long as before; an attack or block takes 0.3 s, 0.7 s at the 95th percentile and 1.3 s at most,
  which is over the benchmark's limits (as the slowest decision of the version before was). Accepted by the user's rule
  of 2026-12-19: a small edge that repeats is enough.
- Life points as the measure of a position (what a card is worth in life, instead of Forge's numbers), together with the
  play-outs for combat, against the version before both: A 55.3% (51.9-58.7, 832 games) on the benchmark's decks and
  54.8% (51.4-58.2, 832) on the fresh ones (`bench/fresh`); B 24.8% (20.5-29.0), so even in Commander; C 95/95; the
  same speed as before. The scoring alone had 52.3% (50.8-53.8, 4,080) on both sets of decks.
- A land is always played when one may be; the measure only says which (the user's rule of 2026-12-22, after fitted
  weights that valued mana little made the AI stop playing lands): A 49.0% (46.1-51.9, 1,120 games, the sequential
  test said no better), B 25.2% (21.0-29.5), C 96/96, 0.78x the mean decision time of the version before; the slowest
  decisions are over the limits as they were before. Accepted as a fix of at least 48%.

## Deck building for draft and sealed

Read in Java (`LimitedDeckBuilder`, `CardRulesPredicates`); `rf_app::limited::build` does what Forge meant:

- `CardRulesPredicates.IS_NON_LAND` is `coreType(Land)`, the test for a land. So the step "one more card when the deck is
  cheap" takes a land (and counts it as a spell), and the third colour only ever looks at lands, which never has an
  effect. Here both take cards that are not lands, and the third colour is a splash of at most four cards.
- A deck of more than 40 cards loses a card at random, which is as likely a spell as a land; here basic lands go first.
- `addLands` throws when the deck has no coloured symbol at all (a pool of artifacts); here it gets lands of its colours.
- Its drafters ask `TokenDb.getToken` for the tokens that cards make, which draws a random number the first time a token
  is asked for. That shifts every number drawn after it, so the same seed does not give the same decks twice in one
  Forge session. Not copied; the tokens are followed as cards that make them, without the draw.

## Deck building for Commander draft

Read in Java (`CommanderDraftDeckBuilder`, `CommanderLimitedPlayerAI`); `rf_app::limited::commander` does what Forge
meant:

- `fixCommanderDeckSize` fills a deck that is short with cards at random from everything the drafter took, whatever
  their colours, so a deck can break the colour identity of its own commanders. Here it takes the best cards that the
  commanders allow, and basic lands when there are none.
- `selectCommanders` says that Backgrounds come last, but it sorts with `reversed()` over the whole comparator, so they
  come first. Here they come last. (Forge only gets there when it builds a deck for a person.)
- A drafter that drafted no commander gets a free commander (The Prismatic Piper, Faceless One), whose colour identity
  is empty, and the builder then fills the deck with cards of any colour. Here the deck keeps to the identity.
- Its partner pick while drafting asks for real partners only; its deck builder also asks for the implied partnership
  of Commander Masters. Both are kept, since both are what Forge does.

## Adding to this list

Whoever adds an `AI_ODDITY` to the replayer adds a line here in the same commit: what the AI does, with
a card where it was seen, the Java method, and whether the Java was read or only the recording.
