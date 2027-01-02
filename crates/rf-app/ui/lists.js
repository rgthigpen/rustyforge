// Public decklists, and what the window says of Claude's seats: how a deck is laid out in the window that shows it, and
// the words and switches that only a table with Claude has. Nothing here draws: these are the functions that decide (and
// `ui/lists.test.js` tests them).
"use strict";

(() => {
  // the name of that computer player (`claude::NAME`)
  const CLAUDE = "Claude";
  // a deck with more kinds of land than this has them in two columns
  const ONE_COLUMN = 10;

  const count = (cards) => cards.reduce((n, c) => n + c.count, 0);
  const byName = (a, b) => a.name.localeCompare(b.name);
  const isLand = (c) => /\bLand\b/.test(c.types ?? "");

  // the lands: one of each by name, then those with several copies, so that a column ends in a whole basic land
  function landColumns(lands) {
    const sorted = [...lands].sort((a, b) => (a.count > 1) - (b.count > 1) || byName(a, b));
    if (sorted.length <= ONE_COLUMN) return [sorted];
    const half = Math.ceil(sorted.length / 2);
    const first = sorted.slice(0, half), second = sorted.slice(half);
    if (second.filter((c) => c.count > 1).length > 1) first.push(second.pop());
    return [first, second];
  }

  // a list (`{ commander, main }`) as columns `{ title, count, cards }`: the commanders, then by mana value, lands last.
  // `count` is what stands beside the title; none beside the commander's, nor over the second column of lands
  function columns(list) {
    const out = [];
    if (list.commander?.length) out.push({ title: "Commander", count: null, cards: list.commander });
    const main = list.main ?? [];
    const spells = main.filter((c) => !isLand(c));
    for (let v = 0; v <= 7; v++) {
      const cards = spells.filter((c) => (v === 7 ? c.mv >= 7 : (c.mv ?? 0) === v)).sort(byName);
      if (cards.length) out.push({ title: v === 7 ? "7+" : String(v), count: count(cards), cards });
    }
    const lands = main.filter(isLand);
    if (lands.length) {
      landColumns(lands).forEach((cards, i) => out.push({ title: i ? "" : "Lands", count: i ? null : count(lands), cards }));
    }
    return out;
  }

  const total = (list) => count([...(list.commander ?? []), ...(list.main ?? [])]);

  // how far apart the columns stand, and the cards in them, so that `cols` fit the table with cards `size` wide
  function spacing(cols, size) {
    const step = Math.min(146, (1440 - 104) / Math.max(1, cols.length));
    const most = Math.max(2, ...cols.map((c) => c.cards.length));
    return { step, dy: Math.min(30, (900 - 150 - size * 1.4 - 20) / (most - 1)) };
  }

  // whether Claude sits in one of the seats of a room, or of the setup table
  const inRoom = (seats) => (seats ?? []).some((s) => s.who === "computer" && s.ai === CLAUDE);
  const atSetup = (seats) => (seats ?? []).some((s) => s.seated && s.ai === CLAUDE);

  // what a message says of Claude's seats: who thinks (a seat, or null), and why the built-in AI stepped in, by seat
  const said = (claude) => ({ thinking: claude?.thinking ?? null, steppedIn: new Map(claude?.steppedIn ?? []) });

  const api = { CLAUDE, columns, total, spacing, inRoom, atSetup, said };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else window.Lists = api;
})();
