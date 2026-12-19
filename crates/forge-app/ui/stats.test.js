"use strict";
// Run by tests/stats.rs: node ui/stats.test.js
const assert = require("assert");
globalThis.window = {};
require("./stats.js");
const { tally, share, shuffle, hand } = window.Stats;

const L = (count, name, kind, mv, cost, makes = "") => ({ count, name, kind, mv, cost, makes });
// Boros Burn as the app checks it
const burn = [
  L(4, "Goblin Guide", "creature", 1, "{R}"), L(4, "Monastery Swiftspear", "creature", 1, "{R}"),
  L(4, "Eidolon of the Great Revel", "creature", 2, "{R}{R}"), L(2, "Phlage", "creature", 3, "{1}{R}{W}"),
  L(4, "Lightning Bolt", "instant", 1, "{R}"), L(4, "Boros Charm", "instant", 2, "{R}{W}"),
  L(4, "Lightning Helix", "instant", 2, "{R}{W}"), L(2, "Skullcrack", "instant", 2, "{1}{R}"),
  L(4, "Lava Spike", "sorcery", 1, "{R}"), L(4, "Rift Bolt", "sorcery", 3, "{2}{R}"), L(4, "Skewer the Critics", "sorcery", 3, "{2}{R}"),
  L(4, "Inspiring Vantage", "land", 0, null, "WR"), L(2, "Sacred Foundry", "land", 0, null, "WR"),
  L(4, "Bloodstained Mire", "land", 0, null, ""), L(6, "Mountain", "land", 0, null, "R"),
];
const t = tally(burn, []);
assert.deepStrictEqual(t.at, [0, 16, 14, 10, 0, 0, 0, 0]);
assert.strictEqual(t.average, "1.9");
assert.deepStrictEqual(t.rows, [{ k: "W", need: 10, have: 6 }, { k: "R", need: 44, have: 12 }]);
assert.strictEqual(share(10, t.needs), 19);
assert.strictEqual(share(6, t.haves), 33);

// the command zone counts in the curve, the costs and the sources
const withLeader = tally([L(1, "Sol Ring", "artifact", 1, "{1}", "C"), L(1, "Swamp", "land", 0, null, "B")], [L(1, "Edgar", "creature", 4, "{2}{B}{B}")]);
assert.deepStrictEqual(withLeader.at, [0, 1, 0, 0, 1, 0, 0, 0]);
assert.deepStrictEqual(withLeader.rows, [{ k: "B", need: 2, have: 1 }, { k: "C", need: 0, have: 1 }]);
const elf = tally([L(1, "Forest", "land", 0, null, "G")], [L(1, "Selvala", "creature", 3, "{1}{G}{G}", "*")]);
assert.deepStrictEqual(elf.rows, [{ k: "G", need: 2, have: 2 }]);

// any colour counts for each colour that the costs use, and never for colorless; a hybrid symbol for both colours
const any = tally([L(2, "Birds", "creature", 1, "{G}", "*"), L(1, "Hybrid", "instant", 1, "{R/W}")], []);
assert.deepStrictEqual(any.rows, [{ k: "W", need: 1, have: 2 }, { k: "R", need: 1, have: 2 }, { k: "G", need: 2, have: 2 }]);

// seven and eight or more mana value are one bar; an empty deck has nothing and no NaN
assert.strictEqual(tally([L(1, "Big", "creature", 9, "{9}")], []).at[7], 1);
const none = tally([], []);
assert.deepStrictEqual([none.at.every((n) => n === 0), none.average, none.rows.length], [true, "0.0", 0]);
assert.strictEqual(share(0, 0), 0);

// a hand is the same for the same seed and deck, has seven cards, and each draw adds one at the end
const a = hand(burn, 5, 0), b = hand(burn, 5, 0);
assert.deepStrictEqual(a.cards.map((c) => c.name), b.cards.map((c) => c.name));
assert.strictEqual(a.cards.length, 7);
const drawn = hand(burn, 5, 3);
assert.deepStrictEqual(drawn.cards.slice(0, 7).map((c) => c.name), a.cards.map((c) => c.name));
assert.strictEqual(drawn.cards.length, 10);
assert.strictEqual(hand(burn, 5, 99).cards.length, 7 + window.Stats.MOST_DRAWN);
assert.notDeepStrictEqual(hand(burn, 6, 0).cards.map((c) => c.name), a.cards.map((c) => c.name));
// lands first, then by mana value
const order = a.cards.map((c) => (c.kind === "land" ? -1 : c.mv));
assert.deepStrictEqual(order, order.slice().sort((x, y) => x - y));
// a shuffle keeps every card; a small deck is all in the hand and cannot be drawn from
assert.deepStrictEqual(shuffle([1, 2, 3, 4, 5], 9).sort(), [1, 2, 3, 4, 5]);
const few = hand([L(2, "Bolt", "instant", 1, "{R}"), L(1, "Mountain", "land", 0, null, "R")], 1, 4);
assert.deepStrictEqual([few.cards.length, few.left], [3, 0]);
assert.strictEqual(hand([], 1, 0).cards.length, 0);
console.log("ok");
