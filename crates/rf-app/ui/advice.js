// Claude's advice on a deck, as logic: which decks it is offered for, the conversation about it (each message costs money:
// none goes without a click, and never two at a time), what the changes do to a deck, and how tightly the cards of a change
// lie. An answer is what the app gets from `deck_advice`: `{ says: [paragraph], changes: [{ title, why, out: [{ name,
// count, place }], in: [...] }], cards, kept }` with `place` `main`, `side` or `commander`; with `kept` the changes that
// are shown stay.
// Nothing here draws (ui/advice.test.js runs it with node); the window is in decks.js.
"use strict";

window.Advice = (() => {
  const PLACES = ["commander", "main", "side"];

  // not for a pool (a draft's too) or a cube
  const offers = (d) => !!d && !d.limited && !d.cube;

  const total = (list) => (list ?? []).reduce((n, l) => n + l.count, 0);
  // the cards of the deck as the builder counts them: the sideboard apart
  const count = (d) => total(d.main) + total(d.commander);

  // the deck's lines as they are, printings and order too: what "Undo the advice" gives back, and what ends it
  const lines = (d) => JSON.stringify([d.kind, d.format, ...PLACES.map((p) => d[p] ?? [])]);

  // a deck's file may spell a card in another way than the app does (`also`), by its first face only for one
  const same = (l, name, cards) => l.name === name || !!cards?.[name]?.also?.includes(l.name);

  // the deck's three lists with the changes of `picked` made: all that goes out first. A card that has a line where it
  // goes keeps its printing, as one that comes from another part of the deck does; a new one has the usual printing
  function apply(d, changes, cards, picked = changes.map((_, i) => i)) {
    const out = Object.fromEntries(PLACES.map((p) => [p, (d[p] ?? []).map((l) => ({ ...l }))]));
    const chosen = changes.filter((_, i) => picked.includes(i));
    for (const c of chosen) {
      for (const { name, count: n, place } of c.out) {
        let left = n;
        const list = out[place];
        // a card may be on several lines, one for each printing: the last ones go first
        for (let i = list.length - 1; i >= 0 && left > 0; i -= 1) {
          if (!same(list[i], name, cards)) continue;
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
        let line = list.findLast((l) => same(l, name, cards));
        if (!line) {
          const had = PLACES.flatMap((p) => d[p] ?? []).find((l) => same(l, name, cards));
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

  // which changes can still be made: not those that were (`made`), nor one whose cards are no longer in the deck
  function standing(d, changes, cards, made = new Set()) {
    const gone = new Map();
    return changes.map((_, i) => i).filter((i) => {
      if (made.has(i)) return false;
      const need = side(changes[i].out).cards.map((c) => [c.place + "|" + c.name, c]);
      const has = ({ place, name }) => total((d[place] ?? []).filter((l) => same(l, name, cards)));
      if (need.some(([key, c]) => (gone.get(key) ?? 0) + c.count > has(c))) return false;
      for (const [key, c] of need) gone.set(key, (gone.get(key) ?? 0) + c.count);
      return true;
    });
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

  // The conversation about one deck. `invoke({ draft, talk, word })` asks the app, `told()` is called when what `now`
  // holds has changed. `now` is what the window shows:
  //   state    "wish" (what the player wants may be written first), "asking", "ready" or "failed"
  //   lines    what was said, oldest first: { you, text: [paragraph] }
  //   answer   the last one with changes; `off` are those without their tick, `made` those that the deck got
  //   text     what stands in the box; scroll: how far each column is down, null for the newest of what was said
  function talker(invoke, told, clock = Date.now) {
    let now = null, last = 0;
    const fresh = (before) => {
      // a higher number for each conversation, also after the page was loaded anew
      last = Math.max(last + 1, clock());
      return { talk: last, state: "wish", lines: [], answer: null, off: new Set(), made: new Set(), text: "", error: "", failed: "", scroll: [null, 0], before };
    };
    function send(draft, text) {
      const mine = now;
      const left = mine.answer ? standing(draft, mine.answer.changes, mine.answer.cards, mine.made) : [];
      Object.assign(mine, { state: "asking", error: "", failed: text, before: null });
      mine.scroll[0] = null;
      const word = { text, left, off: left.filter((i) => mine.off.has(i)) };
      const done = (result) => {
        // started over, or the deck was left: nobody waits for it
        if (mine !== now) return;
        result();
        told();
      };
      invoke({ draft: JSON.parse(JSON.stringify(draft)), talk: mine.talk, word }).then((answer) => done(() => {
        mine.lines.push({ you: false, text: answer.says });
        Object.assign(mine, { state: "ready", failed: "" });
        mine.scroll[0] = null;
        if (answer.kept && mine.answer) return;
        Object.assign(mine, { answer: { changes: answer.changes, cards: answer.cards }, off: new Set(), made: new Set() });
        mine.scroll[1] = 0;
      }), (e) => done(() => {
        Object.assign(mine, { state: "failed", error: String(e) });
        mine.scroll[0] = null;
      }));
    }
    return {
      get now() { return now; },
      open() { now ??= fresh(null); },
      // what stands in the box goes to Claude. At first it may be empty
      say(draft) {
        const text = now.text.trim();
        if (now.state === "asking" || (!text && now.state !== "wish")) return false;
        now.text = "";
        if (text) now.lines.push({ you: true, text: [text] });
        // what failed never came to Claude: it goes along
        send(draft, [now.failed, text].filter(Boolean).join("\n\n"));
        return true;
      },
      // "Try again"
      retry(draft) { if (now.state === "failed") send(draft, now.failed); },
      // the old conversation is there to go back to until the new one begins
      over() { now = fresh(now); },
      back() { if (now?.before) now = now.before; },
      // the deck was left: whatever is on its way is dropped
      forget() { now = null; },
    };
  }

  return { offers, count, lines, apply, standing, side, fan, talker };
})();
