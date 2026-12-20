"use strict";
// The cube editor: the deck builder (decks.js) with its Commander layout on top, and under the crack the whole cube in
// columns, a strip for each card. What a cube is, how it is saved and how many can draft it is the app's (src/limited/
// own.rs); this lays the columns out, draws the strips that are in view, and puts the cube's numbers at the right.
// The arithmetic needs no page (ui/cube.test.js runs it with node).
window.Cube = (() => {
  // a card's width, the strip of it that shows, where the columns start and stop, and the gap where the mana value goes up
  const SIZE = 90, STRIP = 19, TOP = 330, FOOT = 322, BOTTOM = 884, GAP = 7, FULL = Math.round(SIZE * 1.4);
  const LEFT = 384, ROOM = BOTTOM - TOP;
  // the strips are drawn from a little above what shows to a little below, so that the card under a strip is there
  const BEYOND = 40;
  const COLORS = ["W", "U", "B", "R", "G", "M", "C", "land"];
  const KIND_ORDER = ["creature", "planeswalker", "battle", "instant", "sorcery", "artifact", "enchantment", "land", "other"];

  // which column of the colors a card is in: its color, many colors, none, or a land
  const colorOf = (c) => (c.kind === "land" ? "land" : (c.colors ?? "").length > 1 ? "M" : c.colors || "C");
  const mvOf = (c) => Math.max(0, c.mv ?? 0);
  const byName = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
  const inOrder = (a, b) => mvOf(a) - mvOf(b) || byName(a, b);

  // the cube's cards in columns: by color (all eight, even empty ones), by mana value (6 and up together), or by type
  function groupsOf(lines, by) {
    const keyOf = by === "color" ? colorOf : by === "type" ? (c) => (KIND_ORDER.includes(c.kind) ? c.kind : "other") : (c) => (c.kind === "land" ? "land" : Math.min(mvOf(c), 6));
    const order = by === "color" ? COLORS : by === "type" ? KIND_ORDER : [0, 1, 2, 3, 4, 5, 6, "land"];
    const out = [];
    for (const k of order) {
      const es = lines.filter((c) => keyOf(c) === k).sort(inOrder);
      if (es.length || by === "color") out.push({ k, es, total: es.reduce((n, c) => n + c.count, 0) });
    }
    return out;
  }

  // where each strip of a column is, from the top of the column, with a small gap where the mana value goes up (not when
  // the column is of one mana value), and how tall the column is: the last card is shown whole
  function stack(es, by) {
    const ys = [];
    let y = 0;
    es.forEach((c, j) => {
      if (j && by !== "mv" && mvOf(c) !== mvOf(es[j - 1])) y += GAP;
      ys.push(y);
      y += STRIP;
    });
    return { ys, height: es.length ? ys[ys.length - 1] + FULL : 0 };
  }

  // the columns of a cube as they are drawn: x, the strips, and the tallest height
  function layout(lines, by) {
    const groups = groupsOf(lines, by);
    const step = groups.length > 7 ? 98 : 110;
    const most = Math.max(1, ...groups.map((g) => g.total));
    const cols = groups.map((g, i) => ({ ...g, ...stack(g.es, by), x: LEFT + i * step, dent: Math.max(30, Math.round((52 * g.total) / most)) }));
    return { cols, tall: Math.max(0, ...cols.map((c) => c.height)), step };
  }

  // the strips of a column to draw at a scroll position: those that show, and those under them that cover them
  function range(col, scroll) {
    const n = col.es.length;
    if (!n) return [0, -1];
    const top = scroll, bottom = scroll + ROOM + BEYOND;
    let from = 0;
    // a card is above what shows when its strip and the gap before the next are
    while (from < n - 1 && col.ys[from + 1] <= top) from += 1;
    let to = from;
    while (to < n - 1 && col.ys[to + 1] < bottom) to += 1;
    return [from, to];
  }

  const reach = (tall) => Math.max(0, tall - ROOM);
  // the nub of the scroll bar: how long, and where, for a track of `room` pixels
  function nub(tall, scroll, room = 540) {
    const h = Math.max(60, Math.round(room * Math.min(1, ROOM / Math.max(1, tall))));
    const away = reach(tall);
    return { h, y: away ? Math.round(((room - h) * Math.min(scroll, away)) / away) : 0 };
  }

  // the seats of a table that are lit: as many as can play, of eight
  const seats = (n) => Array.from({ length: 8 }, (_, i) => i < n);

  const pure = { colorOf, groupsOf, stack, layout, range, nub, reach, seats, SIZE, STRIP, TOP, ROOM, FULL };
  if (typeof window === "undefined" || typeof document === "undefined") return pure;

  // ---- on the page -------------------------------------------------------------------------------------------------

  // what decks.js gives: its state and the pieces that the deck builder is made of
  let kit = null;
  const state = { scroll: 0, rev: 0, memo: null, cols: null };

  const attach = (k) => { kit = k; };
  const cube = () => kit.s.cube;
  const meta = (key, def) => Number(kit.s.draft.meta.find(([k]) => k === key)?.[1] ?? def);
  const lines = () => kit.s.view?.main ?? [];
  const count = () => kit.s.draft.main.reduce((n, l) => n + l.count, 0);

  function setMeta(key, value) {
    const m = kit.s.draft.meta;
    const at = m.findIndex(([k]) => k === key);
    if (at >= 0) m[at] = [key, String(value)]; else m.push([key, String(value)]);
  }

  // the cube's numbers or its cards changed: drawn again, and the app counts who can sit down
  function changed(full = false) {
    state.rev += 1;
    kit.paintDeck();
    kit.check(full);
  }

  // one more (or less) of a card; the cube is changed at once, with the card as the results or the cube show it
  function bump(name, d, print = null) {
    const s = kit.s, all = s.draft.main;
    let line = all.find((l) => l.name === name);
    const card = kit.cardOf(name);
    if (d > 0) {
      if (!line) {
        const p = print ?? (card?.set ? { set: card.set, number: card.number } : null);
        line = { name, count: 0, set: p ? p.set : null, art: p ? `[${p.number}]` : null };
        all.push(line);
      }
      line.count += d;
    } else if (line) {
      line.count += d;
      if (line.count <= 0) all.splice(all.indexOf(line), 1);
    } else return;
    const view = s.view?.main;
    const shown = view?.findIndex((c) => c.name === name) ?? -1;
    if (line.count <= 0) { if (shown >= 0) view.splice(shown, 1); }
    else if (shown >= 0) view[shown].count = line.count;
    else if (view && card) view.push({ ...card, count: line.count, own: line.set, art: line.art, bad: null, makes: [] });
    changed(!view || (line.count > 0 && shown < 0 && !card));
    kit.paintResults(name);
  }

  function save() {
    const s = kit.s;
    return kit.host().invoke("cube_save", { draft: s.draft }).then((r) => {
      s.draft.id = r.id;
      s.saved = kit.strip(s.draft);
      s.status = "";
      kit.paintDeck();
      kit.check(false);
      return r.id;
    }).catch((e) => { s.status = String(e); kit.paintPanel(); throw e; });
  }

  // a draft of this cube, for everybody that it seats (eight at most)
  function draft() {
    const s = kit.s, c = cube(), n = Math.min(8, s.view?.draft ?? 0);
    if (!s.draft.id || kit.dirty() || n < 2 || c.busy) return;
    c.busy = true;
    kit.host().invoke("limited_start", { draft: true, product: s.draft.id, packs: null, pod: n }).then((view) => {
      c.busy = false;
      if (s.cube !== c) return;
      s.cube = null;
      s.draft = null;
      s.view = null;
      c.api.draft(view);
    }).catch((e) => { c.busy = false; s.status = String(e); kit.paintPanel(); });
  }

  // back to the cubes, with this one chosen
  function leave() {
    const s = kit.s, c = cube();
    const id = s.draft?.id ?? null;
    s.cube = null;
    s.draft = null;
    s.view = null;
    s.found = null;
    s.ask = null;
    s.look = null;
    c.api.leave(id);
  }

  // the cube of a draft that was just opened: nothing is scrolled, and nothing is drawn yet
  function opened(api, saved) {
    state.scroll = 0;
    state.rev += 1;
    state.memo = null;
    state.cols = null;
    return { api, by: "color", busy: false, saved };
  }

  // ---- the words and numbers at the right ----------------------------------------------------------------------------

  function numbers(L) {
    const { el, px, word } = kit;
    const v = kit.s.view;
    const small = (t, x, y) => L.append(word(t, x, y, "cu-small"));
    const stepper = (label, key, value, lo, hi, y) => {
      small(label, 1208, y + 10);
      for (const [text, x, d] of [["\u2212", 1292, -1], ["+", 1380, 1]]) {
        const b = el("button", "cu-step", { left: px(x), top: px(y) }, text);
        b.setAttribute("aria-label", `${label}: ${d < 0 ? "one less" : "one more"}`);
        const next = Math.max(lo, Math.min(hi, value + d));
        b.disabled = next === value;
        b.onclick = () => { setMeta(key, next); changed(); };
        L.append(b);
      }
      L.append(word(String(value), value > 9 ? 1332 : 1342, y, "cu-big"));
    };
    stepper("packs", "Packs", meta("Packs", 3), 1, 6, 344);
    stepper("cards", "Cards", meta("Cards", 15), 5, 20, 396);
    // who can sit down: a seat is lit for each player there are cards for
    for (const [name, n, y] of [["draft", v?.draft, 470], ["sealed", v?.sealed, 528]]) {
      small(name, 1208, y);
      seats(n ?? 0).forEach((on, i) => {
        const stud = el("div", "lm-stud small" + (on ? " hot" : ""), { left: px(1208 + i * 26), top: px(y + 28), width: "17px", height: "17px" });
        stud.setAttribute("aria-hidden", "true");
        L.append(stud);
      });
      if (n != null) L.append(word(n ? String(n) : "too few cards", n ? 1288 : 1274, y - 6, n ? "cu-num" : "cu-few"));
    }
  }

  // Save while there is something to save, else Draft: which looks as if it cannot be pressed when nobody can sit down
  function billets(L) {
    const s = kit.s, v = s.view;
    if (kit.dirty()) { L.append(kit.billet("Save", 1184, 700, 252, 60, save)); return; }
    const b = kit.billet("Draft", 1184, 700, 252, 60, draft);
    if (!s.draft.id || (v?.draft ?? 0) < 2) { b.disabled = true; b.classList.add("not-yet"); }
    L.append(b);
  }

  // ---- the columns ---------------------------------------------------------------------------------------------------

  // how the cube is laid out, worked out again only when it or the way changed
  function laid() {
    const by = cube().by, key = `${state.rev}|${by}`;
    // the cards that the app sent are another list than those it sent before
    if (state.memo?.key !== key || state.memo.src !== lines()) state.memo = { key, src: lines(), lay: layout(lines(), by) };
    return state.memo.lay;
  }

  // the part of the cube that never needs drawing again unless the screen is: the clipping box, the strips in it, the bar
  function build(L) {
    const { el } = kit;
    const clip = el("div", "cu-clip");
    const strips = el("div", "cu-strips");
    clip.append(strips);
    const track = el("div", "dk-track cu-track");
    const bar = el("button", "dk-nub cu-nub");
    bar.setAttribute("aria-label", "Scroll the cube");
    const node = el("div", "cu-cols");
    node.append(clip, track, bar);
    L.append(node);
    const c = { node, strips, track, bar, items: new Map(), sig: new Map() };
    clip.addEventListener("wheel", (e) => {
      e.preventDefault();
      scrollTo(state.scroll + (e.deltaMode === 1 ? e.deltaY * STRIP : e.deltaY));
    }, { passive: false });
    // the nub is dragged by the same distance as the cards move
    bar.onpointerdown = (e) => {
      bar.setPointerCapture(e.pointerId);
      const y0 = e.clientY, at0 = state.scroll, k = bar.getBoundingClientRect().height / bar.offsetHeight;
      bar.onpointermove = (m) => {
        const n = nub(laid().tall, 0);
        scrollTo(at0 + (((m.clientY - y0) / k) * reach(laid().tall)) / Math.max(1, 540 - n.h));
      };
      bar.onpointerup = () => { bar.onpointermove = null; };
    };
    state.cols = c;
    return c;
  }

  let frame = 0;
  function scrollTo(to) {
    state.scroll = Math.max(0, Math.min(reach(laid().tall), Math.round(to)));
    if (frame) return;
    frame = requestAnimationFrame(() => { frame = 0; if (state.cols && kit.s.cube) columns(); });
  }

  // the strips of one column that are in view, as they were drawn before where they still are
  function strips(c, col, ci, scroll) {
    const { px } = kit;
    const sig = col.es.map((e) => `${e.name}${e.count}${e.img}`).join("|");
    if (c.sig.get(ci) !== sig) {
      for (const [key, nodes] of c.items) if (key.startsWith(ci + ":")) { nodes.forEach((n) => n.remove()); c.items.delete(key); }
      c.sig.set(ci, sig);
    }
    const [from, to] = range(col, scroll);
    const have = [...c.items.keys()].filter((key) => key.startsWith(ci + ":")).map((key) => +key.split(":")[1]);
    for (const i of have) if (i < from || i > to) { c.items.get(ci + ":" + i).forEach((n) => n.remove()); c.items.delete(ci + ":" + i); }
    const first = have.filter((i) => i >= from && i <= to).sort((a, b) => a - b)[0];
    const make = (i) => {
      const e = col.es[i], y = TOP + col.ys[i];
      const last = i === col.es.length - 1;
      const node = kit.card(c.strips, e, SIZE, col.x, y, 0, {
        title: e.name + (e.count > 1 ? " \u00d7" + e.count : "") + (e.bad ? "\n" + e.bad : ""),
        onclick: (ev) => kit.lookOr(`main ${e.name}`, e.name, () => bump(e.name, -1), ev),
        look2: () => kit.lookAt(e.name),
      });
      node.dataset.k = `main|${e.name}`;
      const nodes = [node];
      if (e.count > 1) { kit.badge(c.strips, e.count, col.x - 14, y - 2, 22); nodes.push(c.strips.lastElementChild); }
      if (e.bad) { kit.ember(c.strips, col.x + 4, y + 2, SIZE - 8, last ? FULL - 4 : STRIP - 2); nodes.push(c.strips.lastElementChild); }
      void px;
      return nodes;
    };
    // those above the ones that are there come before them, those below come after
    if (first == null) {
      for (let i = from; i <= to; i += 1) c.items.set(ci + ":" + i, make(i));
    } else {
      const last = Math.max(...have.filter((i) => i >= from && i <= to));
      for (let i = last + 1; i <= to; i += 1) c.items.set(ci + ":" + i, make(i));
      let before = c.items.get(ci + ":" + first)[0];
      for (let i = first - 1; i >= from; i -= 1) {
        const nodes = make(i);
        for (const n of nodes) c.strips.insertBefore(n, before);
        before = nodes[0];
        c.items.set(ci + ":" + i, nodes);
      }
    }
  }

  function columns() {
    const c = state.cols, lay = laid();
    state.scroll = Math.max(0, Math.min(reach(lay.tall), state.scroll));
    c.strips.style.transform = `translateY(${-state.scroll}px)`;
    lay.cols.forEach((col, ci) => strips(c, col, ci, state.scroll));
    // the columns that are gone (fewer than before) leave nothing behind
    for (const [key, nodes] of c.items) if (+key.split(":")[0] >= lay.cols.length) { nodes.forEach((n) => n.remove()); c.items.delete(key); }
    const n = nub(lay.tall, state.scroll);
    c.bar.style.top = kit.px(TOP + n.y);
    c.bar.style.height = kit.px(n.h);
    c.bar.hidden = c.track.hidden = reach(lay.tall) <= 0;
  }

  // ---- the plate: the dents above the columns, the ways to lay them out, the count and the rest ----------------------

  function paint(L) {
    const { el, px, word, s } = kit;
    // the columns stay; everything else is made again
    let c = state.cols;
    if (!c || !L.contains(c.node)) { L.replaceChildren(); c = build(L); }
    for (const n of [...L.children]) if (n !== c.node) n.remove();
    const lay = laid(), by = cube().by;
    // a dent above each column, as deep as the column is long, with its symbol and how many cards
    lay.cols.forEach((col) => {
      const dent = el("div", "dk-dent", { left: px(col.x), top: px(FOOT - col.dent), width: px(SIZE), height: px(col.dent) });
      const row = el("div", "dk-dent-row");
      row.append(mark(col, by), el("span", "dk-dent-n", null, String(col.total)));
      if (by === "mv" && col.k === 6) row.append(el("span", "dk-dent-word", null, "+"));
      dent.append(row);
      L.append(dent);
    });
    const ways = el("div", "dk-ways cu-ways", { left: "900px", top: "216px" });
    ways.setAttribute("role", "radiogroup");
    ways.setAttribute("aria-label", "Lay the cube out by");
    for (const [k, w] of [["color", "Color"], ["mv", "Mana value"], ["type", "Type"]]) {
      const b = el("button", "dk-way" + (k === by ? " on" : ""), null, w);
      b.setAttribute("role", "radio");
      b.setAttribute("aria-checked", k === by ? "true" : "false");
      b.onclick = () => { cube().by = k; state.scroll = 0; s.stats.on = false; state.rev += 1; kit.paintDeck(); };
      ways.append(b);
    }
    L.append(ways);
    const n = count();
    const box = el("div", "dk-count cu-count", { left: "1206px", top: "222px" });
    box.setAttribute("aria-label", `${n} cards`);
    box.append(el("span", "dk-count-n", null, String(n)), el("span", "dk-count-of", null, "cards"));
    L.append(box);
    numbers(L);
    billets(L);
    columns();
    if (s.stats.on) kit.statsPlate(L);
    kit.tally(L);
  }

  // the symbol above a column: a color's pip, a land or a type's glyph, or the mana value
  function mark(col, by) {
    const { el, G, GLYPH, DIGIT } = kit;
    if (by === "color" && col.k === "M") return el("span", "dk-dent-glyph cu-multi", null, "\ue985");
    if (by === "color" && col.k !== "land") return window.Table.pip(col.k, 24, "cu-pip");
    if (by === "mv" && col.k !== "land") return el("span", "dk-dent-glyph", null, DIGIT[col.k]);
    void G;
    return el("span", "dk-dent-glyph typed", null, GLYPH[col.k === "land" ? "land" : col.k] ?? "");
  }

  return { ...pure, attach, opened, paint, bump, save, draft, leave, changed, scrollTo, state };
})();
