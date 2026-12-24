"use strict";
// The results of the deck builder pulled down over the deck: a grid of cards that scrolls through all of them. Which
// rows show at a scroll position, and which pages of the search they are on, is only arithmetic: no page is needed
// for it (ui/browse.test.js runs it with node); the grid itself is in decks.js.
window.Browse = (() => {
  const COLS = 8;
  // a row's step, the room above the first row, a card's height, and the height of what shows
  const ROW = 182, TOP = 22, CARD = 165, VIEW = 786;
  // the cards asked for at once: a page of five rows
  const PER = 40;

  const rowsOf = (count) => Math.ceil(count / COLS);
  // where the card at an index is: the box is at x 352 of the page, and the cards from 384
  const at = (i) => [32 + (i % COLS) * 129, TOP + Math.floor(i / COLS) * ROW];
  const heightOf = (count) => TOP + rowsOf(count) * ROW + 12;

  // the rows to draw at a scroll position, with one more row each way, and the pages of results that they are on
  function plan(scroll, count, view = VIEW) {
    const rows = rowsOf(count);
    if (!rows) return { from: 0, to: -1, pages: [] };
    const from = Math.max(0, Math.ceil((scroll - TOP - CARD) / ROW) - 1);
    const to = Math.min(rows - 1, Math.floor((scroll + view - TOP) / ROW) + 1);
    const pages = [];
    for (let p = Math.floor((from * COLS) / PER); p <= Math.floor((Math.min(count, (to + 1) * COLS) - 1) / PER); p += 1) pages.push(p);
    return { from, to, pages };
  }

  return { COLS, ROW, TOP, VIEW, PER, rowsOf, heightOf, at, plan };
})();
