"use strict";
// The lines of the menu that asks which mana to make: from the mana abilities of one card, and from the engine's own
// question which kind to make. Nothing here needs a page: `app.js` draws the lines and places the menu.
window.Mana = (() => {
  // the kinds as the engine names them in its question
  const SYMBOL = { white: "W", blue: "U", black: "B", red: "R", green: "G", colorless: "C" };
  const EDGE = 8, W = 1440, H = 900;

  // one line for each kind an ability offers (`makes`), or one for the ability; `kind` goes with the answer. Where the
  // abilities differ in what else they cost or do (`also`), the line says it
  function lines(choices) {
    const out = choices.flatMap((c) =>
      c.makes
        ? c.makes.map((m) => ({ i: c.i, kind: m.kind, way: m.way, also: c.also ?? "", title: c.text }))
        : [{ i: c.i, way: c.way ?? c.text, also: c.also ?? "", title: c.text }],
    );
    const differ = new Set(choices.filter((c) => (c.kind ?? "mana") === "mana").map((c) => c.also ?? "")).size > 1;
    return out.map(({ also, ...l }) => (differ && also ? { ...l, way: `${l.way}, ${also}` } : l));
  }

  // the lines of the question which kind of mana to make
  const asked = (choices) => choices.map((c) => ({ i: c.i, way: `Add {${SYMBOL[c.text] ?? "C"}}`, title: c.text }));

  const isKind = (text) => Object.hasOwn(SYMBOL, text);

  // where a menu of this size goes: beside its card (`card`: the middle and how wide and high it shows), to the right
  // if there is room, else to the left; over a card in the hand, which is low. All of it stays on the table
  function place(card, menu) {
    const within = (v, most) => Math.max(EDGE, Math.min(v, most - EDGE));
    if (card.y > 700) return { left: within(card.x - menu.w / 2, W - menu.w), top: within(Math.min(card.y - card.h / 2, H - 250) - menu.h - 8, H - menu.h) };
    const right = card.x + card.w / 2 + 6;
    const left = right + menu.w <= W - EDGE ? right : card.x - card.w / 2 - 6 - menu.w;
    return { left: within(left, W - menu.w), top: within(card.y - menu.h / 2, H - menu.h) };
  }

  return { lines, asked, isKind, place };
})();
