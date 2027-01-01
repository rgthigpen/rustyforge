// Sideboarding between the games of a match: the sideboard fanned over the crack, the deck's piles under it. A click moves
// one copy to the other side; a right click looks at the card closely. The rules are the app's (`sideboard`,
// `sideboard_go`); in a friends' room the screen also says who is ready.
"use strict";

window.Side = (() => {
  const { el, px } = window.Table;
  const DIGIT = ["\ue605", "\ue606", "\ue607", "\ue608", "\ue609", "\ue60a", "\ue60b", "\ue60c"], LAND = "\ue622";
  // how the cards of a fan lean
  const LEAN = [-1, 0.8, -0.5, 1, -0.8, 0.6, 0.9];

  // ---- what lies where (ui/side.test.js) ----------------------------------------------------------------------

  const sum = (list) => list.reduce((a, b) => a + b, 0);

  // how many of each row are in the deck and in the sideboard
  const counts = (cards, main = "main", side = "side") => cards.map((c) => [c[main], c[side]]);

  // one copy of row `i` goes over, out of `from` ("main" or "side"); the same counts if there is none
  function move(now, i, from) {
    const at = from === "main" ? 0 : 1;
    if (!now[i]?.[at]) return now;
    return now.map((p, k) => (k !== i ? p : at ? [p[0] + 1, p[1] - 1] : [p[0] - 1, p[1] + 1]));
  }

  // whether anything is not where it was in the deck as brought
  const changed = (cards, now) => now.some(([main, side], i) => main !== cards[i].firstMain || side !== cards[i].firstSide);

  // the sizes of both, and whether the next game may begin with them; `most` is null if there is no limit
  function mayGo(now, min, most) {
    const main = sum(now.map((p) => p[0])), side = sum(now.map((p) => p[1]));
    const short = main < min, over = most != null && side > most;
    return { main, side, short, over, ok: !short && !over };
  }

  // the rows of the sideboard: those it was brought with first, then those that came from the deck. `lit`: more lie
  // here than did
  function fanned(cards, now) {
    const list = cards.map((c, i) => ({ i, n: now[i][1], lit: now[i][1] > c.firstSide, came: !c.firstSide })).filter((r) => r.n > 0);
    return [...list.filter((r) => !r.came), ...list.filter((r) => r.came)].map(({ i, n, lit }) => ({ i, n, lit }));
  }

  // the deck's cards by mana value, six and more together, lands last
  function piles(cards, now) {
    const keyOf = (c) => (c.kind === "land" ? "land" : Math.min(c.mv ?? 0, 6));
    const groups = [];
    for (const k of [0, 1, 2, 3, 4, 5, 6, "land"]) {
      const rows = cards.map((c, i) => ({ i, n: now[i][0], lit: now[i][0] > c.firstMain })).filter((r) => r.n > 0 && keyOf(cards[r.i]) === k)
        .sort((a, b) => (cards[a.i].mv ?? 0) - (cards[b.i].mv ?? 0) || cards[a.i].name.localeCompare(cards[b.i].name));
      if (rows.length) groups.push({ k, rows, total: sum(rows.map((r) => r.n)) });
    }
    return groups;
  }

  // where the fans of the sideboard lie, `copies` in each: in one row while the cards can stay big, else in two, and
  // at the last overlapping
  const LEFT = 48, ACROSS = 1350;
  const tall = (size) => Math.round(size * 1.4);
  const fanOf = (size) => Math.max(10, Math.round((size * 22) / 138));
  const gapOf = (size) => Math.max(12, Math.round((size * 24) / 138));
  const wideOf = (size, list) => sum(list.map((n) => size + (n - 1) * fanOf(size))) + Math.max(0, list.length - 1) * gapOf(size);

  function fans(copies) {
    const n = copies.length;
    const row = (size, list, y) => {
      // too many for the room: each a little over the one before
      const over = wideOf(size, list) - ACROSS;
      const gap = gapOf(size) - (over > 0 && list.length > 1 ? over / (list.length - 1) : 0);
      let x = LEFT;
      return list.map((c) => {
        const at = [Math.round(x), y];
        x += size + (c - 1) * fanOf(size) + gap;
        return at;
      });
    };
    const made = (size, rows, ys) => ({ size, fan: fanOf(size), places: rows.flatMap((list, k) => row(size, list, ys[k])) });
    for (let size = 138; size >= 80; size -= 2) if (wideOf(size, copies) <= ACROSS) return made(size, [copies], [88]);
    // two rows: as even in width as they can be
    const split = (size) => {
      let best = 1;
      const worst = (k) => Math.max(wideOf(size, copies.slice(0, k)), wideOf(size, copies.slice(k)));
      for (let k = 2; k < n; k += 1) if (worst(k) < worst(best)) best = k;
      return { rows: [copies.slice(0, best), copies.slice(best)], fits: worst(best) <= ACROSS };
    };
    for (let size = 80; ; size -= 2) {
      const two = split(size);
      if (two.fits || size <= 60) return made(size, two.rows, [70, 70 + tall(size) + 8]);
    }
  }

  // the deck's piles as columns: the biggest cards that let all of them fit, a long pile going on in the next column
  const X0 = 60, X1 = 1125, TOP = 530, BOTTOM = 836;
  function columns(groups) {
    for (let size = 124; ; size -= 4) {
      const strip = Math.round(size * 0.21);
      const per = Math.max(1, Math.floor((BOTTOM - TOP - tall(size)) / strip) + 1);
      const cols = [];
      for (const g of groups) for (let a = 0; a < g.rows.length; a += per) cols.push({ g, rows: g.rows.slice(a, a + per), first: a === 0 });
      if (cols.length * (size + 22) - 22 <= X1 - X0 || size <= 60) {
        const step = cols.length > 1 ? Math.min(196, Math.floor((X1 - X0 - size) / (cols.length - 1))) : 0;
        return { size, strip, step, cols };
      }
    }
  }

  // ---- the screen -----------------------------------------------------------------------------------------------

  // `data` is what the app said (`sideboard`), `now` where the cards are; `from`: "table" the finished game, "room"
  // the room's table
  const s = { data: null, now: null, from: "table", look: null, status: "", busy: false };
  let host = null;

  const room = () => window.Menus.state.room;
  const me = () => room()?.view?.seats[room().view.you];
  // in a room, once you said you are ready, nothing moves until you take it back
  const waiting = () => !!me()?.ready;

  function open(h) {
    host = h;
    const over = h.ui.over, screen = h.ui.screen;
    h.invoke("sideboard", {}).then((data) => {
      // another game has begun since it was asked for
      if (h.ui.over !== over || h.ui.screen !== screen || (room() && room().view?.phase !== "between")) return;
      Object.assign(s, { data, now: counts(data.cards), from: screen ? "room" : "table", look: null, status: "", busy: false });
      window.Menus.state.screen = "side";
      window.Menus.state.ask = null;
      h.ui.screen = "main";
      h.draw();
    }).catch((e) => {
      h.ui.status = window.Menus.state.status = String(e);
      h.draw();
    });
  }

  function close() {
    Object.assign(s, { data: null, now: null, look: null, status: "", busy: false });
  }

  // back to where it was opened from
  function back() {
    window.Menus.state.screen = room() ? "setup" : "main";
    if (s.from === "table") host.ui.screen = null;
    close();
    host.draw();
  }

  function go() {
    if (!s.data || s.busy || waiting() || !mayGo(s.now, s.data.min, s.data.most).ok) return;
    const args = { counts: s.now.map((p) => [...p]) };
    s.busy = true;
    s.status = "";
    const failed = (e) => { s.status = String(e); s.busy = false; host.draw(); };
    // with friends it is sent and the screen stays; alone the next game begins
    if (room()) host.invoke("sideboard_go", args).then(() => { s.busy = false; host.draw(); }).catch(failed);
    else host.nextWith(() => host.invoke("sideboard_go", args), "Shuffling…").then(close).catch(failed);
  }

  // the cards as they lie now, for them to move from (motion.js)
  const places = () => new Map([...document.querySelectorAll(".dk-part > .sb-card")].map((e) => [e.dataset.k, { e, ...window.Motion.place(e) }]));

  function redraw(change) {
    const before = places();
    change();
    host.draw();
    const M = window.Motion, after = places();
    const p = M.on() && before.size && after.size ? M.plan(before, after) : null;
    if (!p) return;
    for (const [k, sh] of p.moved) M.slide(after.get(k).e, sh);
    for (const k of p.came) M.slide(after.get(k).e, { dx: 0, dy: 0, from: 0, to: 0, k: 0.9, fade: 0 }, 160);
    for (const k of p.gone) M.ghost(before.get(k).e, before.get(k), null, 160, true);
  }

  const ctxOf = (layer) => ({ layer, lit: new Map(), at: new Map(), picture: host.picture });

  function card(layer, c, size, x, y, turn, look) {
    const e = window.Table.card({ name: c.name, cost: c.cost, types: c.types, colors: c.colors, img: c.img }, size, { x, y, turn, upright: true, bare: true, look }, ctxOf(layer));
    e.classList.add("dk-card");
    return e;
  }

  // a card of the fans or the piles: `from` is the side it lies on
  function moving(layer, i, from, k, size, x, y, turn, lit) {
    const c = s.data.cards[i];
    const e = card(layer, c, size, x, y, turn, lit ? "usable" : undefined);
    e.classList.add("sb-card");
    e.dataset.k = `${from}|${i}|${k}`;
    e.setAttribute("role", "button");
    e.setAttribute("aria-label", `${c.name}, ${from === "main" ? "in the deck" : "in the sideboard"}`);
    if (waiting()) e.setAttribute("aria-disabled", "true");
    else {
      e.classList.add("can");
      e.onclick = () => { if (!s.busy) redraw(() => { s.now = move(s.now, i, from); s.status = ""; }); };
    }
    e.oncontextmenu = (ev) => { ev.preventDefault(); lookAt(c); };
  }

  // ---- a card looked at closely, as in the deck builder ----------------------------------------------------------

  let looking = 0;
  function lookAt(c) {
    const n = ++looking;
    host.invoke("card_detail", { name: c.name }).then((d) => {
      if (n !== looking || !s.data) return;
      s.look = { card: c, detail: d };
      host.draw();
    }).catch((e) => { s.status = String(e); host.draw(); });
  }

  function closeLook() {
    looking += 1;
    s.look = null;
    host.draw();
  }

  function paintLook(layer) {
    const { card: c, detail: d } = s.look;
    const L = el("div", "dk-part dk-over");
    layer.append(L);
    L.append(window.Steel(window.Skin.slab()));
    L.lastChild.classList.add("dk-slab");
    L.append(el("div", "dk-veil"));
    card(L, c, 300, 60, 56, -1.5).classList.add("dk-big");
    const shown = d.printings?.find((p) => p.img === c.img) ?? d.printings?.[d.default ?? 0];
    L.append(el("div", "dk-credit", { left: "62px", top: "492px", width: "340px" }, [shown?.artist, shown ? `${shown.set} ${shown.number}` : ""].filter(Boolean).join(" · ")));
    if (d.text) {
      const e = window.Table.rules("dk-rules", { left: "454px", top: "60px", width: "690px", maxHeight: "780px" }, d.text);
      L.append(e);
      window.Table.fitRules(e, 19);
    }
    L.append(window.Menus.button("Close", 1168, 836, "underlined", closeLook, { width: "268px", textAlign: "center" }));
  }

  // ---- drawing and keys -----------------------------------------------------------------------------------------

  const JAG = [-5, 9, -7, 6, -10, 8, -4, 10, -8, 5, -6, 7, -9, 4, 8, -5, 6];
  function slab() {
    const lines = window.Skin.lines, [c, k] = lines.crack(346, 30 / 1440, 1440), H = [];
    for (let x = -20, i = 0; x <= 1470; x += 90, i += 1) H.push([x, c - x * k + (i ? lines.jag(JAG[i % JAG.length]) : 0)]);
    const hot = H.slice(0, 4);
    const e = window.Steel(window.Skin.slab({ crack: H, glows: [{ pts: hot, w: 40, o: 0.55 }], warm: hot, hot: hot.slice(0, -1), white: hot.slice(0, -2) }));
    e.classList.add("svg-layer");
    return e;
  }

  // "Game 2 · You 0   Ann 1": long names are cut short, the wins stay
  function score() {
    const d = s.data;
    const box = el("div", "lm-word lm-note fr-right sb-score");
    box.append(el("span", "sb-game", null, `Game ${d.game}   ·`));
    d.names.forEach((name, i) => {
      const one = el("span", "sb-who");
      const n = el("span", "sb-whose", null, name);
      n.title = name;
      one.append(n, el("span", "sb-wins", null, String(d.wins[i] ?? 0)));
      box.append(one);
    });
    return box;
  }

  // the friends at the table and who of them is ready, you first
  function readyList(L) {
    const view = room().view;
    const people = view.seats.map((seat, i) => ({ seat, i })).filter((x) => x.seat.who === "person").sort((a, b) => (b.i === view.you) - (a.i === view.you));
    L.append(el("div", "lm-word lm-note sb-ready", null, "ready"));
    people.forEach(({ seat, i }, k) => {
      const you = i === view.you;
      const stud = el("div", "stud wins fr-mark" + (seat.ready ? " on" : ""), { left: "1190px", top: px(557 + k * 26), width: "14px", height: "14px" });
      stud.setAttribute("role", "img");
      stud.setAttribute("aria-label", seat.ready ? "ready" : "not ready");
      const name = el("div", "lm-word lm-seat fr-name" + (you ? " me" : "") + (seat.away ? " gone" : ""), { left: "1214px", top: px(553 + k * 26), width: "200px" }, you ? "You" : seat.name);
      name.title = seat.name;
      L.append(stud, name);
    });
  }

  function draw(stage, h) {
    host = h;
    if (!s.data) return;
    const d = s.data;
    const may = mayGo(s.now, d.min, d.most);
    stage.append(slab());
    const layer = el("div", "layer menus decks sideboard");
    stage.append(layer);
    const L = el("div", "dk-part");
    layer.append(L);

    // over the crack: the sideboard, every copy lying there
    const title = el("div", "engraved sb-title", null, "Sideboard");
    const n = el("span", may.over ? "dk-count short" : null);
    n.append(el("span", may.over ? "dk-count-n" : null, null, String(may.side)));
    title.append(n);
    L.append(title, score());
    const list = fanned(d.cards, s.now);
    const F = fans(list.map((r) => r.n));
    list.forEach((r, at) => {
      const [x, y] = F.places[at];
      for (let k = 0; k < r.n; k += 1) moving(L, r.i, "side", k, F.size, x + k * F.fan, y, LEAN[at % LEAN.length], r.lit);
    });

    // under it: the deck, in the piles of the deck builder
    const name = el("div", "engraved sb-name", null, d.name);
    name.title = d.name;
    L.append(name);
    const box = el("div", "dk-count sb-count" + (may.short ? " short" : ""));
    box.setAttribute("aria-label", d.min ? `${may.main} of ${d.min} cards` : `${may.main} cards`);
    box.append(el("span", "dk-count-n", null, String(may.main)));
    if (d.min) box.append(el("span", "dk-count-of", null, `/ ${d.min}`));
    L.append(box);
    const groups = piles(d.cards, s.now);
    const C = columns(groups);
    const most = Math.max(1, ...groups.map((g) => g.total));
    C.cols.forEach((col, ci) => {
      const x = X0 + ci * C.step, g = col.g;
      if (col.first) {
        const h2 = Math.max(34, (62 * g.total) / most);
        const dent = el("div", "dk-dent", { left: px(x), top: px(TOP - 10 - h2), width: px(C.size), height: px(h2) });
        const row = el("div", "dk-dent-row");
        row.append(el("span", "dk-dent-glyph" + (g.k === "land" ? " typed" : ""), null, g.k === "land" ? LAND : DIGIT[g.k]), el("span", "dk-dent-n", null, String(g.total)));
        if (g.k === 6) row.append(el("span", "dk-dent-word", null, C.size >= 100 ? "and up" : "+"));
        dent.append(row);
        L.append(dent);
      }
      col.rows.forEach((r, j) => {
        const y = TOP + j * C.strip;
        moving(L, r.i, "main", 0, C.size, x, y, 0, r.lit);
        const d2 = Math.min(26, C.strip);
        if (r.n > 1) L.append(el("div", "dk-badge", { left: px(x - 20), top: px(y - 1), width: px(d2), height: px(d2), lineHeight: px(d2), fontSize: px(Math.round(d2 * 0.72)) }, String(r.n)));
      });
    });

    if (room()) readyList(L);
    if (waiting()) {
      const late = window.Online.nextWaiting(room().view);
      if (late) L.append(el("div", "lm-word lm-note wait fr-right sb-wait", null, late));
      const not = el("button", "underlined fr-right sb-not", null, "Not ready");
      not.onclick = () => host.invoke("online_ready", { ready: false }).catch((e) => { s.status = String(e); host.draw(); });
      L.append(not);
    } else {
      const b = window.Menus.billet("Next game", 1140, 664, 284, 56, go);
      if (!may.ok) { b.disabled = true; b.classList.add("not-yet"); }
      L.append(b);
      if (changed(d.cards, s.now)) {
        const reset = el("button", "mbutton underlined dk-saveas sb-reset", null, "Reset");
        reset.onclick = () => redraw(() => { s.now = counts(d.cards, "firstMain", "firstSide"); s.status = ""; });
        L.append(reset);
      }
    }
    if (s.status) L.append(el("div", "dk-badnote sb-status", null, s.status));
    const corner = el("div", "dk-corner", { left: "14px", top: "838px" });
    const leave = el("button", "corner", null, "Back");
    leave.onclick = back;
    corner.append(leave);
    layer.append(corner);
    if (s.look) paintLook(layer);
  }

  // Escape goes back, Enter begins the next game
  function key(e) {
    if (e.key === "Escape") {
      if (s.look) closeLook(); else if (s.data) back();
      return true;
    }
    if (e.key === "Enter" && !s.look && !e.target?.closest?.("button")) { go(); return true; }
    return false;
  }

  return { open, close, draw, key, state: s, counts, move, changed, mayGo, fanned, piles, fans, columns };
})();
