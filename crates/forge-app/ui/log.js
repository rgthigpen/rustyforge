// The game's log, as the window reads it. The entries come from the game (src/view/log.rs): each is `{ k, p, d, i, u, t,
// f }`: its kind, its parts (words, and players and cards as objects), the text of an ability, the spell or ability on
// the stack that it is about (`i`) and the one that was resolving while it was written (`u`), and the turn and the step.
// Nothing here draws: these are the functions that make groups of them (and `ui/log.test.js` tests them).
"use strict";

(() => {
  // the steps of a turn that are combat
  const COMBAT = new Set(["BeginCombat", "DeclareAttackers", "DeclareBlockers", "CombatDamage", "EndCombat"]);
  // what puts something on the stack, and what ends it there
  const PUTS = new Set(["cast", "activate", "trigger"]);
  const ENDS = new Set(["resolve", "counter", "fizzle"]);

  // the words of parts, as a person reads them
  const words = (parts) => (parts ?? []).map((x) => (typeof x === "string" ? x : x.p ?? x.c ?? "")).join("");
  const plain = (e) => words(e.p);

  // the entries that were read, and a chunk of more of them (`{ from, total, entries }`): what comes next is added, and
  // what overlaps what is known is taken over, so that asking twice does no harm. A chunk that leaves a gap is not used.
  function merge(have, chunk) {
    const from = chunk?.from ?? 0;
    const list = chunk?.entries ?? [];
    if (from > have.length) return have;
    return have.slice(0, from).concat(list);
  }

  // where the entries that are missing begin, given how many there are in all; -1 if none is
  const missing = (have, total) => (total > have.length ? have.length : -1);

  // how a spell or ability ended, as parts: "resolved", "countered by Counterspell", "no target left", "nothing happened"
  function outcomeOf(e) {
    if (e.k === "resolve") return { kind: "resolve", parts: ["resolved"] };
    if (e.k === "fizzle") {
      return / nothing$/.test(plain(e)) ? { kind: "resolve", parts: ["nothing happened"] } : { kind: "fizzle", parts: ["no target left"] };
    }
    const at = e.p.findIndex((x) => typeof x === "string" && x.includes("countered"));
    if (at < 0) return { kind: "counter", parts: ["countered"] };
    const first = e.p[at];
    return { kind: "counter", parts: [first.slice(first.indexOf("countered")), ...e.p.slice(at + 1)] };
  }

  // entries as turns, each a heading and the groups under it: a spell or ability with its outcome and what it did, one
  // group for the combat, and lines
  function group(entries) {
    const turns = [];
    let turn = null;
    // the stack objects that are known, by their number: where their outcome goes, and where what they do goes
    let open = new Map();
    let doing = new Map();
    let combat = null;
    const into = () => (combat ? combat.nodes : turn.nodes);
    const start = (head, number) => {
      turn = { turn: number, head, nodes: [] };
      turns.push(turn);
      open = new Map();
      doing = new Map();
      combat = null;
    };
    entries.forEach((e, index) => {
      const line = { e, index };
      if (e.k === "turn") { start(line, e.t); return; }
      if (!turn) start(null, e.t ?? 0);
      if (combat && !COMBAT.has(e.f)) combat = null;
      // an attack begins the group of the combat; what is said about attackers, blockers and damage in it is in it
      if (!combat && e.k === "attack") {
        combat = { type: "combat", attacks: [], nodes: [] };
        turn.nodes.push(combat);
      }
      if (e.k === "attack" && combat) { combat.attacks.push({ line, blocks: [], unblocked: false }); return; }
      if (e.k === "block" && combat) {
        // "X is not blocked": X is the attacker; "X blocks Y": Y is
        const names = e.p.filter((x) => typeof x === "object" && x.c != null).map((x) => x.c);
        const un = / is not blocked$/.test(plain(e));
        const name = un ? names[0] : names[names.length - 1];
        const mine = combat.attacks.filter((a) => a.line.e.p.some((x) => typeof x === "object" && x.c === name));
        const target = mine.find((a) => !a.blocks.length && !a.unblocked) ?? mine[mine.length - 1];
        if (target) {
          if (un) target.unblocked = true; else target.blocks.push(line);
          return;
        }
      }
      if (PUTS.has(e.k) && e.i) {
        const node = { type: "spell", cast: line, i: e.i, outcome: null, below: [] };
        open.set(e.i, node);
        into().push(node);
        return;
      }
      if (ENDS.has(e.k) && e.i && open.has(e.i)) {
        const node = open.get(e.i);
        node.outcome = { ...outcomeOf(e), index };
        // nothing happened between the cast and this: what it did goes under the cast; otherwise it is a block of its own
        const here = into();
        if (here[here.length - 1] === node && !doing.has(e.i)) {
          doing.set(e.i, node);
        } else if (e.k === "resolve") {
          const later = { type: "later", cast: line, i: e.i, below: [] };
          here.push(later);
          doing.set(e.i, later);
        }
        return;
      }
      const owner = e.u ? doing.get(e.u) : null;
      if (owner) { owner.below.push(line); return; }
      into().push({ type: "line", line, n: 1 });
    });
    for (const t of turns) {
      t.nodes = squash(t.nodes);
      for (const n of t.nodes) if (n.type === "combat") compact(n);
      const all = t.nodes.flatMap((n) => (n.type === "combat" ? n.nodes : [n]));
      for (const n of all) if (n.below) n.below = alike(n.below);
    }
    return turns;
  }

  // lines that are the same, one after the other, are one: "Ann draws 2 cards", "3 × Ann creates a Goblin token"
  function squash(nodes) {
    const out = [];
    for (const n of nodes) {
      const before = out[out.length - 1];
      if (n.type === "line" && before?.type === "line" && before.line.e.k === n.line.e.k && plain(before.line.e) === plain(n.line.e)) {
        before.n += 1;
        before.last = n.line.index;
        continue;
      }
      out.push(n);
    }
    return out;
  }

  // the same for what a spell did: each line says how often it was said (`n`)
  function alike(lines) {
    return squash(lines.map((line) => ({ type: "line", line, n: 1 }))).map((x) => ({ ...x.line, n: x.n }));
  }

  // in a combat: attackers that look alike and fared alike are one, and the rest of it is put together as well
  function compact(c) {
    const out = [];
    for (const a of c.attacks) {
      const before = out[out.length - 1];
      const same = before && !before.blocks.length && !a.blocks.length && before.unblocked === a.unblocked
        && plain(before.line.e) === plain(a.line.e);
      if (same) { before.n += 1; before.last = a.line.index; } else out.push({ ...a, n: 1 });
    }
    c.attacks = out;
    c.nodes = squash(c.nodes);
  }

  // the parts of a line that was said `n` times: "Ann draws a card" twice is "Ann draws 2 cards"; any other says "3 ×"
  function merged(e, n) {
    if (n < 2) return { parts: e.p, count: null };
    if (e.k === "draw") {
      const parts = e.p.map((x) => (typeof x === "string" ? x.replace(/ a card$/, ` ${n} cards`) : x));
      if (parts.some((x, i) => x !== e.p[i])) return { parts, count: null };
    }
    return { parts: e.p, count: n };
  }

  const api = { COMBAT, words, plain, merge, missing, group, merged, outcomeOf };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else window.Log = api;
})();
