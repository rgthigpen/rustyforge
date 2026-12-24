"use strict";
// Run by tests/raise.rs: node ui/raise.test.js
const assert = require("assert");
globalThis.window = {};
const none = { setAttribute() {} };
globalThis.document = { getElementById: () => none, createElement: () => ({ setAttribute() {} }) };
require("./raise.js");
const { place } = window.Raise;

// a card in the open grows to twice its size where it is
assert.deepStrictEqual(place(700, 400, 100, 140, false), { scale: 2, x: 700, y: 400 });
// a small one to twice its size, a big one no wider than 360, a very big one a little
assert.strictEqual(Math.round(place(700, 400, 60, 84, false).scale * 60), 120);
assert.strictEqual(Math.round(place(700, 400, 240, 336, false).scale * 240), 360);
assert.strictEqual(Math.round(place(700, 400, 400, 560, false).scale * 400), 414);
// a hand card that hangs out of the window, and one in a corner, are moved until all of them shows
const hand = place(700, 890, 160, 224, false);
assert.ok(hand.y + (224 * hand.scale) / 2 <= 892.001 && hand.x === 700);
const corner = place(5, 5, 100, 140, false);
assert.ok(corner.x - 100 >= 7.999 && corner.y - 140 >= 7.999);
// a tapped card is as wide as it is long
const tapped = place(1435, 400, 100, 140, true);
assert.ok(Math.abs(tapped.x + 140 - 1432) < 0.001);
console.log("ok");
