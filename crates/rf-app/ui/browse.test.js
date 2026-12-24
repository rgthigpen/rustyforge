"use strict";
// Run by tests/browse.rs: node ui/browse.test.js
const assert = require("assert");
globalThis.window = {};
require("./browse.js");
const { plan, heightOf, rowsOf, at, ROW, TOP, VIEW } = window.Browse;

assert.deepStrictEqual(at(0), [32, TOP]);
assert.deepStrictEqual(at(9), [32 + 129, TOP + ROW]);
assert.strictEqual(rowsOf(0), 0);
assert.strictEqual(rowsOf(8), 1);
assert.strictEqual(rowsOf(9), 2);
// nothing found: nothing to draw, nothing to ask for
assert.deepStrictEqual(plan(0, 0), { from: 0, to: -1, pages: [] });
// three cards are one row on the first page
assert.deepStrictEqual(plan(0, 3), { from: 0, to: 0, pages: [0] });
// at the top of many: the rows that show (4 and a bit) and one more below; a page is five rows, so that is two pages
const top = plan(0, 32000);
assert.strictEqual(top.from, 0);
assert.strictEqual(top.to, Math.floor((VIEW - TOP) / ROW) + 1);
assert.deepStrictEqual(top.pages, [0, 1]);
// in the middle: only rows around the scroll position, and the pages they are on
const mid = plan(1000 * ROW, 32000);
assert.ok(mid.from > 900 && mid.to - mid.from <= 7);
assert.deepStrictEqual(mid.pages, [...new Set(mid.pages)].sort((a, b) => a - b));
for (const p of mid.pages) assert.ok(p * 5 <= mid.to && p * 5 + 4 >= mid.from);
assert.ok(mid.pages.includes(Math.floor((mid.from * 8) / 40)) && mid.pages.includes(Math.floor((mid.to * 8) / 40)));
// at the end: the last row, and the last page, which is not full
const count = 32001;
const end = plan(heightOf(count) - VIEW, count);
assert.strictEqual(end.to, rowsOf(count) - 1);
assert.strictEqual(end.pages[end.pages.length - 1], Math.floor((count - 1) / 40));
assert.ok(end.pages.every((p) => p * 40 < count));
// the scroll position can not run past what there is
assert.ok(heightOf(count) > rowsOf(count) * ROW);
console.log("ok");
