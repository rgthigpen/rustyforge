"use strict";
// Run with node ui/puzzles.test.js
const assert = require("assert");
const P = require("./puzzles.js");

const card = (name) => ({ name });
const pz = (id, o = {}) => ({ id, title: "", hand: [], solved: false, ...o });
const all = [
  { tab: "sets", code: "NEW", name: "Newest Set", puzzles: [pz("n1", { solved: true }), pz("n2", { hand: [card("Giant Growth")] }), pz("n3", { solved: true }), pz("n4")] },
  { tab: "sets", code: "OLD", name: "Older Set", puzzles: [pz("o1", { solved: true }), pz("o2", { hand: [card("Lightning Bolt")] })] },
  { tab: "others", code: "TUT", name: "Tutorial", puzzles: [pz("t1", { title: "First steps" }), pz("t2", { title: "Flying over" })] },
];

// which puzzle Next goes to: the next one of the group that is not solved, never an earlier one
assert.strictEqual(P.next(all, "n1"), "n2");
assert.strictEqual(P.next(all, "n2"), "n4");
assert.strictEqual(P.next(all, "n4"), null);
assert.strictEqual(P.next(all, "o2"), null);
assert.strictEqual(P.next(all, "gone"), null);

// which one is chosen when the list opens: the newest set and its first unsolved puzzle
assert.deepStrictEqual(P.opening(all), { tab: "sets", code: "NEW", id: "n2" });
const done = [{ tab: "sets", code: "NEW", name: "N", puzzles: [pz("n1", { solved: true })] }];
assert.strictEqual(P.opening(done).id, "n1");
assert.strictEqual(P.opening([all[2]]).tab, "others");
assert.strictEqual(P.opening([]), null);
assert.deepStrictEqual(P.find(all, "o2"), { tab: "sets", code: "OLD", id: "o2" });

// the search: set names and codes, puzzle names, cards in hand
const codes = (tab, q) => P.shown(all, tab, q).map((g) => g.code);
assert.deepStrictEqual(codes("sets", ""), ["NEW", "OLD"]);
assert.deepStrictEqual(codes("sets", " older "), ["OLD"]);
assert.deepStrictEqual(codes("sets", "new"), ["NEW"]);
assert.deepStrictEqual(codes("sets", "bolt"), ["OLD"]);
assert.deepStrictEqual(codes("others", "flying"), ["TUT"]);
assert.deepStrictEqual(codes("sets", "flying"), []);
assert.deepStrictEqual(codes("sets", "nothing at all"), []);
// what is chosen among what is found
assert.strictEqual(P.pick(all, "sets", "", { code: "OLD", id: "o2" }).p.id, "o2");
assert.strictEqual(P.pick(all, "sets", "bolt", { code: "NEW", id: "n2" }).p.id, "o2");
assert.strictEqual(P.pick(all, "others", "flying", null).p.id, "t2");
assert.strictEqual(P.pick(all, "sets", "older", null).p.id, "o1");
assert.strictEqual(P.pick(all, "sets", "nothing at all", null).p, null);

// the goal in the turn words: on your own turn, if there is one
const board = (active, watching) => ({ me: 0, active, watching, players: [{ id: 0 }, { id: 1 }] });
const puzzle = { goal: "Win this turn" };
assert.strictEqual(P.turnGoal(puzzle, board(0)), "Win this turn");
assert.strictEqual(P.turnGoal(puzzle, board(1)), null);
assert.strictEqual(P.turnGoal(puzzle, board(0, true)), null);
assert.strictEqual(P.turnGoal({ goal: "" }, board(0)), null);
assert.strictEqual(P.turnGoal(null, board(0)), null);
assert.strictEqual(P.turnGoal(puzzle, null), null);

console.log("puzzles ok");
