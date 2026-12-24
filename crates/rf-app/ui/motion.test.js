"use strict";
// Run by tests/motion.rs: node ui/motion.test.js
const assert = require("assert");
globalThis.window = {};
require("./motion.js");
const { factor, span, shift, plan, turnOf, from, to } = window.Motion;

// the setting rules the speed, and reduced motion beats it
assert.strictEqual(factor("at once", false), 0);
assert.strictEqual(factor("quick", false), 1);
assert.strictEqual(factor("slow", false), 2.5);
assert.strictEqual(factor(undefined, false), 1);
assert.strictEqual(factor("slow", true), 0);
assert.strictEqual(span(110, 2.5), 275);
assert.strictEqual(span(110, 0), 0);

// a card that stays put, even a pixel off, does not move; one that turns or goes does
const a = { x: 100, y: 200, w: 80, h: 112, turn: 0 };
assert.strictEqual(shift(a, { ...a, x: 100.5 }), null);
assert.deepStrictEqual(shift(a, { ...a, x: 140, turn: 90 }), { dx: -40, dy: 0, from: 0, to: 90 });
assert.ok(shift(a, { ...a, turn: 90 }));
// the tilt that a card is laid down with is not a turn
assert.strictEqual(shift(a, { ...a, turn: 2 }), null);
assert.deepStrictEqual(shift(a, { ...a, x: 140, turn: 2 }), { dx: -40, dy: 0, from: 2, to: 2 });
// the middle counts, not the corner: a card that is the same place but bigger has not moved
assert.strictEqual(shift(a, { x: 90, y: 186, w: 100, h: 140, turn: 0 }), null);
assert.strictEqual(from({ dx: 5, dy: -3, from: 90, to: 0 }), "translate(5px, -3px) rotate(90deg)");
assert.strictEqual(turnOf("rotate(-1.4deg)"), -1.4);
assert.strictEqual(turnOf(""), 0);

// which cards move between two drawings: those in both, those that came, those that went
const before = new Map([[1, a], [2, a], [3, a]]);
const after = new Map([[1, a], [2, { ...a, y: 300 }], [4, a]]);
const p = plan(before, after);
assert.deepStrictEqual(p.moved.map((m) => m[0]), [2]);
assert.deepStrictEqual(p.came, [4]);
assert.deepStrictEqual(p.gone, [3]);
// a drawing that changed nothing but the lights has nothing to animate
assert.deepStrictEqual(plan(before, new Map(before)), { moved: [], came: [], gone: [] });
// too many at once: none
const big = new Map(Array.from({ length: 50 }, (_, i) => [i, a]));
assert.strictEqual(plan(new Map(), big), null);
console.log("ok");
// a card from a library starts small, and comes to where it lies
assert.strictEqual(from({ dx: 1, dy: 2, from: 0, to: 90, k: 0.5 }), "translate(1px, 2px) rotate(0deg) scale(0.5)");
assert.strictEqual(to({ dx: 1, dy: 2, from: 0, to: 90, k: 0.5 }), "translate(0px, 0px) rotate(90deg) scale(1)");
