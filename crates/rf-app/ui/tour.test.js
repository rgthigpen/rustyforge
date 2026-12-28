"use strict";
const assert = require("assert");
const T = require("./tour.js");

assert.strictEqual(T.title("duel", "Modern"), "Modern tournament");
assert.strictEqual(T.title("duel", "Any"), "Tournament");
assert.strictEqual(T.title("commander", "Any"), "Commander tournament");

const view = (o = {}) => ({ kind: "duel", games: 3, tour: { rounds_now: 4, minutes: 50 }, ...o });
assert.strictEqual(T.subtitle(view(), 13), "13 players \u00b7 best of three \u00b7 4 rounds \u00b7 50 minutes");
assert.strictEqual(T.subtitle(view({ kind: "commander", games: 1, tour: { rounds_now: 1, minutes: 0 } }), 1), "1 player \u00b7 1 round \u00b7 no time limit");

assert.strictEqual(T.seatWord({ ready: true }, "duel", "Modern").text, "ready");
assert.strictEqual(T.seatWord({}, "duel", "Modern").text, "choosing a deck");
assert.strictEqual(T.seatWord({ deck_bad: true }, "duel", "Modern").text, "not Modern legal");
assert.strictEqual(T.seatWord({ deck_bad: true }, "duel", "Any").text, "not legal");
assert.strictEqual(T.seatWord({ deck_bad: true }, "commander", "Any").text, "not legal");
assert.strictEqual(T.seatWord({ away: true, ready: true }, "duel", "Modern").text, "away");

{
  const seat = (ready) => ({ who: "person", ready, deck_ok: true });
  // an organiser who only organises: all have to be ready, and two at least
  assert.deepStrictEqual(T.startState({ you: null, seats: [seat(true), seat(false), seat(false)] }), { start: false, text: "waiting for 2 players" });
  assert.deepStrictEqual(T.startState({ you: null, seats: [seat(true)] }), { start: false, text: "waiting for players" });
  assert.deepStrictEqual(T.startState({ you: null, seats: [seat(true), seat(true)] }), { start: true, text: "" });
  // one who plays starts with their own deck chosen, ready or not
  assert.deepStrictEqual(T.startState({ you: 0, seats: [seat(false), seat(true)] }), { start: true, text: "" });
  assert.strictEqual(T.startState({ you: 0, seats: [{ who: "person", deck_ok: false }, seat(true)] }).start, false);
}

// the clock runs on from when the server said it
assert.strictEqual(T.timeWords({ stage: "rounds", time_left: 1930, sentAt: 1000 }, 1000), "32:10 left");
assert.strictEqual(T.timeWords({ stage: "rounds", time_left: 1930, sentAt: 1000 }, 11500), "32:00 left");
assert.strictEqual(T.timeWords({ stage: "rounds", time_left: 3, sentAt: 0 }, 9000), "time over");
assert.strictEqual(T.timeWords({ stage: "rounds", time_over: true }, 0), "time over");
assert.strictEqual(T.timeWords({ stage: "rounds" }, 0), null);
assert.strictEqual(T.timeWords({ stage: "over", time_left: 5 }, 0), null);
assert.strictEqual(T.awayWords({ away_for: 372 }, 0, 0), "away 6:12");
assert.strictEqual(T.awayWords({ away_for: 58 }, 0, 4000), "away 1:02");
assert.strictEqual(T.awayWords({}, 0, 4000), "away");

assert.deepStrictEqual([5, 2, 1, 0, null].map(T.turnsWords), ["5 more turns", "2 more turns", "1 more turn", "last turn", null]);

{
  const table = (seats, done = false, wins = seats.map(() => 0)) => ({ seats, wins, points: [], done });
  const t = (o) => ({ stage: "rounds", kind: "duel", you: 0, host: false, people: [{}, {}, {}, {}, {}], rounds: [[table([0, 1]), table([2, 3]), table([4], true)]], can_go_on: false, ...o });
  assert.strictEqual(T.myState(t()), "play");
  assert.strictEqual(T.myState(t({ you: null })), "organise");
  assert.strictEqual(T.myState(t({ you: 4 })), "bye");
  assert.strictEqual(T.myState(t({ stage: "over" })), "over");
  assert.strictEqual(T.myState(t({ people: [{ left: true }] })), "out");
  assert.strictEqual(T.mayWatch(t()), false);
  assert.strictEqual(T.mayWatch(t({ you: 4 })), true);
  assert.strictEqual(T.doneWords(t()), "waiting for 2 matches");
  assert.strictEqual(T.doneWords(t({ kind: "commander", rounds: [[table([0, 1], true), table([2, 3])]] })), "waiting for 1 table");
  assert.strictEqual(T.doneWords(t({ can_go_on: true })), "waiting for the next round");
  assert.strictEqual(T.doneWords(t({ can_go_on: true, host: true })), "every match is done");
}

assert.strictEqual(T.result({ seats: [3, 0], wins: [0, 2] }, 0), "won 2\u20130");
assert.strictEqual(T.result({ seats: [0, 3], wins: [1, 2] }, 0), "lost 1\u20132");
assert.strictEqual(T.result({ seats: [0, 3], wins: [1, 1] }, 0), "drawn 1\u20131");
assert.strictEqual(T.record({ won: 2, lost: 1, drawn: 1 }), "2\u20131\u20131");
assert.strictEqual(T.record({ won: 4, lost: 0, drawn: 0 }), "4\u20130");
assert.deepStrictEqual([1, 2, 3, 4, 11, 12, 13, 21, 22, 32].map(T.ordinal), ["1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "32nd"]);

// every player of 2 to 32 has a place in the standings, on the stage
for (let n = 2; n <= 32; n += 1) {
  for (const over of [false, true]) {
    const l = T.standingsLayout(n, over);
    assert.ok(l.cols * l.rows >= n, `${n} players`);
    assert.ok(l.y + (l.rows - 1) * l.step + 24 <= 900, `${n} players fit down`);
    assert.ok(l.x + l.cols * l.wide <= 1500, `${n} players fit across`);
  }
}
// every table of a round stands above the crack
for (let n = 1; n <= 16; n += 1) {
  const l = T.tablesLayout(n, false);
  for (let i = 0; i < n; i += 1) assert.ok(l.at(i).y + 80 <= 440 && l.at(i).x < 1440, `table ${i} of ${n}`);
}
for (let n = 1; n <= 8; n += 1) {
  const l = T.tablesLayout(n, true);
  for (let i = 0; i < n; i += 1) assert.ok(l.at(i).y + l.head + 4 * l.row <= 440, `table ${i} of ${n}`);
}
// the rounds stand one behind the other, on the stage
for (let total = 1; total <= 7; total += 1) {
  for (let now = -1; now < total; now += 1) {
    const xs = T.stepsAt(total, now);
    assert.strictEqual(xs.length, total);
    xs.forEach((x, i) => assert.ok(x >= 60 && x < 1330 && (!i || x > xs[i - 1] + 130), `${total} rounds, ${now}`));
  }
}

console.log("ok");
