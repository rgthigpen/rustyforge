"use strict";
// Run by tests/side.rs: node ui/side.test.js
const assert = require("assert");
globalThis.window = { Table: { el: () => ({}), px: (n) => n + "px" } };
require("./side.js");
const { counts, move, changed, mayGo, fanned, piles, fans, columns } = window.Side;

const row = (name, mv, main, side, o = {}) => ({ name, mv, kind: "creature", main, side, firstMain: main, firstSide: side, ...o });
const cards = [row("Guide", 1, 4, 0), row("Mountain", 0, 56, 0, { kind: "land" }), row("Ornithopter", 0, 0, 0), row("Exile", 1, 0, 3), row("Peace", 2, 0, 12)];
const brought = counts(cards);
assert.deepStrictEqual(brought, [[4, 0], [56, 0], [0, 0], [0, 3], [0, 12]]);

// one copy goes over at a time, and none where there is none
const moved = move(move(brought, 0, "main"), 3, "side");
assert.deepStrictEqual(moved, [[3, 1], [56, 0], [0, 0], [1, 2], [0, 12]]);
assert.deepStrictEqual(move(brought, 0, "side"), brought);
assert.deepStrictEqual(brought[0], [4, 0], "the counts before are not touched");
assert.ok(changed(cards, moved) && !changed(cards, brought));
assert.ok(!changed(cards, move(move(moved, 0, "side"), 3, "main")), "moved back is not changed");
assert.deepStrictEqual(counts(cards, "firstMain", "firstSide"), brought);

// the next game may begin with a deck that is big enough and a sideboard that is not too big
assert.deepStrictEqual(mayGo(brought, 60, 15), { main: 60, side: 15, short: false, over: false, ok: true });
assert.ok(mayGo(move(brought, 0, "main"), 60, 15).short);
assert.ok(mayGo(move(brought, 0, "main"), 60, 15).over);
assert.ok(mayGo(move(brought, 3, "side"), 60, 15).ok, "a bigger deck is fine");
assert.ok(mayGo(move(brought, 0, "main"), 0, null).ok, "no limits");

// the sideboard: what it was brought with first, then what came from the deck; more than were there glows
assert.deepStrictEqual(fanned(cards, moved), [{ i: 3, n: 2, lit: false }, { i: 4, n: 12, lit: false }, { i: 0, n: 1, lit: true }]);
assert.deepStrictEqual(fanned(cards, counts(cards.map((c) => ({ ...c, side: 0 })))), []);

// the piles: by mana value, lands last; a card of no cost is not a land
const p = piles(cards, moved);
assert.deepStrictEqual(p.map((g) => [g.k, g.total]), [[1, 4], ["land", 56]]);
assert.deepStrictEqual(p[0].rows, [{ i: 3, n: 1, lit: true }, { i: 0, n: 3, lit: false }]);
assert.deepStrictEqual(piles([row("Ornithopter", 0, 1, 0), row("Big", 9, 1, 0), row("Six", 6, 1, 0)], [[1, 0], [1, 0], [1, 0]]).map((g) => [g.k, g.total]), [[0, 1], [6, 2]]);

// the fans stay on the table, above the crack, however many there are
for (const copies of [[], [1], [4], [3, 3, 3, 2, 2, 2], Array(15).fill(1), [...Array(10).fill(2), ...Array(5).fill(1)], Array(25).fill(1), Array(40).fill(4), [60]]) {
  const f = fans(copies);
  assert.strictEqual(f.places.length, copies.length);
  f.places.forEach(([x, y], i) => {
    assert.ok(x >= 48 && x + f.size + (copies[i] - 1) * f.fan <= 1440, `fan ${i} of ${copies.length} is off the table: ${x}`);
    assert.ok(y >= 70 && y + Math.round(f.size * 1.4) <= 306, `fan ${i} of ${copies.length} reaches the crack: ${y}`);
  });
}
assert.strictEqual(fans([3, 3, 3, 2, 2, 2]).size, 138);
assert.ok(new Set(fans(Array(25).fill(1)).places.map((q) => q[1])).size === 2, "too many for one row make two");

// the columns stay between the edge and the button, and a long pile goes on in the next one
const group = (k, n) => ({ k, rows: Array.from({ length: n }, (_, i) => ({ i, n: 1 })), total: n });
for (const groups of [[], [group(1, 1)], [group(1, 6), group(2, 2), group("land", 5)], [0, 1, 2, 3, 4, 5, 6, "land"].map((k) => group(k, k === 2 ? 12 : 3)), [group(1, 40)]]) {
  const c = columns(groups);
  c.cols.forEach((col, i) => {
    assert.ok(60 + i * c.step + c.size <= 1125, `column ${i} is too far right`);
    assert.ok(530 + (col.rows.length - 1) * c.strip + Math.round(c.size * 1.4) <= 836, `column ${i} is too long`);
  });
  assert.strictEqual(c.cols.reduce((n, col) => n + col.rows.length, 0), groups.reduce((n, g) => n + g.rows.length, 0));
}
const drawn = columns([1, 2, 3, 5, "land"].map((k) => group(k, k === 1 ? 6 : 2)));
assert.deepStrictEqual([drawn.size, drawn.step, drawn.cols.length], [124, 196, 5]);
console.log("side: ok");
