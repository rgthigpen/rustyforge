// The deck builder: a search panel on its own plate at the left, the cards it finds at the right, the deck under the
// crack as piles; a card looked at closely; the advanced search; import and export. The search, the deck's rules and
// the files are the app's (src/search.rs, builder.rs, deckio.rs); this places things and says what they are.
"use strict";

window.Decks = (() => {
  const { el, px } = window.Table;
  const Q = window.Query;

  const G = { W: "\ue600", U: "\ue601", B: "\ue602", R: "\ue603", G: "\ue604", C: "\ue904" };
  const COLOR = { W: "white", U: "blue", B: "black", R: "red", G: "green", C: "colorless" };
  const DIGIT = ["\ue605", "\ue606", "\ue607", "\ue608", "\ue609", "\ue60a", "\ue60b", "\ue60c"];
  const KINDS = [["creature", "\ue61f", "Creatures"], ["planeswalker", "\ue623", "Planeswalkers"], ["battle", "\ue9d1", "Battles"], ["instant", "\ue621", "Instants"],
    ["sorcery", "\ue624", "Sorceries"], ["artifact", "\ue61e", "Artifacts"], ["enchantment", "\ue620", "Enchantments"], ["land", "\ue622", "Lands"]];
  const GLYPH = Object.fromEntries(KINDS.map(([k, g]) => [k, g]));
  const GEM = "\ue96c";
  const RARE = [["c", "common"], ["u", "uncommon"], ["r", "rare"], ["m", "mythic"]];
  const RORDER = { c: 0, common: 0, u: 1, uncommon: 1, r: 2, rare: 2, s: 3, special: 3, m: 4, mythic: 4 };
  // the formats a constructed deck steps through, and the Commander variants along the crack
  const FORMATS = ["Modern", "Pioneer", "Standard", "Legacy", "Vintage", "Pauper", "Historic", "Any"];
  const VARIANTS = [["commander", "Commander"], ["brawl", "Brawl"], ["oathbreaker", "Oathbreaker"], ["tiny", "Tiny Leaders"], ["duelcmd", "Duel Commander"]];
  const FKEY = { Modern: "modern", Pioneer: "pioneer", Standard: "standard", Legacy: "legacy", Vintage: "vintage", Pauper: "pauper", Historic: "historic",
    commander: "commander", brawl: "brawl", oathbreaker: "oathbreaker", duelcmd: "duel" };
  const FL = ["modern", "pioneer", "standard", "legacy", "vintage", "pauper", "commander", "brawl", "oathbreaker", "historic"];
  const FNAME = { standard: "Standard", pioneer: "Pioneer", modern: "Modern", legacy: "Legacy", vintage: "Vintage", pauper: "Pauper", commander: "Commander",
    edh: "Commander", brawl: "Brawl", oathbreaker: "Oathbreaker", historic: "Historic", duel: "Duel Commander", tlr: "Tiny Leaders" };
  const KWS = ["flying", "trample", "haste", "vigilance", "deathtouch", "lifelink", "first strike", "double strike", "reach", "flash", "hexproof", "menace",
    "defender", "indestructible", "ward", "prowess"];
  const TILT = [-1.2, 0.8, -0.4, 1.4, -0.9, 0.5, 1.1, -1.5, 0.3, -0.6, 1.2, -0.3, 0.7, -1];
  // how far a line wanders from its course is the skin's: none for a straight line
  const JAG = [-5, 9, -7, 6, -10, 8, -4, 10, -8, 5, -6, 7, -9, 4, 8, -5, 6].map(window.Skin.lines.jag);
  const crackPts = (y0, rise) => {
    const pts = [], [c, k] = window.Skin.lines.crack(y0, rise / 1440, 1440);
    for (let x = -20, i = 0; x <= 1470; x += 90, i += 1) pts.push([x, c - x * k + (i ? JAG[i % JAG.length] : 0)]);
    return pts;
  };

  const s = {
    draft: null, saved: "", view: null,
    q: "", base: "", mode: {}, page: 0, found: null, by: "mv",
    look: null, adv: null, imp: null, armed: null, lists: { sets: [] },
    // a draft or the deck built from a pool (limited.js): { kind: "draft" | "build", id, api, ... }, else null
    lim: null,
    // a cube being edited (cube.js), else null
    cube: null,
    status: "", ask: null, busy: false, types: false,
    // the results pulled down over the deck, kept in the settings
    browse: false,
    // the stats plate pulled up over the piles; the sample hand is the deck shuffled by a seed, and what was drawn
    stats: { on: false, seed: 1, drawn: 0, rise: false },
    // the better cards from strictly-better.com, in place of the piles: asked only when the person clicks Upgrade (upgrade.js)
    up: null,
    // Claude's advice (advice.js): whether its window is up, and what "Undo the advice" gives back
    advice: false, undo: null,
  };
  // nothing asked yet; a question still on its way is forgotten (`n` goes on)
  const freshUp = () => ({ on: false, state: "idle", answer: null, key: "", shape: "", base: null, pick: null, rows: {}, off: 0, n: (s.up?.n ?? 0) + 1 });
  s.up = freshUp();
  const adviser = window.Advice.talker((m) => host.invoke("deck_advice", m), () => paintAdvice());
  const dropAdvice = () => { adviser.forget(); s.advice = false; s.undo = null; };
  let host = null;
  let nodes = {};
  // the grid of the results while they are pulled down (`paintGrid`)
  let grid = null;

  // ---- the deck ------------------------------------------------------------------------------------------------

  const drafting = () => s.lim?.kind === "draft";
  const building = () => s.lim?.kind === "build";
  // a draft or a pool of Commander sets: its commander or two, and the crowns that choose them
  const leading = () => (drafting() ? !!s.lim.ev.commander : building() && !!s.lim.commander);
  const leadOf = () => (drafting() ? s.lim.ev.commander : s.view?.lead);
  const BASICS = ["Plains", "Island", "Swamp", "Mountain", "Forest"];
  const commanderKind = () => !s.lim && !s.cube && s.draft && s.draft.kind !== "duel" && s.draft.kind !== "ffa";
  const cubing = () => !!s.cube;
  // the layout with the results in one row on top: a Commander deck, and a cube
  const Copies = window.Copies;
  // the deck's cards each by itself, not in piles; the choice is kept in the settings
  const apart = () => !!s.apart && !s.lim && !cubing();
  const wide = () => commanderKind() || cubing() || apart();
  const strip = (d) => JSON.stringify({ ...d, id: undefined });
  const dirty = () => !s.saved || strip(s.draft) !== s.saved;
  const isOath = () => s.draft?.kind === "oathbreaker";

  function startQuery() {
    if (s.lim) return "";
    const d = s.draft;
    if (!commanderKind()) return d.format && d.format !== "Any" ? `f:${FKEY[d.format] ?? d.format.toLowerCase()} ` : "";
    const f = FKEY[d.kind] ? `f:${FKEY[d.kind]}` : "";
    const id = s.view?.identity != null && d.commander.length ? ` id:${(s.view.identity || "c").toLowerCase()}` : "";
    return (f + id).trim() + " ";
  }

  function open(h, id) {
    host = h;
    s.lim = null;
    s.cube = null;
    s.busy = true;
    s.status = ""; s.wrote = "";
    dropAdvice();
    window.Menus.askClaude();
    window.Menus.state.screen = "decks";
    host.draw();
    if (!s.lists.sets.length) host.invoke("builder_lists").then((l) => { s.lists = l; }).catch(() => {});
    host.invoke("deck_open", { id }).then((draft) => {
      s.draft = draft;
      s.saved = id.startsWith("new:") ? "" : strip(draft);
      s.view = null; s.look = null; s.adv = null; s.imp = null; s.armed = null; s.page = 0; s.mode = {}; s.ask = null; s.types = false;
      s.by = "mv";
      s.browse = !!window.Menus.state.settings?.browse;
      s.apart = !!window.Menus.state.settings?.apart;
      s.apartAt = 0;
      s.stats.on = false;
      s.up = freshUp();
      s.q = startQuery();
      s.busy = false;
      host.draw();
      check().then(() => {
        // the commander's colours start the query as its id: term
        if (commanderKind() && s.draft.commander.length && !Q.termIn(s.q, ["id"])) setQ(startQuery());
      });
      search();
    }).catch((e) => { s.status = String(e); s.busy = false; host.draw(); });
  }

  let checking = 0;
  // `cards` is false for a cube that was changed here, which only needs its numbers again (the cards are as they were)
  function check(cards = true) {
    const n = ++checking;
    const light = cubing() && !cards && s.view?.main;
    const asked = cubing()
      ? host.invoke("cube_check", { draft: s.draft, cards: !light })
      : building() && s.lim.commander ? host.invoke("limited_check", { id: s.lim.id, draft: s.draft }) : host.invoke("deck_check", { draft: s.draft });
    return asked.then((v) => {
      if (n !== checking) return;
      s.view = light ? { ...s.view, count: v.count, draft: v.draft, sealed: v.sealed, unknown: v.unknown } : v;
      paintDeck();
      // a Commander deck's commander, crowns and dim cards come with its check
      if (building() && s.lim.commander) { paintPanel(); paintResults(); }
    }).catch((e) => { s.status = String(e); paintDeck(); });
  }

  // a change to the deck: drawn again once the app has looked at it
  function changed() {
    if (cubing()) { window.Cube.changed(true); return; }
    paintDeck();
    check();
    if (building()) persist();
  }

  const section = (which) => (which === "side" ? s.draft.side : which === "commander" ? s.draft.commander : s.draft.main);
  function mostOf(c) {
    if (c?.most) return c.most;
    if (c?.basic) return 999;
    return commanderKind() ? 1 : 4;
  }

  // one more (or less) of a card in a section: of the printing given, if any; a new line gets that, else the card's default
  function bump(name, d, which = "main", print = null) {
    if (cubing()) { window.Cube.bump(name, d, print); return; }
    if (building()) { moveCard(name, d, which); return; }
    const list = section(which);
    let line = Copies.find(list, name, print);
    const card = cardOf(name);
    if (d > 0) {
      const total = [...s.draft.main, ...s.draft.side].filter((l) => l.name === name).reduce((n, l) => n + l.count, 0);
      if (which !== "commander" && card && total >= mostOf(card)) return;
      if (!line || (print && !Copies.like(line, print))) {
        const p = print ?? (card?.set ? Copies.lineOf(card) : { set: null, art: null });
        const fresh = { name, count: 0, set: p.set, art: p.art };
        // beside the card's other printings, else last
        list.splice(line ? list.indexOf(line) + 1 : list.length, 0, fresh);
        line = fresh;
      }
      line.count += d;
    } else if (line) {
      line.count += d;
      if (line.count <= 0) list.splice(list.indexOf(line), 1);
    }
    changed();
  }

  // what the app said of a card last: from the deck's view, the results or the close look
  function cardOf(name) {
    const v = s.view;
    const all = [...(v?.main ?? []), ...(v?.side ?? []), ...(v?.commander ?? []), ...(s.found?.cards ?? [])];
    return all.find((c) => c.name === name) ?? grid?.known.get(name) ?? (s.look?.card?.name === name ? s.look.card : null);
  }

  // the copies that are lit in the close look (or all of them, or the commander) get a printing
  function choosePrint(name, p) {
    const to = Copies.lineOf(p);
    for (const l of s.draft.commander) if (l.name === name) Object.assign(l, to);
    const { copies, lit } = s.look;
    copies.forEach((c, i) => { if (!lit || lit.includes(i)) copies[i] = { ...c, ...to }; });
    Copies.write(s.draft, name, copies);
    changed();
  }

  // ---- the search ----------------------------------------------------------------------------------------------

  // a pool is searched by itself: the names of the cards that are in it
  const within = () => (building() ? { within: [...new Set(s.draft.side.filter((l) => l.count > 0).map((l) => l.name))] } : {});
  let searching = 0;
  let typing = 0;
  const per = () => (wide() ? 7 : 14);
  // one row of results or two over the deck; pulled down, the first page of all of them
  function search() {
    const n = ++searching;
    const down = s.browse;
    return host.invoke("search_cards", { query: s.q, page: down ? 0 : s.page, per: down ? window.Browse.PER : per(), ...within() }).then((r) => {
      if (n !== searching) return;
      s.found = r;
      r.browse = down;
      if (down) paintGrid(r);
      else { s.page = r.page; paintResults(); lookAhead(); }
      paintPanel();
    }).catch((e) => { s.status = String(e); paintPanel(); });
  }

  // the first cards of the grid, asked for while the results are still up, so that they come down with them
  let ahead = null;
  function lookAhead() {
    const q = s.q;
    if (ahead?.q === q) return;
    host.invoke("search_cards", { query: q, page: 0, per: window.Browse.PER, ...within() }).then((r) => { ahead = { q, r }; }).catch(() => {});
  }

  // what is found already is shown at once the other way round: false if there is nothing to show yet
  function turnResults(down) {
    const r = down ? (ahead?.q === s.q ? ahead.r : null) : s.page === 0 && s.found?.browse ? s.found : null;
    if (!r) return false;
    searching += 1;
    s.found = down ? { ...r, browse: true } : { ...r, browse: false, cards: r.cards.slice(0, per()), page: 0, pages: Math.max(1, Math.ceil(r.count / per())) };
    if (down) paintGrid(s.found);
    else paintResults();
    return true;
  }

  function setQ(q, now = true) {
    s.q = q;
    s.page = 0;
    if (nodes.query && nodes.query.value !== q) nodes.query.value = q;
    paintPanel();
    clearTimeout(typing);
    if (now) search(); else typing = setTimeout(search, 140);
  }

  // ---- drawing -------------------------------------------------------------------------------------------------

  function part(layer, cls) {
    const p = el("div", "dk-part " + (cls ?? ""));
    layer.append(p);
    return p;
  }

  function word(text, x, y, cls, style = {}) {
    return el("div", "mword " + (cls ?? ""), { left: px(x), top: px(y), ...style }, text);
  }

  function button(text, x, y, cls, onclick, style = {}) {
    const b = el("button", "mbutton " + (cls ?? ""), { left: px(x), top: px(y), ...style }, text);
    if (onclick) b.onclick = onclick;
    return b;
  }

  // the molten billet, hugging its word, at the right of the place kept for it
  function billet(text, x, y, w, size, onclick) {
    const room = Math.round((w * 136) / 268);
    // a long word is set smaller, not wider than its place
    let f = window.Skin.fit(text, size);
    while (f.w > w && size > 16) f = window.Skin.fit(text, --size);
    const bw = Math.min(f.w, w), bh = f.h;
    const b = el("button", "billet", { left: px(x + w - bw), top: px(y + (room - bh) / 2), width: px(bw), height: px(bh), fontSize: px(size), lineHeight: px(bh) });
    b.insertAdjacentHTML("beforeend", window.Skin.billet(bw, bh));
    b.append(el("span", null, null, text));
    b.onclick = onclick;
    return b;
  }

  // a mark of the panel: a round pip, a disc, a glyph or a gem; lit or not
  function mark(layer, o) {
    const b = el("button", "dk-mark " + (o.cls ?? "") + (o.on ? " on" : ""), { left: px(o.x), top: px(o.y), width: px(o.d), height: px(o.d), lineHeight: px(o.d), fontSize: px(o.fs) }, o.ch);
    b.setAttribute("aria-label", o.label);
    b.setAttribute("aria-pressed", o.on ? "true" : "false");
    if (o.bg) b.style.setProperty("--pip", o.bg);
    b.onclick = o.click;
    layer.append(b);
    return b;
  }

  function opt(layer, text, x, y, on, click, o = {}) {
    const b = el("button", "dk-opt " + (o.cls ?? "") + (on ? " on" : ""), { left: px(x), top: px(y) }, text);
    b.setAttribute("aria-label", o.label ?? text);
    b.setAttribute("aria-pressed", on ? "true" : "false");
    b.onclick = click;
    layer.append(b);
    return b;
  }

  function tag(layer, text, x, y) {
    layer.append(el("div", "dk-tag", { left: px(x), top: px(y) }, text));
  }

  const ctxOf = (layer) => ({ layer, lit: new Map(), at: new Map(), picture: host.picture });

  // a card from the app, at a place
  function card(layer, c, size, x, y, turn, o = {}) {
    const e = window.Table.card({ name: c.name, cost: c.cost, types: c.types, colors: c.colors, img: c.img }, size, { x, y, turn, upright: true, bare: true, look: o.look, z: o.z }, ctxOf(layer));
    e.classList.add("dk-card");
    if (o.op != null) e.style.opacity = o.op;
    if (o.onclick) { e.onclick = o.onclick; e.classList.add("can"); }
    if (o.look2) e.oncontextmenu = (ev) => { ev.preventDefault(); o.look2(); };
    if (o.title) e.title = o.title;
    return e;
  }

  function badge(layer, n, x, y, d = 26, bad = false) {
    layer.append(el("div", "dk-badge" + (bad ? " bad" : ""), { left: px(x), top: px(y), width: px(d), height: px(d), lineHeight: px(d), fontSize: px(Math.round(d * 0.72)) }, String(n)));
  }

  // ember lines across what shows of a card that the game forbids
  function ember(layer, x, y, w, h) {
    layer.insertAdjacentHTML("beforeend", window.Skin.ember(`left:${px(x)};top:${px(y)};width:${px(w)};height:${px(h)}`));
  }

  // the crack is at the top of the deck, or at the bottom of the screen while the results are pulled down
  const crackY = (down = s.browse) => (down ? 794 : wide() ? 198 : 398);
  // where it is at x as `slab` draws it
  function crackAt(y0, x) {
    const pts = crackPts(y0, 6);
    const i = pts.findIndex((p) => p[0] >= x);
    return pts[i - 1][1] + ((pts[i][1] - pts[i - 1][1]) * (x - pts[i - 1][0])) / (pts[i][0] - pts[i - 1][0]);
  }

  // the slab is four pictures, over each other as `Skin.slab` draws them in one: the steel with the plate, the heat of the
  // horizontal crack, the vertical crack, and the horizontal crack. The heat and the crack slide to their new height when
  // the results are pulled down or pushed up (see setBrowse); the others stay.
  const PARTS = ["metal", "glow", "forks", "crack"];
  function slabPart(y0, part) {
    const V = [];
    for (let y = -20, i = 0; y <= 930; y += 70, i += 1) V.push([346 + (i ? JAG[i % JAG.length] * 0.7 : 0), y]);
    const H = [[346, y0 - 2], ...crackPts(y0, 6).filter((p) => p[0] > 380)];
    const hot = H.slice(0, 4);
    const steel = window.Steel(window.Skin.slab({
      part, crack: H, forks: [V], plates: [{ pts: [[-20, -20], ...V, [-20, 930]], shade: 0.2 }],
      glows: [{ pts: hot, w: 40, o: 0.55 }], warm: hot, hot: hot.slice(0, -1), white: hot.slice(0, -2),
    }));
    if (part !== "metal") steel.classList.add("bare");
    return steel;
  }

  function slab(y0) {
    const both = el("div", "svg-layer");
    both.append(...PARTS.map((k) => slabPart(y0, k)));
    return both;
  }

  // the other crack is drawn once in the background, so that pulling the results down or up has it at once
  const warmed = new Set();
  function warm() {
    const y = crackY(!s.browse);
    if (!warmed.has(y)) { warmed.add(y); setTimeout(() => { slabPart(y, "glow"); slabPart(y, "crack"); }, 600); }
  }

  function draw(stage, h) {
    host = h;
    stage.replaceChildren();
    if (!s.draft) {
      stage.append(slab(398));
      const layer = el("div", "layer menus decks");
      stage.append(layer);
      layer.append(word(s.status || "Opening the deck…", 380, 420, s.status ? "ember" : "dim big-word"));
      layer.append(button("Back", 24, 838, "corner", leave));
      return;
    }
    if (s.imp) { drawImport(stage); return; }
    stage.append(slab(crackY()));
    warm();
    const layer = el("div", "layer menus decks");
    stage.append(layer);
    nodes = { layer };
    if (!drafting()) buildSearchBox(layer);
    nodes.panel = part(layer, "dk-panel");
    nodes.results = part(layer, "dk-results");
    nodes.deck = part(layer, "dk-deck");
    if (!drafting()) buildHead(layer);
    if (!drafting() && !cubing()) buildHandle(layer);
    const corner = el("div", "dk-corner", { left: "14px", top: "838px" });
    const buttons = s.lim ? [[s.lim.between || s.lim.sideboard ? "Back" : "Leave", leave], ["Stats", toggleStats]] : [["Back", leave], ["Import", () => openImport("import")], ["Export", () => openImport("export")], ["Stats", toggleStats]];
    for (const [text, go] of buttons) {
      const b = el("button", "corner", null, text);
      b.onclick = go;
      if (text === "Stats") nodes.statsButton = b;
      corner.append(b);
    }
    layer.append(corner);
    nodes.over = part(layer, "dk-over");
    paintPanel();
    paintResults();
    paintDeck();
    if (s.look) paintLook();
    if (s.adv) paintAdvanced();
    if (s.ask) paintAsk();
    paintAdvice();
  }

  // the search box: clearly a box to search in, with a magnifier and a caret
  function buildSearchBox(layer) {
    const pool = building();
    layer.append(el("div", "dk-qwell" + (pool ? " pool" : ""), { left: "20px", top: "14px", width: "308px", height: pool ? "52px" : "94px" }));
    layer.insertAdjacentHTML("beforeend", window.Skin.glass(26, "dk-glass", `left:30px;top:${building() ? 25 : 24}px`));
    const q = el("textarea", "dk-query", { left: "62px", top: pool ? "20px" : "18px", width: "260px", height: pool ? "36px" : "84px" });
    q.setAttribute("aria-label", pool ? "Search your pool" : "Search cards (Scryfall syntax)");
    q.placeholder = pool ? "Search your pool" : "Search cards";
    q.spellcheck = false;
    q.value = s.q;
    q.oninput = () => setQ(q.value.replace(/\n/g, " "), false);
    q.onkeydown = (e) => {
      if (e.key === "Enter") { e.preventDefault(); clearTimeout(typing); s.page = 0; search(); }
    };
    // a click into the box takes all that is there, so that typing starts anew; one more click puts the caret
    let entered = false;
    q.onmousedown = () => { entered = document.activeElement !== q; };
    q.onclick = () => { if (entered && q.selectionStart === q.selectionEnd) q.select(); entered = false; };
    layer.append(q);
    nodes.query = q;
  }

  // whether the query takes more than one line of its box (a skin may draw the box no higher than the query needs)
  function fitSearch() {
    const q = nodes.query, well = nodes.layer?.querySelector(".dk-qwell:not(.pool)");
    if (!q || !well) return;
    const was = q.style.height;
    q.style.height = "0px";
    well.classList.toggle("long", q.scrollHeight > 40);
    q.style.height = was;
  }

  // ---- the panel: marks and words that write the query, lit by what it says ---------------------------------------

  function paintPanel() {
    const L = nodes.panel;
    if (!L) return;
    L.replaceChildren();
    if (s.lim) { if (drafting()) tablePanel(L); else poolPanel(L); return; }
    const q = s.q;
    const f = s.found;
    const bad = f?.bad ?? [];
    nodes.layer?.querySelector(".dk-qwell")?.classList.toggle("bad", bad.length > 0);
    fitSearch();
    const n = f?.count;
    L.append(el("div", "dk-found", { left: "24px", top: "112px" }, n == null ? "" : `${n} ${n === 1 ? "card" : "cards"}`));
    const adv = el("button", "dk-advanced", { left: "172px", top: "116px" }, "Advanced Search");
    adv.onclick = openAdvanced;
    L.append(adv);
    if (bad.length) L.append(el("div", "dk-badnote", { left: "26px", top: "152px", width: "300px" }, `can't read ${bad.join(" ")}, left out`));
    const dy = 26;
    const pipsFor = (key, y, defOp) => {
      const t = Q.termIn(q, [key]);
      const op = t ? t.op : s.mode[key] ?? defOp;
      const have = t ? Q.letters(t.v).toUpperCase() : "";
      ["W", "U", "B", "R", "G", "C"].forEach((k, i) => {
        const on = k === "C" ? have === "C" : have.includes(k);
        mark(L, { cls: "m-pip", on, x: 26 + i * 40, y: y + dy, d: 30, fs: 18, ch: G[k], bg: `var(--pip-${k})`, label: (key === "c" ? "color " : "identity ") + COLOR[k],
          click: () => {
            const next = k === "C" ? (have === "C" ? "" : "C") : [..."WUBRG"].filter((x) => (x === k ? !have.includes(x) : have.includes(x))).join("");
            setQ(Q.rewrite(q, [key], next ? key + op + next.toLowerCase() : null));
          } });
      });
      return t;
    };
    tag(L, "color", 28, 160 + dy);
    const ct = pipsFor("c", 182, ":");
    const cur = ct ? (ct.op === ">=" ? ":" : ct.op) : s.mode.c ?? ":";
    [["=", "exactly"], [":", "including"], ["<=", "at most"]].forEach(([op, w], i) => {
      opt(L, w, [22, 104, 204][i], 216 + dy, !!ct && cur === op, () => { s.mode.c = op; if (ct) setQ(Q.rewrite(q, ["c"], "c" + op + ct.v)); else paintPanel(); }, { cls: "small" });
    });
    tag(L, "commander identity", 28, 258 + dy);
    pipsFor("id", 280, ":");
    // mana value: a comparison, and a disc per value
    tag(L, "mana value", 28, 326 + dy);
    const mt = Q.termIn(q, ["mv"]);
    const mop = mt ? mt.op : s.mode.mv ?? "=";
    const SHOW = { ":": "=", "=": "=", "<=": "≤", ">=": "≥", "<": "<", ">": ">", "!=": "≠" };
    const CYCLE = ["=", "<=", ">="];
    opt(L, SHOW[mop] ?? "=", 20, 344 + dy, !!mt, () => {
      const nx = CYCLE[(CYCLE.indexOf(mop === ":" ? "=" : mop) + 1) % 3];
      s.mode.mv = nx;
      if (mt) setQ(Q.rewrite(q, ["mv"], "mv" + nx + mt.v)); else paintPanel();
    }, { cls: "cmp", label: "comparison: " + mop });
    for (let v = 0; v <= 7; v += 1) {
      const on = mt && Number(mt.v) === v;
      mark(L, { cls: "m-disc", on, x: 58 + v * 34, y: 347 + dy, d: 28, fs: 16, ch: DIGIT[v], label: "mana value " + v,
        click: () => setQ(Q.rewrite(q, ["mv"], on ? null : "mv" + (mop === ":" ? "=" : mop) + v)) });
    }
    tag(L, "type", 28, 392 + dy);
    KINDS.forEach(([k, g, name], i) => {
      const on = !!Q.termIn(q, ["t"], (t) => t.v === k);
      mark(L, { cls: "m-glyph", on, x: 22 + i * 37, y: 410 + dy, d: 34, fs: 22, ch: g, label: name,
        click: () => setQ(Q.rewrite(q, ["t"], on ? null : "t:" + k, (t) => t.v === k)) });
    });
    tag(L, "rarity", 28, 458 + dy);
    const rt = Q.termIn(q, ["r"]);
    RARE.forEach(([k, name], i) => {
      const on = rt && RORDER[rt.v] === RORDER[k];
      mark(L, { cls: "m-gem g-" + k, on, x: 22 + i * 30, y: 476 + dy, d: 32, fs: 23, ch: GEM, label: name,
        click: () => setQ(Q.rewrite(q, ["r"], on ? null : "r:" + k)) });
    });
    tag(L, "set", 170, 458 + dy);
    const st = Q.termIn(q, ["s"]);
    const SETL = s.lists.sets ?? [];
    const si = st ? SETL.indexOf(st.v.toUpperCase()) : -1;
    opt(L, st ? st.v.toUpperCase() : "every set", 166, 474 + dy, !!st, () => {
      const nx = st && si < 0 ? null : SETL[si + 1];
      setQ(Q.rewrite(q, ["s"], nx ? "s:" + nx.toLowerCase() : null));
    });
    // power and toughness: a comparison and a number, each a click to change
    const pt = (key, name, x) => {
      tag(L, name, x + 4, 524 + dy);
      const t = Q.termIn(q, [key]);
      const op = t ? t.op : s.mode[key] ?? ">=";
      opt(L, SHOW[op] ?? op, x, 542 + dy, !!t, () => {
        const nx = CYCLE[(CYCLE.indexOf(op === ":" ? "=" : op) + 1) % 3];
        s.mode[key] = nx;
        if (t) setQ(Q.rewrite(q, [key], key + nx + t.v)); else paintPanel();
      }, { cls: "cmp", label: name + " comparison" });
      opt(L, t ? t.v : "any", x + 26, 542 + dy, !!t, () => {
        const nx = t ? Number(t.v) + 1 : 0;
        setQ(Q.rewrite(q, [key], nx > 8 || Number.isNaN(nx) ? null : key + (op === ":" ? "=" : op) + nx));
      }, { label: name });
    };
    pt("pow", "power", 22);
    pt("tou", "toughness", 166);
    tag(L, "keyword", 28, 590 + dy);
    const kt = Q.termIn(q, ["k"]);
    const ki = kt ? KWS.indexOf(kt.v) : -1;
    opt(L, kt ? kt.v : "any", 22, 608 + dy, !!kt, () => {
      const nx = kt && ki < 0 ? null : KWS[ki + 1];
      setQ(Q.rewrite(q, ["k"], nx ? "k:" + (nx.includes(" ") ? `"${nx}"` : nx) : null));
    });
    tag(L, "legal in", 170, 590 + dy);
    const ft = Q.termIn(q, ["f"]);
    const fi = ft ? FL.indexOf(ft.v) : -1;
    opt(L, ft ? FNAME[ft.v] ?? ft.v : "any format", 166, 608 + dy, !!ft, () => {
      const nx = ft && fi < 0 ? null : FL[fi + 1];
      setQ(Q.rewrite(q, ["f"], nx ? "f:" + nx : null));
    });
    if (s.status) L.append(el("div", "dk-badnote", { left: "26px", top: "690px", width: "300px" }, s.status));
  }

  // ---- what the search found -------------------------------------------------------------------------------------

  // a result: the card, how many of it are in the deck as a badge, and a word if it can't be played yet. `i` says its tilt.
  function result(L, c, i, x, y, size) {
    if (building()) {
      // a card of the pool, as that printing, with how many of it are left
      const line = s.draft.side.find((l) => l.name === c.name);
      if (line?.set) c = { ...c, img: `c|${c.name}||${line.set}|${line.art ?? ""}` };
    }
    const inDeck = building()
      ? s.draft.side.filter((l) => l.name === c.name).reduce((n, l) => n + l.count, 0)
      : [...s.draft.main, ...s.draft.side].filter((l) => l.name === c.name).reduce((n, l) => n + l.count, 0);
    const full = building() || cubing() ? false : inDeck >= mostOf(c) || s.draft.commander.some((l) => l.name === c.name);
    const lead = building() && s.lim.commander ? s.view?.lead : null;
    // a cube may have cards that cannot be played yet
    const later = !cubing() && !c.playable;
    // the close look opens on the printing that was found
    const hint = !building() && c.set ? { set: c.set, art: `[${c.number}]` } : null;
    card(L, c, size, x, y, TILT[i % TILT.length], {
      op: full ? 0.42 : lead?.lead.length && lead.outside.includes(c.name) ? 0.5 : 1, look: later ? "dim" : s.armed != null ? "usable" : undefined,
      title: c.name + (later ? "\ncan't be played yet" : ""),
      // looked at by a click, added by two, as the deck's cards are looked at and taken out; while a place in the command
      // zone waits for its card, one click chooses it
      onclick: (ev) => {
        const e = ev.currentTarget, at = window.Motion.on() ? window.Motion.rect(e) : null;
        if (later) lookAt(c.name, e, null, hint);
        else if (s.armed != null) pick(c, e, at);
        else lookOr(`result ${c.name}`, c.name, () => pick(c, e, at), ev, { hint });
      },
      look2: () => lookAt(c.name, null, null, hint),
    });
    if (building() ? inDeck > 1 : inDeck) badge(L, inDeck, x - 9, y + Math.round(size * 1.4) - 29);
    if (lead?.leads.includes(c.name)) crown(L, c.name, x + 90, y - 18);
    if (later) L.append(el("div", "dk-later", { left: px(x - 10), top: px(y + Math.round(size * 1.4) + 2), width: px(size + 20) }, "can't be played yet"));
  }

  // the results over the deck; `name` is a card whose count changed, which only the grid needs to know
  function paintResults(name) {
    const L = nodes.results;
    if (!L) return;
    if (drafting()) { paintPack(L); return; }
    if (s.browse) {
      if (grid && L.contains(grid.box)) paintCells(name);
      else if (s.found?.browse) paintGrid(s.found);
      return;
    }
    const f = s.found;
    if (!f || f.browse) return;
    L.replaceChildren();
    const cmd = wide();
    f.cards.forEach((c, i) => {
      const size = cmd ? 110 : 118;
      result(L, c, i, cmd ? 384 + i * 144 : 384 + (i % 7) * 148, cmd ? 24 : 24 + Math.floor(i / 7) * 184, size);
    });
    if (!f.cards.length) L.append(word("No card is like that", 390, cmd ? 80 : 120, "dim big-word"));
    pager(L, 344, 1392, cmd ? 66 : 160, f.page, f.pages, "cards", (d) => { s.page = Math.max(0, Math.min(f.pages - 1, s.page + d)); search(); });
  }

  // the arrows at both sides of a page of cards, where there is a page that way, and which page it is
  function pager(L, left, right, y, page, pages, what, go) {
    if (pages < 2) return;
    const arrow = (x, ch, label, d) => {
      const b = el("button", "dk-next", { left: px(x), top: px(y) }, ch);
      b.setAttribute("aria-label", label);
      b.onclick = () => go(d);
      L.append(b);
    };
    if (page > 0) arrow(left, "‹", `Previous ${what}`, -1);
    if (page < pages - 1) arrow(right, "›", `More ${what}`, 1);
    L.append(el("div", "dk-pageno", { left: px(right - 8), top: px(y + 70) }, `${page + 1}/${pages}`));
  }

  // ---- all the results, pulled down over the deck --------------------------------------------------------------------

  // a box that scrolls through all of them with the steel nub drawn at its right; only the cards that show (and a row
  // more each way) are in the page, and a page of the search is asked for when its cards come into view
  function paintGrid(r) {
    const L = nodes.results;
    if (!L) return;
    const B = window.Browse;
    const keepTop = s.keep && grid ? grid.box.scrollTop : 0;
    L.replaceChildren();
    const box = el("div", "dk-grid");
    const content = el("div", "dk-grid-content", { height: px(B.heightOf(r.count)) });
    box.append(content);
    const track = el("div", "dk-track");
    const nub = el("button", "dk-nub");
    nub.setAttribute("aria-label", "Scroll the cards");
    L.append(box, track, nub);
    // a card moved between the pool and the deck leaves the rows where they are
    if (keepTop) box.scrollTop = keepTop;
    s.keep = false;
    const g = { box, content, track, nub, count: r.count, query: s.q, within: within(), pages: new Map([[0, r.cards]]), asked: new Set([0]), cells: new Map(), known: new Map(r.cards.map((c) => [c.name, c])), queued: false };
    grid = g;
    box.onscroll = () => {
      if (g.queued) return;
      g.queued = true;
      requestAnimationFrame(() => { g.queued = false; if (g === grid) paintCells(); });
    };
    // the nub is dragged by the same distance as the box scrolls
    nub.onpointerdown = (e) => {
      nub.setPointerCapture(e.pointerId);
      const y0 = e.clientY, top0 = box.scrollTop, k = nub.getBoundingClientRect().height / nub.offsetHeight;
      const reach = (content.offsetHeight - B.VIEW) / (track.offsetHeight - nub.offsetHeight);
      nub.onpointermove = (m) => { box.scrollTop = top0 + ((m.clientY - y0) / k) * reach; };
      nub.onpointerup = () => { nub.onpointermove = null; };
    };
    if (!r.cards.length) L.append(word("No card is like that", 390, 120, "dim big-word"));
    paintCells();
  }

  // the cells of the rows that show, from the pages that are there; a page that is not there yet is asked for
  function paintCells(name) {
    const g = grid, B = window.Browse;
    const p = B.plan(g.box.scrollTop, g.count);
    const first = p.from * B.COLS, last = Math.min(g.count, (p.to + 1) * B.COLS) - 1;
    for (const [i, cell] of g.cells) if (i < first || i > last) { cell.el.remove(); g.cells.delete(i); }
    for (let i = first; i <= last; i += 1) {
      const c = g.pages.get(Math.floor(i / B.PER))?.[i % B.PER];
      const cell = g.cells.get(i);
      if (!c || (cell?.c === c && c.name !== name)) continue;
      cell?.el.remove();
      const wrap = el("div", "dk-cell");
      const [x, y] = B.at(i);
      result(wrap, c, i, x, y, 118);
      g.content.append(wrap);
      g.cells.set(i, { c, el: wrap });
    }
    for (const page of p.pages) if (!g.pages.has(page) && !g.asked.has(page)) more(g, page);
    // the nub: as long as what shows is of all there is, at its place in it
    const room = g.track.offsetHeight, reach = g.content.offsetHeight - B.VIEW;
    const h = Math.max(60, Math.round(room * Math.min(1, B.VIEW / g.content.offsetHeight)));
    g.nub.style.height = px(h);
    g.nub.style.top = px(g.track.offsetTop + (reach > 0 ? Math.round(((room - h) * g.box.scrollTop) / reach) : 0));
    g.nub.hidden = g.track.hidden = reach <= 0;
  }

  function more(g, page) {
    g.asked.add(page);
    host.invoke("search_cards", { query: g.query, page, per: window.Browse.PER, ...g.within }).then((r) => {
      if (g !== grid) return;
      g.pages.set(page, r.cards);
      for (const c of r.cards) g.known.set(c.name, c);
      paintCells();
    }).catch(() => g.asked.delete(page));
  }

  // a card chosen in the results: into the deck, or into the command zone while a place there is open
  function pick(c, from, a) {
    const M = window.Motion;
    // the card flies on, as a copy, from where it was (`a`) to its pile, or to the count while the deck is a strip
    if (s.armed != null) {
      const p = c.set ? { set: c.set, number: c.number } : null;
      s.draft.commander[s.armed] = { name: c.name, count: 1, set: p?.set ?? null, art: p ? `[${p.number}]` : null };
      s.draft.commander = s.draft.commander.filter(Boolean);
      disarm();
      changed();
      check().then(() => { if (!s.armed) setQ(Q.rewrite(s.q, ["id"], s.view?.identity != null ? "id:" + (s.view.identity || "c").toLowerCase() : null)); });
      return;
    }
    bump(c.name, 1, "main");
    paintResults(c.name);
    if (a) {
      const to = nodes.deck.querySelector(`.card[data-k="main|${c.name.replace(/"/g, '\\"')}"]`);
      const b = to ? M.place(to) : s.browse && nodes.deck.querySelector(".dk-count-n") ? M.rect(nodes.deck.querySelector(".dk-count-n")) : null;
      if (b) M.flight(from, a, to ? b : { ...b, x: b.x - 10, y: b.y - 10, w: a.w * 0.35 }, { time: 200 });
    }
  }

  // ---- the deck under the crack ---------------------------------------------------------------------------------

  function buildHead(layer) {
    const name = el("input", "dk-name");
    name.setAttribute("aria-label", cubing() ? "Cube name" : "Deck name");
    name.value = s.draft.name;
    name.oninput = () => { s.draft.name = name.value; paintDeck(); if (building()) persist(); };
    layer.append(name);
    nodes.name = name;
    headAt();
  }

  // the name is over the deck at the crack, or at the left of the strip while the results are pulled down
  function headAt() {
    const cmd = commanderKind() || apart();
    nodes.name.className = "dk-name" + (cubing() ? "" : s.browse ? " strip" : cmd ? " small" : "");
    Object.assign(nodes.name.style, cubing() ? { left: "376px", top: "208px", width: "512px", height: "50px" } : s.browse ? { left: "376px", top: "822px", width: "300px" } : cmd ? { left: "1196px", top: "200px", width: "240px" } : { left: "376px", top: "414px", width: building() ? px(nameWidth()) : "300px" });
  }

  // the handle on the crack: the only way to pull the results down over the deck and back
  function buildHandle(layer) {
    const b = el("button", "dk-handle");
    b.onclick = () => setBrowse(!s.browse);
    layer.append(b);
    nodes.handle = b;
    handleAt();
  }

  function handleAt() {
    const b = nodes.handle;
    b.style.left = "868px";
    b.style.top = px(Math.round(crackAt(crackY(), 910) - 22));
    b.innerHTML = window.Skin.handle(s.browse);
    b.setAttribute("aria-label", s.browse ? "Back to the deck" : "See more cards");
  }

  // the results are pulled down over the deck, or pushed back up; the choice is kept in the settings
  function setBrowse(down) {
    s.browse = down;
    const set = window.Menus.state.settings;
    if (set) { set.browse = down; host.invoke("save_settings", { settings: set }).catch(() => {}); }
    // the deck waits as it is; what is only open over it is closed
    if (down) { s.stats.on = false; s.up.on = false; s.types = false; }
    grid = null;
    // everything is at its new place at once; the crack, the handle, the results and the piles only look as if they
    // came from the old height (the steel that stays is not touched)
    const M = window.Motion, dy = crackY(!down) - crackY(down);
    const was = M.on() && nodes.deck.firstChild ? M.copy(nodes.deck) : null;
    const top0 = parseFloat(nodes.handle.style.top);
    const both = nodes.layer.parentNode.firstChild;
    const moving = ["glow", "crack"].map((k) => slabPart(crackY(), k));
    both.children[1].replaceWith(moving[0]);
    both.children[3].replaceWith(moving[1]);
    warm();
    headAt();
    handleAt();
    nodes.results.replaceChildren();
    quiet = true;
    paintDeck();
    quiet = false;
    if (!turnResults(down)) search();
    for (const e of moving) M.go(e, [{ transform: `translateY(${dy}px)` }, { transform: "none" }], 220, { kind: "slab" });
    M.go(nodes.handle, [{ transform: `translateY(${top0 - parseFloat(nodes.handle.style.top)}px)` }, { transform: "none" }], 220, { kind: "slab" });
    M.go(nodes.results, [{ transform: `translateY(${dy}px)`, opacity: 0.4 }, { transform: "none", opacity: 1 }], 220, { kind: "slab" });
    if (down) {
      // the piles go down and fade, as a copy over the strip that takes their place
      if (was) fadeAway(was, -dy, 220);
    } else M.go(nodes.deck, [{ transform: `translateY(${dy}px)`, opacity: 0 }, { transform: "none", opacity: 1 }], 220, { kind: "slab" });
  }

  // the cards of the piles by section and name, as they lie now (motion.js): the layout, a card added or taken out moves
  // the others, which slide from where they were; and the count pulses when it changed
  let quiet = false, counted = null;
  const pileCards = (L) => new Map([...L.querySelectorAll(":scope > .card[data-k]")].map((e) => [e.dataset.k, { e, ...window.Motion.place(e) }]));
  function glide(L, before) {
    const M = window.Motion, now = pileCards(L);
    if (!M.on() || !before || quiet || !before.size || !now.size) return;
    const p = M.plan(before, now);
    if (!p) return;
    for (const [k, sh] of p.moved) M.slide(now.get(k).e, sh);
    for (const k of p.came) M.slide(now.get(k).e, { dx: 0, dy: 0, from: 0, to: 0, k: 0.9, fade: 0 }, 160);
    for (const k of p.gone) M.ghost(before.get(k).e, before.get(k), null, 160, true);
  }

  // the count of cards pulses when it changes
  function tally(L) {
    const n = L.querySelector(".dk-count-n");
    if (n && counted != null && n.textContent !== counted && !quiet) window.Motion.pulse(n, 1.2, 220);
    counted = n ? n.textContent : counted;
  }

  function paintDeck() {
    const L = nodes.deck;
    if (!L) return;
    if (cubing()) {
      if (nodes.name && document.activeElement !== nodes.name) nodes.name.value = s.draft.name;
      // its box is as wide as the name, which "Build it for me" and the crown change
      if (nodes.name && !drafting()) headAt();
      nodes.statsButton?.classList.toggle("on", s.stats.on);
      nodes.statsButton?.setAttribute("aria-pressed", s.stats.on ? "true" : "false");
      window.Cube.paint(L);
      return;
    }
    // "Undo the advice" is there until the deck is changed in any other way
    if (s.undo && window.Advice.lines(s.draft) !== s.undo.after) s.undo = null;
    const was = pileCards(L);
    L.replaceChildren();
    const d = s.draft;
    const v = s.view;
    const cmd = commanderKind(), tall = cmd || apart();
    if (nodes.name && document.activeElement !== nodes.name) nodes.name.value = d.name;
    nodes.statsButton?.classList.toggle("on", s.stats.on);
    nodes.statsButton?.setAttribute("aria-pressed", s.stats.on ? "true" : "false");
    if (s.lim && !s.browse) { limitedDeck(L, was); return; }
    if (s.browse) { deckStrip(L); tally(L); return; }
    // the format, or the Commander game: a click opens every kind of deck
    const kind = cmd ? VARIANTS.find(([k]) => k === d.kind)?.[1] ?? "" : d.format || "Any";
    const f = el("button", "dk-format", tall ? { left: "370px", top: "212px" } : { left: "684px", top: "420px" }, kind);
    f.setAttribute("aria-label", `Format: ${kind}. Change it`);
    f.setAttribute("aria-expanded", s.types ? "true" : "false");
    f.onclick = toggleTypes;
    L.append(f);
    if (!cmd) {
      const sh = el("div", "dk-shards" + (tall ? " down" : ""), tall ? { left: "1206px", top: "392px" } : { left: "836px", top: "428px" });
      for (const [k, n] of v?.shards ?? []) {
        const one = el("span", "dk-shard");
        const p = window.Table.pip(k, 28, "dk-shard-pip");
        one.append(p, el("span", "dk-shard-n", null, String(n)));
        one.setAttribute("aria-label", `${n} ${COLOR[k]} mana symbols`);
        sh.append(one);
      }
      L.append(sh);
    }
    const ways = el("div", "dk-ways", tall ? { left: "930px", top: "216px" } : { left: "990px", top: "424px" });
    ways.setAttribute("role", "radiogroup");
    // Upgrade is a way too, for a deck that has a format the site knows
    const upAsk = window.Upgrade.asks(d), upOn = upAsk && s.up.on;
    for (const [k, w] of [["mv", "Mana value"], ["type", "Type"], ...(upAsk ? [["up", "Upgrade"]] : [])]) {
      const on = k === "up" ? upOn : k === s.by && !upOn;
      const b = el("button", "dk-way" + (on ? " on" : ""), null, w);
      b.setAttribute("role", "radio");
      b.setAttribute("aria-checked", on ? "true" : "false");
      b.onclick = k === "up" ? openUpgrade : () => { s.by = k; s.stats.on = false; s.up.on = false; paintDeck(); };
      ways.append(b);
    }
    L.append(ways);
    // the ways end before the name, however many and long they are; for constructed decks three end before the count
    if (tall) ways.style.left = px(Math.min(930, 1170 - ways.offsetWidth));
    else if (upAsk) {
      // three words are tighter, and go right of the colours and left of the count
      ways.classList.add("three");
      const sh = L.querySelector(".dk-shards");
      const from = sh ? sh.offsetLeft + sh.offsetWidth + 6 : 900;
      ways.style.left = px(Math.max(from, Math.min(990, 1226 - ways.offsetWidth)));
    }
    // how many of how many
    const count = v?.count ?? 0, target = v?.target ?? (cmd ? 100 : 60);
    const box = el("div", "dk-count" + (tall ? " small" : ""), tall ? { left: "1198px", top: "262px" } : { left: "1236px", top: "404px" });
    box.setAttribute("aria-label", `${count} of ${target} cards`);
    box.append(el("span", "dk-count-n", null, String(count)), el("span", "dk-count-of", null, `/ ${target}`));
    L.append(box);
    if (v?.readOnly) L.append(word("in your Forge folder", tall ? 1200 : 1240, tall ? 238 : 552, "dk-from"));
    // what the embers on the cards and the count do not say already
    const fault = v?.problem && !/cards|identity|copies|not allowed|nonexisting|sideboard|illegal cards/.test(v.problem[1]) ? v.problem : null;
    if (fault) L.append(el("div", "dk-fault", tall ? { left: "1206px", top: "650px", width: "228px" } : { left: "1180px", top: "540px", width: "250px" }, fault[1]));
    // save, and try it
    const bx = tall ? 1184 : 1174, bw = tall ? 252 : 264, by = tall ? 668 : 662;
    if (dirty()) L.append(billet(v?.readOnly ? "Save a copy" : "Save", bx, by, bw, v?.readOnly ? 36 : 60, save));
    else L.append(el("div", "dk-saved", { left: px(bx - 6), top: px(by + 30), width: px(bw + 6) }, "Saved"));
    L.append(button("Save as…", bx - 6, 768, "underlined dk-saveas", saveAs, { width: px(bw + 6), textAlign: "center" }));
    // only with a key that works; where the deck was saved to then goes under "Try it"
    const advice = window.Menus.state.claude && !s.lim && window.Advice.offers(d);
    if (advice && s.undo) {
      const both = el("div", "dk-advised");
      both.append(button("Undo advice", 0, 0, "underlined dk-advice", undoAdvice), button("Talk on", 0, 0, "underlined dk-advice", openAdvice));
      L.append(both);
    } else if (advice) L.append(button("Give advice on this deck", 1170, 803, "underlined dk-advice", openAdvice));
    if (s.wrote) {
      const w = el("div", "dk-wrote" + (advice ? " low" : ""), { left: px(bx - 6), top: px(advice ? 880 : 804), width: px(bw + 6) }, `Saved to ${s.wrote}`);
      if (advice) w.title = s.wrote;
      L.append(w);
    }
    L.append(button("Try it", bx - 6, 836, "underlined dk-try", tryIt, { width: px(bw + 6), textAlign: "center" }));
    if (cmd) commandZone(L);
    if (upOn) upgradeView(L); else if (apart()) spread(L); else piles(L);
    if (!upOn) spreadSwap(L, cmd, ways);
    if (s.stats.on) statsPlate(L);
    if (s.types) typeList(L, tall);
    glide(L, was);
    tally(L);
  }

  // the deck while the results are pulled down: how many cards, how many in each group of the piles, and Save if it is not
  function deckStrip(L) {
    const v = s.view;
    const cmd = building() && s.lim.commander;
    const count = cmd ? v?.count ?? 0 : building() ? mainCount() : v?.count ?? 0, target = cmd ? 60 : building() ? 40 : v?.target ?? (commanderKind() ? 100 : 60);
    const row = el("div", "dk-strip", { left: "702px", top: "816px", width: "724px" });
    const box = el("div", "dk-count");
    box.setAttribute("aria-label", `${count} of ${target} cards`);
    box.append(el("span", "dk-count-n", null, String(count)), el("span", "dk-count-of", null, `/ ${target}`));
    const curve = el("div", "dk-curve");
    for (const g of v ? groupsOf(v) : []) {
      const one = el("span", "dk-chip");
      one.append(dentMark(g), el("span", "dk-dent-n", null, String(g.total)));
      curve.append(one);
    }
    row.append(box, curve);
    if (building()) {
      const b = el("button", "mbutton underlined dk-strip-save", null, s.lim.sideboard ? "Next game" : "Ready");
      b.disabled = cmd ? !v?.lead || !!v.lead.problem : mainCount() < 40;
      b.onclick = ready;
      row.append(b);
    } else if (dirty()) {
      const b = el("button", "mbutton underlined dk-strip-save", null, v?.readOnly ? "Save a copy" : "Save");
      b.onclick = save;
      row.append(b);
    }
    L.append(row);
  }

  // ---- the stats: a steel plate pulled up over the piles -------------------------------------------------------------

  // a copy of something that was drawn, over the screen, goes `dy` down while it fades, and is gone
  function fadeAway(node, dy, time = 180) {
    const M = window.Motion;
    const wrap = el("div", "layer menus decks flying");
    const part = el("div", "dk-part");
    part.append(node);
    wrap.append(part);
    M.layer().append(wrap);
    M.go(wrap, [{ transform: "none", opacity: 1 }, { transform: `translateY(${dy}px)`, opacity: 0 }], time, { kind: "away", done: () => wrap.remove() }) ?? wrap.remove();
  }

  // a new hand each time it is pulled up
  function toggleStats() {
    // closed, the plate goes down again as a copy while the piles are there at once
    const was = s.stats.on && window.Motion.on() ? nodes.deck.querySelector(":scope > .dk-stats") : null;
    if (was) fadeAway(window.Motion.copy(was), 40);
    s.stats.on = !s.stats.on;
    s.stats.rise = s.stats.on;
    if (s.stats.on) s.up.on = false;
    if (s.stats.on) { s.stats.seed = Math.floor(Math.random() * 1e9); s.stats.drawn = 0; s.stats.deal = "all"; }
    // the stats are over the piles: the results go up first
    if (s.browse) setBrowse(false);
    else paintDeck();
  }

  // the plate's rim: a rough line along its top and down its two sides, a point every so often
  const rim = (x0, y0, x1, y1, i0) => {
    const pts = [];
    const n = Math.max(1, Math.round(Math.hypot(x1 - x0, y1 - y0) / 80));
    for (let i = 0; i <= n; i += 1) {
      const j = i === 0 || i === n ? 0 : JAG[(i + i0) % JAG.length] * 0.5;
      pts.push([x0 + ((x1 - x0) * i) / n + (x0 === x1 ? j : 0), y0 + ((y1 - y0) * i) / n + (y0 === y1 ? j : 0)]);
    }
    return pts;
  };

  function statsPlate(L) {
    const cmd = wide();
    const x0 = 368, x1 = cmd ? 1188 : 1172, y0 = cmd ? 266 : 480;
    const top = rim(x0, y0, x1, y0, 3);
    const right = rim(x1, y0, x1, 930, 5).slice(1);
    const left = rim(x0, y0, x0, 930, 9);
    const hot = top.slice(0, 2);
    const body = el("div", "dk-stats");
    const rose = s.stats.rise;
    s.stats.rise = false;
    const steel = el("div", "dk-stats-steel", { clipPath: `inset(${y0 - 14}px ${1440 - x1 - 12}px 0 ${x0 - 12}px)` });
    steel.append(window.Steel(window.Skin.slab({
      crack: [...top, ...right], forks: [left], cut: 14, warm: hot, glows: [{ pts: hot, w: 16, o: 0.4 }],
      plates: [{ pts: [[x0 + 3, y0 + 3], [x1 - 3, y0 + 3], [x1 - 3, 920], [x0 + 3, 920]], shade: 0.3 }],
    })));
    body.append(el("div", "dk-stats-shadow"));
    body.lastChild.append(steel);
    L.append(body);
    const v = s.view;
    const t = window.Stats.tally(v?.main ?? [], cmd ? v?.commander ?? [] : []);
    const g = cmd
      ? { x: 394, right: 1178, head: 286, base: 528, high: 170, step: 42, axis: 958, row: 58, wide: 106, card: 104, hand: 628 }
      : { x: 394, right: 1166, head: 498, base: 654, high: 100, step: 40, axis: 948, row: 46, wide: 104, card: 96, hand: 700 };
    statsCurve(body, t, g);
    statsColors(body, t, g);
    // a cube has no opening hand
    if (!cubing()) statsHand(body, g, cmd);
    if (rose) {
      // the plate rises and its bars grow from their base
      const M = window.Motion;
      M.go(body, [{ transform: "translateY(40px)", opacity: 0.4 }, { transform: "none", opacity: 1 }], 180, { kind: "rise" });
      for (const bar of body.querySelectorAll(".dk-st-bar")) {
        const side = bar.classList.contains("color");
        bar.style.transformOrigin = !side ? "50% 100%" : parseFloat(bar.style.left) < g.axis ? "100% 50%" : "0 50%";
        M.go(bar, [{ transform: side ? "scaleX(0)" : "scaleY(0)" }, { transform: "none" }], 240, { kind: "grow", delay: 60 });
      }
    }
  }

  // a word of the plate; the plate's pieces do not take clicks except the hand's
  function say(layer, text, x, y, w, align, cls) {
    layer.append(el("div", "dk-st " + cls, { left: px(x), top: px(y), width: px(w), textAlign: align }, text));
  }

  // a disc of the plate with a Mana font glyph, or a colour's pip
  function disc(layer, x, y, d, k, glyph) {
    const e = glyph ? el("span", "dk-st dk-st-disc", { left: px(x), top: px(y), width: px(d), height: px(d), lineHeight: px(d), fontSize: px(Math.round(d * 0.62)) }, glyph)
      : window.Table.pip(k, d, "dk-st dk-st-pip");
    if (!glyph) Object.assign(e.style, { position: "absolute", left: px(x), top: px(y) });
    layer.append(e);
  }

  // the curve: a steel bar for each mana value, with how many; the average above the colours
  function statsCurve(layer, t, g) {
    const top = Math.max(1, ...t.at);
    t.at.forEach((n, v) => {
      const x = g.x + v * g.step, w = g.step - 8, h = n ? Math.max(6, Math.round((g.high * n) / top)) : 3;
      const bar = el("div", "dk-st dk-st-bar" + (n ? "" : " none"), { left: px(x), top: px(g.base - h), width: px(w), height: px(h) });
      bar.setAttribute("role", "img");
      bar.setAttribute("aria-label", `${n} with mana value ${v}${v === 7 ? " or more" : ""}`);
      layer.append(bar);
      if (n) say(layer, String(n), x - 10, g.base - h - 31, w + 20, "center", "dk-st-n");
      disc(layer, x + w / 2 - 12, g.base + 10, 24, "C", DIGIT[v]);
      if (v === 7) say(layer, "+", x + w / 2 + 16, g.base + 10, 20, "left", "dk-st-word big");
    });
    say(layer, `average ${t.average}`, g.x + 3 * g.step, g.head, 5 * g.step - 8, "right", "dk-st-word");
  }

  // the colours: symbols in the costs to the left of each colour, its sources to the right, both as shares
  function statsColors(layer, t, g) {
    const { rows } = t;
    const biggest = Math.max(0.01, ...rows.map((r) => Math.max(window.Stats.share(r.need, t.needs), window.Stats.share(r.have, t.haves)) / 100));
    const ax = g.axis;
    const gap = Math.min(g.row, Math.floor((g.base + 34 - g.head - 30) / Math.max(1, rows.length))), bh = Math.min(26, gap - 10);
    if (rows.length) {
      say(layer, "in costs", ax - 222, g.head, 200, "right", "dk-st-word");
      if (!cubing()) say(layer, "mana sources", ax + 24, g.head, 200, "left", "dk-st-word");
    }
    rows.forEach(({ k, need, have }, i) => {
      const y = g.head + 34 + i * gap, d = bh + 4;
      disc(layer, ax - d / 2, y - 2, d, k);
      // what a cube's cards make is not what its drafters will play with: the costs only
      [[need, t.needs, -1, "symbols in costs"], [have, t.haves, 1, "sources"]].slice(0, cubing() ? 1 : 2).forEach(([n, of, dir, what]) => {
        if (!n) return;
        const w = Math.max(4, Math.round((g.wide * (n / of)) / biggest)), x = dir < 0 ? ax - 24 - w : ax + 24;
        const bar = el("div", "dk-st dk-st-bar color", { left: px(x), top: px(y), width: px(w), height: px(bh) });
        bar.style.setProperty("--pip", `var(--pip-${k})`);
        bar.setAttribute("role", "img");
        bar.setAttribute("aria-label", `${n} ${COLOR[k]} ${what}`);
        layer.append(bar);
        const pct = window.Stats.share(n, of) + "%";
        if (dir < 0) {
          say(layer, String(n), x - 44, y + bh / 2 - 13, 36, "right", "dk-st-n");
          say(layer, pct, x - 96, y + bh / 2 - 8, 50, "right", "dk-st-pct");
        } else {
          say(layer, String(n), x + w + 8, y + bh / 2 - 13, 36, "left", "dk-st-n");
          say(layer, pct, x + w + 8 + (n > 9 ? 32 : 19), y + bh / 2 - 8, 50, "left", "dk-st-pct");
        }
      });
    });
  }

  // a sample hand, its cards overlapping more as they grow; new hand shuffles again, draw takes the next card
  function statsHand(layer, g, cmd) {
    const v = s.view;
    const { cards, left } = window.Stats.hand(v?.main ?? [], s.stats.seed, s.stats.drawn);
    if (!cards.length) return;
    s.stats.drawn = Math.max(0, cards.length - 7);
    const size = g.card;
    const apart = Math.min(size + 12, cards.length > 1 ? (g.right - g.x - size) / (cards.length - 1) : 0);
    const deal = s.stats.deal;
    s.stats.deal = null;
    cards.forEach((c, i) => {
      const e = card(layer, c, size, g.x + i * apart, g.hand + [2, 0, 3, 1, 0, 2, 1][i % 7], [-1, 0.5, -0.4, 0.8, -0.6, 0.4, -0.8][i % 7], { look2: () => lookAt(c.name), title: c.name });
      // dealt one after the other: a whole new hand, or the one card that was drawn
      if (deal === "all" || (deal === "one" && i === cards.length - 1)) {
        const t = e.style.transform;
        window.Motion.go(e, [{ transform: `translateY(-16px) ${t}`, opacity: 0 }, { transform: t, opacity: 1 }], 160, { kind: "deal", delay: deal === "all" ? i * 25 : 0 });
      }
    });
    const y = g.hand + Math.round(size * 1.4) + 14;
    const row = el("div", "dk-stats-hand", { left: px(g.x - 4), top: px(y) });
    const again = el("button", "dk-st-button", null, "New hand");
    again.onclick = () => { s.stats.seed += 1; s.stats.drawn = 0; s.stats.deal = "all"; paintDeck(); };
    const draw = el("button", "dk-st-button", null, "Draw");
    draw.disabled = left <= 0;
    draw.onclick = () => { s.stats.drawn += 1; s.stats.deal = "one"; paintDeck(); };
    row.append(again, draw);
    layer.append(row);
  }

  // every kind of deck: the constructed formats, and the Commander games
  function toggleTypes() {
    s.types = !s.types;
    paintDeck();
  }

  function typeList(L, cmd) {
    const list = el("div", "more-list dk-types", cmd ? { left: "376px", top: "258px" } : { left: "684px", top: "466px" });
    const d = s.draft;
    const [left, right] = [el("div", "dk-types-col"), el("div", "dk-types-col")];
    const one = (col, text, on, go) => {
      const b = el("button", "format" + (on ? " on" : ""), null, text);
      b.onclick = go;
      col.append(b);
    };
    for (const f of FORMATS) one(left, f, !cmd && d.format === f, () => setType("duel", f));
    for (const [k, w] of VARIANTS) one(right, w, d.kind === k, () => setType(k, ""));
    list.append(left, right);
    L.append(list);
  }

  // the deck becomes another kind: a Commander deck keeps its cards, its commanders go into the deck if it is not one
  function setType(kind, format) {
    const d = s.draft;
    const was = commanderKind();
    s.types = false;
    s.armed = null;
    if (kind === "duel") {
      d.kind = "duel";
      d.format = format;
      if (was) { d.main = [...d.commander, ...d.main]; d.commander = []; }
      let q = Q.rewrite(s.q, ["f"], format === "Any" ? null : "f:" + FKEY[format]);
      q = Q.rewrite(q, ["id"], null);
      setQ(q);
    } else {
      d.kind = kind;
      d.format = "";
      if (kind !== "oathbreaker" && d.commander.length > 2) d.commander = d.commander.slice(0, 2);
      setQ(Q.rewrite(s.q, ["f"], FKEY[kind] ? "f:" + FKEY[kind] : null));
    }
    changed();
    if (was !== commanderKind()) host.draw();
  }

  // the commander (or oathbreaker and signature spell) in the command zone; an empty place is a hollow
  function commandZone(L) {
    const v = s.view;
    const slots = v?.slots?.length ? v.slots : isOath() ? ["oathbreaker", "signature spell"] : ["commander"];
    const at = isOath() ? [[1204, 330, 96, -3], [1300, 362, 78, 8]] : [[1212, 330, 100, -2], [1300, 362, 78, 8]];
    slots.forEach((what, i) => {
      const [x, y, size, turn] = at[i];
      const c = v?.commander?.[i];
      const line = s.draft.commander[i];
      if (line && c) {
        card(L, c, size, x, y, turn, {
          title: `${c.name}${c.bad ? "\n" + c.bad : ""}`,
          onclick: (ev) => lookOr(`zone ${i}`, c.name, () => { s.draft.commander.splice(i, 1); changed(); }, ev),
          look2: () => lookAt(c.name),
          look: s.armed === i ? "target" : undefined,
        });
        if (c.bad) ember(L, x + 4, y + 4, size - 8, Math.round(size * 1.4) - 8);
      } else {
        const hollow = el("button", "hollow dk-slot" + (s.armed === i ? " on" : ""), { left: px(x), top: px(y), width: px(size), height: px(Math.round(size * 1.4)), transform: `rotate(${window.Table.turned(turn)}deg)` }, "+");
        hollow.setAttribute("aria-label", `Choose the ${what}`);
        hollow.onclick = () => (s.armed === i ? disarm() : arm(i, what));
        L.append(hollow);
        L.append(el("div", "dk-slot-word", { left: px(x - 10), top: px(y + Math.round(size * 1.4) + 4), width: px(size + 20) }, what));
      }
    });
    const ident = v?.identity ?? "";
    [...ident].forEach((k, i) => {
      const p = window.Table.pip(k, 26, "mpip");
      Object.assign(p.style, { position: "absolute", left: px(1216 + i * 34), top: "486px" });
      L.append(p);
    });
    if (v?.bracket) {
      const sec = el("section", "dk-bracket", { left: "1206px", top: "520px", width: "228px" });
      sec.setAttribute("aria-label", `Bracket ${v.bracket.n}`);
      sec.append(el("div", "dk-tag static", null, "bracket"), el("div", "dk-bracket-n", null, String(v.bracket.n)));
      for (const why of v.bracket.why.slice(0, 4)) sec.append(el("div", "dk-why", null, why));
      L.append(sec);
    }
  }

  // a place in the command zone is open: the next card clicked goes there, and the search looks for such cards
  function arm(i, what) {
    s.armed = i;
    s.qBeforeArm = s.q;
    const want = what === "signature spell" ? "(t:instant or t:sorcery)" : what === "oathbreaker" ? "is:oathbreaker" : what === "background" ? "t:background" : "is:commander";
    let q = Q.rewrite(s.q, ["id"], null);
    if (what === "signature spell" && s.view?.identity != null) q = Q.rewrite(q, ["id"], "id:" + (s.view.identity || "c").toLowerCase());
    setQ((q.trim() + " " + want).trim());
    paintDeck();
  }

  function disarm() {
    s.armed = null;
    if (s.qBeforeArm != null) { const q = s.qBeforeArm; s.qBeforeArm = null; setQ(q); }
    paintDeck();
  }

  // the deck's cards by mana value or by type, lands last
  function groupsOf(v) {
    const keyOf = (c) => (s.by === "type" ? c.kind : c.kind === "land" ? "land" : Math.min(c.mv ?? 0, 6));
    const order = s.by === "type" ? [...KINDS.map((k) => k[0]), "other"] : [0, 1, 2, 3, 4, 5, 6, "land"];
    const lines = v.main.map((c, i) => ({ c, i, which: "main" }));
    const groups = [];
    for (const k of order) {
      const es = lines.filter((e) => keyOf(e.c) === k).sort((a, b) => (a.c.mv ?? 0) - (b.c.mv ?? 0) || a.c.name.localeCompare(b.c.name));
      if (es.length) groups.push({ k, es, total: es.reduce((n, e) => n + e.c.count, 0) });
    }
    return groups;
  }

  // the mana value or the type of a group, as a disc or a glyph
  function dentMark(g) {
    const glyph = s.by === "type" || g.k === "land";
    return el("span", "dk-dent-glyph" + (glyph ? " typed" : ""), null, glyph ? GLYPH[s.by === "type" ? g.k : "land"] ?? "" : DIGIT[g.k]);
  }

  // the printing that a card of the deck's view has on its line
  const own = (c) => ({ set: c.own ?? null, art: c.art ?? null });

  // piles of them, the sideboard last; a hollow over each pile as deep as the pile is big
  function piles(L) {
    const v = s.view;
    if (!v) return;
    const cmd = commanderKind();
    const groups = groupsOf(v);
    const side = v.side.map((c, i) => ({ c, i, which: "side" })).sort((a, b) => (a.c.mv ?? 0) - (b.c.mv ?? 0) || a.c.name.localeCompare(b.c.name));
    if (!s.lim && (side.length || !cmd)) groups.push({ k: "side", es: side, total: side.reduce((n, e) => n + e.c.count, 0) });
    const top = cmd ? 330 : 548, foot = cmd ? 322 : 540, bottom = 892, x0 = 384, x1 = building() && s.lim.people ? 1170 : cmd ? 1190 : 1180;
    // the biggest cards that let every pile fit, long piles going on in a next column
    let size = cmd ? 100 : 118, cols = [];
    for (; size >= 60; size -= 4) {
      const strip = Math.round(size * (cmd ? 0.2 : 0.2034)), cardH = Math.round(size * 1.4);
      const perCol = Math.max(1, Math.floor((bottom - top - cardH) / strip) + 1);
      cols = [];
      for (const g of groups) {
        if (!g.es.length) { cols.push({ g, es: [], first: true }); continue; }
        for (let a = 0; a < g.es.length; a += perCol) cols.push({ g, es: g.es.slice(a, a + perCol), first: a === 0 });
      }
      if (cols.length * (size + (cmd ? 16 : s.lim ? 26 : 50)) <= x1 - x0 || size <= 60) break;
    }
    const strip = Math.round(size * 0.2), cardH = Math.round(size * 1.4);
    const step = Math.min(cmd ? 116 : 168, Math.floor((x1 - x0) / Math.max(1, cols.length)));
    const most = Math.max(1, ...groups.filter((g) => g.k !== "side").map((g) => g.total));
    cols.forEach((col, ci) => {
      const x = x0 + ci * step + (col.g.k === "side" && !cmd ? 12 : 0);
      if (col.first) {
        const g = col.g;
        const sideDent = g.k === "side";
        const h = sideDent ? 40 : Math.max(32, ((cmd ? 52 : 66) * g.total) / most);
        const dent = el("div", "dk-dent", { left: px(x - (sideDent ? 8 : 0)), top: px(foot - h), width: px(sideDent ? Math.max(size, 150) : size), height: px(h) });
        const row = el("div", "dk-dent-row");
        if (!sideDent) row.append(dentMark(g));
        row.append(el("span", "dk-dent-n", null, String(g.total)));
        if (sideDent) row.append(el("span", "dk-dent-word", null, "sideboard"));
        else if (!cmd && g.k === 6 && s.by === "mv") row.append(el("span", "dk-dent-word", null, size >= 100 ? "and up" : "+"));
        else if (cmd && g.k === 6 && s.by === "mv") row.append(el("span", "dk-dent-word", null, "+"));
        dent.append(row);
        L.append(dent);
      }
      col.es.forEach((e, j) => {
        const c = e.c;
        const y = top + j * strip;
        const last = j === col.es.length - 1;
        const bad = c.bad;
        // in a Commander deck what the commander's colors do not hold glows
        const outside = building() && s.lim.commander && s.view?.lead?.lead.length && s.view.lead.outside.includes(c.name);
        const ce = card(L, c, size, x, y, 0, {
          look: outside ? "target" : c.playable === false ? "dim" : undefined,
          title: `${c.name}${c.count > 1 ? " ×" + c.count : ""}${bad ? "\n" + bad : ""}${c.playable === false ? "\ncan't be played yet" : ""}`,
          onclick: drafting() ? (ev) => lookAt(c.name, ev.currentTarget) : (ev) => lookOr(`${e.which} ${c.name} ${e.i}`, c.name, () => bump(c.name, -1, e.which, own(c)), ev, { line: { which: e.which, ...own(c) } }),
          look2: () => lookAt(c.name, null, null, null, { which: e.which, ...own(c) }),
        });
        ce.dataset.k = `${e.which}|${c.name}|${c.own ?? ""}|${c.art ?? ""}`;
        if (bad) ember(L, x + 4, y + 2, size - 8, last ? cardH - 4 : strip - 2);
        if (c.count > 1 || bad) badge(L, c.count, x - (cmd ? 15 : 22), y - (cmd ? 2 : 1), cmd ? 23 : 26, !!bad);
        // a card of the picks that may lead has a crown beside it
        if (drafting() && s.lim.ev.commander?.leads.includes(c.name)) crown(L, c.name, x + size + 3, y - 8);
        if (step >= size + 40 && !s.lim) {
          const code = el("button", "dk-code", { left: px(x + size + 2), top: px(y + 2) }, c.set ?? "");
          code.setAttribute("aria-label", `${c.name}: printing ${c.set}. Choose another`);
          code.onclick = (ev) => lookAt(c.name, ev.currentTarget, null, null, { which: e.which, ...own(c) });
          if (c.set) L.append(code);
        }
      });
    });
  }

  // piles, or every card by itself: one mark that shows the other way
  function spreadSwap(L, cmd, ways) {
    const on = apart();
    const at = cmd ? { left: px(ways.offsetLeft - 62), top: "218px" } : { left: "1242px", top: on ? "334px" : "506px" };
    const b = el("button", "dk-swap", at);
    b.setAttribute("aria-label", on ? "Show the deck in piles" : "Show every card by itself");
    b.title = on ? "Piles" : "Every card";
    b.innerHTML = window.Skin.deckView(on);
    b.onclick = () => {
      s.apart = !on;
      s.apartAt = 0;
      s.stats.on = false;
      s.page = 0;
      const set = window.Menus.state.settings;
      if (set) { set.apart = s.apart; host.invoke("save_settings", { settings: set }).catch(() => {}); }
      host.draw();
      search();
    };
    L.append(b);
  }

  // every card by itself in rows that scroll, group after group; basic lands of one printing are one card with a count
  function spread(L) {
    const v = s.view;
    if (!v) return;
    const cmd = commanderKind();
    const groups = groupsOf(v);
    const side = v.side.map((c, i) => ({ c, i, which: "side" })).sort((a, b) => (a.c.mv ?? 0) - (b.c.mv ?? 0) || a.c.name.localeCompare(b.c.name));
    if (side.length) groups.push({ k: "side", es: side, total: side.reduce((n, e) => n + e.c.count, 0) });
    const COLS = 7, W = 104, DX = 114, DY = 178, X = 32, TOP = 30, VIEW = 640;
    const box = el("div", "dk-grid dk-spread", { top: "264px", width: "846px", height: px(VIEW) });
    const content = el("div", "dk-grid-content dk-part", { width: "846px" });
    box.append(content);
    let n = 0;
    for (const g of groups) {
      if (g.k === "side") n = Math.ceil(n / COLS) * COLS;
      let first = true;
      for (const e of g.es) {
        const c = e.c, one = !!c.basic || BASICS.includes(c.name);
        for (let k = 0; k < (one ? 1 : c.count); k += 1, n += 1) {
          const line = { which: e.which, ...own(c), nth: one ? null : k };
          const x = X + (n % COLS) * DX, y = TOP + Math.floor(n / COLS) * DY;
          if (first) {
            const row = el("div", "dk-dent-row dk-spread-mark", { left: px(x), top: px(y - 30), bottom: "auto", right: "auto" });
            if (g.k !== "side") row.append(dentMark(g));
            row.append(el("span", "dk-dent-n", null, String(g.total)));
            if (g.k === "side") row.append(el("span", "dk-dent-word", null, "sideboard"));
            content.append(row);
            first = false;
          }
          card(content, c, W, x, y, 0, {
            look: c.playable === false ? "dim" : undefined, title: `${c.name}${c.bad ? "\n" + c.bad : ""}`,
            onclick: (ev) => lookOr(`${e.which} ${c.name} ${e.i} ${k}`, c.name, () => bump(c.name, -1, e.which, own(c)), ev, { line }),
            look2: () => lookAt(c.name, null, null, null, line),
          });
          if (c.bad) ember(content, x + 4, y + 4, W - 8, 138);
          if (one && c.count > 1) badge(content, c.count, x - 10, y - 8, 28);
        }
      }
    }
    const high = TOP + Math.ceil(n / COLS) * DY + 10;
    content.style.height = px(high);
    L.append(box);
    if (high > VIEW) {
      const track = el("div", "dk-track", { left: "1184px", top: "290px", height: "580px" }), nub = el("button", "dk-nub", { left: "1180px" });
      nub.setAttribute("aria-label", "Scroll the deck");
      L.append(track, nub);
      const h = Math.max(60, Math.round((580 * VIEW) / high));
      const place = () => { s.apartAt = box.scrollTop; nub.style.height = px(h); nub.style.top = px(290 + ((580 - h) * box.scrollTop) / (high - VIEW)); };
      box.onscroll = place;
      box.scrollTop = s.apartAt ?? 0;
      place();
    }
  }


  // ---- the better cards: from strictly-better.com, in place of the piles ------------------------------------------------

  // Upgrade is clicked: the site is asked, unless what it said for this very deck is still here (the deck is the same,
  // and what the answer was is not a failure); then it is shown again as it was
  function openUpgrade() {
    const u = s.up;
    s.stats.on = false;
    s.types = false;
    u.on = true;
    const kept = ["ready", "none"].includes(u.state) && u.key === strip(s.draft);
    if (!kept) { u.state = "asking"; u.key = strip(s.draft); }
    if (s.browse) setBrowse(false); else paintDeck();
    if (!kept) askUpgrades();
  }

  function askUpgrades() {
    const u = s.up, n = ++u.n;
    Object.assign(u, { state: "asking", key: strip(s.draft), shape: s.draft.kind + "|" + s.draft.format, answer: null, rows: {}, base: null, pick: null, off: 0 });
    paintDeck();
    host.invoke("deck_upgrades", { draft: s.draft }).then((answer) => {
      if (n !== u.n) return;
      u.answer = answer;
      u.state = window.Upgrade.bases(answer, s.draft).length ? "ready" : "none";
      paintDeck();
    }).catch(() => {
      if (n !== u.n) return;
      u.state = "failed";
      paintDeck();
    });
  }

  // what each better card of a card changes: asked when the card is first chosen; a card without rows shows none
  function askRows(base) {
    const u = s.up, n = u.n;
    u.rows[base.name] = "asking";
    host.invoke("deck_upgrade_rows", { draft: s.draft, id: base.id })
      .then((r) => { if (n === u.n) { u.rows[base.name] = r; paintDeck(); } })
      .catch(() => { if (n === u.n) { u.rows[base.name] = {}; paintDeck(); } });
  }

  function upgradeView(L) {
    const u = s.up, d = s.draft, U = window.Upgrade;
    const cmd = commanderKind() || apart(), dy = cmd ? -126 : 0, y0 = 486 + dy;
    const mid = (text, bad) => L.append(word(text, 384, 600 + dy, "dk-up-mid" + (bad ? " bad" : ""), { width: "788px", textAlign: "center" }));
    // the deck became another game or format since: the answer is not about it
    if (u.state !== "asking" && u.state !== "failed" && u.shape !== d.kind + "|" + d.format) {
      u.state = "asking";
      u.shape = d.kind + "|" + d.format;
      setTimeout(askUpgrades, 0);
    }
    if (u.state === "asking") { mid("Asking strictly-better.com"); return; }
    if (u.state === "failed") {
      mid("strictly-better.com did not answer", true);
      L.append(button("Try again", 718, 640 + dy, "underlined dk-up-link", askUpgrades));
      return;
    }
    const bases = U.bases(u.answer, d);
    if (!bases.length) { mid("No better cards for this deck"); return; }
    const cur = bases.find((b) => b.name === u.base) ?? bases[0];
    // strictly better first, as they are shown
    const groups = U.groups(cur.ups);
    const ordered = groups.flatMap((g) => g.ups);
    const pick = ordered.find((x) => x.name === u.pick) ?? ordered[0];
    const info = (name) => u.answer.cards?.[name] ?? { name };
    // the deck's cards that have better ones, a strip each, the chosen one lit
    const shown = U.listed(bases, u.off);
    const step = Math.max(12, Math.min(30, Math.floor((892 - y0 - 165) / Math.max(1, shown.length - 1))));
    const wheel = bases.length > U.LISTED ? (ev) => {
      ev.preventDefault();
      u.off = Math.max(0, Math.min(bases.length - U.LISTED, (u.off ?? 0) + Math.sign(ev.deltaY) * 3));
      paintDeck();
    } : null;
    shown.forEach((b, j) => {
      const y = y0 + j * step;
      const ce = card(L, info(b.name), 118, 384, y, 0, {
        look: b === cur ? "usable" : undefined,
        title: b.name,
        onclick: () => { u.base = b.name; u.pick = null; paintDeck(); },
        look2: () => lookAt(b.name),
      });
      if (wheel) ce.onwheel = wheel;
      badge(L, b.ups.length, 384 + 124, y + 1);
    });
    L.append(word("strictly-better.com", 384, y0 + (shown.length - 1) * step + 175, "dk-up-site"));
    // the card, an arrow, and its better cards
    card(L, info(cur.name), 100, 548, 500 + dy, 0, { onclick: () => lookAt(cur.name), look2: () => lookAt(cur.name) });
    L.insertAdjacentHTML("beforeend", window.Skin.next(`left:${px(654)};top:${px(556 + dy)}`));
    const right = cmd ? 1190 : 1420, count = ordered.length, gap = 16 * (groups.length - 1);
    const stride = Math.min(104, Math.floor((right - 700 - gap - 96) / Math.max(1, count - 1)));
    let x = 700;
    for (const g of groups) {
      L.append(word(g.word, x, 474 + dy, "dk-up-word"));
      for (const up of g.ups) {
        card(L, info(up.name), 96, x, 500 + dy, 0, {
          look: up === pick ? "usable" : undefined,
          title: `${up.name}, ${g.word} than ${cur.name}`,
          onclick: () => { u.pick = up.name; paintDeck(); },
          look2: () => lookAt(up.name),
        });
        x += stride;
      }
      x += 16 + (96 - stride);
    }
    // what changes, from the card's page on the site
    if (u.rows[cur.name] === undefined) askRows(cur);
    const mine = u.rows[cur.name]?.[pick.name];
    U.rows(mine?.rows).forEach((r, i) => {
      const y = 656 + dy + i * 28;
      L.append(word(r.field, 548, y + 3, "dk-up-field", { width: "140px", textAlign: "right" }));
      L.append(word(r.text, 704, y, "dk-up-text " + (r.up ? "up" : "down"), { width: "460px" }));
    });
    // put it in the deck (or the sideboard) in place of the old one
    const swap = (k) => {
      const moved = U.swap(d, cur.name, cur.zone, pick.name, k, info(pick.name), mostOf(info(pick.name)));
      if (!moved) return;
      u.pick = null;
      u.key = strip(d);
      changed();
    };
    L.append(button(cur.n > 1 ? `Swap all ${cur.n}` : "Swap", 548, 836 + dy, "underlined dk-up-link", () => swap(cur.n)));
    if (cur.n > 1) L.append(button("Swap one", 690, 836 + dy, "underlined dk-up-link", () => swap(1)));
  }

  // ---- Claude's advice: a window over the builder ----------------------------------------------------------------

  function openAdvice() {
    s.advice = true;
    s.types = false;
    adviser.open();
    paintDeck();
    paintAdvice();
  }

  function closeAdvice() {
    s.advice = false;
    // a close look that is still on its way does not open over the builder
    looking += 1;
    paintAdvice();
  }

  const standing = (a) => window.Advice.standing(s.draft, a.answer.changes, a.answer.cards, a.made);
  const picked = (a) => standing(a).filter((i) => !a.off.has(i));
  const advised = (a, which) => window.Advice.apply(s.draft, a.answer.changes, a.answer.cards, which);

  function takeAdvice() {
    const a = adviser.now, which = picked(a);
    if (!which.length) return;
    const before = JSON.stringify({ main: s.draft.main, side: s.draft.side, commander: s.draft.commander });
    Object.assign(s.draft, advised(a, which));
    which.forEach((i) => a.made.add(i));
    s.undo = { before, after: window.Advice.lines(s.draft), made: a.made, which };
    closeAdvice();
    changed();
  }

  function undoAdvice() {
    Object.assign(s.draft, JSON.parse(s.undo.before));
    // and they can be made again
    s.undo.which.forEach((i) => s.undo.made.delete(i));
    s.undo = null;
    changed();
  }

  // what stands in the box goes to Claude
  function tellClaude() {
    if (adviser.say(s.draft)) paintAdvice();
  }

  // the box to write to Claude in: Enter sends, Shift+Enter begins a new line
  function adviceBox(a, cls, words) {
    const box = el("textarea", "ad-write " + cls);
    box.value = a.text;
    box.maxLength = 4000;
    box.placeholder = words;
    box.setAttribute("aria-label", words || "What do you want from this deck?");
    box.spellcheck = false;
    box.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
      e.preventDefault();
      tellClaude();
    });
    return box;
  }

  // drawn over everything in the builder; while a card is looked at closely from it, it is out of the way
  function paintAdvice() {
    // what is being written goes on where it was
    const wrote = nodes.veil?.querySelector(".ad-write");
    const at = wrote && document.activeElement === wrote ? [wrote.selectionStart, wrote.selectionEnd] : null;
    nodes.veil?.remove();
    nodes.veil = null;
    const under = nodes.layer, stage = under?.parentNode;
    if (under) under.inert = false;
    const a = adviser.now;
    if (!s.advice || !a || s.look || !s.draft || !stage || window.Menus.state.screen !== "decks") return;
    under.inert = true;
    const veil = el("div", "overlay veil ad-veil", { zIndex: 2000 }), inner = el("div", "inner");
    veil.append(inner);
    veil.setAttribute("role", "dialog");
    veil.setAttribute("aria-modal", "true");
    veil.setAttribute("aria-label", "Advice for your deck");
    const controls = el("div", "layer menus decks ad-controls");
    const top = el("div", "ad-top");
    const link = (text, go) => { const b = el("button", "close second", { position: "static", width: "auto" }, text); b.onclick = go; top.append(b); };
    if (a.state === "wish" && a.before) link("Back", () => { adviser.back(); paintAdvice(); });
    if (a.lines.some((l) => l.you)) link("Start over", () => { adviser.over(); paintAdvice(); });
    link("Close", closeAdvice);
    inner.append(el("div", "panel-title ad-title", null, "Advice for your deck"), top);
    const dots = () => {
      const d = el("div", "thinking ad-dots" + (window.Skin.lines.grid ? " square" : "") + (window.Motion.on() ? "" : " still"));
      d.style.setProperty("--at", `-${Date.now() % 1200}ms`);
      d.setAttribute("aria-hidden", "true");
      d.append(el("i"), el("i"), el("i"));
      return d;
    };
    const again = () => { adviser.retry(s.draft); paintAdvice(); };
    let rows = null, says = null, box = null;
    if (a.state === "wish") {
      inner.append(el("div", "word ad-mid ad-wish", null, "What do you want from this deck?"));
      box = adviceBox(a, "first", "");
      box.oninput = () => { a.text = box.value; };
      controls.append(box, adviceGo("Get advice", 546, (w) => 720 - w / 2, tellClaude));
    } else if (!a.answer) {
      const asking = a.state === "asking";
      const said = el("div", "word ad-mid" + (asking ? "" : " bad"), null, asking ? "Claude is reading your deck" : a.error);
      said.setAttribute("role", asking ? "status" : "alert");
      inner.append(said);
      if (asking) inner.append(dots()); else controls.append(button("Try again", 620, 520, "underlined ad-again", again));
    } else {
      says = el("div", "ad-says");
      says.tabIndex = 0;
      says.setAttribute("role", "log");
      for (const l of a.lines) for (const p of l.text) says.append(el("p", "word" + (l.you ? " ad-you" : ""), null, p));
      if (a.state === "asking") {
        const d = dots();
        d.classList.add("small");
        says.append(d);
      } else if (a.state === "failed") {
        says.append(el("p", "word ad-bad", null, a.error), button("Try again", 0, 0, "underlined ad-retry", again));
      }
      inner.append(says);
      if (standing(a).length) {
        rows = adviceRows(a, inner, controls);
        // the old changes, until Claude has answered
        if (a.state === "asking") for (const e of [rows, inner.querySelector(".ad-total"), controls.querySelector(".billet")]) { e.classList.add("ad-old"); e.inert = true; }
      }
      box = adviceBox(a, "more", "Tell Claude what you want");
      const send = button("Send", 388, 812, "underlined ad-send", tellClaude);
      const ready = () => { send.disabled = a.state === "asking" || !a.text.trim(); };
      box.oninput = () => { a.text = box.value; ready(); };
      ready();
      controls.append(box, send);
    }
    inner.append(controls);
    // a click beside what is shown closes it, as on the other windows; not while something is written
    veil.onclick = (e) => { if ((e.target === veil || e.target === inner || e.target === rows) && !a.text.trim()) closeAdvice(); };
    stage.append(veil);
    nodes.veil = veil;
    if (box && (at || a.state === "wish")) {
      box.focus();
      box.setSelectionRange(...(at ?? [box.value.length, box.value.length]).map((n) => Math.min(n, box.value.length)));
    }
    // where it was scrolled to, and stays so when it is drawn again; what is new begins with what the player wrote last
    [says, rows].forEach((col, k) => {
      if (!col) return;
      col.scrollTop = a.scroll[k] ?? [...col.querySelectorAll(".ad-you")].at(-1)?.offsetTop ?? 0;
      col.onscroll = () => { a.scroll[k] = col.scrollTop; };
    });
  }

  // a billet of the window, `y` its top; `x` tells its left from its width
  function adviceGo(text, y, x, onclick) {
    const grid = !!window.Skin.lines.grid, size = grid ? 30 : 34;
    const f = window.Skin.fit(text, size);
    f.w += 30;
    f.h = Math.max(f.h, 60);
    const go = el("button", "billet", { left: px(x(f.w)), top: px(y), width: px(f.w), height: px(f.h), fontSize: px(size), lineHeight: px(f.h) });
    go.insertAdjacentHTML("beforeend", window.Skin.billet(f.w, f.h));
    go.append(el("span", null, null, text));
    go.onclick = onclick;
    return go;
  }

  // the changes, each with its box to tick, and what they make of the deck's count
  function adviceRows(a, inner, controls) {
    const { changes, cards } = a.answer;
    const shown = standing(a), few = shown.length <= 3, size = few ? 104 : 78;
    inner.append(el("div", "ad-line"));
    const rows = el("div", "ad-rows");
    const info = (name) => cards[name] ?? { name, img: `c|${name}|` };
    const total = el("div", "word ad-total");
    const to = el("span", "ad-to");
    total.append(`${window.Advice.count(s.draft)} → `, to, " cards");
    total.setAttribute("aria-live", "polite");
    const go = adviceGo("Change the deck", 812, (w) => 1392 - w, takeAdvice);
    const tally = () => {
      const which = picked(a);
      to.textContent = String(window.Advice.count(advised(a, which)));
      go.disabled = !which.length;
      go.classList.toggle("not-yet", !which.length);
    };
    shown.forEach((i) => {
      const c = changes[i];
      const row = el("div", "ad-row" + (a.off.has(i) ? " off" : ""), { minHeight: px(few ? 184 : 136) });
      const what = el("label", "ad-what");
      const box = el("input", "ad-tick");
      box.type = "checkbox";
      box.checked = !a.off.has(i);
      box.onchange = () => {
        if (box.checked) a.off.delete(i); else a.off.add(i);
        row.classList.toggle("off", !box.checked);
        tally();
      };
      what.append(box, el("span", "ad-name", null, c.title), el("span", "ad-why", null, c.why));
      row.append(what, adviceFan(window.Advice.side(c.out), window.Advice.side(c.in), size, info));
      rows.append(row);
    });
    inner.append(rows, total);
    controls.append(go);
    tally();
    return rows;
  }

  // the cards of one change: what goes out, dimmed, an arrow, what comes in; each different card once
  function adviceFan(out, come, size, info) {
    const plan = window.Advice.fan(out.cards.length, come.cards.length, size, 480);
    const h = Math.round(plan.size * 1.4);
    const fan = el("div", "ad-fan", { height: px(h + 10) });
    const group = (side, x0, sign, cls) => {
      if (!side.cards.length) return;
      let taken = -99, up = false;
      side.cards.forEach((c, k) => {
        const x = x0 + Math.round(k * plan.step);
        card(fan, info(c.name), plan.size, x, 8, 0, { z: 10 + k, title: c.name, look2: () => lookAt(c.name) }).classList.add(cls);
        // how many, if more than one, and where if not in the main deck
        const text = [c.count > 1 ? c.count : "", c.place === "main" ? "" : c.place].filter(Boolean).join(" ");
        if (!text) return;
        // two that would lie on each other go one above the other
        up = x < taken && !up;
        taken = x + 10 + String(text).length * 10;
        fan.append(el("div", "ad-n", { left: px(x + 2), top: px(8 + h - (up ? 42 : 22)), zIndex: 100 + k }, String(text)));
      });
      const total = sign + side.count;
      fan.append(el("div", "ad-badge " + cls, { left: px(x0 - 12), top: "0px", width: px(total.length > 2 ? 40 : 32) }, total));
    };
    group(out, 0, "−", "ad-out");
    if (out.cards.length && come.cards.length) fan.insertAdjacentHTML("beforeend", window.Skin.next(`left:${px(plan.arrow)};top:${px(8 + Math.round(plan.size * 0.7) - 14)}`));
    group(come, plan.in, "+", "ad-in");
    return fan;
  }

  // ---- save, try, leave ------------------------------------------------------------------------------------------

  function save() {
    const was = s.draft.id;
    return host.invoke("deck_save", { draft: s.draft }).then((r) => {
      s.draft.id = r.id;
      s.saved = strip(s.draft);
      if (r.catalog) window.Menus.state.catalog = { ...window.Menus.state.catalog, decks: r.catalog.decks };
      s.status = "";
      if (was !== r.id) check();
      paintDeck();
      return r.id;
    }).catch((e) => { s.status = String(e); paintPanel(); throw e; });
  }

  // a .dck anywhere the player says, in a native window; the deck in the builder stays as it is
  function saveAs() {
    host.invoke("deck_save_as", { draft: s.draft }).then((p) => {
      if (!p) return;
      s.wrote = p;
      paintDeck();
    }).catch((e) => { s.status = String(e); paintPanel(); });
  }

  function tryIt() {
    const go = (id) => window.Menus.tryDeck(id, s.draft.kind, s.draft.format);
    if (dirty() || !s.draft.id) save().then(go).catch(() => {});
    else go(s.draft.id);
  }

  function leave() {
    if (s.lim) { leaveLimited(); return; }
    // a cube that was only looked at, a copy too, has nothing to lose
    const lose = cubing() ? strip(s.draft) !== s.cube.first : s.draft && (s.draft.main.length || s.draft.commander.length);
    if (lose && dirty()) {
      s.ask = { text: "Leave without saving?", yes: "Leave", no: "Stay", go: cubing() ? window.Cube.leave : really };
      paintAsk();
      return;
    }
    if (cubing()) window.Cube.leave(); else really();
  }

  function really() {
    dropAdvice();
    const id = s.draft?.id;
    s.ask = null;
    s.lim = null;
    s.draft = null;
    s.imp = null;
    // back to the decks, with this one picked
    window.Menus.toDecks(id);
  }

  function paintAsk() {
    const L = nodes.over;
    if (!L) return;
    L.replaceChildren();
    const a = s.ask;
    L.append(el("div", "mveil", { left: "0px", top: "0px" }));
    L.append(word(a.text, 420, 330, "ask-line"));
    L.append(billet(a.yes, 586, 430, 268, 56, () => { s.ask = null; a.go(); }));
    L.append(button(a.no, 586, 584, "underlined", () => { s.ask = null; L.replaceChildren(); }, { width: "268px", textAlign: "center" }));
  }

  // ---- a card looked at closely ----------------------------------------------------------------------------------

  // a card is clicked: looked at closely at once; a second click right after it does `act` instead (takes one out of the
  // deck, or adds a result). The close look is over the card by then, so that click lands there. Two clicks are one
  // double click if they are this close, or if the system says so (people can set how slow theirs may be)
  const DOUBLE = 350, SLOWEST = 900;
  const again = (e) => { const gap = performance.now() - first.at; return gap < DOUBLE || (e?.detail === 2 && gap < SLOWEST); };
  let first = null;
  // `o.take`: the close look has a Take button that does `act` (the draft); `o.hint`: the printing to show, {set, art}
  function lookOr(key, name, act, ev, o = {}) {
    if (first?.key === key && again(ev)) { second(); return; }
    first = { key, at: performance.now(), act };
    lookAt(name, ev?.currentTarget, o.take ? act : null, o.hint, o.line);
  }

  // the second of two quick clicks
  function second() {
    const { act } = first;
    first = null;
    looking += 1;
    if (s.look) closeLook();
    act();
  }
  window.addEventListener("click", (e) => {
    if (!first || !again(e) || !s.look || !nodes.over?.contains(e.target)) return;
    e.stopPropagation();
    second();
  }, true);

  let looking = 0;
  // `line`: the line of the deck it is on (`which`, `set`, `art`), and which of its copies (`nth`): those are lit
  function lookAt(name, from, take = null, hint = null, line = null) {
    const n = ++looking;
    // where the card was that is looked at: the big one grows from there
    const where = from && window.Motion.on() && !s.look ? window.Motion.rect(from) : null;
    host.invoke("card_detail", { name }).then((c) => {
      if (n !== looking) return;
      const at = line ?? [...s.draft.main, ...s.draft.side, ...s.draft.commander].find((l) => l.name === name);
      const pick = Copies.shown(c.printings, at?.set ? at : hint, c.default ?? 0);
      const copies = Copies.of(s.draft, name);
      let lit = line ? Copies.on(s.draft, name, line.which, line) : null;
      if (lit && line.nth != null) lit = [lit[line.nth]];
      if (lit?.length === copies.length) lit = null;
      // `only`: looked at from the advice, where nothing of the deck is changed
      s.look = { card: c, pick, page: Math.floor(pick / 16), take, copies, lit, only: s.advice };
      paintLook(where ?? true);
    }).catch((e) => { s.status = String(e); paintPanel(); });
  }

  function closeLook() {
    s.look = null;
    // it fades out as a copy; the rest is at its place at once
    if (nodes.over?.firstChild && window.Motion.on()) fadeAway(window.Motion.copy(nodes.over), 0, 110);
    if (nodes.over) nodes.over.replaceChildren();
    paintResults();
    paintAdvice();
  }

  // `opening`: the look was just asked for, and the card grows from `opening` (where it was, if that is known)
  function paintLook(opening) {
    const L = nodes.over;
    if (!L || !s.look) return;
    L.replaceChildren();
    const { card: c, pick } = s.look;
    const P = c.printings;
    const chosen = P[pick] ?? P[0];
    L.append(window.Steel(window.Skin.slab()));
    L.lastChild.classList.add("dk-slab");
    L.append(el("div", "dk-veil"));
    const big = { ...c, img: chosen ? chosen.img : c.img };
    const e = card(L, big, 300, 60, 56, -1.5, { look: c.playable ? undefined : "dim" });
    e.classList.add("dk-big");
    if (opening) {
      const M = window.Motion;
      M.go(L, [{ opacity: 0 }, { opacity: 1 }], 140, { kind: "open" });
      if (opening.w) {
        const k = opening.w / 300, t = `rotate(${window.Table.turned(-1.5)}deg)`;
        M.go(e, [{ transform: `translate(${opening.x + opening.w / 2 - 210}px, ${opening.y + opening.h / 2 - 266}px) ${t} scale(${k})` }, { transform: `translate(0px, 0px) ${t} scale(1)` }], 200, { kind: "grow" });
      }
    }
    L.append(el("div", "dk-credit", { left: "62px", top: "492px", width: "340px" }, [chosen?.artist, chosen ? `${chosen.set} ${chosen.number}` : ""].filter(Boolean).join(" · ")));
    const count = (which) => section(which).filter((l) => l.name === c.name).reduce((n, l) => n + l.count, 0);
    // the printing that is shown, as the deck's line of it says it (a line may name none, and show the usual one)
    const printOf = (which) => {
      if (!chosen) return null;
      if (cubing()) return { set: chosen.set, number: chosen.number };
      const line = section(which).find((l) => l.name === c.name && Copies.shown(P, l, c.default ?? 0) === pick);
      return line ? { set: line.set, art: line.art } : Copies.lineOf(chosen);
    };
    // the copies are counted anew after one more or one less
    const recount = () => { s.look.copies = Copies.of(s.draft, c.name); s.look.lit = null; };
    const stepper = (label, which, y, size) => {
      const row = el("div", "dk-stepper", { left: "50px", top: px(y) });
      const n = count(which);
      row.append(el("span", "dk-step-label", null, label));
      const less = el("button", "dk-step", null, "−");
      less.setAttribute("aria-label", `One less ${which === "side" ? "in the sideboard" : "in the deck"}`);
      less.onclick = () => { bump(c.name, -1, which, printOf(which)); recount(); paintLook(); paintResults(c.name); };
      const more = el("button", "dk-step", null, "+");
      more.setAttribute("aria-label", `One more ${which === "side" ? "in the sideboard" : "in the deck"}`);
      more.disabled = !c.playable && !cubing();
      more.onclick = () => { bump(c.name, 1, which, printOf(which)); recount(); paintLook(); paintResults(c.name); };
      row.append(less, el("div", "dk-step-n" + (n ? " on" : ""), { fontSize: px(size) }, String(n)), more);
      L.append(row);
    };
    if (s.look.only) { /* the deck is not changed from the advice */ }
    else if (building()) limitedStepper(L, c);
    else if (cubing()) stepper("Cube", "main", 548, 84);
    else if (!s.lim) {
      stepper("Deck", "main", 548, 84);
      stepper("Sideboard", "side", 650, 60);
    }
    if (s.look.take) {
      L.append(billet("Take", 1168, 706, 268, 60, () => {
        const t = s.look.take;
        first = null;
        looking += 1;
        closeLook();
        t();
      }));
    }
    if (!c.playable && !cubing()) L.append(el("div", "dk-badnote", { left: "62px", top: "760px", width: "340px" }, "can't be played yet"));
    if (!s.lim) L.append(el("div", "dk-tag", { left: "454px", top: "24px" }, "printing"));
    // which copies the next printing is for: all of them, or one
    const many = s.lim || cubing() || s.look.only ? 0 : s.look.copies.length;
    if (many > 1) {
      const row = el("div", "dk-copies", { left: "546px", top: "14px" });
      row.setAttribute("role", "group");
      row.setAttribute("aria-label", "Copies the printing is for");
      const { copies, lit } = s.look;
      [null, ...copies.keys()].forEach((k) => {
        const on = k == null ? !lit : !!lit?.includes(k);
        const b = el("button", "dk-copy" + (on ? " on" : ""), null, k == null ? `All ${many}` : String(k + 1));
        b.setAttribute("aria-label", k == null ? `All ${many} copies` : `Copy ${k + 1}`);
        b.setAttribute("aria-pressed", on ? "true" : "false");
        b.onclick = () => {
          s.look.lit = k == null ? null : [k];
          if (k != null) { s.look.pick = Copies.shown(P, copies[k], c.default ?? 0); s.look.page = Math.floor(s.look.pick / 16); }
          paintLook();
        };
        row.append(b);
      });
      L.append(row);
    }
    const PER = 16, pages = Math.max(1, Math.ceil(P.length / PER)), page = s.look.page % pages;
    const GEMS = { C: "c", U: "u", R: "r", M: "m", S: "s", L: "c", T: "c" };
    (s.lim ? [] : P.slice(page * PER, page * PER + PER)).forEach((p, j) => {
      const i = page * PER + j, x = 452 + (j % 8) * 114, y = 56 + Math.floor(j / 8) * 226, on = i === pick;
      card(L, { ...c, img: p.img }, 96, x, y, [-1, 0.8, -0.4, 1.2, -0.8, 0.4, 1, -1.2][j % 8], {
        look: on ? "target" : undefined,
        title: `${p.setName} (${p.set}) ${p.number}${p.artist ? "\n" + p.artist : ""}`,
        onclick: () => {
          s.look.pick = i;
          const inDeck = [...s.draft.main, ...s.draft.side, ...s.draft.commander].some((l) => l.name === c.name);
          if (inDeck && !s.look.only) choosePrint(c.name, p);
          paintLook();
        },
      });
      const lab = el("div", "dk-print" + (on ? " on" : ""), { left: px(x), top: px(y + 142) });
      const top = el("div", "dk-print-top");
      top.append(el("span", "dk-gem g-" + (GEMS[p.rarity] ?? "c"), null, GEM), document.createTextNode(` ${p.set} `), el("span", "dk-print-num", null, p.number.length > 4 ? "" : p.number));
      lab.append(top, el("div", "dk-print-year", null, String(p.year)));
      L.append(lab);
      // how many copies have this printing
      const n = many > 1 ? s.look.copies.filter((l) => Copies.shown(P, l, c.default ?? 0) === i).length : 0;
      if (n) badge(L, n, x - 10, y - 8, 28);
    });
    if (!s.lim) pager(L, 398, 1376, 230, page, pages, "printings", (d) => { s.look.page = page + d; paintLook(); });
    if (!s.lim) L.append(el("div", "dk-tag", { left: "454px", top: "524px" }, "may be played in"));
    const fm = el("div", "dk-formats", { left: "452px", top: "552px", width: "900px" });
    for (const f of s.lim ? [] : c.formats) {
      const w = el("span", "dk-legal " + f.legal.replace(" ", "-"), null, f.name);
      w.setAttribute("aria-label", `${f.name}: ${f.legal}`);
      fm.append(w);
    }
    L.append(fm);
    if (c.text) {
      const e = window.Table.rules("dk-rules", { left: "454px", top: s.lim ? "60px" : "690px", width: "690px", maxHeight: s.lim ? "780px" : "190px" }, c.text);
      L.append(e);
      window.Table.fitRules(e, 19);
    }
    L.append(button("Close", 1168, 836, "underlined", closeLook, { width: "268px", textAlign: "center" }));
    paintAdvice();
  }

  // ---- advanced search: a window laid out like Scryfall's that writes the query --------------------------------------

  function openAdvanced() {
    s.adv = { f: { name: "", text: "", type: "", cost: "", sets: "", artist: "" }, cols: "", cmode: ":", ident: "", stats: [["mv", "<=", ""], ["pow", ">=", ""]], legal: ["legal", ""], rar: [], order: "name", partial: true };
    paintAdvanced();
  }

  function advQuery() {
    const a = s.adv, f = a.f;
    const words = (t) => t.trim().split(/\s+/).filter(Boolean);
    const quote = (t) => (/[\s:()]/.test(t) ? `"${t}"` : t);
    const parts = [...words(f.name)];
    if (f.text.trim()) parts.push("o:" + quote(f.text.trim()));
    words(f.type).forEach((w) => parts.push(a.partial ? "t:" + w : "t:/\\b" + w + "\\b/"));
    if (a.cols) parts.push("c" + a.cmode + a.cols.toLowerCase());
    if (a.ident) parts.push("id:" + a.ident.toLowerCase());
    if (f.cost.trim()) parts.push("m:" + f.cost.replace(/\s/g, ""));
    a.stats.forEach(([k, op, val]) => { if (val !== "") parts.push(k + op + val); });
    if (a.legal[1]) parts.push((a.legal[0] === "legal" ? "f:" : a.legal[0] + ":") + a.legal[1]);
    const sets = words(f.sets.replace(/,/g, " "));
    if (sets.length) parts.push(sets.length === 1 ? "s:" + sets[0].toLowerCase() : "(" + sets.map((x) => "s:" + x.toLowerCase()).join(" or ") + ")");
    if (a.rar.length) parts.push(a.rar.length === 1 ? "r:" + a.rar[0] : "(" + a.rar.map((x) => "r:" + x).join(" or ") + ")");
    if (f.artist.trim()) parts.push("a:" + quote(f.artist.trim()));
    if (a.order !== "name") parts.push("order:" + a.order);
    return parts.join(" ");
  }

  function paintAdvanced() {
    const L = nodes.over;
    if (!L || !s.adv) return;
    const focused = document.activeElement?.dataset?.field;
    L.replaceChildren();
    const a = s.adv;
    L.append(el("div", "dk-scrim"));
    const plate = el("div", "dk-plate");
    plate.append(window.Steel(window.Skin.slab()));
    L.append(plate);
    L.append(el("h2", "dk-adv-title", { left: "54px", top: "20px" }, "Advanced search"));
    const label = (t, x, y) => L.append(el("div", "dk-adv-label", { left: px(x), top: px(y) }, t));
    const line = el("div", "dk-adv-query", { left: "56px", top: "694px", width: "1060px" });
    const refresh = () => { line.textContent = advQuery() || " "; };
    const field = (key, x, y, w, ph, aria) => {
      const i = el("input", "dk-field", { left: px(x), top: px(y), width: px(w) });
      i.placeholder = ph;
      i.value = a.f[key];
      i.spellcheck = false;
      i.dataset.field = key;
      i.setAttribute("aria-label", aria);
      i.oninput = () => { a.f[key] = i.value; refresh(); };
      L.append(i);
      if (focused === key) setTimeout(() => i.focus(), 0);
    };
    const [Lx, C, R, CR] = [56, 236, 800, 960];
    label("card name", Lx, 112); field("name", C, 102, 460, "Any words in the name, e.g. “bolt”", "Card name");
    label("rules text", Lx, 176); field("text", C, 166, 460, "Any text, e.g. “draw a card”", "Rules text");
    label("type line", Lx, 240); field("type", C, 230, 330, "e.g. creature goblin", "Type line");
    opt(L, "allow partial", 578, 236, a.partial, () => { a.partial = !a.partial; paintAdvanced(); }, { cls: "small" });
    label("colors", Lx, 306); label("commander", Lx, 372);
    label("mana cost", Lx, 436); field("cost", C, 426, 220, "e.g. {2}{R}{R}", "Mana cost");
    label("stats", Lx, 500);
    label("legal", R, 112); label("sets", R, 176); field("sets", CR, 166, 440, "Set codes, e.g. m11 mh3", "Sets");
    label("rarity", R, 240); label("artist", R, 306); field("artist", CR, 296, 440, "e.g. Christopher Moeller", "Artist");
    label("sort by", R, 372);
    const pips = (have, y, key) => ["W", "U", "B", "R", "G", "C"].forEach((k, i) => {
      const on = have.includes(k);
      mark(L, { cls: "m-pip", on, x: 236 + i * 44, y, d: 34, fs: 20, ch: G[k], bg: `var(--pip-${k})`, label: COLOR[k],
        click: () => { a[key] = k === "C" ? (have === "C" ? "" : "C") : [..."WUBRG"].filter((x) => (x === k ? !have.includes(x) : have.includes(x))).join(""); paintAdvanced(); } });
    });
    pips(a.cols, 300, "cols");
    [["=", "exactly"], [":", "including"], ["<=", "at most"]].forEach(([op, w], i) => opt(L, w, [512, 594, 692][i], 300, a.cmode === op, () => { a.cmode = op; paintAdvanced(); }, { cls: "small" }));
    pips(a.ident, 366, "ident");
    const STAT = [["mv", "mana value"], ["pow", "power"], ["tou", "toughness"], ["loy", "loyalty"]];
    const CMP = ["=", "<", "<=", ">", ">=", "!="];
    const SHOW = { "=": "=", "<": "<", "<=": "≤", ">": ">", ">=": "≥", "!=": "≠" };
    a.stats.forEach(([k, op, val], i) => {
      const y = 494 + i * 56;
      const si = STAT.findIndex((x) => x[0] === k);
      opt(L, STAT[si][1], 230, y, val !== "", () => { a.stats[i][0] = STAT[(si + 1) % STAT.length][0]; paintAdvanced(); }, { label: "stat " + (i + 1) });
      opt(L, SHOW[op], 380, y - 4, val !== "", () => { a.stats[i][1] = CMP[(CMP.indexOf(op) + 1) % CMP.length]; paintAdvanced(); }, { cls: "cmp big", label: "comparison" });
      const n = el("input", "dk-field num", { left: "420px", top: px(y - 6), width: "70px" });
      n.value = val;
      n.inputMode = "numeric";
      n.dataset.field = "stat" + i;
      n.setAttribute("aria-label", STAT[si][1] + " value");
      n.oninput = () => { a.stats[i][2] = n.value.replace(/[^\d]/g, ""); refresh(); };
      L.append(n);
      if (focused === "stat" + i) setTimeout(() => n.focus(), 0);
    });
    const FM = ["", ...FL], ST = ["legal", "banned", "restricted"];
    opt(L, a.legal[0], 956, 106, !!a.legal[1], () => { a.legal[0] = ST[(ST.indexOf(a.legal[0]) + 1) % 3]; paintAdvanced(); });
    opt(L, a.legal[1] ? FNAME[a.legal[1]] : "any format", 1086, 106, !!a.legal[1], () => { a.legal[1] = FM[(FM.indexOf(a.legal[1]) + 1) % FM.length]; paintAdvanced(); });
    RARE.forEach(([k, name], i) => {
      const on = a.rar.includes(k);
      mark(L, { cls: "m-gem g-" + k, on, x: 956 + i * 40, y: 232, d: 38, fs: 27, ch: GEM, label: name, click: () => { a.rar = on ? a.rar.filter((x) => x !== k) : [...a.rar, k]; paintAdvanced(); } });
    });
    [["name", "name"], ["cmc", "mana value"], ["color", "color"], ["rarity", "rarity"], ["set", "newest set"]].forEach(([k, w], i) =>
      opt(L, w, [956, 1034, 1160, 956, 1040][i], 366 + (i > 2 ? 44 : 0), a.order === k, () => { a.order = k; paintAdvanced(); }));
    L.append(el("div", "dk-adv-label", { left: "56px", top: "664px" }, "query"));
    L.append(line);
    refresh();
    L.append(billet("Search", 1168, 706, 268, 66, applyAdvanced));
    L.append(button("Cancel", 1168, 836, "underlined", closeAdvanced, { width: "268px", textAlign: "center" }));
    // it fades in with its plate rising the first time, not at every change in it
    if (!a.shown) { a.shown = true; window.Motion.open(L); }
  }

  function applyAdvanced() {
    const q = advQuery();
    s.adv = null;
    nodes.over.replaceChildren();
    if (q) setQ(q);
  }

  function closeAdvanced() {
    s.adv = null;
    nodes.over.replaceChildren();
  }

  // ---- import and export -----------------------------------------------------------------------------------------

  function openImport(tab) {
    s.imp = { tab, text: "", source: "pasted", read: null, style: "dck", out: "", note: "" };
    host.draw();
    if (tab === "export") exportText();
  }

  function readText(text, source) {
    s.imp.text = text;
    s.imp.source = source;
    s.imp.note = "";
    return host.invoke("deck_import", { text, commander: commanderKind(), cube: cubing() }).then((r) => {
      s.imp.read = r;
      host.draw();
    }).catch((e) => { s.imp.note = String(e); host.draw(); });
  }

  function exportText() {
    host.invoke("deck_export", { draft: s.draft, style: s.imp.style }).then((t) => { s.imp.out = t; host.draw(); }).catch((e) => { s.imp.note = String(e); host.draw(); });
  }

  // a dropped file, by the app's drag-and-drop event
  function dropped(paths) {
    if (!s.draft || s.lim || !paths?.length) return;
    if (s.advice) closeAdvice();
    if (!s.imp || s.imp.tab !== "import") s.imp = { tab: "import", text: "", source: "pasted", read: null, style: "dck", out: "", note: "" };
    host.invoke("read_deck_file", { path: paths[0] }).then((f) => readText(f.text, "from " + f.name)).catch((e) => { s.imp.note = String(e); host.draw(); });
  }

  function pasted(e) {
    if (!s.imp || s.imp.tab !== "import" || e.target?.tagName === "TEXTAREA" || e.target?.tagName === "INPUT") return;
    const text = e.clipboardData?.getData("text") ?? "";
    if (text.trim()) { e.preventDefault(); readText(text, "pasted"); }
  }

  // the deck that an import makes, as a draft
  function importedDraft() {
    const r = s.imp.read;
    // a cube keeps what it is dealt as; its cards are what was read
    if (cubing()) return { ...s.draft, name: r.name || s.draft.name, main: r.main, side: [], commander: [] };
    const kind = s.draft.kind;
    const d = { id: null, name: r.name || s.draft.name || "Imported deck", kind, format: s.draft.format, main: r.main, side: r.side, commander: commanderKind() ? r.commander : [], meta: [], extra: [] };
    if (!commanderKind() && r.commander.length) d.main = [...r.commander, ...d.main];
    return d;
  }

  function drawImport(stage) {
    const imp = s.imp;
    const paste = imp.tab === "import";
    const V = [];
    for (let y = -20, i = 0; y <= 930; y += 70, i += 1) V.push([690 + (i ? JAG[i % JAG.length] : 0) + window.Skin.lines.jag(Math.sin(i) * 6), y]);
    const hot = paste ? V.slice(0, 6) : V.slice(0, 3);
    stage.append(window.Steel(window.Skin.slab({ crack: V, glows: [{ pts: hot, w: 40, o: 0.6 }], warm: hot, hot: hot.slice(0, -1), white: hot.slice(0, -2) })));
    stage.lastChild.classList.add("svg-layer");
    const layer = el("div", "layer menus decks");
    stage.append(layer);
    nodes = { layer };
    const tabs = el("div", "dk-tabs", { left: "30px", top: "14px" });
    tabs.setAttribute("role", "tablist");
    for (const [k, w] of [["import", "Import"], ["export", "Export"]]) {
      const t = el("button", "tab" + (k === imp.tab ? " on" : ""), null, w);
      t.setAttribute("role", "tab");
      t.setAttribute("aria-selected", k === imp.tab ? "true" : "false");
      t.onclick = () => { imp.tab = k; host.draw(); if (k === "export") exportText(); };
      tabs.append(t);
    }
    layer.append(tabs);
    const list = el("div", "dk-lines", { left: "40px", top: "128px", width: "630px", height: "690px" });
    let deck = null;
    if (paste) {
      const r = imp.read;
      if (r) {
        const head = el("div", "dk-kind-row", { left: "38px", top: "76px" });
        head.append(el("span", "dk-kind", null, r.styleName), el("span", "dk-source", null, imp.source));
        layer.append(head);
      }
      layer.append(button("Open a file", 520, 74, "underlined dk-open", () => {
        host.invoke("deck_open_file").then((f) => { if (f) readText(f.text, "from " + f.name); }).catch((e) => { imp.note = String(e); host.draw(); });
      }));
      if (r) layer.append(button("Paste again", 380, 74, "underlined dk-open", () => { imp.read = null; imp.text = ""; host.draw(); }));
      if (!r) {
        const t = el("textarea", "dk-paste", { left: "40px", top: "128px", width: "620px", height: "660px" });
        t.placeholder = `Paste a ${cubing() ? "cube" : "deck"} list here, or drop a file on the window.\n\n${cubing() ? "CubeCobra, " : ""}Arena, Moxfield, MTGO (a list or a .dek file) and Forge's .dck are found by themselves.`;
        t.spellcheck = false;
        t.setAttribute("aria-label", cubing() ? "A cube list" : "A deck list");
        t.value = imp.text;
        t.oninput = () => { clearTimeout(typing); typing = setTimeout(() => { if (t.value.trim()) readText(t.value, "pasted"); }, 500); };
        layer.append(t);
        setTimeout(() => t.focus(), 0);
      } else {
        for (const [i, l] of r.lines.entries()) {
          const row = el("div", "dk-line l-" + l.what);
          const text = el("span", "dk-line-text", null, l.text || " ");
          row.append(text);
          const c = l.card ? [...r.main, ...r.side, ...r.commander].find((x) => x.name === l.card) : null;
          if (l.what === "unknown" && l.fix) {
            const fix = el("button", "dk-fix", null, l.fix + "?");
            fix.onclick = () => {
              const lines = imp.text.split("\n");
              const at = lines.findIndex((x) => x.trimEnd() === l.text);
              if (at >= 0) {
                const m = l.text.match(/^(\s*(?:SB:\s*)?\d*x?\s*)(.*?)(\s*(?:[([{<|].*)?)$/);
                lines[at] = m ? m[1] + l.fix + m[3] : l.fix;
              }
              readText(lines.join("\n"), imp.source);
            };
            row.append(fix);
          } else if (l.what === "unknown" && (cubing() || /^\s*\d/.test(l.text))) row.append(el("span", "dk-line-note", null, "no such card"));
          if (c) {
            const bad = (s.importMarks ?? {})[c.name];
            if (bad) { row.classList.add("l-banned"); row.append(el("span", "dk-line-note", null, bad)); }
          }
          void i;
          list.append(row);
        }
        deck = importedDraft();
      }
    } else {
      const styles = el("div", "dk-styles", { left: "34px", top: "76px" });
      styles.setAttribute("role", "radiogroup");
      for (const [k, w] of [["dck", "Forge .dck"], ["mtgo", "MTGO"], ["arena", "Arena"], ["moxfield", "Moxfield"]]) {
        const b = el("button", "dk-way" + (k === imp.style ? " on" : ""), null, w);
        b.setAttribute("role", "radio");
        b.setAttribute("aria-checked", k === imp.style ? "true" : "false");
        b.onclick = () => { imp.style = k; exportText(); };
        styles.append(b);
      }
      layer.append(styles);
      for (const t of (imp.out || "").split("\n")) {
        const head = /^\[.*\]$|^(Deck|Sideboard|Commander|SIDEBOARD:|COMMANDER:)$/.test(t.trim());
        list.append(el("div", "dk-line l-out" + (head ? " l-header" : ""), null, t || " "));
      }
      deck = s.draft;
    }
    // the box to paste in has the place to itself until something is read
    if (!paste || imp.read) layer.append(list);
    if (imp.note) layer.append(word(imp.note, 40, 800, "ember small wrap"));
    // what was read lies on the table at the right
    nodes.deck = part(layer, "dk-deck");
    if (deck) importDeck(nodes.deck, deck, paste);
    if (paste) {
      if (imp.read) {
        layer.append(billet(cubing() ? "Make cube" : "Make deck", 1168, 706, 268, 50, () => {
          const d = importedDraft();
          s.draft = d;
          if (!cubing()) s.saved = "";
          s.imp = null;
          s.view = null;
          s.q = startQuery();
          host.draw();
          check().then(() => { if (commanderKind() && d.commander.length) setQ(startQuery()); });
          search();
        }));
        layer.append(button(`Add to ${s.draft.name || "this deck"}`, 1168, 836, "underlined", () => {
          const d = importedDraft();
          const into = (list, add) => {
            for (const l of add) {
              const have = list.find((x) => x.name === l.name);
              if (have) have.count += l.count; else list.push({ ...l });
            }
          };
          into(s.draft.main, d.main);
          into(s.draft.side, d.side);
          if (commanderKind() && !s.draft.commander.length) s.draft.commander = d.commander;
          s.imp = null;
          host.draw();
          check();
          search();
        }, { width: "268px", textAlign: "center" }));
      }
    } else {
      layer.append(billet("Copy", 1168, 706, 268, 60, () => {
        copyText(imp.out).then(() => { imp.note = "Copied."; host.draw(); });
      }));
      layer.append(button("Save as file", 1168, 836, "underlined", () => {
        host.invoke("deck_export_file", { draft: s.draft, style: imp.style }).then((p) => { if (p) { imp.note = `Saved to ${p}`; host.draw(); } }).catch((e) => { imp.note = String(e); host.draw(); });
      }, { width: "268px", textAlign: "center" }));
    }
    layer.append(button("Back", 24, 838, "corner", () => { s.imp = null; host.draw(); paintResults(); }));
  }

  function copyText(text) {
    if (navigator.clipboard?.writeText) return navigator.clipboard.writeText(text).catch(() => fallbackCopy(text));
    return Promise.resolve(fallbackCopy(text));
  }

  function fallbackCopy(text) {
    const t = el("textarea", null, { position: "fixed", left: "-9999px" });
    t.value = text;
    document.body.append(t);
    t.select();
    document.execCommand("copy");
    t.remove();
  }

  // the deck an import makes, or the deck to export, as piles by mana value with each card's printing
  let importing = 0;
  function importDeck(L, d, paste) {
    const n = ++importing;
    host.invoke("deck_check", { draft: d }).then((v) => {
      if (n !== importing || !s.imp) return;
      L.replaceChildren();
      if (paste) {
        const marks = {};
        for (const c of [...v.main, ...v.side]) if (c.bad && /banned|not legal|restricted/.test(c.bad)) marks[c.name] = c.bad;
        const changedMarks = JSON.stringify(marks) !== JSON.stringify(s.importMarks ?? {});
        s.importMarks = marks;
        if (changedMarks) { host.draw(); return; }
      }
      const name = el("input", "dk-name big", { left: "736px", top: "18px", width: "440px" });
      name.setAttribute("aria-label", "Deck name");
      name.value = d.name;
      name.oninput = () => { if (paste) { s.imp.read.name = name.value; } else s.draft.name = name.value; };
      L.append(name);
      if (!cubing()) L.append(el("div", "dk-format static", { left: "740px", top: "82px" }, commanderKind() ? (VARIANTS.find((x) => x[0] === d.kind)?.[1] ?? "") : d.format || "Any"));
      const box = el("div", "dk-count", { left: "1230px", top: "12px" });
      box.append(el("span", "dk-count-n", null, String(v.count)), el("span", "dk-count-of", null, cubing() ? "cards" : `/ ${v.target}`));
      L.append(box);
      const keyOf = (c) => (c.kind === "land" ? "land" : Math.min(c.mv ?? 0, 6));
      const groups = [];
      for (const k of [0, 1, 2, 3, 4, 5, 6, "land"]) {
        const es = v.main.filter((c) => keyOf(c) === k).sort((a, b) => (a.mv ?? 0) - (b.mv ?? 0) || a.name.localeCompare(b.name));
        if (es.length) groups.push({ k, es, total: es.reduce((t, c) => t + c.count, 0) });
      }
      const side = [...v.commander, ...v.side];
      if (side.length) groups.push({ k: "side", es: side, total: side.reduce((t, c) => t + c.count, 0) });
      const step = Math.min(120, Math.floor(700 / Math.max(1, groups.length)));
      const size = Math.min(84, step - 30), strip = 20, cardH = Math.round(size * 1.4);
      const most = Math.max(1, ...groups.filter((g) => g.k !== "side").map((g) => g.total));
      groups.forEach((g, i) => {
        const x = 720 + i * step + (g.k === "side" ? 8 : 0);
        const h = g.k === "side" ? 36 : Math.max(32, (58 * g.total) / most);
        const dent = el("div", "dk-dent", { left: px(x - (g.k === "side" ? 6 : 0)), top: px(206 - h), width: px(g.k === "side" ? 124 : size), height: px(h) });
        const row = el("div", "dk-dent-row");
        if (g.k !== "side") row.append(el("span", "dk-dent-glyph" + (g.k === "land" ? " typed" : ""), null, g.k === "land" ? GLYPH.land : DIGIT[g.k]));
        row.append(el("span", "dk-dent-n", null, String(g.total)));
        if (g.k === "side") row.append(el("span", "dk-dent-word", null, "sideboard"));
        dent.append(row);
        L.append(dent);
        g.es.forEach((c, j) => {
          const y = 216 + j * strip, last = j === g.es.length - 1;
          // a cube is long: what is under the screen is not drawn
          if (y > 900) return;
          const bad = c.bad && /banned|not legal|restricted/.test(c.bad) ? c.bad : null;
          card(L, c, size, x, y, 0, { title: c.name + (bad ? "\n" + bad : "") });
          if (bad) ember(L, x + 4, y + 2, size - 8, last ? cardH - 4 : strip - 2);
          if (c.count > 1 || bad) badge(L, c.count, x - 12, y - 1, 20, !!bad);
          L.append(el("div", "dk-code static", { left: px(x + size + 2), top: px(y + 1) }, c.set ?? ""));
        });
      });
    }).catch(() => {});
  }

  // ---- draft and sealed (limited.js) -------------------------------------------------------------------------------
  // The same screen with other things on it. A draft: the table and which way the packs go on the plate, the pack over the
  // crack where the results are, and your picks as the piles of the deck. A pool: the pool is what the search finds (the
  // search only looks in it), the lands are chosen on the plate, and the deck is the piles. A card is looked at by one
  // click and taken (or moved between the pool and the deck) by two, as everywhere here.

  const mainCount = () => s.draft.main.reduce((n, l) => n + l.count, 0);
  const poolCount = () => s.draft.side.reduce((n, l) => n + l.count, 0);
  const nameWidth = () => Math.max(120, Math.min(420, window.Skin.fit(s.draft.name || "Deck", 42).w - 6));
  const fresh = (name) => ({ id: null, name, kind: "duel", format: "Any", main: [], side: [], commander: [], meta: [], extra: [], limited: true });

  function clearScreen() {
    dropAdvice();
    Object.assign(s, { look: null, adv: null, imp: null, armed: null, page: 0, mode: {}, ask: null, types: false, by: "mv", q: "", busy: false, status: "", found: null, view: null, cube: null });
    s.stats.on = false;
    grid = null;
    first = null;
  }

  // a draft: `ev` is what the app says of it (the pack, your picks, the table); `api` is what limited.js does when you
  // pick the last card (`over`) or leave
  function openDraft(h, ev, api) {
    host = h;
    window.Menus.state.screen = "decks";
    clearScreen();
    s.lim = { kind: "draft", id: ev.id, ev, api, busy: false };
    s.draft = fresh("");
    s.view = draftView(ev);
    s.browse = false;
    comingPics.clear();
    host.draw();
    setTimeout(() => fetchComing(ev), 250);
  }

  // the picks as the piles want them: a line for each card, with how many there are
  function draftView(ev) {
    const lines = [];
    // the cards that lead are in the slots, not in the piles
    for (const c of ev.commander ? window.Lead.inPiles(ev.picks, ev.commander.lead) : ev.picks) {
      const l = lines.find((x) => x.name === c.name);
      if (l) l.count += 1; else lines.push({ ...c, count: 1 });
    }
    return { main: lines, side: [], commander: [], count: ev.picks.length, target: ev.total };
  }

  // the crown of a card that may lead: lit once it does; clicking it chooses it or lets it go
  function crown(L, name, x, y) {
    const on = !!leadOf()?.lead.some((c) => c.name === name);
    const b = el("button", "dk-mark m-crown" + (on ? " on" : ""), { left: px(x), top: px(y), width: "44px", height: "44px" });
    b.insertAdjacentHTML("beforeend", window.Skin.crown(on));
    b.setAttribute("aria-label", (on ? "Stop leading with " : "Lead with ") + name);
    b.setAttribute("aria-pressed", on ? "true" : "false");
    b.onclick = () => crownClick(name);
    L.append(b);
    return b;
  }

  // the crown is clicked: the app says who leads now. In a draft that is the draft's; in a pool the deck is made again
  // (the commander or two leave the pool and the deck, and what they leave comes back to it).
  function crownClick(name) {
    const l = s.lim;
    if (!l || l.crowning) return;
    l.crowning = true;
    host.invoke("limited_lead", { id: l.id, name, deck: building() ? s.draft : null }).then((r) => {
      l.crowning = false;
      if (s.lim !== l) return;
      if (drafting()) {
        l.ev.commander = r.commander;
        s.view = draftView(l.ev);
        paintPanel();
        paintResults();
        paintDeck();
        return;
      }
      Object.assign(s.draft, { main: r.main, side: r.side, commander: r.commander, name: r.name });
      s.keep = true;
      if (nodes.name) nodes.name.value = r.name;
      changed();
      search();
    }).catch((e) => { l.crowning = false; s.status = String(e); paintPanel(); });
  }

  // the commander of a Commander draft, at `y`: the word, a slot for the commander and one for a partner, the free
  // commander as a third card that is dim until it leads, the colors of all that lead, and a crown on each that does
  function commanderPlate(L, lead, y, pip) {
    tag(L, "commander", 28, y);
    const free = lead.free, seats = lead.lead.filter((c) => c.name !== free?.name);
    [0, 1].forEach((i) => {
      const x = 24 + i * 104, c = seats[i];
      L.append(el("div", "hollow dk-slot-empty", { left: px(x), top: px(y + 28), width: "96px", height: "134px" }));
      if (!c) return;
      card(L, c, 96, x, y + 28, 0, { title: c.name, onclick: (ev) => lookAt(c.name, ev.currentTarget), look2: () => lookAt(c.name) });
      crown(L, c.name, x + 62, y + 14);
    });
    if (free) {
      const on = lead.lead.some((c) => c.name === free.name);
      card(L, free, 96, 232, y + 28, 0, { op: on ? 1 : 0.42, title: free.name, onclick: (ev) => lookAt(free.name, ev.currentTarget), look2: () => lookAt(free.name) });
      crown(L, free.name, 294, y + 14);
      tag(L, "free", 260, y + 170);
    }
    [...lead.identity].forEach((k, i) => {
      const p = window.Table.pip(k, pip, "mpip");
      Object.assign(p.style, { position: "absolute", left: px(30 + i * (pip + 10)), top: px(y + 170) });
      p.setAttribute("aria-label", COLOR[k]);
      L.append(p);
    });
  }

  // the colors of what has been picked, how many cards of each
  function tablePanel(L) {
    const ev = s.lim.ev, n = ev.seats.length;
    L.append(el("div", "lm-word lm-title", { left: "26px", top: "30px" }, `Pack ${ev.round}`));
    L.append(el("div", "lm-word lm-sub", { left: "30px", top: "92px" }, ev.commander ? window.Lead.pickWords(ev) : `pick ${ev.pick} of ${ev.of}`));
    // with friends the table is read down the plate, so that any name fits (`peopleList`)
    if (ev.people) peopleList(L, ev);
    else ev.seats.forEach((name, i) => {
      const a = Math.PI / 2 + (i * 2 * Math.PI) / n, c = Math.cos(a), x = 172 + c * 108, y = 268 + Math.sin(a) * 92;
      const stud = el("div", "lm-stud" + (i === 0 ? " hot" : ""), { left: px(x - 17), top: px(y - 17), width: "34px", height: "34px", lineHeight: "34px" }, i === 0 ? "" : name[0]);
      stud.setAttribute("role", "img");
      stud.setAttribute("aria-label", name);
      L.append(stud);
      if (i) L.append(el("div", "lm-word lm-seat", { left: px(x + (c > 0.3 ? 22 : c < -0.3 ? -22 - name.length * 8.5 : -name.length * 4.4)), top: px(y + (Math.abs(c) <= 0.3 ? -38 : -9)) }, name));
    });
    // which way the packs go: an arrow at the middle of the table, pointing left or right
    const left = ev.direction === "left";
    if (!ev.people) {
      L.insertAdjacentHTML("beforeend", window.Skin.next(`left:150px;top:244px${left ? ";transform:rotate(180deg)" : ""}`));
      L.append(el("div", "lm-word lm-note", { left: "122px", top: "292px" }, `passing ${ev.direction}`));
    }
    const cmd = !!ev.commander, at = cmd ? 640 : 438, step = cmd ? 74 : 62;
    if (cmd) commanderPlate(L, ev.commander, 404, 28);
    L.append(el("div", "lm-word lm-note", { left: "28px", top: px(at) }, "your colors"));
    const have = {};
    for (const c of ev.picks) for (const k of c.colors ?? "") have[k] = (have[k] ?? 0) + 1;
    [..."WUBRG"].filter((k) => have[k]).forEach((k, i) => {
      const p = window.Table.pip(k, 30, "mpip");
      Object.assign(p.style, { position: "absolute", left: px(28 + i * step), top: px(at + 28) });
      p.setAttribute("aria-label", `${have[k]} ${COLOR[k]}`);
      L.append(p, el("div", "lm-word lm-n", { left: px(28 + i * step + 34), top: px(at + 30) }, String(have[k])));
    });
  }

  // ---- with friends ---------------------------------------------------------------------------------------------

  // the people round the table, one under the other in the order of the seats: you first, then the one on your left.
  // Before each how many packs wait there; after it, that somebody is away (the host can take them out) or has left
  function peopleList(L, ev) {
    const n = ev.people.length, you = ev.you ?? 0;
    // "left" is the seat after yours: down the list
    L.insertAdjacentHTML("beforeend", window.Skin.next(`left:28px;top:125px;transform:rotate(${ev.direction === "left" ? 90 : -90}deg)`));
    L.append(el("div", "lm-word lm-note", { left: "70px", top: "132px" }, `passing ${ev.direction}`));
    for (let k = 0; k < n; k++) {
      const i = (you + k) % n, p = ev.people[i], y = 172 + k * 29, me = i === you;
      if (p.packs) {
        const pack = el("div", "fr-packs", { left: "26px", top: px(y) });
        pack.insertAdjacentHTML("beforeend", window.Skin.pack(window.Skin.foil(null)));
        L.append(pack, el("div", "lm-word lm-n fr-count", { left: "48px", top: px(y - 2) }, String(p.packs)));
      }
      const state = p.left ? "left" : p.away ? "away" : "";
      const remove = p.away && !p.left && ev.host;
      const name = el("div", "lm-word lm-seat fr-name" + (me ? " me" : "") + (state ? " gone" : ""), { left: "76px", top: px(y + 2), width: px(remove ? 118 : state ? 190 : 256) }, me ? "You" : p.name);
      name.title = p.name;
      L.append(name);
      if (state) L.append(el("div", "lm-word ember fr-state", { left: px(remove ? 200 : 274), top: px(y + 2) }, state));
      if (remove) {
        const b = el("button", "underlined fr-remove", { left: "252px", top: px(y - 3) }, "Remove");
        b.setAttribute("aria-label", `Remove ${p.name} from the game`);
        b.onclick = () => host.invoke("limited_remove", { id: s.lim.id, seat: i }).catch(() => {});
        L.append(b);
      }
    }
    // the time for this pick, where there is a limit
    if (ev.timeLeft != null && ev.pack.length) {
      // counted from when the view came, however often it is drawn again
      ev.until ??= Date.now() + ev.timeLeft * 1000;
      s.lim.until = ev.until;
      const left = Math.ceil(Math.max(0, ev.until - Date.now()) / 1000);
      const clock = el("div", "lm-word lm-title fr-clock" + (left <= 10 ? " ember" : ""), { right: "1124px", top: "126px" }, window.Online.clock(left * 1000));
      clock.setAttribute("role", "timer");
      L.append(clock);
    }
  }

  // the clock runs on without anything being drawn again
  setInterval(() => {
    const e = s.lim?.until && document.querySelector("#stage .fr-clock");
    if (!e) return;
    const ms = Math.max(0, s.lim.until - Date.now()), text = window.Online.clock(Math.ceil(ms / 1000) * 1000);
    if (e.textContent !== text) e.textContent = text;
    e.classList.toggle("ember", ms <= 10000);
  }, 250);

  // while the deck is built: who is ready
  function readyList(L) {
    const l = s.lim;
    L.append(el("div", "lm-word lm-note", { left: "1188px", top: "494px" }, "ready"));
    l.people.forEach((p, i) => {
      const y = 520 + i * 22, me = i === l.you;
      const stud = el("div", "stud wins fr-mark" + (p.ready ? " on" : ""), { left: "1190px", top: px(y + 3), width: "14px", height: "14px" });
      stud.setAttribute("role", "img");
      stud.setAttribute("aria-label", p.ready ? "ready" : "not ready");
      const state = p.left ? "left" : p.away ? "away" : "";
      const remove = p.away && !p.left && l.host;
      const name = el("div", "lm-word lm-seat fr-name" + (me ? " me" : "") + (state ? " gone" : ""), { left: "1214px", top: px(y), width: px(remove ? 98 : state ? 168 : 216) }, me ? "You" : p.name);
      name.title = p.name;
      L.append(stud, name);
      if (state) L.append(el("div", "lm-word ember fr-state", { left: px(remove ? 1318 : 1388), top: px(y) }, state));
      if (remove) {
        const b = el("button", "underlined fr-remove low", { left: "auto", right: "14px", top: px(y - 1) }, "Remove");
        b.setAttribute("aria-label", `Remove ${p.name} from the game`);
        b.onclick = () => host.invoke("limited_remove", { id: l.id, seat: i }).catch((e) => { s.status = String(e); paintPanel(); });
        L.append(b);
      }
    });
  }

  // you said you are ready: who is waited for, and the way to take it back
  function waitingReady(L) {
    const late = s.lim.people.find((p, i) => i !== s.lim.you && (!p.ready || p.away) && !p.left);
    if (late) L.append(el("div", "lm-word lm-note wait fr-right", { right: "14px", top: "732px" }, `waiting for ${late.name}`));
    const b = el("button", "underlined fr-right", { right: "18px", top: "772px" }, "Not ready");
    b.onclick = () => host.invoke("limited_unready", { id: s.lim.id }).then((r) => {
      Object.assign(s.lim, { people: r.people, readied: false });
      paintDeck();
    }).catch((e) => { s.status = String(e); paintPanel(); });
    L.append(b);
  }

  // the pack, over the crack
  function paintPack(L) {
    L.replaceChildren();
    const pack = s.lim.ev.pack, n = pack.length;
    const ev = s.lim.ev;
    // you have picked faster than the others: no pack is in front of you
    if (!n && ev.people && ev.waitingFor != null) {
      L.append(el("div", "lm-word lm-sub fr-waiting", { left: "384px", top: "172px", width: "1010px" }, `waiting for ${ev.people[ev.waitingFor].name}`));
      return;
    }
    // a pack of a Commander draft has twenty cards, nine to a row; with all twenty the rows are smaller still
    const lay = ev.commander
      ? n > 18 ? { per: 9, size: 88, dx: 112, dy: 128, y0: 12 } : { per: 9, size: 104, dx: 116, dy: 164, y0: 22 }
      : n > 16 ? { per: 10, size: 92, dx: 100, dy: 138 } : n > 14 ? { per: 8, size: 110, dx: 124, dy: 178 } : { per: 7, size: 118, dx: 148, dy: 184 };
    pack.forEach((c, i) => {
      const x = 384 + (i % lay.per) * lay.dx, y = (lay.y0 ?? 24) + Math.floor(i / lay.per) * lay.dy;
      const hint = { set: c.set, art: `[${c.number}]` };
      card(L, c, lay.size, x, y, TILT[i % TILT.length], {
        title: c.name,
        // once the commander is whole, what its colors cannot hold goes dim
        op: window.Lead.dim(ev.commander, c.name) ? 0.34 : undefined,
        onclick: (ev) => {
          const e = ev.currentTarget, at = window.Motion.on() ? window.Motion.rect(e) : null;
          lookOr(`pack ${c.i}`, c.name, () => take(c, e, at), ev, { take: true, hint });
        },
        look2: () => lookAt(c.name, null, null, hint),
      });
    });
  }

  // a card of the pack is taken: it is in your picks at once, and flies there; the next pack comes when the app has
  // let the others pick
  function take(c, from, at) {
    const l = s.lim;
    if (!l || l.busy) return;
    l.busy = true;
    const ev = l.ev, M = window.Motion;
    ev.picks = [...ev.picks, c];
    ev.pack = ev.pack.filter((x) => x.i !== c.i);
    s.view = draftView(ev);
    paintResults();
    paintDeck();
    paintPanel();
    if (at) {
      const to = nodes.deck.querySelector(`:scope > .card[data-k="main|${c.name.replace(/"/g, '\\"')}"]`);
      if (to) M.flight(from, at, M.place(to), { time: 200 });
    }
    const seen = ev.picks.length - 1;
    host.invoke("limited_pick", { id: l.id, index: c.i, seen }).then((next) => {
      l.busy = false;
      if (s.lim !== l) return;
      if (next.phase === "draft") acceptPack(next); else l.api.over(next);
      // something came while this pick was on its way: how it is now
      if (l.missed) { l.missed = false; l.api.again?.(); }
    }).catch((e) => {
      l.busy = l.missed = false;
      s.status = String(e);
      host.invoke("limited_open", { id: l.id }).then((v) => { if (s.lim === l && v.phase === "draft") acceptPack(v); }).catch(() => {});
    });
  }

  // the pictures of the packs that come next are fetched while this one is looked at
  const comingPics = new Map();
  function fetchComing(ev) {
    for (const key of ev.coming ?? []) {
      if (!key || comingPics.has(key)) continue;
      const img = new Image();
      img.src = host.picture(key);
      comingPics.set(key, img);
    }
  }

  function acceptPack(next) {
    setTimeout(() => fetchComing(next), 250);
    const l = s.lim;
    // the second card of a pack that is picked from twice: it is the same pack, which does not come again
    const again = l.ev.twice;
    l.ev = next;
    s.view = draftView(next);
    paintPanel();
    paintResults();
    paintDeck();
    // the pack comes from the seat that passes to us: from the right when packs go left
    if (again) return;
    const side = next.direction === "left" ? 1 : -1;
    window.Motion.go(nodes.results, [{ transform: `translateX(${side * 150}px)`, opacity: 0 }, { transform: "none", opacity: 1 }], 200, { kind: "pack" });
  }

  // with friends: the event goes on while its draft or deck is in front of you. `view` is what the app says of it now;
  // what you are doing (a half-built deck, a card looked at closely, how far it is scrolled) stays
  function pushed(view) {
    const l = s.lim;
    if (!l || l.id !== view.id) return;
    if (l.kind === "draft") {
      // a pick on its way is answered first
      if (l.busy) { l.missed = true; return; }
      if (view.phase !== "draft") { l.api.over(view); return; }
      if (view.picks.length < l.ev.picks.length) return;
      if (view.picks.length !== l.ev.picks.length || view.pack.length !== l.ev.pack.length) {
        // another pack: what was looked at closely in the old one is gone
        if (s.look) closeLook();
        acceptPack(view);
        return;
      }
      const waited = l.ev.waitingFor !== view.waitingFor;
      l.ev = view;
      paintPanel();
      if (waited) paintResults();
      return;
    }
    // a sideboard between two games has nothing to do with who is ready for the next round
    if (view.phase === "draft" || l.sideboard) return;
    // the first round began without you at a table
    if (view.phase !== "build" && !l.between) {
      s.lim = null;
      s.draft = null;
      l.api.ready(view);
      return;
    }
    const people = view.people ?? l.people;
    if (JSON.stringify(people) === JSON.stringify(l.people) && !!view.ready === l.readied) return;
    Object.assign(l, { people, readied: !!view.ready });
    paintDeck();
  }

  // the table takes over: what was drafted or built is with the host
  function closeLimited() {
    if (!s.lim) return;
    clearTimeout(s.lim.timer);
    s.lim = null;
    s.draft = null;
    s.look = null;
    s.ask = null;
  }

  const limited = () => s.lim?.id ?? null;

  // a cube to edit (cube.js): `draft` is what the app made of it (src/limited/own.rs); `api` is what limited.js does when it is
  // left (`leave`, given the cube's id if it has one) and when a draft of it is opened (`draft`)
  function openCube(h, draft, api) {
    host = h;
    window.Menus.state.screen = "decks";
    clearScreen();
    s.lim = null;
    s.draft = draft;
    s.draft.cube = true;
    s.draft.limited = true;
    // a cube that was not saved yet has something to save
    s.saved = draft.id ? strip(draft) : "";
    s.cube = { ...window.Cube.opened(api), first: strip(draft) };
    s.browse = false;
    host.draw();
    check();
    search();
  }

  // a deck to build: `data` is the pool and the deck so far, `api` what limited.js does when it is ready or left
  function openBuild(h, data, api) {
    host = h;
    window.Menus.state.screen = "decks";
    clearScreen();
    s.lim = { kind: "build", id: data.id, event: data.name, api, lands: data.lands ?? [], timer: 0, commander: !!data.commander, people: data.people ?? null, you: data.you ?? 0, host: !!data.host, readied: !!data.ready, between: !!(data.people && data.between), sideboard: !!api.sideboard };
    s.draft = data.draft;
    s.draft.limited = true;
    s.browse = !!window.Menus.state.settings?.browse;
    host.draw();
    check();
    search();
  }

  // the deck is kept a moment after it changed, and when it is left
  function persist() {
    const l = s.lim;
    // a sideboard between two games is only for this match: nothing of it is kept in the event
    if (l?.kind !== "build" || l.sideboard) return;
    clearTimeout(l.timer);
    l.timer = setTimeout(() => host.invoke("limited_deck", { id: l.id, draft: s.draft }).catch(() => {}), 350);
  }

  // a card goes from the pool to the deck (`d` > 0) or back; the basic lands are not in the pool, there are always more
  function moveCard(name, d, which) {
    if (which !== "main") return;
    const D = s.draft, basic = BASICS.includes(name);
    const takeOne = (list, line) => { line.count -= 1; if (line.count <= 0) list.splice(list.indexOf(line), 1); };
    const give = (list, src) => {
      let t = list.find((l) => l.name === src.name && l.set === src.set && l.art === src.art);
      if (!t) { t = { name: src.name, count: 0, set: src.set, art: src.art }; list.push(t); }
      t.count += 1;
    };
    if (d > 0) {
      const src = D.side.find((l) => l.name === name && l.count > 0);
      const from = src ?? (basic ? s.lim.lands.find((l) => l.name === name) ?? { name, set: null, art: null } : null);
      if (!from) return;
      give(D.main, from);
      if (src) takeOne(D.side, src);
    } else {
      const src = D.main.find((l) => l.name === name);
      if (!src) return;
      const was = { ...src };
      takeOne(D.main, src);
      if (!basic) give(D.side, was);
    }
    s.keep = true;
    changed();
    search();
  }

  // the left plate of a pool: how many cards are left, the colors that look only among them, the lands, build for me
  function poolPanel(L) {
    const n = poolCount();
    L.append(el("div", "lm-word lm-left", { left: "24px", top: "80px" }, `${n} ${n === 1 ? "card" : "cards"} left`));
    tag(L, "color", 28, 134);
    const t = Q.termIn(s.q, ["c"]);
    const have = t ? Q.letters(t.v).toUpperCase() : "";
    ["W", "U", "B", "R", "G", "C"].forEach((k, i) => {
      const on = k === "C" ? have === "C" : have.includes(k);
      mark(L, { cls: "m-pip", on, x: 26 + i * 40, y: 158, d: 30, fs: 18, ch: G[k], bg: `var(--pip-${k})`, label: "color " + COLOR[k],
        click: () => {
          const next = k === "C" ? (have === "C" ? "" : "C") : [..."WUBRG"].filter((x) => (x === k ? !have.includes(x) : have.includes(x))).join("");
          setQ(Q.rewrite(s.q, ["c"], next ? "c" + (t ? t.op : ":") + next.toLowerCase() : null));
        } });
    });
    tag(L, "lands", 28, 228);
    BASICS.forEach((name, i) => {
      const y = 254 + i * 52, k = "WUBRG"[i];
      const n2 = s.draft.main.filter((l) => l.name === name).reduce((a, l) => a + l.count, 0);
      const p = window.Table.pip(k, 34, "mpip");
      Object.assign(p.style, { position: "absolute", left: "30px", top: px(y) });
      p.setAttribute("aria-label", name);
      L.append(p);
      const less = el("button", "lm-step", { left: "86px", top: px(y - 12) }, "−");
      less.setAttribute("aria-label", `One ${name} less`);
      less.disabled = !n2;
      less.onclick = () => bump(name, -1, "main");
      const more = el("button", "lm-step", { left: "178px", top: px(y - 12) }, "+");
      more.setAttribute("aria-label", `One ${name} more`);
      more.onclick = () => bump(name, 1, "main");
      L.append(less, el("div", "lm-word lm-land" + (n2 ? " on" : ""), { left: px(n2 > 9 ? 132 : 140), top: px(y + 2) }, String(n2)), more);
    });
    L.append(button("Build it for me", 24, 536, "underlined", suggest));
    // a Commander draft: the commander, and what is wrong with the deck for it
    if (s.lim.commander) {
      const lead = s.view?.lead;
      if (lead) {
        commanderPlate(L, lead, 594, 26);
        const fault = window.Lead.problem(lead, s.draft.main);
        if (fault) L.append(el("div", "dk-badnote lm-fault", { left: "28px", top: "796px", width: "300px" }, fault));
      }
      return;
    }
    if (s.status) L.append(el("div", "dk-badnote", { left: "26px", top: "690px", width: "300px" }, s.status));
  }

  function suggest() {
    const l = s.lim;
    host.invoke("limited_suggest", { id: l.id }).then((d) => {
      if (s.lim !== l) return;
      s.draft.main = d.main;
      s.draft.side = d.side;
      s.draft.commander = d.commander;
      s.draft.name = d.name;
      changed();
      search();
    }).catch((e) => { s.status = String(e); paintPanel(); });
  }

  // the deck of a pool, or the picks of a draft, under the crack
  function limitedDeck(L, was) {
    const draft = drafting(), cmd = building() && s.lim.commander;
    // a Commander deck is counted with its commander or two, out of 60
    const n = draft ? s.lim.ev.picks.length : cmd ? s.view?.count ?? mainCount() : mainCount(), target = draft ? s.lim.ev.total : cmd ? 60 : 40;
    const short = !draft && (cmd ? window.Lead.outOfRange(n) : n < 40);
    const wrong = cmd && (!s.view?.lead || !!s.view.lead.problem);
    if (draft) L.append(el("div", "lm-word lm-heading", { left: "376px", top: "414px" }, "Your picks"));
    else L.append(el("div", "lm-word lm-event", { left: px(376 + nameWidth() + 14), top: "436px", maxWidth: px(990 - 376 - nameWidth() - 34), overflow: "hidden", textOverflow: "ellipsis" }, s.lim.event));
    const ways = el("div", "dk-ways", { left: "990px", top: "424px" });
    ways.setAttribute("role", "radiogroup");
    for (const [k, w] of [["mv", "Mana value"], ["type", "Type"]]) {
      const b = el("button", "dk-way" + (k === s.by ? " on" : ""), null, w);
      b.setAttribute("role", "radio");
      b.setAttribute("aria-checked", k === s.by ? "true" : "false");
      b.onclick = () => { s.by = k; s.stats.on = false; paintDeck(); };
      ways.append(b);
    }
    L.append(ways);
    const box = el("div", "dk-count" + (short ? " short" : ""), { left: "1236px", top: "404px" });
    box.setAttribute("aria-label", `${n} of ${target} cards`);
    box.append(el("span", "dk-count-n", null, String(n)), el("span", "dk-count-of", null, `/ ${target}`));
    L.append(box);
    if (!draft && s.lim.readied) waitingReady(L);
    else if (!draft) {
      const b = billet(s.lim.sideboard ? "Next game" : "Ready", 1174, 706, 264, 60, ready);
      if (cmd ? wrong : n < 40) { b.disabled = true; b.classList.add("not-yet"); }
      L.append(b);
    }
    if (!draft && s.lim.people) readyList(L);
    piles(L);
    if (s.stats.on) statsPlate(L);
    glide(L, was);
    tally(L);
  }

  // the close look in a pool: the deck's number of the card, with − and + to move one between the pool and the deck
  function limitedStepper(L, c) {
    const count = s.draft.main.filter((l) => l.name === c.name).reduce((n, l) => n + l.count, 0);
    const basic = BASICS.includes(c.name);
    const left = s.draft.side.filter((l) => l.name === c.name).reduce((n, l) => n + l.count, 0);
    const row = el("div", "dk-stepper", { left: "50px", top: "548px" });
    row.append(el("span", "dk-step-label", null, "Deck"));
    const less = el("button", "dk-step", null, "−");
    less.setAttribute("aria-label", "One back in the pool");
    less.disabled = !count;
    less.onclick = () => { bump(c.name, -1, "main"); paintLook(); };
    const more = el("button", "dk-step", null, "+");
    more.setAttribute("aria-label", "One more in the deck");
    more.disabled = !c.playable || (!basic && !left);
    more.onclick = () => { bump(c.name, 1, "main"); paintLook(); };
    row.append(less, el("div", "dk-step-n" + (count ? " on" : ""), { fontSize: px(84) }, String(count)), more);
    L.append(row);
  }

  // the deck is chosen: 40 cards at least
  function ready() {
    const l = s.lim;
    if (!l || (l.commander ? !s.view?.lead || s.view.lead.problem : mainCount() < 40)) return;
    clearTimeout(l.timer);
    if (l.sideboard) { nextGame(l); return; }
    host.invoke("limited_ready", { id: l.id, draft: s.draft }).then((view) => {
      if (s.lim !== l) return;
      // with friends the rounds begin when all are ready: the deck stays here until then
      if (view.phase === "build") {
        Object.assign(l, { people: view.people, readied: true });
        paintDeck();
        return;
      }
      s.lim = null;
      s.draft = null;
      l.api.ready(view);
    }).catch((e) => { s.status = String(e); paintPanel(); });
  }

  // a sideboard between two games: `api.ready` sends the deck and goes to the table
  function nextGame(l) {
    if (l.busy) return;
    l.busy = true;
    s.status = "";
    l.api.ready(s.draft).then(() => {
      if (s.lim === l) closeLimited();
    }).catch((e) => {
      l.busy = false;
      s.status = String(e);
      host.draw();
    });
  }

  function leaveLimited() {
    const l = s.lim;
    if (l.kind === "build" && !l.sideboard) {
      clearTimeout(l.timer);
      host.invoke("limited_deck", { id: l.id, draft: s.draft }).catch(() => {});
    }
    // an event with friends is left after a question, over what is in front of you
    if (l.api.asks) { l.api.leave(); return; }
    s.lim = null;
    s.draft = null;
    s.look = null;
    s.ask = null;
    l.api.leave();
  }

  // ---- keys ------------------------------------------------------------------------------------------------------

  function key(e) {
    if (!s.draft) { if (e.key === "Escape") { really(); return true; } return false; }
    if (s.lim && !s.look && e.key === "Escape" && !s.ask && !s.stats.on && !s.browse && e.target?.tagName !== "TEXTAREA" && e.target?.tagName !== "INPUT") { leave(); return true; }
    const typingIn = e.target?.tagName === "INPUT" || e.target?.tagName === "TEXTAREA";
    if (s.ask) {
      if (e.key === "Escape") { s.ask = null; nodes.over?.replaceChildren(); return true; }
      if (e.key === "Enter") { const a = s.ask; s.ask = null; a.go(); return true; }
      return true;
    }
    // its boxes and buttons take the other keys themselves
    if (s.advice && !s.look) {
      if (e.key === "Escape") { closeAdvice(); return true; }
      return false;
    }
    if (s.adv) {
      if (e.key === "Escape") { closeAdvanced(); return true; }
      if (e.key === "Enter") { applyAdvanced(); return true; }
      return false;
    }
    if (s.look) {
      if (e.key === "Escape") { closeLook(); return true; }
      return false;
    }
    if (s.imp) {
      if (e.key === "Escape") { s.imp = null; host.draw(); return true; }
      return false;
    }
    const find = (e.key === "/" && !typingIn) || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f");
    if (find) {
      nodes.query?.focus();
      nodes.query?.setSelectionRange(nodes.query.value.length, nodes.query.value.length);
      return true;
    }
    if (e.key === "Escape") {
      if (s.types) { s.types = false; paintDeck(); return true; }
      if (s.armed != null) { disarm(); return true; }
      if (e.target === nodes.query) {
        const base = startQuery();
        if (s.q.trim() !== base.trim()) setQ(base); else nodes.query.blur();
        return true;
      }
      if (typingIn) { e.target.blur(); return true; }
      if (s.stats.on) { toggleStats(); return true; }
      if (s.up.on) { s.up.on = false; paintDeck(); return true; }
      if (s.browse) { setBrowse(false); return true; }
      leave();
      return true;
    }
    return false;
  }

  window.addEventListener("paste", pasted);

  window.Cube.attach({
    s, el, px, host: () => host, card, badge, ember, word, billet, check, paintDeck, paintResults, paintPanel, lookOr, lookAt, cardOf,
    statsPlate, tally, dirty, strip, G, GLYPH, DIGIT,
  });

  return { open, openDraft, openBuild, openCube, draw, key, dropped, pushed, closeLimited, limited, state: s };
})();
