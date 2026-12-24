"use strict";
// The deck's stats, as numbers: the mana curve, the colours in the costs against the colours the deck's permanents
// make, and a sample hand. No page is needed for any of it (ui/stats.test.js runs it with node); the plate that shows
// it is in decks.js.
//
// A deck line is what the app says of it (`deck_check`): `count`, `kind`, `mv`, `cost` like `{1}{R/W}`, and `makes`,
// the mana its permanent makes by itself: letters of `WUBRG` and `C`, or `*` for any colour.
window.Stats = (() => {
  const COLORS = "WUBRG";
  const MOST_DRAWN = 13;

  // the curve of the non-land cards (the commanders too): how many at each mana value from 0 to 6, and 7 or more
  function curve(lines) {
    const at = [0, 0, 0, 0, 0, 0, 0, 0];
    let spells = 0, sum = 0;
    for (const l of lines.filter((x) => x.kind !== "land")) {
      at[Math.max(0, Math.min(l.mv ?? 0, 7))] += l.count;
      spells += l.count;
      sum += l.count * (l.mv ?? 0);
    }
    return { at, spells, average: spells ? (sum / spells).toFixed(1) : "0.0" };
  }

  // the coloured symbols in the costs of the non-land cards, a hybrid symbol once for each of its colours
  function symbols(lines) {
    const need = {};
    for (const l of lines.filter((x) => x.kind !== "land")) {
      for (const k of [...(l.cost ?? "")]) if (COLORS.includes(k)) need[k] = (need[k] ?? 0) + l.count;
    }
    return need;
  }

  // what the deck's permanents make: each once for every colour it can make, any colour only for the colours that
  // the costs ask for, and colorless
  function sources(lines, colors) {
    const have = {};
    for (const l of lines) {
      const m = l.makes ?? "";
      for (const k of [...colors, "C"]) {
        if (m.includes(k) || (m.includes("*") && k !== "C")) have[k] = (have[k] ?? 0) + l.count;
      }
    }
    return have;
  }

  const total = (o) => Object.values(o).reduce((a, b) => a + b, 0);
  const share = (n, of) => (of ? Math.round((100 * n) / of) : 0);

  // everything the plate shows of a deck: its main cards and its command zone (not the sideboard), a commander that
  // makes mana being a source too
  function tally(main, zone) {
    const costs = [...main, ...zone];
    const { at, spells, average } = curve(costs);
    const need = symbols(costs);
    const own = [...COLORS].filter((k) => need[k]);
    const have = sources(costs, own);
    const rows = [...own, "C"].filter((k) => need[k] || have[k]).map((k) => ({ k, need: need[k] ?? 0, have: have[k] ?? 0 }));
    return { at, spells, average, rows, needs: total(need), haves: total(have) };
  }

  // a seeded generator (mulberry32), so that a hand stays the same while the deck does
  function dice(seed) {
    let r = (seed * 2654435761) >>> 0;
    return () => {
      r = (r + 0x6d2b79f5) >>> 0;
      let t = r;
      t = Math.imul(t ^ (t >>> 15), t | 1);
      t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
  }

  function shuffle(list, seed) {
    const out = list.slice(), roll = dice(seed);
    for (let i = out.length - 1; i > 0; i -= 1) {
      const j = Math.floor(roll() * (i + 1));
      [out[i], out[j]] = [out[j], out[i]];
    }
    return out;
  }

  // the cards of a hand: the first seven of the shuffled deck, lands first and then by mana value; each draw adds
  // the next card of the same shuffle, at the end. The commanders are not in it.
  function hand(main, seed, drawn) {
    const library = shuffle(main.flatMap((l) => Array(l.count).fill(l)), seed);
    const more = Math.max(0, Math.min(drawn, MOST_DRAWN, library.length - 7));
    const first = library.slice(0, 7).sort((a, b) =>
      (a.kind === "land" ? -1 : a.mv ?? 0) - (b.kind === "land" ? -1 : b.mv ?? 0) || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    return { cards: first.concat(library.slice(7, 7 + more)), left: Math.max(0, Math.min(MOST_DRAWN, library.length - 7) - more) };
  }

  return { tally, curve, symbols, sources, share, shuffle, hand, MOST_DRAWN };
})();
