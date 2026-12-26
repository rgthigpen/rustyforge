"use strict";
// The deck builder's Upgrade view, as logic: which cards of the deck have better cards, how those are grouped, the rows
// that say what changes, and what a swap does to the deck. The answer is what the app gets from strictly-better.com
// (`deck_upgrades`): `{ found: [{ name, id, ups: [{ name, tier }] }], cards }` with `tier` `s` (strictly better) or `c`
// (better in some decks). No page is needed for any of it (ui/upgrade.test.js runs it with node); the view is in decks.js.
window.Upgrade = (() => {
  // the formats of a constructed deck that the site has; the Commander games all have one
  const FORMATS = ["Standard", "Pioneer", "Modern", "Legacy", "Vintage", "Pauper", "Historic"];
  const WORDS = [["s", "strictly better"], ["c", "better in some decks"]];
  // the longest a row of text is, before it is cut
  const LONGEST = 46;
  // how many cards of the deck are listed at once
  const LISTED = 20;

  // whether a deck is one to ask about: not a draft, a sealed pool or a cube, and a constructed deck has a format
  const asks = (d) => !!d && !d.limited && !d.cube && (!["duel", "ffa"].includes(d.kind) || FORMATS.includes(d.format));

  const same = (a, b) => a.toLowerCase() === b.toLowerCase();
  const copies = (list, name) => list.filter((l) => same(l.name, name)).reduce((n, l) => n + l.count, 0);
  const has = (d, name) => copies(d.main, name) + copies(d.side, name) + copies(d.commander ?? [], name) > 0;

  // the cards of the deck (main, or else the sideboard) that have better cards it does not have yet, in the answer's order
  function bases(answer, d) {
    const out = [];
    for (const f of answer?.found ?? []) {
      const ups = f.ups.filter((u) => !has(d, u.name));
      const n = copies(d.main, f.name) || copies(d.side, f.name);
      if (ups.length && n) out.push({ name: f.name, id: f.id, zone: copies(d.main, f.name) ? "main" : "side", n, ups });
    }
    return out;
  }

  // the better cards under the small words: strictly better first
  const groups = (ups) => WORDS.map(([tier, word]) => ({ tier, word, ups: ups.filter((u) => u.tier === tier) })).filter((g) => g.ups.length);

  const cut = (text) => (text.length > LONGEST ? text.slice(0, LONGEST - 1) + "…" : text);

  // the rows of what changes: the field in small grey letters, then "old → new", "+ text" or "− text"; better is `up`
  function rows(list) {
    return (list ?? []).slice(0, 6).map(([dir, field, old, now]) => ({
      field: field.toLowerCase(),
      text: field === "ADDS" ? "+ " + cut(now || old) : field === "DROPS" ? "− " + cut(now || old) : cut(old) + "  →  " + cut(now),
      up: dir === "up",
    }));
  }

  // `k` copies of a card of the deck become the better card, in the same part of the deck: no more than `most` of it, as
  // many of the line as there are. The better card has the printing the card is shown with. How many were swapped.
  function swap(d, from, zone, to, k, info, most) {
    const list = zone === "side" ? d.side : d.main;
    // a card may be on several lines, one for each printing: the last ones go first
    const old = list.filter((l) => same(l.name, from)).reverse();
    const moved = Math.min(k, old.reduce((n, l) => n + l.count, 0), most);
    if (moved <= 0) return 0;
    let left = moved;
    for (const l of old) {
      const n = Math.min(left, l.count);
      l.count -= n;
      left -= n;
      if (l.count <= 0) list.splice(list.indexOf(l), 1);
    }
    let line = list.find((l) => same(l.name, to));
    if (!line) {
      line = { name: to, count: 0, set: info?.set || null, art: info?.set && info.number ? `[${info.number}]` : null };
      list.push(line);
    }
    line.count += moved;
    return moved;
  }

  // the part of the list that shows, the cards the wheel has gone past left out
  const listed = (all, from) => all.slice(Math.max(0, Math.min(from, all.length - LISTED)), Math.max(0, Math.min(from, all.length - LISTED)) + LISTED);

  return { asks, has, bases, groups, cut, rows, swap, listed, LISTED, FORMATS };
})();
