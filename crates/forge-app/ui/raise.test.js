"use strict";
// Run by tests/raise.rs: node ui/raise.test.js
const assert = require("assert");
globalThis.window = {};
const none = { setAttribute() {} };
globalThis.document = { getElementById: () => none, createElement: () => ({ setAttribute() {} }) };
require("./raise.js");
const { place } = window.Raise;

// a card in the open grows where it is
assert.deepStrictEqual(place(700, 400, 100, 140, false), { scale: 1.15, x: 700, y: 400 });
// a small one by enough to see, a big one by not too much
assert.strictEqual(Math.round(place(700, 400, 60, 84, false).scale * 60), 74);
assert.strictEqual(Math.round(place(700, 400, 300, 420, false).scale * 300), 330);
// a hand card that hangs out of the window, and one in a corner, are moved until all of them shows
const hand = place(700, 890, 160, 224, false);
assert.ok(hand.y + (224 * hand.scale) / 2 <= 892.001 && hand.x === 700);
const corner = place(5, 5, 100, 140, false);
assert.ok(corner.x - 57.5 >= 7.999 && corner.y - 80.5 >= 7.999);
// a tapped card is as wide as it is long
const tapped = place(1435, 400, 100, 140, true);
assert.ok(Math.abs(tapped.x + 80.5 - 1432) < 0.001);
console.log("ok");
