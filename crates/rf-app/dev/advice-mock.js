// What the page without the app answers to `deck_advice`: the two samples of the drawings (a Commander deck that is
// short of cards, and a Burn deck), and with &advice=slow|fail|none|long the other cases. Every later message gets the
// other changes of the drawings, one with a question mark only words, and "fail" in it none. The words are made up.
"use strict";

window.__advice = (() => {
  const names = (text) => text.split(";");
  const cards = (colors, text) => Object.fromEntries(names(text).map((name) => [name, { name, colors, types: "Creature", img: `c|${name}|`, set: "ABC", number: "1", playable: true }]));
  // `list` is "n Name;n Name"
  const move = (list, place = "main") => names(list).map((t) => ({ name: t.slice(t.indexOf(" ") + 1), count: +t.split(" ")[0], place }));
  const change = (title, why, out, come) => ({ title, why, out: out ? move(out) : [], in: come ? move(come) : [] });
  const known = (changes) => {
    const out = {};
    for (const c of changes) for (const { name } of [...c.out, ...c.in]) out[name] = cards(/Mountain|Skullcrack|Blaze|Phlage|Chaos|Terminate/.test(name) ? "R" : /Plains|Path|Swords/.test(name) ? "W" : "B", name)[name];
    return out;
  };
  const answer = (says, changes) => ({ says, changes, cards: known(changes) });

  const vampires = () => answer([
    "Edgar Markov wants one thing: a lot of cheap Vampires. Every Vampire you cast brings a 1/1 with it, even while Edgar is still in the command zone.",
    "You have a great start with Bloodline Keeper and Captivating Vampire, but only two Vampires in all, and 30 Swamps that can't cast your red and white cards.",
    "So I filled the deck with small Vampires first, then gave it the lands to cast them, cards to keep your hand full, and answers for what the others do.",
    "Counterspell has to go: it is blue, and Edgar isn't.",
  ], [
    change("Lands for all three colors", "Edgar needs red, white and black early. 36 lands is right for a deck this cheap.", "18 Swamp",
      "9 Plains;10 Mountain;1 Battlefield Forge;1 Sacred Foundry;1 Godless Shrine;1 Blood Crypt;1 Command Tower"),
    change("Vampires, mostly cheap ones", "The heart of the deck. Most cost one to three mana, so you often cast two in a turn.", "",
      "3 Cordial Vampire;3 Vampire Nocturnus;3 Stromkirk Captain;3 Legion Lieutenant;2 Indulgent Aristocrat;2 Gifted Aetherborn;2 Vampire Nighthawk;2 Bloodghast;2 Vampire of the Dire Moon;2 Falkenrath Exterminator;2 Vampire Gourmand;2 Butcher of Malakir;2 Blood Artist;2 Viscera Seer"),
    change("Answers", "Cheap ways to remove what stops your attack, and one way to clear the table if you fall behind.", "1 Counterspell",
      "2 Path to Exile;2 Chaos Warp;2 Terminate;2 Anguished Unmaking;1 Toxic Deluge;1 Swords to Plowshares"),
    change("Cards in hand", "Small creatures run out fast. These refill your hand while you keep attacking.", "",
      "2 Read the Bones;2 Vanquisher's Banner;2 Phyrexian Arena;2 Skullclamp"),
    change("A faster start", "Mana rocks let Edgar himself arrive a turn or two earlier.", "",
      "2 Sol Talisman;2 Commander's Sphere;1 Mind Stone;1 Orzhov Signet;1 Rakdos Signet;1 Arcane Signet"),
  ]);

  const burn = () => answer([
    "This is a fine Burn deck, and most of it should stay as it is. Its plan is clear: three damage for one mana, again and again.",
    "Two things hold it back. Phlage is banned in Modern, and you are four cards short of 60.",
    "I'd keep the land count low. Every land you draw late is a Lightning Bolt you didn't.",
  ], [
    change("Phlage has to go", "It is banned in Modern. Two more Skullcracks take its place: three damage, and nobody gains life that turn.", "2 Phlage, Titan of Fire's Fury", "2 Skullcrack"),
    change("Four more burn spells", "These bring you to 60. Searing Blaze kills a small creature and still hits the player.", "", "4 Searing Blaze"),
    change("Smoother mana", "Two lands that make both colors instead of two Mountains, so Boros Charm and Helix are never stuck in your hand.", "2 Mountain", "2 Battlefield Forge"),
  ]);

  // far more than fits without scrolling: nine paragraphs, seven changes with long reasons, 32 different cards coming in and many going out
  const long = (d) => {
    const said = "Your deck has a good idea at its heart, and I would keep that idea while giving it far more support than it has now, because at the moment too many of your draws do nothing on their own, and the ones that do something are often stuck waiting for the right color of mana to show up.";
    const why = "This is the change that matters most. Without it the rest hardly counts, because you will often sit with a full hand and nothing you can cast until turn five or six. With it you start on time, keep up with the table, and still have something to do late in the game.";
    const coming = Array.from({ length: 32 }, (_, i) => `1 Vampire of the ${i + 1}th Night`);
    const going = d.main.slice(0, 7).map((l) => `${l.count} ${l.name}`);
    return answer(Array(9).fill(said), [
      change("A great many more creatures for the early and middle turns", why, going.slice(0, 4).join(";"), coming.join(";")),
      change("Lands, and then yet more lands that make every color you need", why, going.slice(4).join(";"), "3 Plains;2 Mountain;2 Command Tower"),
      change("Answers", Array(3).fill(why).join(" "), "", "1 Path to Exile;1 Terminate;1 Chaos Warp"),
      change("Cards in hand", why, "", "2 Skullclamp"),
      change("More answers", why, "", "1 Lightning Helix"),
      change("And a finisher to end the game with", why, "", "1 Sol Ring"),
      { title: "A sideboard for the matches that are left over", why, out: [], in: move("3 Swords to Plowshares", "side") },
    ]);
  };

  const big = () => answer([
    "That suits Edgar too. He still gives you a small Vampire whenever you cast a big one, so you get blockers while you set up.",
    "I took out the cheap Vampires and put in fewer, stronger ones, with more lands to pay for them. Your colors can't counter spells, so I added more removal instead.",
    "Should I lean further into clearing the table, or is this about the right amount?",
  ], [
    change("Lands for a slower deck", "Your Vampires cost more now, so there are 38 lands. Most of them make two colors.", "18 Swamp",
      "10 Plains;11 Mountain;1 Battlefield Forge;1 Sacred Foundry;1 Godless Shrine;1 Blood Crypt;1 Command Tower"),
    change("Big Vampires", "Each of these takes over the game if nobody deals with it, and Edgar makes them bigger.", "",
      "2 Rabid Bloodsucker;2 Nightdrinker Moroii;2 Sengir, the Dark Baron;2 Astarion, the Decadent;2 Anowon, the Ruin Sage;2 Felisa, Fang of Silverquill;2 Butcher of Malakir;2 Bloodthirsty Conqueror"),
    change("Control of the table", "White, black and red can't counter spells, so these deal with a threat once it lands.", "1 Counterspell",
      "3 Path to Exile;3 Chaos Warp;3 Terminate;3 Anguished Unmaking;3 Toxic Deluge;3 Swords to Plowshares"),
    change("Cards in hand", "A long game is won by whoever still has cards. These pay you a little every turn.", "",
      "3 Read the Bones;3 Vanquisher's Banner;2 Phyrexian Arena;2 Skullclamp"),
    change("Mana for the big turns", "These bring your five and six mana Vampires out a turn or two sooner.", "",
      "2 Sol Talisman;2 Commander's Sphere;2 Mind Stone;2 Orzhov Signet;2 Rakdos Signet;2 Arcane Signet"),
  ]);
  const less = () => answer(["Then let's leave your lands alone. The other two changes matter more anyway."], burn().changes.slice(0, 2));

  let talk = null;
  return ({ draft, talk: number, word }, mode) => {
    const commander = draft.kind !== "duel", more = number === talk;
    if (/\bfail\b/.test(word.text)) return new Promise((_, no) => setTimeout(() => no("Claude is busy."), 50));
    const later = (made) => new Promise((done) => setTimeout(() => done(made), mode === "slow" ? 4000 : 50));
    if (more && word.text.includes("?")) return later({ says: ["Because it does more for its mana than what it replaces. I'd keep it, but the deck works without it too."], changes: [], cards: {}, kept: true });
    if (more && mode !== "long") return later(commander ? big() : less());
    talk = number;
    const made = () => (mode === "long" ? long(draft) : commander ? vampires() : burn());
    if (mode === "fail") return Promise.reject("Claude is busy.");
    if (mode === "none") return Promise.resolve({ says: ["This deck is in good shape: its colors, its curve and its lands fit each other.", "I would change nothing."], changes: [], cards: {} });
    // &advice=slow: after a few seconds
    return later(made());
  };
})();
