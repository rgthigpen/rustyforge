"use strict";
// Run by tests/copies.rs: node ui/copies.test.js
const assert = require("assert");
globalThis.window = {};
require("./copies.js");
const C = window.Copies;

const deck = () => ({
  main: [
    { name: "Shock", count: 1, set: "M19", art: "[156]" },
    { name: "Bolt", count: 3, set: "MSC", art: "[806]" },
    { name: "Mountain", count: 20, set: null, art: null },
  ],
  side: [{ name: "Bolt", count: 1, set: "MSC", art: "[806]" }],
});
const lines = (list, name) => list.filter((l) => l.name === name).map((l) => `${l.count} ${l.set} ${l.art}`);

// each copy by itself, the sideboard's last
let d = deck();
assert.strictEqual(C.of(d, "Bolt").length, 4);
assert.deepStrictEqual(C.of(d, "Bolt").map((c) => c.which), ["main", "main", "main", "side"]);
assert.deepStrictEqual(C.on(d, "Bolt", "side", { set: "msc", art: "[806]" }), [3]);

// one copy gets another printing: a line of its own, beside the others, and nothing else moves
let copies = C.of(d, "Bolt");
copies[1] = { ...copies[1], ...C.lineOf({ set: "TLE", number: "32" }) };
C.write(d, "Bolt", copies);
assert.deepStrictEqual(d.main.map((l) => l.name), ["Shock", "Bolt", "Bolt", "Mountain"]);
assert.deepStrictEqual(lines(d.main, "Bolt"), ["2 MSC [806]", "1 TLE [32]"]);
assert.deepStrictEqual(lines(d.side, "Bolt"), ["1 MSC [806]"]);

// all get the same one: one line again, and the count is what it was
copies = C.of(d, "Bolt").map((c) => ({ ...c, set: "FCA", art: "[40]" }));
C.write(d, "Bolt", copies);
assert.deepStrictEqual(lines(d.main, "Bolt"), ["3 FCA [40]"]);
assert.deepStrictEqual(lines(d.side, "Bolt"), ["1 FCA [40]"]);

// one more or less goes to the printing asked for, else to the last line
d = { main: [{ name: "Bolt", count: 1, set: "A", art: "[1]" }, { name: "Bolt", count: 1, set: "B", art: "[2]" }], side: [] };
assert.strictEqual(C.find(d.main, "Bolt", { set: "a", art: "[1]" }).set, "A");
assert.strictEqual(C.find(d.main, "Bolt", { set: "C", art: "[3]" }).set, "B");
assert.strictEqual(C.find(d.main, "Bolt").set, "B");
assert.strictEqual(C.find(d.main, "Shock"), undefined);

// which picture a line shows
const P = [{ set: "MSC", number: "806" }, { set: "TLE", number: "32" }, { set: "TLE", number: "33" }];
assert.strictEqual(C.shown(P, { set: "tle", art: "[33]" }), 2);
assert.strictEqual(C.shown(P, { set: "TLE", art: null }), 1);
assert.strictEqual(C.shown(P, { set: "TLE", art: "[99]" }), 1);
assert.strictEqual(C.shown(P, { set: null }, 1), 1);
assert.strictEqual(C.shown(P, { set: "XXX", art: "[1]" }, 0), 0);
