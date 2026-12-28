"use strict";
// Run by tests/online_ui.rs: node ui/online.test.js
const assert = require("assert");
const O = require("./online.js");

// a code is typed in any case; O, I and L are read as 0, 1 and 1; the dash and spaces are not part of it
assert.strictEqual(O.normalize("k7mq2-xrd4b"), "K7MQ2XRD4B");
assert.strictEqual(O.normalize("KO1IL 22-XXXXX"), "K011122XXX");
assert.strictEqual(O.normalize("OILoil"), "011011");
assert.strictEqual(O.normalize("K7MQ2XRD4BEXTRA").length, 10);
assert.strictEqual(O.normalize(null), "");
// pasted, with the dash or without it, or among other words
assert.strictEqual(O.pasted("K7MQ2-XRD4B"), "K7MQ2XRD4B");
assert.strictEqual(O.pasted("K7MQ2XRD4B"), "K7MQ2XRD4B");
assert.strictEqual(O.pasted("  k7mq2 xrd4b\n"), "K7MQ2XRD4B");
assert.strictEqual(O.pasted("join me: K7MQ2-XRD4B, soon"), "K7MQ2XRD4B");
assert.strictEqual(O.pasted("k7"), "K7");
// as it is written, and how hot the crack is
assert.strictEqual(O.written("K7MQ2XRD4B"), "K7MQ2-XRD4B");
assert.strictEqual(O.written("K7M"), "K7M");
assert.strictEqual(O.written("K7MQ2-XRD4B"), "K7MQ2-XRD4B");
assert.strictEqual(O.goneWords({ why: "The host does not know you any more. Join again with the code." }), "You are no longer at the table");
assert.strictEqual(O.heat(""), 0);
assert.strictEqual(O.heat("K7MQ2"), 0.5);
assert.ok(O.whole("K7MQ2XRD4B") && !O.whole("K7MQ2"));
// the clock
assert.strictEqual(O.clock(42_000), "0:42");
assert.strictEqual(O.clock(125_000), "2:05");
assert.strictEqual(O.clock(-5), "0:00");

// how long somebody is away: from the first time they are seen away, and forgotten when they are back
const t = O.tracker();
t.set([2], 1000);
assert.strictEqual(t.text(2, 43_000), "away 0:42");
t.set([2, 0], 50_000);
assert.strictEqual(t.text(2, 61_000), "away 1:00");
assert.strictEqual(t.text(0, 61_000), "away 0:11");
t.set([0], 70_000);
assert.strictEqual(t.text(2, 71_000), null);
t.set([], 80_000);
assert.ok(!t.any());

// a kind with fewer seats than there are people cannot be chosen
assert.ok(O.fits({ opponents: 1 }, 2));
assert.ok(!O.fits({ opponents: 1 }, 3));
assert.ok(O.fits({ opponents: 3 }, 4));

const seat = (who, o = {}) => ({ name: "", who, ready: false, deck_ok: false, away: false, ai: null, ...o });
const view = (seats, you = 0) => ({ kind: "commander", seats, you });
// who is waited for
let v = view([seat("person", { name: "Robin", ready: true }), seat("person", { name: "Theo" }), seat("open")]);
assert.deepStrictEqual(O.waitingFor(v, true), { start: false, text: "waiting for Theo" });
v.seats[1].ready = true;
assert.deepStrictEqual(O.waitingFor(v, true), { start: false, text: "waiting for a friend" });
v.seats[2] = seat("nobody");
assert.deepStrictEqual(O.waitingFor(v, true), { start: true, text: "" });
// two have to play
v.seats[1] = seat("nobody");
assert.deepStrictEqual(O.waitingFor(v, true), { start: false, text: "waiting for a friend" });
v.seats[1] = seat("computer", { name: "Ada", ready: true });
assert.strictEqual(O.waitingFor(v, true).start, true);
// no start, and no words, while your own deck does not fit
assert.deepStrictEqual(O.waitingFor(v, false), { start: false, text: "" });
assert.strictEqual(O.nextWaiting(view([seat("person", { ready: true }), seat("person", { name: "Mara" })])), "waiting for Mara");
assert.strictEqual(O.nextWaiting(view([seat("person", { ready: true }), seat("person", { name: "Mara", ready: true })])), "");
assert.strictEqual(O.persons(v), 1);
assert.strictEqual(O.sitting(v), 2);

// seats
assert.strictEqual(O.seatKind(seat("open"), true), "open-host");
assert.strictEqual(O.seatKind(seat("open"), false), "open");
assert.strictEqual(O.seatKind(seat("person", { ready: true }), false), "ready");
assert.strictEqual(O.seatKind(seat("person", { away: true, ready: true }), true), "away");
assert.strictEqual(O.seatKind(seat("person"), true), "choosing");
assert.strictEqual(O.seatKind(seat("computer"), true), "computer-host");

// the table to go back to
const kinds = [{ key: "commander", name: "Commander" }];
assert.deepStrictEqual(O.goBack({ table: "Mara", kind: "commander", turn: 9 }, kinds), { title: "Mara's table", line: "Commander, turn 9" });
assert.deepStrictEqual(O.goBack({ table: "Mara", kind: "commander", turn: 0 }, kinds), { title: "Mara's table", line: "Commander" });
assert.strictEqual(O.goBack(null, kinds), null);
assert.strictEqual(O.goBack({ table: "Mara", kind: "draft", turn: 2 }, kinds).line, "Draft, turn 2");

// why it is over
assert.strictEqual(O.goneWords({ why: "closed", table: "Robin" }), "Robin closed the table");
assert.strictEqual(O.goneWords({ why: "closed", table: "" }), "The host closed the table");
assert.strictEqual(O.goneWords({ why: "removed" }), "You were removed from the game");
assert.strictEqual(O.goneWords({ why: "The host is gone." }), "The host is gone");
assert.ok(O.leaveText(true).includes("everybody") && !O.leaveText(false).includes("everybody"));
assert.ok(O.leaveText(true, true).includes("everybody") && O.leaveText(false, true).includes("for good"));
assert.strictEqual(O.refusal("The table is full"), "The table is full");
assert.strictEqual(O.refusal(new Error("x")), "No connection");
// a watched board has only the number of each hand: that many cards, face down, and each with an id of its own
const watched = O.backs({ me: 1, players: [{ hand: 2, hand_cards: [] }, { hand: 3 }, { hand: 0, hand_cards: [] }] });
assert.deepStrictEqual(watched.players.map((p) => p.hand_cards.length), [2, 3, 0]);
assert.ok(watched.players.every((p) => p.hand_cards.every((c) => c.hidden && Object.keys(c).length === 2)));
assert.strictEqual(new Set(watched.players.flatMap((p) => p.hand_cards.map((c) => c.id))).size, 5);
assert.strictEqual(watched.me, 1);
// cards that are told are left as they are
assert.deepStrictEqual(O.backs({ players: [{ hand: 1, hand_cards: [{ id: 7 }] }] }).players[0].hand_cards, [{ id: 7 }]);

// what a window does when a draft or sealed event with friends changes
const step = (p, at, fresh = false) => O.eventStep(p, at, fresh);
assert.strictEqual(step({ begins: true }, "deck"), "match");
assert.strictEqual(step({ begins: true }, "watching"), "match");
assert.strictEqual(step({ begins: true }, "elsewhere"), "match");
assert.strictEqual(step({ watch_over: true }, "watching"), "unwatch");
assert.strictEqual(step({ watch_over: true }, "rounds"), "none");
assert.strictEqual(step({}, "watching"), "none");
assert.strictEqual(step({}, "table"), "table");
assert.strictEqual(step({}, "deck"), "deck");
assert.strictEqual(step({}, "rounds"), "rounds");
assert.strictEqual(step({}, "room"), "follow");
assert.strictEqual(step({}, "elsewhere"), "none");
assert.strictEqual(step({}, "elsewhere", true), "none");

console.log("ok");

// what came out of the check of a match
const said = (c, event) => { const w = O.checkedWords(c, event); return [w.kind, w.head, ...w.lines]; };
assert.deepStrictEqual(said({ fine: 2, wrong: [], unknown: 0, illegal: [] }), ["fine", "Match checked"]);
assert.deepStrictEqual(said({ fine: 9, wrong: [], unknown: 0, illegal: [] }, true), ["fine", "Matches checked"]);
assert.deepStrictEqual(said({ fine: 1, wrong: [], unknown: 0, illegal: ["Bo"] }), ["odd", "Match checked", "Bo's deck isn't legal in this format."]);
assert.deepStrictEqual(said({ fine: 1, wrong: [], unknown: 1, illegal: [] }), ["odd", "Couldn't check the match"]);
assert.deepStrictEqual(said({ fine: 0, wrong: ["One."], unknown: 1, illegal: [] }), ["bad", "This match doesn't add up", "One."]);
assert.deepStrictEqual(said({ wrong: ["1", "2", "3", "4"] }, true), ["bad", "A match doesn't add up", "1", "2", "And 2 more."]);

// a server's address, as it is typed or pasted: its letters, whole or not, among other words; a friend's code is none
{
  const key = "A".repeat(52), code = "K7MQ2XRD4B", sum = "0123AB";
  const server = `RFS1-${key}-${sum}`, table = `RFS1-${key}-${code}-${sum}`;
  assert.strictEqual(O.address(server), `RFS1${key}${sum}`);
  assert.strictEqual(O.address(`join ${table.toLowerCase()} tonight`), `RFS1${key}${code}${sum}`);
  assert.strictEqual(O.address(`${server} see you`), `RFS1${key}${sum}`);
  assert.strictEqual(O.address(`RFS1-${key.slice(0, 30)}\n${key.slice(30)}-${code}-${sum}`), `RFS1${key}${code}${sum}`);
  assert.strictEqual(O.address("rfsl-ab"), "RFS1AB");
  assert.strictEqual(O.address("K7MQ2-XRD4B"), null);
  assert.ok(O.wholeAddress(O.address(table)) && O.wholeAddress(O.address(server)));
  assert.ok(!O.wholeAddress(O.address(table.slice(0, -1))));
  assert.strictEqual(O.shortAddress(table), "K7MQ2\u2026XRD4B");
  assert.strictEqual(O.shortAddress(server), "RFS1A\u2026123AB");
  assert.strictEqual(O.shortAddress("RFS1ABC"), "RFS1ABC");
  const list = [{ name: "Friday server", address: server }];
  assert.strictEqual(O.serverName(table, list), "Friday server");
  assert.strictEqual(O.serverName(table.replace("A", "B"), list), null);
  assert.strictEqual(O.serverName("RFS1", list), null);
}
