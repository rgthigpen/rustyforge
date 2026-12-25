"use strict";
// Run by tests/mana.rs: node ui/mana.test.js
const assert = require("assert");
globalThis.window = {};
require("./mana.js");
const { lines, asked, isKind, place } = window.Mana;
const ways = (list) => list.map((l) => l.way);
const make = (way) => ({ kind: Number("WUBRGC".indexOf(way)), way: `Add {${way}}` });

// one ability with a choice: a line for each kind, each with the kind to answer with
const harbor = [{ i: 3, card: 7, kind: "mana", way: "Add {G} or {U}", text: "t", makes: [make("U"), make("G")] }];
assert.deepStrictEqual(ways(lines(harbor)), ["Add {U}", "Add {G}"]);
assert.deepStrictEqual(lines(harbor).map((l) => [l.i, l.kind]), [[3, 1], [3, 4]]);

// two abilities, as Watery Grave: as they were, with no kind to answer with
const grave = [{ i: 0, way: "Add {U}" }, { i: 1, way: "Add {B}" }];
assert.deepStrictEqual(ways(lines(grave)), ["Add {U}", "Add {B}"]);
assert.ok(lines(grave).every((l) => l.kind === undefined));

// a basic land is one line, so a click taps it
assert.strictEqual(lines([{ i: 0, way: "Add {G}" }]).length, 1);

// a painland: all of them flat, and those that hurt say so
const pain = [
  { i: 0, kind: "mana", way: "Add {C}" },
  { i: 1, kind: "mana", way: "Add {G} or {U}", also: "1 damage", makes: [make("U"), make("G")] },
];
assert.deepStrictEqual(ways(lines(pain)), ["Add {C}", "Add {U}, 1 damage", "Add {G}, 1 damage"]);

// what every line does alike is not said: there is nothing to tell apart
const confluence = [{ i: 0, kind: "mana", also: "pay 1 life", makes: ["W", "U", "B", "R", "G"].map(make) }];
assert.deepStrictEqual(ways(lines(confluence)), ["Add {W}", "Add {U}", "Add {B}", "Add {R}", "Add {G}"]);

// an ability that is no mana ability does not make a mana line say more
assert.deepStrictEqual(ways(lines([{ i: 0, kind: "activate", way: "{1} Draw" }, confluence[0]]))[1], "Add {W}");

// the engine's own question which kind
const q = [{ i: 0, text: "green" }, { i: 1, text: "colorless" }];
assert.deepStrictEqual(ways(asked(q)), ["Add {G}", "Add {C}"]);
assert.ok(isKind("blue") && !isKind("Flying") && !isKind("toString"));
// the color a mana ability chooses comes with a capital
assert.ok(isKind("Blue"));
assert.deepStrictEqual(ways(asked([{ i: 0, text: "White" }])), ["Add {W}"]);

// the menu stays on the table and off its card: at the right edge, at the bottom, over the hand
const menu = { w: 120, h: 170 };
const covers = (card, at) =>
  at.left < card.x + card.w / 2 && at.left + menu.w > card.x - card.w / 2 && at.top < card.y + card.h / 2 && at.top + menu.h > card.y - card.h / 2;
for (const card of [{ x: 300, y: 500, w: 90, h: 126 }, { x: 1400, y: 640, w: 90, h: 126 }, { x: 40, y: 80, w: 90, h: 126 }, { x: 720, y: 830, w: 120, h: 168 }, { x: 1430, y: 850, w: 120, h: 168 }]) {
  const at = place(card, menu);
  assert.ok(at.left >= 8 && at.left + menu.w <= 1432 && at.top >= 8 && at.top + menu.h <= 892, JSON.stringify([card, at]));
  assert.ok(!covers(card, at), JSON.stringify([card, at]));
}

// the menu keeps off what is written beside its card, on the other side if need be
const words = { left: 910, top: 380, w: 320, h: 190 };
const beside = { x: 850, y: 500, w: 90, h: 126 };
const at = place(beside, menu, [words]);
assert.ok(at.left + menu.w <= beside.x - beside.w / 2, JSON.stringify(at));
// with no side free it goes over the card
const both = place(beside, menu, [words, { left: 600, top: 380, w: 180, h: 190 }]);
assert.ok(both.top + menu.h <= beside.y - beside.h / 2, JSON.stringify(both));

console.log("mana: ok");
