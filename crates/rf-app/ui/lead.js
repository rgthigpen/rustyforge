"use strict";
// What a Commander draft says that needs no page: the words over the pack, which cards leave the piles for the slots of
// the commander, the title of the deck, the line that says what is wrong with it, and how the tables of a round are
// read. The app decides who may lead and what is outside their colors (src/limited/hub.rs); this only words it and
// places things. Tested with node (lead.test.js).
window.Lead = (() => {
  // the words over the pack: two are taken each time one comes, and one after the first
  function pickWords(ev) {
    const n = ev.pick, of = ev.of;
    return ev.twice ? `picks ${n} and ${n + 1} of ${of}` : `pick ${n} of ${of}`;
  }

  // the picks that are in the piles: those that lead are in the slots, one card for each place
  function inPiles(picks, lead) {
    const left = lead.map((c) => c.name);
    return picks.filter((c) => {
      const at = left.indexOf(c.name);
      if (at < 0) return true;
      left.splice(at, 1);
      return false;
    });
  }

  // the commanders' names, short, joined: "Kamahl and Rograkh"
  const short = (name) => name.split(",")[0];
  const title = (cards) => cards.map((c) => short(c.name)).join(" and ");

  // how many cards of the deck (lines with a count) the commander's colors do not hold
  function outsideCount(lines, outside) {
    const out = new Set(outside);
    return lines.reduce((n, l) => n + (out.has(l.name) ? l.count ?? 1 : 0), 0);
  }

  // the line of the build screen: what is missing, or what does not belong; nothing if all is well
  function problem(lead, lines) {
    if (!lead.lead.length) return "Choose a commander";
    const out = lines.filter((l) => lead.outside.includes(l.name));
    const n = outsideCount(lines, lead.outside);
    if (!n) return null;
    return n === 1 ? `${out[0].name} is not in its colors` : `${n} cards are not in its colors`;
  }

  // the count of a deck is in ember when a deck of this size is not allowed: 60 to 100 with its commander or two
  const outOfRange = (n) => n < 60 || n > 100;

  // a pack card that the commander's colors do not hold goes dim, once the commander is whole
  const dim = (lead, name) => !!lead && lead.whole && lead.outside.includes(name);

  // the table of a round: its players, and the points they won if it is played; the winner's stud is lit
  function lit(table, i) {
    return table.done && table.points[i] === table.seats.length - 1 && table.seats.length > 1;
  }

  const points = (n) => `${n} ${n === 1 ? "point" : "points"}`;

  return { pickWords, inPiles, short, title, outsideCount, problem, outOfRange, dim, lit, points };
})();
