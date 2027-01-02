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

// which changes still fit the deck: those before come first, and one that was made does not come again
const stand = (d, made) => A.standing(d, changes, cards, made && new Set(made));
assert.deepStrictEqual(stand(deck()), [0, 1, 2]);
assert.deepStrictEqual(stand(deck(), [2]), [0, 1]);
assert.deepStrictEqual(stand({ ...deck(), main: [L(1, "Phlage"), L(2, "Mountain"), L(1, "Mountain")] }), [1, 2]);
assert.deepStrictEqual(stand({ ...deck(), ...A.apply(d, changes, cards, [0]) }, [0]), [1, 2]);
assert.deepStrictEqual(A.standing({ main: [L(3, "Mountain")] }, [{ out: [E(2, "Mountain")] }, { out: [E(1, "Mountain"), E(1, "Mountain")] }, { out: [E(1, "Mountain")] }], {}), [0, 2]);
assert.deepStrictEqual(A.standing({ main: [L(3, "Fire")] }, [{ out: [E(3, "Fire // Ice")] }], { "Fire // Ice": { also: ["Fire"] } }), [0]);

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

// the conversation: nothing goes without a click, and one message at a time
(async () => {
  const sent = [];
  let told = 0;
  const t = A.talker((m) => new Promise((ok, no) => sent.push({ ...m, ok, no })), () => told++, () => 100);
  const tick = () => new Promise((r) => setImmediate(r));
  const say = (d, text) => { t.now.text = text; return t.say(d); };
  const one = deck();
  const answer = (says, more = {}) => ({ says: [says], changes, cards, ...more });
  t.open();
  assert.deepStrictEqual([t.now.state, sent.length], ["wish", 0]);
  assert.ok(say(one, "  Faster. "));
  assert.deepStrictEqual([sent[0].word, sent[0].talk, t.now.text, t.now.lines], [{ text: "Faster.", left: [], off: [] }, 100, "", [{ you: true, text: ["Faster."] }]]);
  assert.ok(!say(one, "And more"), "not while one is on its way");
  assert.strictEqual(t.now.text, "And more", "it stays in the box");
  t.open();
  assert.strictEqual(sent.length, 1);
  sent[0].ok(answer("A."));
  await tick();
  assert.deepStrictEqual([t.now.state, t.now.answer.changes.length, t.now.lines.length, told], ["ready", 3, 2, 1]);
  assert.ok(!say(one, "  "), "nothing to say");

  // Claude hears what is still there and what has no tick; a reply that keeps the changes keeps the ticks
  t.now.off.add(1);
  t.now.made.add(2);
  say(one, "Why?");
  assert.deepStrictEqual(sent[1].word, { text: "Why?", left: [0, 1], off: [1] });
  sent[1].ok({ says: ["So."], changes: [], cards: {}, kept: true });
  await tick();
  assert.deepStrictEqual([t.now.answer.changes.length, [...t.now.off], [...t.now.made]], [3, [1], [2]]);

  // what failed goes again, alone or with what is written next
  say(one, "Smaller.");
  sent[2].no("Claude is busy.");
  await tick();
  assert.deepStrictEqual([t.now.state, t.now.error], ["failed", "Claude is busy."]);
  t.retry(one);
  t.retry(one);
  assert.deepStrictEqual([sent.length, sent[3].word.text, t.now.error], [4, "Smaller.", ""]);
  sent[3].no("Claude is busy.");
  await tick();
  say(one, "Much.");
  assert.strictEqual(sent[4].word.text, "Smaller.\n\nMuch.");
  sent[4].ok(answer("B.", { changes: changes.slice(0, 1) }));
  await tick();
  assert.deepStrictEqual([t.now.answer.changes.length, t.now.off.size, t.now.made.size, t.now.failed], [1, 0, 0, ""]);
  assert.deepStrictEqual(t.now.lines.map((l) => l.text[0]), ["Faster.", "A.", "Why?", "So.", "Smaller.", "Much.", "B."]);

  // started over: the old one is there until the new one begins, without a wish too
  const old = t.now;
  t.over();
  assert.deepStrictEqual([t.now.state, t.now.lines.length, t.now.before], ["wish", 0, old]);
  t.back();
  assert.strictEqual(t.now, old);
  t.over();
  assert.ok(say(one, ""));
  assert.deepStrictEqual([sent[5].word.text, t.now.lines.length, t.now.before], ["", 0, null]);
  assert.ok(sent[5].talk > sent[4].talk);

  // what is on its way for a conversation that is no more is dropped
  const before = told;
  t.forget();
  sent[5].ok(answer("late"));
  await tick();
  assert.deepStrictEqual([t.now, told], [null, before]);
  t.open();
  say(one, "");
  t.over();
  say(one, "New.");
  sent[6].no("late");
  await tick();
  assert.deepStrictEqual([t.now.state, t.now.lines.length], ["asking", 1]);
  console.log("advice ok");
})().catch((e) => {
  console.error(e);
  process.exit(1);
});
