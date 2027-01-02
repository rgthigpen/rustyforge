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
  const asked = (choices) => choices.map((c) => ({ i: c.i, way: `Add {${SYMBOL[c.text.toLowerCase()] ?? "C"}}`, title: c.text }));

  const isKind = (text) => Object.hasOwn(SYMBOL, text.toLowerCase());

  const over = (at, menu, r) => at.left < r.left + r.w && at.left + menu.w > r.left && at.top < r.top + r.h && at.top + menu.h > r.top;

  // where a menu of this size goes: beside its card (`card`: the middle and how wide and high it shows), to the right
  // if there is room, else to the left; over a card in the hand, which is low, or over a small pile beside the hand
  // (`card.pile`), closer, as nothing stands up there. All of it stays on the table, and where it
  // can be it keeps off what is written (`keep`, as rectangles): then on the other side, over the card or under it.
  // Beside the card that is being resolved, in the corner (`corner`), it goes under the card, or to the left of what
  // lies there: where the question is written and other questions have their buttons
  function place(card, menu, keep = [], corner = false) {
    const within = (v, most) => Math.max(EDGE, Math.min(v, most - EDGE));
    const x = (left) => within(left, W - menu.w), y = (top) => within(top, H - menu.h);
    const middle = x(card.x - menu.w / 2);
    const above = { left: middle, top: y(Math.min(card.y - card.h / 2, card.pile ? H : H - 250) - menu.h - 8) };
    const below = { left: middle, top: y(card.y + card.h / 2 + 8) };
    const right = card.x + card.w / 2 + 6, left = card.x - card.w / 2 - 6 - menu.w;
    const side = (l) => ({ left: x(l), top: y(card.y - menu.h / 2) });
    const sides = right + menu.w <= W - EDGE ? [side(right), side(left)] : [side(left)];
    const lower = { left: x(left), top: y(below.top + 12) };
    const all = corner ? [below, lower, ...sides, above] : card.y > 700 ? [above] : [...sides, above, below];
    const self = { left: card.x - card.w / 2, top: card.y - card.h / 2, w: card.w, h: card.h };
    return all.find((at) => ![self, ...keep].some((r) => over(at, menu, r))) ?? all[0];
  }

  return { lines, asked, isKind, place };
})();
