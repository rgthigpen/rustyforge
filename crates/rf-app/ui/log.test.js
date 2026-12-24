"use strict";
// Run by tests/log_ui.rs: node ui/log.test.js
const assert = require("assert");
const L = require("./log.js");

const card = (c) => ({ c });
const who = (p) => ({ p });
const e = (k, p, more = {}) => ({ k, p, t: 1, f: "Main1", ...more });

// a spell that resolves with nothing between: one block, with what it did under it
let turns = L.group([
  e("turn", ["Turn 1, ", "Ann's turn"], { f: "Untap" }),
  e("cast", [who("Ann"), " casts ", card("Lightning Bolt"), " targeting ", card("Bears")], { i: 1 }),
  e("resolve", [card("Lightning Bolt"), " resolves"], { i: 1 }),
  e("damage", [card("Lightning Bolt"), " deals 3 damage to ", card("Bears")], { u: 1 }),
  e("zone", [card("Bears"), " dies"], { u: 1 }),
]);
assert.strictEqual(turns.length, 1);
let [spell] = turns[0].nodes;
assert.strictEqual(spell.type, "spell");
assert.deepStrictEqual(spell.outcome.parts, ["resolved"]);
assert.strictEqual(spell.below.length, 2);

// the same thing said again and again under a spell is one line
turns = L.group([
  e("cast", [who("Bo"), " casts ", card("Goblin Lore")], { i: 1 }),
  e("resolve", [card("Goblin Lore"), " resolves"], { i: 1 }),
  ...Array.from({ length: 4 }, () => e("draw", [who("Bo"), " draws a card"], { u: 1 })),
]);
assert.deepStrictEqual(turns[0].nodes[0].below.map((l) => l.n), [4]);

// something in between: the cast says how it ended, and what it did is a block of its own further down
turns = L.group([
  e("cast", [who("Ann"), " casts ", card("Giant Growth")], { i: 1 }),
  e("cast", [who("Bo"), " casts ", card("Shock")], { i: 2 }),
  e("resolve", [card("Shock"), " resolves"], { i: 2 }),
  e("damage", [card("Shock"), " deals 2 damage to ", card("Bears")], { u: 2 }),
  e("resolve", [card("Giant Growth"), " resolves"], { i: 1 }),
  e("other", [card("Bears"), " gets +3/+3"], { u: 1 }),
]);
const kinds = turns[0].nodes.map((n) => n.type);
assert.deepStrictEqual(kinds, ["spell", "spell", "later"]);
assert.strictEqual(turns[0].nodes[0].outcome.kind, "resolve");
assert.strictEqual(turns[0].nodes[2].below.length, 1);
assert.strictEqual(turns[0].nodes[1].below.length, 1);

// countered, and no target left
turns = L.group([
  e("cast", [who("Ann"), " casts ", card("Bears")], { i: 1 }),
  e("counter", [card("Bears"), " is countered by ", card("Counterspell")], { i: 1 }),
  e("cast", [who("Ann"), " casts ", card("Murder")], { i: 2 }),
  e("fizzle", [card("Murder"), " has no legal target left"], { i: 2 }),
]);
assert.strictEqual(turns[0].nodes[0].outcome.kind, "counter");
assert.strictEqual(L.words(turns[0].nodes[0].outcome.parts), "countered by Counterspell");
assert.strictEqual(L.words(turns[0].nodes[1].outcome.parts), "no target left");
// while it is on the stack: no outcome yet
turns = L.group([e("cast", [who("Ann"), " casts ", card("Bears")], { i: 1 })]);
assert.strictEqual(turns[0].nodes[0].outcome, null);

// combat is one group: attackers with their blockers, then the rest
turns = L.group([
  e("turn", ["Turn 2"], { f: "Untap" }),
  e("attack", [card("Bears"), " (2/2) attacks Bo"], { f: "DeclareAttackers" }),
  e("attack", [card("Giant"), " (3/3) attacks Bo"], { f: "DeclareAttackers" }),
  e("block", [card("Wall"), " (0/3) blocks ", card("Bears")], { f: "DeclareBlockers" }),
  e("block", [card("Giant"), " is not blocked"], { f: "DeclareBlockers" }),
  e("damage", [card("Giant"), " deals 3 damage to Bo (17 life left)"], { f: "CombatDamage" }),
  e("draw", [who("Ann"), " draws a card"], { f: "Main2" }),
  e("draw", [who("Ann"), " draws a card"], { f: "Main2" }),
]);
const combat = turns[0].nodes[0];
assert.strictEqual(combat.type, "combat");
assert.strictEqual(combat.attacks.length, 2);
assert.strictEqual(combat.attacks[0].blocks.length, 1);
assert.ok(combat.attacks[1].unblocked);
assert.strictEqual(combat.nodes.length, 1);
// equal lines in a row are one
const draws = turns[0].nodes[1];
assert.strictEqual(draws.n, 2);
assert.strictEqual(L.words(L.merged(draws.line.e, 2).parts), "Ann draws 2 cards");
assert.strictEqual(L.merged(e("other", ["x"]), 8).count, 8);

// attackers that are alike are one
turns = L.group([1, 2, 3].map(() => e("attack", [card("Goblin"), " (1/1) attacks Bo"], { f: "DeclareAttackers" })));
assert.strictEqual(turns[0].nodes[0].attacks.length, 1);
assert.strictEqual(turns[0].nodes[0].attacks[0].n, 3);

// chunks are put together, and asking twice does no harm
let have = L.merge([], { from: 0, total: 5, entries: [1, 2, 3] });
assert.strictEqual(L.missing(have, 5), 3);
have = L.merge(have, { from: 3, total: 5, entries: [4, 5] });
assert.deepStrictEqual(have, [1, 2, 3, 4, 5]);
assert.deepStrictEqual(L.merge(have, { from: 3, total: 5, entries: [4, 5] }), have);
assert.deepStrictEqual(L.merge(have, { from: 9, total: 12, entries: [9] }), have);
assert.strictEqual(L.missing(have, 5), -1);
console.log("ok");
