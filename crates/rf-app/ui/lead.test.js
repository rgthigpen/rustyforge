"use strict";
// Run by tests/lead.rs: node ui/lead.test.js
const assert = require("assert");
globalThis.window = {};
require("./lead.js");
const L = window.Lead;

// two cards are taken each time a pack comes: "picks 3 and 4", then "pick 4"
assert.strictEqual(L.pickWords({ pick: 3, of: 20, twice: true }), "picks 3 and 4 of 20");
assert.strictEqual(L.pickWords({ pick: 4, of: 20, twice: false }), "pick 4 of 20");

// the cards that lead leave the piles, one card each: a second copy stays
const card = (name) => ({ name });
const picks = [card("Kamahl, Heart of Krosa"), card("Murder"), card("Murder"), card("Rograkh, Son of Rohgahh")];
assert.deepStrictEqual(L.inPiles(picks, [card("Kamahl, Heart of Krosa"), card("Rograkh, Son of Rohgahh")]).map((c) => c.name), ["Murder", "Murder"]);
assert.deepStrictEqual(L.inPiles(picks, [card("Murder")]).map((c) => c.name), ["Kamahl, Heart of Krosa", "Murder", "Rograkh, Son of Rohgahh"]);
assert.deepStrictEqual(L.inPiles(picks, [card("The Prismatic Piper")]).length, 4, "a free commander is not in the picks");
assert.strictEqual(L.inPiles(picks, []).length, 4);

// the title: short names joined with "and"
assert.strictEqual(L.title([card("Kamahl, Heart of Krosa"), card("Rograkh, Son of Rohgahh")]), "Kamahl and Rograkh");
assert.strictEqual(L.title([card("Gilanra, Caller of Wirewood")]), "Gilanra");
assert.strictEqual(L.title([card("The Prismatic Piper")]), "The Prismatic Piper");
assert.strictEqual(L.title([]), "");

// the line under the commander
const lead = (cards, outside) => ({ lead: cards.map(card), outside, whole: true });
const deck = [{ name: "Murder", count: 1 }, { name: "Plains", count: 3 }, { name: "Forest", count: 4 }];
assert.strictEqual(L.problem(lead([], []), deck), "Choose a commander");
assert.strictEqual(L.problem(lead(["Kamahl"], []), deck), null);
assert.strictEqual(L.problem(lead(["Kamahl"], ["Murder"]), deck), "Murder is not in its colors");
assert.strictEqual(L.problem(lead(["Kamahl"], ["Murder", "Plains"]), deck), "4 cards are not in its colors");
// one card of a kind counts for its copies: three Plains are three cards
assert.strictEqual(L.problem(lead(["Kamahl"], ["Plains"]), deck), "3 cards are not in its colors");
// cards of the pool that are not in the deck are not the deck's
assert.strictEqual(L.problem(lead(["Kamahl"], ["Doom Blade"]), deck), null);

// the count is in ember outside 60 to 100
assert.deepStrictEqual([59, 60, 100, 101].map(L.outOfRange), [true, false, false, true]);

// a pack card goes dim only once the commander is whole
assert.strictEqual(L.dim({ whole: false, outside: ["Murder"] }, "Murder"), false);
assert.strictEqual(L.dim({ whole: true, outside: ["Murder"] }, "Murder"), true);
assert.strictEqual(L.dim({ whole: true, outside: ["Murder"] }, "Wildsize"), false);
assert.strictEqual(L.dim(null, "Murder"), false);

// the winner of a table that was played has the lit stud: the points of everybody else
const table = { seats: [0, 1, 2, 3], points: [0, 3, 1, 2], done: true };
assert.deepStrictEqual([0, 1, 2, 3].map((i) => L.lit(table, i)), [false, true, false, false]);
assert.strictEqual(L.lit({ ...table, done: false }, 1), false, "nobody has won a table that is not played");
assert.strictEqual(L.lit({ seats: [4, 5, 6], points: [2, 0, 1], done: true }, 0), true, "a table of three");
assert.strictEqual(L.lit({ seats: [4, 5, 6, 7], points: [2, 2, 0, 0], done: true }, 0), false, "a game that was cut short has no winner");
assert.strictEqual(L.points(1), "1 point");
assert.strictEqual(L.points(0), "0 points");
console.log("lead ok");
