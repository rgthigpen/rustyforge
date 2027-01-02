"use strict";
// Run by tests/lists_ui.rs: node ui/lists.test.js
const assert = require("assert");
const L = require("./lists.js");

const card = (name, mv, count = 1, types = "Creature") => ({ name, mv, count, types });
const land = (name, count = 1) => card(name, 0, count, "Land");

// commander first, then by mana value with everything from seven on together, lands last
let cols = L.columns({
  commander: [card("Boss", 4)],
  main: [card("Zebra", 2), card("Ant", 2), card("Rock", 0, 1, "Artifact"), card("Huge", 9), card("Big", 7), land("Forest", 12), land("Arch")],
});
assert.deepStrictEqual(cols.map((c) => c.title), ["Commander", "0", "2", "7+", "Lands"]);
assert.deepStrictEqual(cols.map((c) => c.count), [null, 1, 2, 2, 13]);
assert.deepStrictEqual(cols[2].cards.map((c) => c.name), ["Ant", "Zebra"]);
assert.deepStrictEqual(cols[4].cards.map((c) => c.name), ["Arch", "Forest"]);

// a deck without a commander has no column for one
assert.deepStrictEqual(L.columns({ commander: [], main: [card("A", 1, 4)] }).map((c) => c.title), ["1"]);
assert.strictEqual(L.total({ commander: [card("Boss", 4)], main: [card("A", 1, 4), land("Forest", 20)] }), 25);

// many kinds of land stand in two columns, each ending in a basic land
const many = [..."abcdefghijkl"].map((n) => land(n)).concat([land("Forest", 7), land("Island", 13)]);
cols = L.columns({ main: many });
assert.deepStrictEqual(cols.map((c) => c.title), ["Lands", ""]);
assert.strictEqual(cols[0].count, 32);
assert.strictEqual(cols[0].cards.at(-1).name, "Island");
assert.strictEqual(cols[1].cards.at(-1).name, "Forest");

// the columns fit the table, and the longest one its height
const s = L.spacing(Array(11).fill({ cards: Array(30).fill(0) }), 116);
assert.ok(64 + 10 * s.step + 116 <= 1440 - 40);
assert.ok(146 + 29 * s.dy + 116 * 1.4 <= 900);
assert.strictEqual(L.spacing([{ cards: [0] }], 116).dy, 30);

// who counts as Claude at a table
assert.ok(L.inRoom([{ who: "person" }, { who: "computer", ai: "Claude" }]));
assert.ok(!L.inRoom([{ who: "computer", ai: "Default" }]));
assert.ok(!L.atSetup([{ seated: false, ai: "Claude" }]));

// a message without `claude` says that nobody thinks and nobody stepped in
assert.deepStrictEqual(L.said(undefined), { thinking: null, steppedIn: new Map() });
assert.strictEqual(L.said({ thinking: 2, steppedIn: [] }).thinking, 2);
assert.strictEqual(L.said({ thinking: null, steppedIn: [[1, "Claude is busy."]] }).steppedIn.get(1), "Claude is busy.");
