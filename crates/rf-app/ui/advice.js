// Claude's advice on a deck, as logic: which decks it is offered for, when it is asked (each question costs money: never
// two at a time, and what was said is kept while the deck is the same), what the changes do to a deck, and how tightly
// the cards of a change lie. The answer is what the app gets from `deck_advice`: `{ says: [paragraph], changes:
// [{ title, why, out: [{ name, count, place }], in: [...] }], cards }` with `place` `main`, `side` or `commander`.
// Nothing here draws (ui/advice.test.js runs it with node); the window is in decks.js.
"use strict";

window.Advice = (() => {
  const PLACES = ["commander", "main", "side"];

  // not for a pool (a draft's too) or a cube
  const offers = (d) => !!d && !d.limited && !d.cube;

  const total = (list) => (list ?? []).reduce((n, l) => n + l.count, 0);
  // the cards of the deck as the builder counts them: the sideboard apart
  const count = (d) => total(d.main) + total(d.commander);

  // what a question is about: the game and how many of each card where; printings and the deck's name say nothing of it
  function about(d) {
    const cards = PLACES.map((place) => {
      const n = new Map();
      for (const l of d[place] ?? []) n.set(l.name, (n.get(l.name) ?? 0) + l.count);
      return [...n].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
    });
    return JSON.stringify([d.kind, d.format, cards]);
  }

  // the deck's lines as they are, printings and order too: what "Undo the advice" gives back, and what ends it
  const lines = (d) => JSON.stringify([d.kind, d.format, ...PLACES.map((p) => d[p] ?? [])]);

  // the deck's three lists with the changes of `picked` made: all that goes out first. A card that has a line where it
  // goes keeps its printing, as one that comes from another part of the deck does; a new one has the usual printing
  function apply(d, changes, cards, picked = changes.map((_, i) => i)) {
    // a deck's file may spell a card in another way than the app does (`also`), by its first face only for one
    const same = (l, name) => l.name === name || !!cards?.[name]?.also?.includes(l.name);
    const out = Object.fromEntries(PLACES.map((p) => [p, (d[p] ?? []).map((l) => ({ ...l }))]));
    const chosen = changes.filter((_, i) => picked.includes(i));
    for (const c of chosen) {
      for (const { name, count: n, place } of c.out) {
        let left = n;
        const list = out[place];
        // a card may be on several lines, one for each printing: the last ones go first
        for (let i = list.length - 1; i >= 0 && left > 0; i -= 1) {
          if (!same(list[i], name)) continue;
          const k = Math.min(left, list[i].count);
          list[i].count -= k;
          left -= k;
          if (list[i].count <= 0) list.splice(i, 1);
        }
      }
    }
    for (const c of chosen) {
      for (const { name, count: n, place } of c.in) {
        const list = out[place];
        let line = list.findLast((l) => same(l, name));
        if (!line) {
          const had = PLACES.flatMap((p) => d[p] ?? []).find((l) => same(l, name));
          const card = cards?.[name];
          const print = had ? { set: had.set, art: had.art } : card?.set ? { set: card.set, art: `[${card.number}]` } : { set: null, art: null };
          line = { name, count: 0, ...print };
          // an Oathbreaker deck's `commander` is the Oathbreaker first and its signature spell after it
          if (d.kind === "oathbreaker" && place === "commander" && /\bPlaneswalker\b/.test(card?.types ?? "")) list.unshift(line);
          else list.push(line);
        }
        line.count += n;
      }
    }
    return out;
  }

  // one side of a change, each different card once (a place apart): `[{ name, count, place }]`, and how many in all
  function side(list) {
    const seen = new Map();
    for (const { name, count: n, place } of list ?? []) {
      const key = place + "|" + name;
      if (!seen.has(key)) seen.set(key, { name, count: 0, place });
      seen.get(key).count += n;
    }
    const cards = [...seen.values()];
    return { cards, count: total(cards) };
  }

  // how `out` cards, an arrow and `come` cards lie in `room`: as tight as it takes, and smaller if that is not enough.
  // `{ size, step, arrow, in }`: the cards' width, from one card to the next, and where the arrow and the second fan start
  const ARROW = 62;
  function fan(out, come, size, room) {
    const fans = (out ? 1 : 0) + (come ? 1 : 0), between = Math.max(0, out - 1) + Math.max(0, come - 1);
    const gap = out && come ? ARROW : 0;
    const LEAST = 7;
    const w = Math.max(40, Math.min(size, Math.floor((room - gap - LEAST * between) / Math.max(1, fans))));
    const step = between ? Math.max(2, Math.min(Math.round(w * 0.45), Math.floor(((room - gap - fans * w) / between) * 10) / 10)) : 0;
    const end = out ? (out - 1) * step + w : 0;
    return { size: w, step, arrow: end + 14, in: out ? end + gap : 0 };
  }

  // The one question there may be. `invoke(draft)` asks the app; `open()` says whether the window is up; `told()` is
  // called when what `now` holds has changed. `now` is what the window shows: `{ state: "asking" | "ready" | "failed",
  // answer, error, off }`, `off` the changes that are not ticked
  function asker(invoke, open, told) {
    let now = null, flying = false, round = 0;
    function send() {
      if (flying || now?.state !== "asking") return;
      const { key, draft } = now, mine = round;
      flying = true;
      const done = (result) => {
        flying = false;
        // for the deck that is asked about now, whenever it was sent
        if (mine === round && now?.state === "asking" && now.key === key) {
          Object.assign(now, result);
          told();
        } else if (open()) send(); // the window waits for another deck's answer: its question goes now
      };
      invoke(draft).then((answer) => done({ state: "ready", answer }), (e) => done({ state: "failed", error: String(e) }));
    }
    return {
      get now() { return now; },
      // the button was clicked: what is here for this very deck is shown, else it is asked
      ask(d) {
        const key = about(d);
        if (now?.key !== key) now = { key, state: "asking", draft: JSON.parse(JSON.stringify(d)), answer: null, error: "", off: new Set(), scroll: [0, 0] };
        send();
      },
      // "Try again"
      retry(d) {
        now = null;
        this.ask(d);
      },
      // the deck was left: whatever is on its way is dropped
      forget() {
        now = null;
        round += 1;
      },
    };
  }

  return { offers, count, about, lines, apply, side, fan, asker };
})();
