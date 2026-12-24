// The planes of a planar deck: which of the planes and phenomena a seat plays Planechase with, and the picker that
// chooses them. The rules are the Comprehensive Rules': a planar deck of a player has ten cards or more, two
// phenomena at most, each name once (901.3); one that the whole table shares (901.15a) has forty cards or ten for each
// player, whichever is fewer, and twice as many phenomena as there are players at most. The checks need no page
// (ui/planes.test.js runs them with node); the picker is laid out here and drawn by the skin.
"use strict";

window.Planes = (() => {
  // ---- the rules ----------------------------------------------------------------------------------------------

  // the fewest cards and the most phenomena of a deck
  function limits(players, communal) {
    return communal ? { least: Math.min(40, 10 * players), most: 2 * players } : { least: 10, most: 2 };
  }

  // how many of these names are planes and how many phenomena; `kinds` says what each name is
  function tally(names, kinds) {
    let phenomena = 0;
    for (const n of names) if (kinds.get(n) === "phenomenon") phenomena++;
    return { total: names.length, phenomena, planes: names.length - phenomena };
  }

  // a few words for what is wrong with the deck, or null if it is fit
  function fault(names, kinds, players, communal) {
    const { least, most } = limits(players, communal);
    const t = tally(names, kinds);
    if (t.total < least) return `Too few planes: ${t.total} of ${least}`;
    if (t.phenomena > most) return `Too many phenomena: ${t.phenomena} of ${most}`;
    return null;
  }

  // ten planes at random (`below(n)` is a number from 0 to n - 1)
  function randomTen(all, below = (n) => Math.floor(Math.random() * n)) {
    const pool = all.filter((p) => p.kind === "plane").map((p) => p.name);
    const out = [];
    while (out.length < 10 && pool.length) out.push(...pool.splice(below(pool.length), 1));
    return out;
  }

  // what a seat's choice is called on the setup table, in very few words
  function label(planes, deckCount) {
    if (planes?.from === "deck" && deckCount) return `Deck's ${deckCount}`;
    if (planes?.from === "picked" && planes.picked?.length) return String(planes.picked.length);
    return "Random";
  }

  // ---- the picker ---------------------------------------------------------------------------------------------

  const COLS = 6, GAP = 170, ROW = 124, SIDE = 104;

  // `o`: catalog (every plane and phenomenon: name, kind, img), state (the choice being made: from, picked, deck,
  // kind, scroll, players, communal, title), picture, widgets (word, button, billet of the menus), choose, close, redraw
  function draw(layer, stage, o) {
    const { el, px } = window.Table;
    const { word, button, billet } = o.widgets;
    const s = o.state;
    const kinds = new Map(o.catalog.map((p) => [p.name, p.kind]));
    stage.append(window.Steel(window.Skin.slab()));
    stage.lastChild.classList.add("svg-layer");
    stage.append(el("div", "mveil soft"), layer);
    const head = el("div", "pick-head", { left: "40px", top: "26px" });
    head.append(el("h2", null, null, "Planes"), el("span", "pick-kind", null, s.title));
    layer.append(head);

    const tabs = el("div", "tabs", { left: "40px", top: "92px" });
    tabs.setAttribute("role", "tablist");
    const list = [["random", "Random", ""]];
    if (s.deck?.length) list.push(["deck", "Deck's", s.deck.length]);
    list.push(["picked", "Picked", s.picked.length || ""]);
    for (const [id, name, n] of list) {
      const t = el("button", "tab" + (s.from === id ? " on" : ""), null, name);
      t.setAttribute("role", "tab");
      t.setAttribute("aria-selected", s.from === id);
      if (n !== "") t.append(el("span", "tab-n", null, String(n)));
      t.onclick = () => { s.from = id; s.scroll = 0; o.redraw(); };
      tabs.append(t);
    }
    layer.append(tabs);

    // what is ticked, against what the rules ask
    const names = s.from === "deck" ? s.deck : s.from === "picked" ? s.picked : [];
    const { least, most } = limits(s.players, s.communal);
    const t = tally(names, kinds);
    if (s.from !== "random") {
      const counts = el("div", "plane-counts", { left: "640px", top: "100px" });
      const total = el("span", t.total < least ? "bad" : "", null, `${t.total} of ${least}+`);
      total.title = "Planes and phenomena";
      const ph = el("span", t.phenomena > most ? "bad" : "", null, `${t.phenomena} of ${most} at most`);
      ph.title = "Phenomena";
      counts.append(total, el("span", "plane-sep", null, "·"), ph);
      layer.append(counts);
    }

    // the quick ones, and which sort is shown
    if (s.from === "picked") {
      const row = el("div", "pick-formats", { left: "40px", top: "148px" });
      const quick = (text, go) => {
        const b = el("button", "format", null, text);
        b.onclick = go;
        row.append(b);
      };
      quick("All", () => { s.picked = o.catalog.map((p) => p.name); o.redraw(); });
      quick("None", () => { s.picked = []; o.redraw(); });
      quick("Random 10", () => { s.picked = randomTen(o.catalog); o.redraw(); });
      row.append(el("span", "plane-sep", null, "|"));
      for (const [id, text] of [["all", "Both"], ["plane", "Planes"], ["phenomenon", "Phenomena"]]) {
        const on = (s.kind ?? "all") === id;
        const b = el("button", "format" + (on ? " on" : ""), null, text);
        b.setAttribute("aria-pressed", on);
        b.onclick = () => { s.kind = id; s.scroll = 0; o.redraw(); };
        row.append(b);
      }
      layer.append(row);
    }

    // the cards lie on their sides, as planes do: a few rows at a time are laid out
    const only = s.kind ?? "all";
    const shown = s.from === "random" ? [] : o.catalog.filter((p) => (s.from === "deck" ? s.deck.includes(p.name) : only === "all" || p.kind === only));
    const box = el("div", "pick-box", { left: "0px", top: "192px", width: "1150px", height: "698px" });
    const rows = Math.ceil(shown.length / COLS);
    const inner = el("div", "pick-inner", { height: px(rows * ROW + 40) });
    box.append(inner);
    const ticked = new Set(names);
    const lay = () => {
      inner.replaceChildren();
      const first = Math.max(0, Math.floor(box.scrollTop / ROW) - 1);
      const last = Math.min(rows, first + Math.ceil(698 / ROW) + 3);
      const ctx = { layer: inner, at: new Map(), lit: new Map(), picture: o.picture };
      for (let row = first; row < last; row++) {
        for (let col = 0; col < COLS; col++) {
          const p = shown[row * COLS + col];
          if (!p) break;
          const on = ticked.has(p.name);
          const x = 48 + col * GAP, y = 16 + row * ROW;
          const card = window.Table.card({ name: p.name, img: p.img, wide: true, types: p.kind }, SIDE, { x, y, upright: true, bare: true, look: on || s.from === "deck" ? undefined : "dim" }, ctx);
          card.classList.add("plane-card");
          if (on) card.classList.add("ticked");
          if (on) {
            const mark = el("span", "plane-tick", { left: px(x + 8), top: px(y + 8) });
            mark.insertAdjacentHTML("beforeend", window.Skin.tick(26));
            inner.append(mark);
          }
          if (s.from === "picked") {
            const spot = el("button", "deck-spot", { left: px(x), top: px(y), width: px(Math.round(SIDE * 1.4)), height: px(SIDE) });
            spot.setAttribute("role", "checkbox");
            spot.setAttribute("aria-checked", on);
            spot.setAttribute("aria-label", p.name);
            spot.onclick = () => {
              s.picked = on ? s.picked.filter((n) => n !== p.name) : [...s.picked, p.name];
              s.scroll = box.scrollTop;
              o.redraw();
            };
            inner.append(spot);
          }
        }
      }
    };
    box.onscroll = () => { s.scroll = box.scrollTop; lay(); };
    layer.append(box);
    box.scrollTop = s.scroll;
    lay();
    setTimeout(() => { box.scrollTop = s.scroll; lay(); }, 0);
    if (s.from === "random") layer.append(word("At random", 64, 200, "dim big-word"));

    const bad = s.from === "random" ? null : fault(names, kinds, s.players, s.communal);
    if (bad) layer.append(word(bad, 1090, 640, "ember", { width: "340px", textAlign: "right" }));
    layer.append(billet("Choose", 1168, 706, 268, 60, () => o.choose()));
    layer.append(button("Close", 1168, 836, "underlined", () => o.close(), { width: "268px", textAlign: "center" }));
  }

  return { limits, tally, fault, randomTen, label, draw };
})();
