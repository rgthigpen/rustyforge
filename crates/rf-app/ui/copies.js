"use strict";
// The copies of a card in a deck, one by one. The deck keeps a line for each printing of a card (`{ name, count, set, art }`,
// the art a collector number as `[123]`); here a line is taken apart into its copies and put together again. Only lists: no
// page is needed for it (ui/copies.test.js runs it with node).
window.Copies = (() => {
  const like = (l, p) => (l.set ?? "").toLowerCase() === (p.set ?? "").toLowerCase() && (l.art ?? "") === (p.art ?? "");
  // a printing of the app's, as a line names it
  const lineOf = (p) => ({ set: p.set, art: `[${p.number}]` });

  // every copy of a card, first of the deck, then of the sideboard
  const of = (d, name) => ["main", "side"].flatMap((which) => (d[which] ?? []).filter((l) => l.name === name)
    .flatMap((l) => Array.from({ length: l.count }, () => ({ which, set: l.set ?? null, art: l.art ?? null }))));

  // which of them are those of one line: a list of places in `of`
  function on(d, name, which, line) {
    return of(d, name).flatMap((c, i) => (c.which === which && like(c, line) ? [i] : []));
  }

  // the deck's lines of a card made anew from its copies, one line for each printing, where the first line was
  function write(d, name, copies) {
    for (const which of ["main", "side"]) {
      const at = (d[which] ?? []).findIndex((l) => l.name === name);
      if (at < 0) continue;
      const lines = [];
      for (const c of copies.filter((x) => x.which === which)) {
        const line = lines.find((l) => like(l, c));
        if (line) line.count += 1; else lines.push({ name, count: 1, set: c.set, art: c.art });
      }
      const rest = d[which].filter((l) => l.name !== name);
      rest.splice(at, 0, ...lines);
      d[which] = rest;
    }
  }

  // the line that one more or one less of a card is for: that of the printing asked for, else the last of the card
  const find = (list, name, p) => {
    const mine = list.filter((l) => l.name === name);
    return (p && mine.find((l) => like(l, p))) ?? mine[mine.length - 1];
  };

  // which of a card's printings a line shows: the one it names, else one of its set, else the usual one
  function shown(printings, line, usual = 0) {
    if (!line?.set) return usual;
    const set = line.set.toLowerCase(), num = (line.art ?? "").replace(/^\[|\]$/g, "");
    const at = printings.findIndex((p) => p.set.toLowerCase() === set && (!num || p.number === num));
    const any = at >= 0 ? at : printings.findIndex((p) => p.set.toLowerCase() === set);
    return any >= 0 ? any : usual;
  }

  return { like, lineOf, of, on, write, find, shown };
})();
