"use strict";
// Run by tests/skins.rs-style runners: node ui/planes.test.js
const assert = require("assert");
globalThis.window = {};
require("./planes.js");
const { limits, tally, fault, randomTen, label } = window.Planes;

// CR 901.3: ten cards, two phenomena; CR 901.15a: forty or ten for each player, and twice as many phenomena as players
assert.deepStrictEqual(limits(3, false), { least: 10, most: 2 });
assert.deepStrictEqual(limits(2, true), { least: 20, most: 4 });
assert.deepStrictEqual(limits(5, true), { least: 40, most: 10 });
assert.deepStrictEqual(limits(1, true), { least: 10, most: 2 });

const all = [];
for (let i = 1; i <= 30; i++) all.push({ name: `Plane ${i}`, kind: "plane", img: "" });
for (let i = 1; i <= 4; i++) all.push({ name: `Phenomenon ${i}`, kind: "phenomenon", img: "" });
const kinds = new Map(all.map((p) => [p.name, p.kind]));
const planes = (n) => all.filter((p) => p.kind === "plane").slice(0, n).map((p) => p.name);
const phenomena = (n) => all.filter((p) => p.kind === "phenomenon").slice(0, n).map((p) => p.name);

assert.deepStrictEqual(tally([...planes(5), ...phenomena(2)], kinds), { total: 7, phenomena: 2, planes: 5 });
assert.strictEqual(fault(planes(9), kinds, 2, false), "Too few planes: 9 of 10");
assert.strictEqual(fault(planes(10), kinds, 2, false), null);
assert.strictEqual(fault([...planes(10), ...phenomena(3)], kinds, 2, false), "Too many phenomena: 3 of 2");
assert.strictEqual(fault([...planes(18), ...phenomena(2)], kinds, 2, true), null, "twenty is enough for two players");
assert.strictEqual(fault(planes(19), kinds, 2, true), "Too few planes: 19 of 20");
assert.strictEqual(fault([...planes(20), ...phenomena(4)], kinds, 2, true), null, "four phenomena are fine for two players");

// random 10: ten planes, each once, never a phenomenon
const ten = randomTen(all);
assert.strictEqual(ten.length, 10);
assert.strictEqual(new Set(ten).size, 10);
assert.ok(ten.every((n) => kinds.get(n) === "plane"));
assert.deepStrictEqual(randomTen(all, () => 0), planes(10), "the first one each time takes the first ten");
assert.strictEqual(randomTen(all.slice(0, 4)).length, 4, "fewer than ten if there are not more");

assert.strictEqual(label(undefined, 0), "Random");
assert.strictEqual(label({ from: "random", picked: ["A"] }, 0), "Random");
assert.strictEqual(label({ from: "picked", picked: ["A", "B"] }, 0), "2");
assert.strictEqual(label({ from: "picked", picked: [] }, 0), "Random");
assert.strictEqual(label({ from: "deck", picked: [] }, 14), "Deck's 14");
assert.strictEqual(label({ from: "deck", picked: [] }, 0), "Random");
console.log("ok");
