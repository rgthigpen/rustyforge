"use strict";
// Run by tests/raise.rs: node ui/hand.test.js
const assert = require("assert");
globalThis.window = {};
globalThis.document = { getElementById: () => null, createElement: () => ({ style: {} }), addEventListener() {} };
require("./table.js");
const { handPlaces } = window.Table;

for (let n = 1; n <= 100; n++) {
  const { rows, size, step, at } = handPlaces(n);
  assert.strictEqual(at.length, n);
  for (const c of at) {
    // clear of the piles at the left (up to 320) and of the main button at the right (from 1150)
    assert.ok(720 + c.x - size / 2 >= 320 && 720 + c.x + size / 2 <= 1130, `${n} cards: one at ${c.x}`);
    // the top of every card, with its name, is well inside the window, and no card is turned far
    assert.ok(c.y >= 712 && c.y <= 780, `${n} cards: one at height ${c.y}`);
    assert.ok(Math.abs(c.turn) <= 11.25, `${n} cards: one turned ${c.turn}`);
  }
  // enough of each card shows to read its name, for every hand up to thirty cards; rows do not hide the one behind
  if (n > 1 && n <= 30) assert.ok(step >= 0.43 * size, `${n} cards: ${step} of ${size}`);
  if (rows > 1) assert.ok(new Set(at.map((c) => c.y)).size === rows && at.every((c, i) => !i || c.y === at[i - 1].y || c.y - at[i - 1].y >= 32));
  // from left to right, row after row
  assert.ok(at.every((c, i) => !i || c.x > at[i - 1].x || c.y > at[i - 1].y));
}
// a usual hand lies as it always did
assert.deepStrictEqual(handPlaces(7).at.map((c) => c.turn), [-7.5, -5, -2.5, 0, 2.5, 5, 7.5]);
assert.deepStrictEqual([handPlaces(10).rows, handPlaces(11).rows, handPlaces(24).rows, handPlaces(25).rows], [1, 2, 2, 3]);
// lands pile whatever their art, other cards only if their pictures are the same
const { pileKey } = window.Table;
const printed = (name, types, set) => ({ name, types, img: `c|${name}||${set}|` });
const one = (name, types, set) => pileKey(printed(name, types, set), new Map());
assert.strictEqual(one("Mountain", "Basic Land - Mountain", "M10"), one("Mountain", "Basic Land - Mountain", "TLE"));
assert.notStrictEqual(one("Goblin Guide", "Creature - Goblin", "M10"), one("Goblin Guide", "Creature - Goblin", "TLE"));
assert.strictEqual(one("Goblin Guide", "Creature - Goblin", "TLE"), one("Goblin Guide", "Creature - Goblin", "TLE"));
// a token that something is at work on, or that has what the others have not, is not lost in their pile
const goblin = (more) => pileKey({ name: "Goblin Token", types: "Creature - Goblin", token: true, img: "t|r_1_1_goblin|", now: [1, 1], ...more }, new Map());
assert.strictEqual(goblin({}), goblin({}));
assert.strictEqual(goblin({ kws: ["Haste", "Flying"] }), goblin({ kws: ["Flying", "Haste"] }));
for (const more of [{ work: ["Attacks this turn if able"] }, { gained: ["{T}: Add {R}."] }, { kws: ["Haste"] }, { colors: "R" }, { types: "Artifact Creature - Goblin" }]) assert.notStrictEqual(goblin(more), goblin({}), JSON.stringify(more));
console.log("ok");
