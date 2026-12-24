"use strict";
// Run by tests/cube_ui.rs: node ui/cube.test.js
const assert = require("assert");
globalThis.window = {};
require("./cube.js");
const { colorOf, groupsOf, stack, layout, range, nub, seats, STRIP, ROOM, FULL } = window.Cube;

const C = (name, kind, mv, colors, count = 1) => ({ name, kind, mv, colors, count });
const cards = [
  C("Bolt", "instant", 1, "R"), C("Axe", "sorcery", 1, "R"), C("Wrath", "sorcery", 4, "W"), C("Boros Charm", "instant", 2, "RW"),
  C("Plains", "land", 0, "", 3), C("Sol Ring", "artifact", 1, ""), C("Ash", "creature", 1, "R", 2),
];
assert.deepStrictEqual(["Bolt", "Boros Charm", "Plains", "Sol Ring"].map((n) => colorOf(cards.find((c) => c.name === n))), ["R", "M", "land", "C"]);

// by color: eight columns even when empty, by mana value then name
const g = groupsOf(cards, "color");
assert.deepStrictEqual(g.map((x) => x.k), ["W", "U", "B", "R", "G", "M", "C", "land"]);
assert.deepStrictEqual(g[3].es.map((c) => c.name), ["Ash", "Axe", "Bolt"]);
assert.deepStrictEqual(g.map((x) => x.total), [1, 0, 0, 4, 0, 1, 1, 3]);
// by mana value and by type only have the columns that have cards
assert.deepStrictEqual(groupsOf(cards, "mv").map((x) => x.k), [1, 2, 4, "land"]);
assert.deepStrictEqual(groupsOf(cards, "type").map((x) => x.k), ["creature", "instant", "sorcery", "artifact", "land"]);
assert.deepStrictEqual(groupsOf([], "mv"), []);

// a small gap where the mana value goes up, none in a column of one mana value
const st = stack(g[3].es.concat(C("Fire", "sorcery", 3, "R")), "color");
assert.deepStrictEqual(st.ys, [0, STRIP, 2 * STRIP, 3 * STRIP + 7]);
assert.strictEqual(st.height, 3 * STRIP + 7 + FULL);
assert.deepStrictEqual(stack([C("a", "x", 1), C("b", "x", 2)], "mv").ys, [0, STRIP]);
assert.deepStrictEqual(stack([], "color"), { ys: [], height: 0 });

// eight columns are closer than seven
assert.strictEqual(layout(cards, "color").step, 98);
assert.strictEqual(layout(cards, "type").step, 110);
assert.ok(layout(cards, "color").cols.every((c) => c.dent >= 30 && c.dent <= 52));

// only the strips in view and a few under them
const big = { es: Array.from({ length: 100 }, (_, i) => C("c" + i, "creature", 1, "G")) };
Object.assign(big, stack(big.es, "color"));
const [from, to] = range(big, 0);
assert.strictEqual(from, 0);
assert.ok(to > ROOM / STRIP && to < ROOM / STRIP + 4, `to ${to}`);
const [f2, t2] = range(big, 50 * STRIP);
assert.ok(f2 >= 49 && f2 <= 50 && t2 - f2 < 35, `${f2} ${t2}`);
assert.deepStrictEqual(range({ es: [], ys: [] }, 0), [0, -1]);
assert.strictEqual(range(big, 99999)[0], 99);

// the scroll bar: as long as what shows is of all, at the end when scrolled to the end
assert.deepStrictEqual(nub(100, 0), { h: 540, y: 0 });
const n = nub(big.height, big.height - ROOM);
assert.strictEqual(n.y + n.h, 540);
assert.ok(nub(1e6, 0).h === 60);

assert.deepStrictEqual(seats(3), [true, true, true, false, false, false, false, false]);
assert.strictEqual(seats(0).some(Boolean), false);
console.log("ok");
