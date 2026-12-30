"use strict";
// Puzzles: the shelf of sets, the numbers of the chosen one along the crack, and what the chosen puzzle is; the panel
// that says what a puzzle asks, and its goal over the table. Which puzzle is chosen is only arithmetic (ui/puzzles.test.js).
(() => {
  // ---- which puzzle ---------------------------------------------------------------------------------------------

  const has = (s, q) => String(s ?? "").toLowerCase().includes(q);
  const named = (g, q) => has(g.name, q) || has(g.code, q);
  const hit = (p, q) => has(p.title, q) || (p.hand ?? []).some((c) => has(c.name, q));
  // the groups of a tab; with something typed, those it names, in their own name or in a puzzle's
  function shown(all, tab, typed) {
    const q = typed.trim().toLowerCase();
    return all.filter((g) => g.tab === tab && (!q || named(g, q) || g.puzzles.some((p) => hit(p, q))));
  }
  // what is chosen among them: what was chosen if it is still there, else the first; with something typed that does not
  // name the set, the first puzzle of it that it does name
  function pick(all, tab, typed, sel) {
    const groups = shown(all, tab, typed), q = typed.trim().toLowerCase();
    const g = groups.find((x) => x.code === sel?.code) ?? groups[0];
    if (!g) return { groups, g: null, p: null, n: 0 };
    let p = g.puzzles.find((x) => x.id === sel?.id) ?? g.puzzles[0];
    if (q && !named(g, q) && !hit(p, q)) p = g.puzzles.find((x) => hit(x, q));
    return { groups, g, p, n: g.puzzles.indexOf(p) };
  }
  // where the list stands the first time: the newest set and its first puzzle that is not solved
  function opening(all) {
    const g = all.find((x) => x.tab === "sets") ?? all[0];
    if (!g) return null;
    return { tab: g.tab, code: g.code, id: (g.puzzles.find((p) => !p.solved) ?? g.puzzles[0]).id };
  }
  function find(all, id) {
    for (const g of all) if (g.puzzles.some((p) => p.id === id)) return { tab: g.tab, code: g.code, id };
    return null;
  }
  // the next puzzle of the same group that is not solved; null after the last one
  function next(all, id) {
    const g = all.find((x) => x.puzzles.some((p) => p.id === id));
    if (!g) return null;
    return g.puzzles.slice(g.puzzles.findIndex((p) => p.id === id) + 1).find((p) => !p.solved)?.id ?? null;
  }
  // the goal that is said in place of "Your turn": on your own turn, if the puzzle has one
  const turnGoal = (puzzle, board) => (puzzle?.goal && board && !board.watching && board.players[board.active]?.id === board.me ? puzzle.goal : null);

  const pure = { shown, pick, opening, find, next, turnGoal };
  if (typeof module !== "undefined" && module.exports) { module.exports = pure; return; }

  // ---- the list -------------------------------------------------------------------------------------------------

  const { el, px } = window.Table;
  const JAG = [-5, 9, -7, 6, -10, 8, -4, 10, -8, 5, -6, 7, -9, 4, 8, -5, 6].map(window.Skin.lines.jag);
  const pts = (y0, rise) => { const out = [], [c, k] = window.Skin.lines.crack(y0, rise / 1440, 1440); for (let x = -20, i = 0; x <= 1470; x += 90, i += 1) out.push([x, c - x * k + (i ? JAG[i % JAG.length] : 0)]); return out; };
  const crackAt = (x) => { const [c, k] = window.Skin.lines.crack(560, 46 / 1440, 1440); return c - x * k; };
  const TILT = [-2, 1, -0.6, 1.6, -1.2, 0.8, -1.6, 1.2], SLOTS = 8, MANY = 12;
  // `sel` is the chosen puzzle ({ code, id }), `left` the one that was played last, until the list has taken it up;
  // `first` is the set at the left end of the row
  const m = { all: null, tab: "sets", q: "", first: 0, sel: null, left: null, stale: true, loading: false, status: "" };
  let host = null, refocus = false, typing = 0;

  const word = (t, x, y, cls, st = {}) => el("div", "mword " + (cls ?? ""), { left: px(x), top: px(y), ...st }, t);
  function link(text, x, y, size, o = {}) {
    const b = el("button", "lm-link" + (o.on ? " on" : "") + (o.goth ? " goth" : "") + (o.plain ? " plain" : ""), { left: px(x), top: px(y), fontSize: px(size) }, text);
    if (o.label) b.setAttribute("aria-label", o.label);
    if (o.tf) b.style.transform = o.tf;
    if (o.click) b.onclick = o.click;
    return b;
  }
  function billet(text, x, y, w, size, go) {
    const room = Math.round((w * 136) / 268); let f = window.Skin.fit(text, size);
    while (f.w > w && size > 30) { size -= 2; f = window.Skin.fit(text, size); }
    const bw = Math.min(f.w, w);
    const b = el("button", "billet", { left: px(x + w - bw), top: px(y + (room - f.h) / 2), width: px(bw), height: px(f.h), fontSize: px(size), lineHeight: px(f.h) });
    b.insertAdjacentHTML("beforeend", window.Skin.billet(bw, f.h)); b.append(el("span", null, null, text)); b.onclick = go;
    return b;
  }
  function pack(g, slot, on) {
    const w = on ? 172 : 140, h = Math.round(w * 1.55), x = 62 + slot * 168 - (on ? 16 : 0), y = (on ? 168 : 204) - slot * 4;
    const b = el("button", "lm-pack" + (on ? " on" : ""), { left: px(x), top: px(y), width: px(w), height: px(h), transform: `rotate(${window.Table.turned(TILT[slot])}deg)` });
    const foil = window.Skin.foil(g.code);
    b.insertAdjacentHTML("beforeend", window.Skin.pack(foil));
    const art = el("div", "lm-art"); art.style.setProperty("--foil", foil); b.append(art);
    b.append(el("span", "lm-code", { fontSize: px(Math.round(w * 0.178)) }, g.code), el("span", "lm-pname", { fontSize: px(Math.round(w * 0.113 * (g.name.length > 24 ? 0.8 : 1) * 10) / 10) }, g.name));
    return b;
  }

  // the row of sets is moved only when the chosen one is not on it
  function show() {
    const { groups, g } = pick(m.all, m.tab, m.q, m.sel), at = groups.indexOf(g);
    if (at < m.first || at >= m.first + SLOTS) m.first = Math.max(0, Math.min(groups.length - SLOTS, at - 3));
  }
  // the list is come to: the puzzle that was left is chosen, and what is solved is asked for again
  function open() { m.stale = true; m.status = ""; take(); }
  // a puzzle is on the table: the one the list stands at when it is come back to
  function left(id) { m.left = id; }
  function take() {
    if (!m.all) return;
    const at = m.left != null ? find(m.all, m.left) : m.sel ? null : opening(m.all);
    if (!at) return;
    if (at.tab !== m.tab) m.first = 0;
    if (!shown(m.all, at.tab, m.q).some((g) => g.code === at.code)) m.q = "";
    m.tab = at.tab; m.sel = { code: at.code, id: at.id }; m.left = null;
    show();
  }
  function load() {
    m.stale = false; m.loading = true;
    host.invoke("puzzles").then((all) => { m.all = all; m.loading = false; take(); host.draw(); })
      .catch((e) => { m.loading = false; m.status = String(e); host.draw(); });
  }

  // a game that is under way is asked about first, as everywhere
  function play() {
    const { p } = pick(m.all, m.tab, m.q, m.sel);
    if (!p) return;
    window.Menus.leaveFirst("Leave the game in progress?", () => {
      left(p.id);
      host.puzzle(p.id, "start").catch((e) => { m.status = String(e); host.draw(); });
    });
  }

  const back = () => { window.Menus.state.screen = "main"; host.draw(); };

  function draw(stage, h) {
    host = h;
    if (m.stale && !m.loading) load();
    const H = pts(560, 46), hot = H.filter((q) => q[0] <= 400);
    stage.append(window.Steel(window.Skin.slab({ crack: H, glows: [{ pts: hot, w: 40, o: 0.55 }], warm: hot, hot: hot.slice(0, -1), white: hot.slice(0, -2) })));
    stage.lastChild.classList.add("svg-layer");
    const layer = el("div", "layer menus lm"); stage.append(layer);
    layer.append(el("h2", "engraved lm-heading lm-start", { left: "50px", top: "34px" }, "Puzzles"));
    const out = el("button", "mbutton corner", { left: "22px", top: "838px" }, "Back");
    out.onclick = back;
    layer.append(out);
    if (m.status) layer.append(word(m.status, 260, 846, "ember small"));
    if (!m.all) { if (m.loading) layer.append(word("Loading the puzzles…", 64, 200, "dim big-word")); return; }
    const tabs = el("div", "lm-tabs", { left: "360px" });
    for (const [k, t] of [["sets", "Sets"], ["others", "Others"]]) tabs.append(link(t, 0, 0, 25, { on: k === m.tab, click: () => { m.tab = k; m.first = 0; m.sel = null; host.draw(); } }));
    layer.append(tabs);
    layer.append(el("div", "dk-qwell lm-find", { left: "1080px", top: "40px", width: "308px", height: "52px" }));
    layer.insertAdjacentHTML("beforeend", window.Skin.glass(26, "dk-glass", "left:1092px;top:51px"));
    const input = el("input", "dk-query lm-input", { left: "1128px", top: "48px", width: "254px", height: "36px" });
    input.placeholder = m.tab === "sets" ? "Find a set" : "Find";
    input.setAttribute("aria-label", "Find a set, puzzle or card");
    input.value = m.q;
    // the list is laid out again once typing pauses, so that no key is lost to a new field
    input.oninput = () => {
      m.q = input.value;
      m.first = 0;
      clearTimeout(typing);
      typing = setTimeout(() => { if (window.Menus.state.screen === "puzzles" && host.ui.screen) { refocus = true; host.draw(); } }, 300);
    };
    layer.append(input);
    if (refocus) { refocus = false; setTimeout(() => { input.focus(); input.setSelectionRange(input.value.length, input.value.length); }, 0); }
    const { groups: gs, g, p, n } = pick(m.all, m.tab, m.q, m.sel);
    if (!g) { layer.append(word(m.q.trim() ? `Nothing called ${m.q.trim()}` : "No puzzles here yet", 64, 200, "dim big-word")); return; }
    m.sel = { code: g.code, id: p.id };
    const choose = (code, id) => { m.sel = { code, id }; host.draw(); };
    const row = el("div", "lm-row");
    for (let s = 0; s < SLOTS && m.first + s < gs.length; s += 1) {
      const q = gs[m.first + s], node = pack(q, s, q === g);
      node.setAttribute("aria-pressed", q === g);
      node.onclick = () => choose(q.code, null);
      row.append(node);
      const done = q.puzzles.filter((x) => x.solved).length;
      row.append(el("div", "mword lm-note pz-count" + (done === q.puzzles.length ? " all" : ""), { left: px(62 + s * 168), top: px(449 - s * 4), width: "140px", textAlign: "center" }, `${done} of ${q.puzzles.length}`));
    }
    layer.append(row);
    if (m.first + SLOTS < gs.length) layer.append(link("›", 1396, 270, 72, { goth: true, plain: true, label: "More", click: () => { m.first = Math.min(gs.length - SLOTS, m.first + 7); host.draw(); } }));
    if (m.first > 0) layer.append(link("‹", 6, 270, 72, { goth: true, plain: true, label: "Back along the row", click: () => { m.first = Math.max(0, m.first - 7); host.draw(); } }));
    // the numbers of the puzzles along the crack; the solved ones have their stud lit
    const ps = g.puzzles, step = 74, from = n - (n % MANY), x0 = from ? 100 : 60;
    if (from) layer.append(link("‹", 40, crackAt(40) + 26, 50, { goth: true, plain: true, label: "Puzzles before", click: () => choose(g.code, ps[from - MANY].id) }));
    ps.slice(from, from + MANY).forEach((q, i) => {
      const at = from + i, on = at === n, x = x0 + i * step, y = crackAt(x);
      layer.append(link(String(at + 1), x, y + (on ? 16 : 30), on ? 62 : 40, { goth: true, on, tf: `rotate(${-1.8 * window.Skin.lines.lean}deg)`, label: `Puzzle ${at + 1}${q.solved ? ", solved" : ""}`, click: () => choose(g.code, q.id) }));
      layer.append(el("div", "stud pz-stud" + (q.solved ? " on" : ""), { position: "absolute", left: px(x + (on ? 14 : 8) + (at > 8 ? (on ? 12 : 8) : 0)), top: px(y + 92), width: "15px", height: "15px" }));
    });
    if (from + MANY < ps.length) layer.append(link("›", x0 + MANY * step + 4, crackAt(960) + 26, 50, { goth: true, plain: true, label: "More puzzles", click: () => choose(g.code, ps[from + MANY].id) }));
    // the chosen one: its goal (else its name), how hard it is, the hand it starts with
    layer.append(word(p.goal || p.title, 62, 700, "lm-event-name"));
    layer.append(word([p.goal ? p.title : "", p.level].filter(Boolean).join(" · "), 64, 742, "lm-note lm-label"));
    const k = Math.min(p.hand.length, 7), ctx = { layer, lit: new Map(), at: new Map(), picture: host.picture };
    p.hand.slice(0, 7).forEach((c, i) => {
      const t = i - (k - 1) / 2;
      const e = window.Table.card({ ...c, id: undefined, pt: undefined }, 100, { x: 600 + i * 58, y: 690 + t * t * 2.4, turn: t * 4, upright: true, bare: true }, ctx); e.classList.add("dk-card");
    });
    layer.append(billet("Play", 1120, 694, 280, 72, play));
  }

  // Enter plays the chosen one, unless a button has the key itself
  function key(e) {
    if (e.key !== "Enter" || e.target?.closest?.("button") || !m.all) return false;
    play();
    return true;
  }

  // ---- what a puzzle asks ---------------------------------------------------------------------------------------

  // over the table: when the puzzle begins, and when its goal is clicked (`begun`)
  function panel(p, begun, go) {
    const layer = el("div", "layer menus", { zIndex: 5500 });
    layer.append(el("div", "mveil"));
    // a long text is set smaller and the panel higher; a line break counts as a part of a line
    const long = p.text.length + 60 * (p.text.split("\n").length - 1) > 420;
    const box = el("div", "pz-panel", { top: px(long ? 90 : 200) });
    box.setAttribute("role", "dialog");
    box.setAttribute("aria-label", p.name);
    box.append(el("div", "ask-line pz-name", null, p.name));
    if (p.goal) box.append(el("div", "lm-note pz-goal", null, [p.goal, p.level].filter(Boolean).join(" · ")));
    if (p.text) box.append(el("div", "pz-text" + (long ? " long" : ""), null, p.text));
    layer.append(box);
    layer.append(billet(begun ? "Back" : "Start", 586, long ? 690 : 560, 268, 60, go));
    return layer;
  }

  // the goal over the table (and whose turn it is, or who is waited for) is as large as fits left of the first card (at
  // x 200, or what `room` says), on two lines if one would be small; the second goes above, or `down`
  const FULL = 30, SMALL = 22;
  function fit(w, ROOM = 164, down = false) {
    const top = parseFloat(w.style.top);
    // the goal starts big; the other words are as large as the skin has them
    const full = w.classList.contains("pz-ask") ? FULL : parseFloat(getComputedStyle(w).fontSize) || FULL;
    const size = (s) => w.style.setProperty("font-size", px(s), "important");
    const run = () => {
      if (!w.isConnected) return;
      Object.assign(w.style, { whiteSpace: "nowrap", width: "", lineHeight: "", top: px(top) });
      let one = full;
      size(one);
      while (one > 8 && w.offsetWidth > ROOM) size((one -= 1));
      if (one >= Math.min(SMALL, full)) return;
      Object.assign(w.style, { whiteSpace: "normal", width: px(ROOM), lineHeight: "1.15" });
      let two = full;
      size(two);
      // a word that is too long for a line of its own pushes the box's content out; a glyph may overhang by a few
      while (two > one && (w.scrollWidth > ROOM + 4 || w.offsetHeight > 2.6 * 1.15 * two)) size((two -= 1));
      if (two < one * 1.2) { Object.assign(w.style, { whiteSpace: "nowrap", width: "", lineHeight: "" }); size(one); return; }
      // it grows upwards: the crack is below
      if (!down) w.style.top = px(top - Math.round(1.15 * two));
    };
    run();
    // again once the skin's font is there: it is not as wide as what stood in for it
    const s = getComputedStyle(w);
    document.fonts?.load(`${s.fontWeight} ${FULL}px ${s.fontFamily}`, w.textContent).then(run, () => {});
  }

  window.Puzzles = { ...pure, draw, key, open, left, panel, fit };
})();
