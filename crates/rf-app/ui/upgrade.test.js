"use strict";
// Run by tests/upgrade_ui.rs: node ui/upgrade.test.js
const assert = require("assert");
globalThis.window = {};
require("./upgrade.js");
const U = window.Upgrade;

const L = (count, name, set = null, art = null) => ({ count, name, set, art });
const deck = () => ({ kind: "duel", format: "Modern", main: [L(4, "Monastery Swiftspear", "PIO", "[1]"), L(4, "Lightning Bolt"), L(2, "Rabbit Battery")], side: [L(3, "Path to Exile")], commander: [] });
const answer = {
  found: [
    { name: "Monastery Swiftspear", id: "a", ups: [{ name: "Rabbit Battery", tier: "s" }, { name: "Soul-Scar Mage", tier: "c" }, { name: "Bomat Courier", tier: "s" }] },
    { name: "Path to Exile", id: "b", ups: [{ name: "Swords to Plowshares", tier: "s" }] },
    { name: "Lightning Bolt", id: "c", ups: [{ name: "Rabbit Battery", tier: "s" }] },
    { name: "Ghost", id: "d", ups: [{ name: "Swords to Plowshares", tier: "s" }] },
  ],
};

// which decks are asked about
assert.ok(U.asks(deck()));
assert.ok(U.asks({ kind: "commander", format: "", main: [], side: [] }));
assert.ok(!U.asks({ ...deck(), format: "Any" }));
assert.ok(!U.asks({ ...deck(), limited: true }));
assert.ok(!U.asks({ ...deck(), cube: true }));
assert.ok(!U.asks(null));

// the cards with better cards: those of the deck, without the better cards the deck has already
const bases = U.bases(answer, deck());
assert.deepStrictEqual(bases.map((b) => [b.name, b.zone, b.n, b.ups.map((u) => u.name)]), [
  ["Monastery Swiftspear", "main", 4, ["Soul-Scar Mage", "Bomat Courier"]],
  ["Path to Exile", "side", 3, ["Swords to Plowshares"]],
]);

// the groups, strictly better first, an empty one not at all
const g = U.groups(bases[0].ups);
assert.deepStrictEqual(g.map((x) => [x.word, x.ups.map((u) => u.name)]), [["strictly better", ["Bomat Courier"]], ["better in some decks", ["Soul-Scar Mage"]]]);
assert.deepStrictEqual(U.groups([{ name: "x", tier: "c" }]).map((x) => x.tier), ["c"]);

// the rows
assert.strictEqual(U.cut("a".repeat(46)), "a".repeat(46));
assert.strictEqual(U.cut("a".repeat(47)), "a".repeat(45) + "…");
const r = U.rows([["up", "MANA VALUE", "3", "2"], ["down", "TOUGHNESS", "2", "1"], ["up", "ADDS", "", "haste"], ["down", "DROPS", "", "prowess"], ["up", "ADDS", "", "x".repeat(80)], ["up", "A", "1", "2"], ["up", "B", "1", "2"]]);
assert.strictEqual(r.length, 6);
assert.deepStrictEqual(r.slice(0, 4), [
  { field: "mana value", text: "3  →  2", up: true },
  { field: "toughness", text: "2  →  1", up: false },
  { field: "adds", text: "+ haste", up: true },
  { field: "drops", text: "− prowess", up: false },
]);
assert.strictEqual(r[4].text, "+ " + "x".repeat(45) + "…");
assert.deepStrictEqual(U.rows(undefined), []);

// a swap: all copies, or one, into the better card, in the same part of the deck
let d = deck();
assert.strictEqual(U.swap(d, "Monastery Swiftspear", "main", "Bomat Courier", 4, { set: "KLD", number: "9" }, 4), 4);
assert.deepStrictEqual(d.main.map((l) => [l.name, l.count]), [["Lightning Bolt", 4], ["Rabbit Battery", 2], ["Bomat Courier", 4]]);
assert.deepStrictEqual(d.main[2], L(4, "Bomat Courier", "KLD", "[9]"));
d = deck();
assert.strictEqual(U.swap(d, "Monastery Swiftspear", "main", "Rabbit Battery", 1, null, 4), 1);
assert.deepStrictEqual(d.main.map((l) => [l.name, l.count]), [["Monastery Swiftspear", 3], ["Lightning Bolt", 4], ["Rabbit Battery", 3]]);
// the sideboard stays the sideboard
d = deck();
U.swap(d, "Path to Exile", "side", "Swords to Plowshares", 3, null, 4);
assert.deepStrictEqual(d.side, [L(3, "Swords to Plowshares")]);
assert.strictEqual(d.main.length, 3);
// a card that there may be fewer of is moved only as far as it goes, the rest stays
d = deck();
assert.strictEqual(U.swap(d, "Monastery Swiftspear", "main", "Legend", 4, null, 1), 1);
assert.deepStrictEqual(d.main.map((l) => [l.name, l.count]), [["Monastery Swiftspear", 3], ["Lightning Bolt", 4], ["Rabbit Battery", 2], ["Legend", 1]]);
// a card on two lines, one for each printing, is swapped as one card, the last line first
d = deck();
d.main.push(L(2, "Monastery Swiftspear", "KTK", "[118]"));
assert.strictEqual(U.swap(d, "Monastery Swiftspear", "main", "Legend", 3, null, 4), 3);
assert.deepStrictEqual(d.main.map((l) => [l.name, l.count]), [["Monastery Swiftspear", 3], ["Lightning Bolt", 4], ["Rabbit Battery", 2], ["Legend", 3]]);
// not in the deck: nothing happens
assert.strictEqual(U.swap(deck(), "Nothing", "main", "Legend", 1, null, 4), 0);

// the list shows at most so many, from where the wheel has gone
const many = Array.from({ length: 30 }, (_, i) => i);
assert.strictEqual(U.listed(many, 0).length, U.LISTED);
assert.strictEqual(U.listed(many, 99)[U.LISTED - 1], 29);
assert.strictEqual(U.listed([1, 2], 5).length, 2);
console.log("upgrade ok");
