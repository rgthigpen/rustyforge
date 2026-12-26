"use strict";
// Run by tests/order.rs: node ui/order.test.js
const assert = require("assert");
globalThis.window = { Table: { el: () => ({}), px: (n) => n + "px" } };
require("./order.js");
const { words, geometry, slotAt, moved, answer } = window.Order;

// what the engine does with the answer: the first goes on the stack first, so the last one resolves first
const resolves = (placed, triggers) => placed.map((i) => triggers[i]).reverse();

// untouched, the order is the one the engine offered
assert.deepStrictEqual(answer([0, 1, 2]), [0, 1, 2]);

// the leftmost card dragged to the right end goes on the stack last, and so resolves first
const dragged = moved([0, 1, 2], 0, 2);
assert.deepStrictEqual(dragged, [1, 2, 0]);
assert.deepStrictEqual(resolves(answer(dragged), ["A", "B", "C"]), ["A", "C", "B"]);

// left to right on the screen is last to first in resolving
const screen = ["draw", "scry", "exile"];
const ids = [0, 1, 2];
assert.deepStrictEqual(resolves(answer(ids), screen), ["exile", "scry", "draw"]);

// moving there and back is no change; every place can be reached
assert.deepStrictEqual(moved(moved([0, 1, 2, 3], 3, 0), 0, 3), [0, 1, 2, 3]);
for (let from = 0; from < 4; from++) for (let to = 0; to < 4; to++) assert.strictEqual(moved([0, 1, 2, 3], from, to)[to], from);

// the place under a dragged card, kept inside the stack
const g = geometry(4, true);
assert.strictEqual(slotAt(0, g.step, 4), 0);
assert.strictEqual(slotAt(g.step * 2.4, g.step, 4), 2);
assert.strictEqual(slotAt(-500, g.step, 4), 0);
assert.strictEqual(slotAt(9999, g.step, 4), 3);

// the stack always fits in the window, however many there are
for (let n = 2; n <= 12; n++) assert.ok(geometry(n, true).total <= 1100.001, `n=${n}`);
// where the cards go, as the question says it: a title, then what the first and the last choice end up as
const arrange = (about) => words({ asks: "Arrange", about });
const top = arrange("Order on top of your library\nBottom\nTop");
assert.deepStrictEqual([top.heading, top.first, top.last, top.turned], ["Order on top of your library", "Top", "Bottom", true]);
const grave = arrange("Order in your graveyard\nBottom\nTop");
assert.deepStrictEqual([grave.heading, grave.first, grave.last, grave.turned], ["Order in your graveyard", "Top", "Bottom", true]);
const under = arrange("Order for the bottom of Ana's library\nTop\nBottom");
assert.deepStrictEqual([under.heading, under.first, under.last, under.turned], ["Order for the bottom of Ana's library", "Top", "Bottom", false]);
// only the order of doing things
const doing = arrange(undefined);
assert.deepStrictEqual([doing.first, doing.last, doing.turned], ["First", "Last", false]);
// what a replacement says it is about is not words for an order
assert.strictEqual(words({ asks: "OrderTriggers", about: "a\nb\nTop" }).turned, false);

// drawn the other way round, the answer is still in the engine's order: untouched it is the one that was offered
const offered = [0, 1, 2];
assert.deepStrictEqual(answer(offered, true), [2, 1, 0]);
assert.deepStrictEqual(answer(answer(offered, true), true), offered);
// the card dragged to the left end, under "Top", is sent last: the engine moves it last, so it ends up on top
const shown = moved(answer(offered, true), 2, 0);
assert.deepStrictEqual(shown, [0, 2, 1]);
assert.deepStrictEqual(answer(shown, true), [1, 2, 0]);
console.log("ok");
