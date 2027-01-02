"use strict";
// Run by tests/advice_ui.rs: node ui/advice.test.js
const assert = require("assert");
globalThis.window = {};
require("./advice.js");
const A = window.Advice;

const L = (count, name, set = null, art = null) => ({ count, name, set, art });
const E = (count, name, place = "main") => ({ count, name, place });
const deck = () => ({ kind: "duel", format: "Modern", name: "Burn", main: [L(2, "Phlage"), L(6, "Mountain", "ABC", "[1]"), L(2, "Mountain", "DEF", "[2]"), L(2, "Skullcrack")], side: [L(3, "Path to Exile", "CON", "[15]")], commander: [] });

assert.ok(A.offers(deck()));
assert.ok(!A.offers({ ...deck(), limited: true }));
assert.ok(!A.offers({ ...deck(), cube: true }));
assert.ok(!A.offers(null));
assert.strictEqual(A.count(deck()), 12);
assert.strictEqual(A.count({ main: [L(36, "Swamp")], commander: [L(1, "Edgar Markov")], side: [L(5, "X")] }), 37);

// what a question is about
assert.strictEqual(A.about(deck()), A.about({ ...deck(), name: "Other", main: [L(2, "Skullcrack"), L(8, "Mountain"), L(2, "Phlage")] }));
assert.notStrictEqual(A.about(deck()), A.about({ ...deck(), format: "Legacy" }));
assert.notStrictEqual(A.about(deck()), A.about({ ...deck(), side: [] }));
assert.notStrictEqual(A.lines(deck()), A.lines({ ...deck(), main: [...deck().main].reverse() }));

// the changes
const changes = [
  { out: [E(2, "Phlage")], in: [E(2, "Skullcrack")] },
  { out: [E(3, "Mountain")], in: [E(2, "Path to Exile"), E(1, "Battlefield Forge")] },
  { out: [], in: [E(4, "Searing Blaze")] },
];
const cards = { "Battlefield Forge": { set: "ORI", number: "244" }, "Searing Blaze": {} };
const d = deck();
const all = A.apply(d, changes, cards);
assert.deepStrictEqual(d, deck(), "the deck itself is not touched");
assert.deepStrictEqual(all.main, [
  // the last line of a card goes first, and what is left keeps its printing
  L(5, "Mountain", "ABC", "[1]"), L(4, "Skullcrack"),
  // from the sideboard: the printing it has there; a new card: its usual one, if the answer has it
  L(2, "Path to Exile", "CON", "[15]"), L(1, "Battlefield Forge", "ORI", "[244]"), L(4, "Searing Blaze"),
]);
assert.deepStrictEqual(all.side, deck().side);
assert.strictEqual(A.count(all), 16);
// a line that spells its card in another way
assert.deepStrictEqual(
  A.apply({ main: [L(3, "Fire")] }, [{ out: [E(2, "Fire // Ice")], in: [] }], { "Fire // Ice": { also: ["Fire"] } }).main, [L(1, "Fire")]);
const some = A.apply(d, changes, cards, [0]);
assert.deepStrictEqual(some.main.map((l) => [l.name, l.count]), [["Mountain", 6], ["Mountain", 2], ["Skullcrack", 4]]);
assert.deepStrictEqual(A.apply(d, changes, cards, []).main, deck().main);
const cmd = A.apply({ main: [L(1, "New Lead", "Z", "[3]")], side: [], commander: [L(1, "Old")] }, [{ out: [E(1, "Old", "commander"), E(1, "New Lead")], in: [E(1, "New Lead", "commander"), E(1, "Old")] }], {});
assert.deepStrictEqual(cmd.commander, [L(1, "New Lead", "Z", "[3]")]);
assert.deepStrictEqual(cmd.main, [L(1, "Old")]);

// an Oathbreaker stays before its signature spell, whichever of them is new
const oath = { kind: "oathbreaker", main: [], side: [], commander: [L(1, "Old Walker"), L(1, "Old Spell")] };
const types = { "New Walker": { types: "Legendary Planeswalker - Jace" }, "New Spell": { types: "Instant" } };
const swap = (gone, come) => A.apply(oath, [{ out: gone.map((n) => E(1, n, "commander")), in: come.map((n) => E(1, n, "commander")) }], types).commander.map((l) => l.name);
assert.deepStrictEqual(swap(["Old Walker"], ["New Walker"]), ["New Walker", "Old Spell"]);
assert.deepStrictEqual(swap(["Old Spell"], ["New Spell"]), ["Old Walker", "New Spell"]);
assert.deepStrictEqual(swap(["Old Walker", "Old Spell"], ["New Spell", "New Walker"]), ["New Walker", "New Spell"]);

// each different card once
assert.deepStrictEqual(A.side([E(2, "A"), E(1, "B"), E(3, "A"), E(1, "A", "side")]), { cards: [E(5, "A"), E(1, "B"), E(1, "A", "side")], count: 7 });

// the fans fit their room
for (const [o, i, size] of [[1, 24, 78], [0, 32, 78], [1, 6, 78], [20, 20, 78], [1, 1, 104], [0, 4, 104], [35, 0, 78], [0, 70, 78], [30, 30, 104]]) {
  const f = A.fan(o, i, size, 480);
  const end = i ? f.in + (i - 1) * f.step + f.size : (o - 1) * f.step + f.size;
  assert.ok(end <= 480 + 0.01, `${o}+${i}: ${end}`);
  assert.ok(f.step <= f.size / 2 && f.size <= size);
}
assert.strictEqual(A.fan(0, 32, 78, 480).size, 78);

// one question at a time, and never without a click
(async () => {
  const sent = [];
  let up = true, told = 0;
  const q = A.asker((draft) => new Promise((ok, no) => sent.push({ draft, ok, no })), () => up, () => told++);
  const tick = () => new Promise((r) => setImmediate(r));
  const one = deck(), two = { ...deck(), side: [] };
  q.ask(one);
  q.ask(one);
  assert.strictEqual(sent.length, 1);
  assert.strictEqual(q.now.state, "asking");
  sent[0].ok("a");
  await tick();
  assert.deepStrictEqual([q.now.state, q.now.answer, told], ["ready", "a", 1]);
  q.ask(one);
  assert.strictEqual(sent.length, 1, "kept while the deck is as it was");

  // a deck changed since is asked anew, and one that fails says so
  q.ask(two);
  assert.strictEqual(sent.length, 2);
  sent[1].no("Claude is busy.");
  await tick();
  assert.deepStrictEqual([q.now.state, q.now.error], ["failed", "Claude is busy."]);
  q.ask(two);
  assert.strictEqual(sent.length, 2, "no second try without Try again");
  q.retry(two);
  assert.strictEqual(sent.length, 3);

  // changed while it is on its way: the next question waits for the answer, then goes if the window is up
  q.ask(one);
  assert.strictEqual(sent.length, 3);
  sent[2].ok("old");
  await tick();
  assert.strictEqual(sent.length, 4);
  assert.strictEqual(q.now.state, "asking");

  // there and back while it is on its way: the answer that comes is the one for this deck
  q.ask(two);
  q.ask(one);
  sent[3].ok("one");
  await tick();
  assert.deepStrictEqual([q.now.answer, sent.length], ["one", 4]);

  // with the window shut nothing more is sent until the button is clicked again
  q.ask(two);
  q.ask(one);
  q.ask({ ...two, format: "Legacy" });
  up = false;
  sent[4].ok("stale");
  await tick();
  assert.strictEqual(sent.length, 5);
  q.ask({ ...two, format: "Legacy" });
  assert.strictEqual(sent.length, 6);

  // the deck is left: the answer on its way is dropped, and the next deck's question goes after it
  q.forget();
  up = false;
  sent[5].ok("left");
  await tick();
  assert.strictEqual(q.now, null);
  up = true;
  q.ask(one);
  q.forget();
  q.ask(one);
  sent[6].ok("of the deck that was left");
  await tick();
  assert.strictEqual(q.now.state, "asking");
  assert.strictEqual(sent.length, 8);
  console.log("advice ok");
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
