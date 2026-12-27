// Draft and sealed: what to open (packs lying on the steel), and the three rounds. The draft itself and the deck that is
// built from the pool are screens of the deck builder (decks.js, `openDraft` and `openBuild`); this opens them and takes
// what they hand back. Places and sizes are in limited.css, colors and fonts in the skin; the events are the app's
// (src/limited/hub.rs).
"use strict";

window.Limited = (() => {
  const { el, px } = window.Table;
  const M = window.Motion;

  // how far a line wanders from its course is the skin's: none for a straight line
  const JAG = [-5, 9, -7, 6, -10, 8, -4, 10, -8, 5, -6, 7, -9, 4, 8, -5, 6].map(window.Skin.lines.jag);
  const crackPts = (y0, rise) => {
    const pts = [], [c, k] = window.Skin.lines.crack(y0, rise / 1440, 1440);
    for (let x = -20, i = 0; x <= 1470; x += 90, i += 1) pts.push([x, c - x * k + (i ? JAG[i % JAG.length] : 0)]);
    return pts;
  };
  const NUMBER = ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
  const TILT = [-2, 1, -0.6, 1.6, -1.2, 0.8, -1.6, 1.2];
  const SLOTS = 8;
  const ORDINAL = ["", "1st", "2nd", "3rd", "4th", "5th", "6th", "7th", "8th"];

  const m = {
    // what is shown: the packs to open, or the rounds of an event
    screen: "start",
    home: null,
    tab: "sets", q: "", first: 0, pick: 0, kind: "draft", pod: 8,
    others: false, status: "", opening: false,
    // the start screen chooses what a table with friends opens
    hosting: false,
    // the packs of a mix: the code of a set, or null for a random one; and the place that the next one goes to
    mix: { draft: [null, null, null], sealed: [null, null, null, null, null, null] }, cur: 0,
    rounds: null,
    // pictures of packs: "ok", "none" (there is none), by key
    art: new Map(),
  };
  let host = null;
  let typing = 0;

  // ---- going between the screens ------------------------------------------------------------------------------------

  // the first thing: what can be opened and what waits
  function open(h, hosting = false) {
    host = h;
    window.Menus.state.screen = "limited";
    m.screen = "start";
    m.hosting = hosting;
    m.opening = false;
    m.status = "";
    m.others = false;
    host.draw();
    refresh();
  }

  function refresh() {
    host.invoke("limited_home").then((home) => {
      m.home = home;
      if (m.want) wanted();
      if (m.screen === "start" && window.Menus.state.screen === "limited") host.draw();
    }).catch((e) => { m.status = String(e); host.draw(); });
  }

  // the cube that was edited is the one chosen on the Cubes tab
  function wanted() {
    const at = visible().findIndex((p) => p.id === m.want);
    m.want = null;
    if (at < 0) return;
    m.pick = at;
    // the hollow of a new cube is the first place
    m.first = at + 1 < SLOTS ? 0 : at + 2 - SLOTS;
  }

  function cubesBack(id) {
    window.Menus.state.screen = "limited";
    m.screen = "start";
    m.tab = "cubes";
    m.q = "";
    m.first = 0;
    m.pick = 0;
    m.want = id;
    m.status = "";
    host.draw();
    refresh();
  }

  function back() {
    if (window.Menus.room.event()) { leaveEvent(); return; }
    window.Menus.state.screen = "limited";
    m.screen = "start";
    m.others = false;
    m.status = "";
    host.draw();
    refresh();
  }

  // ---- an event with friends ---------------------------------------------------------------------------------------

  // what the app said of it last (the `limited` event), and whether its screen is being fetched
  let live = null;
  let following = false;
  let stale = false;

  // to the screen of the event as it is now: the draft, the deck or the rounds
  function follow(h) {
    host = h;
    if (!live) return;
    // it changed while its screen was fetched: fetched again
    if (following) { stale = true; return; }
    following = true;
    stale = false;
    host.invoke("limited_open", { id: live.id }).then((view) => {
      following = false;
      // out of the event, or a match has begun since
      if (!live || !host.ui.screen) return;
      if (stale) { follow(host); return; }
      host.ui.screen = "main";
      if (view.phase !== "draft" && view.phase !== "build") window.Menus.state.screen = "limited";
      go(view);
    }).catch((e) => { following = false; m.status = String(e); host.draw(); });
  }

  // what is in front of you, as it is now. Answers can overtake each other: only the last one asked for counts
  let asked = 0;
  function look(id) {
    const n = ++asked;
    host.invoke("limited_open", { id }).then((view) => { if (n === asked) window.Decks.pushed(view); }).catch(() => {});
  }

  // out of the event, asked first: it is out of the room
  function leaveEvent() {
    const isHost = window.Menus.room.host();
    const leave = () => { live = null; window.Menus.room.leave(); };
    if (live?.phase === "over" && !isHost) { leave(); return; }
    const stay = () => { if (window.Menus.state.screen === "decks" && !window.Decks.limited()) follow(host); else host.draw(); };
    host.ui.question = { text: window.Online.leaveText(isHost, true), yes: isHost ? "Close it" : "Leave it", no: "Stay", go: leave, nogo: stay };
    host.draw();
  }

  function where(h, id) {
    const screen = window.Menus.state.screen;
    if (h.ui.watching) return "watching";
    if (!h.ui.screen) return "table";
    if (screen === "decks") return window.Decks.limited() === id ? "deck" : "elsewhere";
    if (screen === "limited") return m.screen === "rounds" && m.rounds?.id === id ? "rounds" : "room";
    return screen === "setup" || screen === "online" ? "room" : "elsewhere";
  }

  // the app says something of an event: of one with friends, or that a match between computers is in
  function pushed(h, p) {
    if (!p?.online) { updated(); return; }
    host = h;
    const fresh = live?.id !== p.id;
    if (!p.watch_over) live = p;
    switch (window.Online.eventStep(p, where(h, p.id), fresh)) {
      case "unwatch": h.stopWatching(); break;
      // a match of yours has begun: the table takes over
      case "match":
        window.Decks.closeLimited();
        h.ui.question = null;
        h.ui.watching = null;
        m.screen = "rounds";
        m.rounds = null;
        window.Menus.state.screen = "limited";
        // at once: what is said of the event while the table opens does not lead away from it
        h.ui.screen = null;
        // gone back to a match that is on: its table is there already, or comes by itself
        if (p.back) { h.draw(); break; }
        h.play(p.id).catch((e) => { m.status = String(e); h.draw(); });
        break;
      // nothing to wait for at an empty table
      case "table":
        if (!p.playing && !h.ui.board && !h.ui.over) { h.ui.screen = "main"; toRounds(h, p.id); } else h.draw();
        break;
      case "deck": look(p.id); break;
      case "rounds": updated(); break;
      case "follow": follow(h); break;
      default: break;
    }
  }

  function forget() { live = null; window.Decks.closeLimited(); }

  // an event as the app says it is: its draft, its deck, or its rounds
  function go(view) {
    m.status = "";
    if (view.phase === "draft") window.Decks.openDraft(host, view, { over: go, leave: back, asks: window.Menus.room.event(), again: () => look(view.id) });
    else if (view.phase === "build") build(view.id, false);
    else showRounds(view);
  }

  // a cube to edit: a new one, or the chosen one (a built-in cube is opened as a copy)
  function editCube(p) {
    host.invoke("cube_open", { id: p?.id ?? null, copy: false }).then((draft) => {
      window.Decks.openCube(host, draft, { leave: cubesBack, draft: go });
    }).catch((e) => { m.status = String(e); host.draw(); });
  }

  // a cube of yours goes to the Trash; the list is drawn again where it was, and the one that took its place is chosen
  function deleteCube(p) {
    host.invoke("cube_delete", { id: p.id }).then(() => host.invoke("limited_home")).then((home) => {
      m.home = home;
      m.status = "";
      host.draw();
    }).catch((e) => { m.status = String(e); host.draw(); refresh(); });
  }

  function build(id, started) {
    host.invoke("limited_build", { id }).then((data) => {
      window.Decks.openBuild(host, data, { ready: showRounds, leave: () => (started ? toRounds(host, id) : back()), asks: !started && window.Menus.room.event() });
    }).catch((e) => { m.status = String(e); window.Menus.state.screen = "limited"; host.draw(); });
  }

  // between two games of a match: the deck as it was played last, in the builder. Nothing of the event changes with it
  function sideboard(h, id) {
    host = h;
    const over = h.ui.over;
    h.invoke("limited_sideboard", { id }).then((data) => {
      // another game has begun since it was asked for
      if (h.ui.over !== over || h.ui.screen) return;
      const friends = window.Menus.room.event(), screen = window.Menus.state.screen;
      h.ui.screen = "main";
      window.Decks.openBuild(h, { ...data, people: null, ready: false }, {
        sideboard: true,
        leave: () => { window.Menus.state.screen = screen; h.ui.screen = null; h.draw(); },
        ready: (draft) => h.nextWith(() => h.invoke("limited_sideboard_go", { id, draft }), friends ? "Waiting for the next game…" : "Shuffling…", friends),
      });
    }).catch((e) => { h.ui.status = String(e); h.draw(); });
  }

  function showRounds(view) {
    window.Menus.state.screen = "limited";
    m.screen = "rounds";
    m.rounds = view;
    m.status = "";
    host.draw();
  }

  // the rounds of an event, from the app (also from the end of a match)
  function toRounds(h, id) {
    host = h;
    window.Menus.state.screen = "limited";
    m.screen = "rounds";
    if (m.rounds?.id !== id) m.rounds = null;
    host.draw();
    return host.invoke("limited_rounds", { id }).then((view) => { m.rounds = view; if (m.screen === "rounds") host.draw(); }).catch((e) => { m.status = String(e); host.draw(); });
  }

  // the app says a match between computers is in
  function updated() {
    if (!host || window.Menus.state.screen !== "limited" || m.screen !== "rounds" || !m.rounds) return;
    const n = ++asked;
    host.invoke("limited_rounds", { id: m.rounds.id }).then((view) => { if (n !== asked) return; m.rounds = view; if (m.screen === "rounds" && window.Menus.state.screen === "limited") host.draw(); }).catch(() => {});
  }

  // ---- small pieces ------------------------------------------------------------------------------------------------

  const word = (text, x, y, cls, style = {}) => el("div", "mword " + (cls ?? ""), { left: px(x), top: px(y), ...style }, text);

  function button(text, x, y, cls, onclick, style = {}) {
    const b = el("button", "mbutton " + (cls ?? ""), { left: px(x), top: px(y), ...style }, text);
    if (onclick) b.onclick = onclick;
    return b;
  }

  // the molten billet, hugging its word, at the right of the place kept for it
  function billet(text, x, y, w, size, onclick) {
    const room = Math.round((w * 136) / 268);
    let f = window.Skin.fit(text, size);
    while (f.w > w && size > 30) { size -= 2; f = window.Skin.fit(text, size); }
    const bw = Math.min(f.w, w), bh = f.h;
    const b = el("button", "billet", { left: px(x + w - bw), top: px(y + (room - bh) / 2), width: px(bw), height: px(bh), fontSize: px(size), lineHeight: px(bh) });
    b.insertAdjacentHTML("beforeend", window.Skin.billet(bw, bh));
    b.append(el("span", null, null, text));
    if (onclick) b.onclick = onclick;
    return b;
  }

  // a word that is a button: `on` is the one chosen
  function link(text, x, y, size, o = {}) {
    const b = el("button", "lm-link" + (o.on ? " on" : "") + (o.goth ? " goth" : "") + (o.plain ? " plain" : ""), { left: px(x), top: px(y), fontSize: px(size) }, text);
    if (o.label) b.setAttribute("aria-label", o.label);
    if (o.tf) b.style.transform = o.tf;
    b.setAttribute("aria-pressed", o.on ? "true" : "false");
    if (!o.on || o.click) b.onclick = o.click;
    return b;
  }

  function slab(stage, H, hotTo) {
    const hot = H.filter((p) => p[0] <= hotTo);
    stage.append(window.Steel(window.Skin.slab({
      crack: H, glows: hot.length > 1 ? [{ pts: hot, w: 40, o: 0.55 }] : [], warm: hot.length > 1 ? hot : undefined,
      hot: hot.length > 2 ? hot.slice(0, -1) : undefined, white: hot.length > 3 ? hot.slice(0, -2) : undefined,
    })));
    stage.lastChild.classList.add("svg-layer");
  }

  // an event by its name: what was opened, and how it is played
  const full = (e) => `${e.name} ${e.kind === "Draft" ? "draft" : "sealed"}`;

  const ctxOf = (layer) => ({ layer, lit: new Map(), at: new Map(), picture: host.picture });

  // ---- what to open ------------------------------------------------------------------------------------------------

  const tabOf = (p) => (p.kind === "cube" ? "cubes" : p.kind === "full" || p.kind === "chaos" ? "chaos" : "sets");

  // a pack of some set that nobody knows before it is opened
  const RANDOM = { id: "random", kind: "random", name: "Random", code: null, draft: true, sealed: true, maxPod: 8, maxSealed: 8 };
  const mixing = () => m.tab === "mix";
  // the Commander tab has the sets that are made to be drafted for it, and only drafts them; they are among the sets too
  const kindNow = () => (m.tab === "commander" ? "draft" : m.kind);
  const inTab = (p) => (m.tab === "commander" ? p.commander && p.draft : tabOf(p) === m.tab);
  const setOf = (code) => (m.home?.products ?? []).find((p) => p.kind === "set" && p.code === code) ?? RANDOM;

  function visible() {
    const q = m.q.trim().toLowerCase();
    if (mixing()) {
      return [RANDOM, ...(m.home?.products ?? []).filter((p) => p.kind === "set" && can(p))]
        .filter((p) => !q || p.name.toLowerCase().includes(q) || (p.code ?? "").toLowerCase().includes(q));
    }
    return (m.home?.products ?? []).filter((p) => inTab(p) && (!q || p.name.toLowerCase().includes(q) || (p.code ?? "").toLowerCase().includes(q)));
  }

  const chosen = (list = visible()) => list[Math.min(m.pick, list.length - 1)] ?? null;
  const can = (p, kind = kindNow()) => (kind === "draft" ? p.draft : p.sealed);
  // the most players: a cube can have too few cards for eight, and sooner for sealed
  const maxOf = (p) => (kindNow() === "sealed" ? p.maxSealed ?? 8 : p.maxPod);
  const podOf = (p) => Math.max(2, Math.min(m.pod, maxOf(p)));

  // a booster: crimped at both ends, the art of the set on its front (a drawn foil while there is none)
  function pack(p, slot, on) {
    const w = on ? 172 : 140;
    return booster(p, 62 + slot * 168 - (on ? 16 : 0), (on ? 168 : 204) - slot * 4, w, TILT[slot % TILT.length], on);
  }

  function booster(p, x, y, w, tilt, on) {
    const h = Math.round(w * 1.55);
    const turn = `rotate(${window.Table.turned(tilt)}deg)`;
    const b = el("button", "lm-pack" + (on ? " on" : ""), { left: px(x), top: px(y), width: px(w), height: px(h), transform: turn });
    b.dataset.turn = turn;
    b.setAttribute("aria-label", p.name);
    b.setAttribute("aria-pressed", on ? "true" : "false");
    const random = p === RANDOM;
    const foil = window.Skin.foil(random ? null : p.code ?? p.id);
    b.insertAdjacentHTML("beforeend", window.Skin.pack(foil));
    const art = el("div", "lm-art");
    art.style.setProperty("--foil", foil);
    if (random) { art.classList.add("random"); art.style.fontSize = px(Math.round(w * 0.56)); art.textContent = "?"; }
    b.append(art);
    if (p.art) {
      const state = m.art.get(p.art);
      const url = host.picture(p.art);
      if (state === "ok") art.style.backgroundImage = `url("${url}")`;
      else if (!state) {
        const img = new Image();
        img.onload = () => { m.art.set(p.art, "ok"); art.style.backgroundImage = `url("${url}")`; };
        img.onerror = () => m.art.set(p.art, "none");
        img.src = url;
      }
    }
    const code = random || p.own ? "" : p.code ?? p.name.split(" ").map((x) => x[0]).join("").slice(0, 5).toUpperCase();
    b.append(el("span", "lm-code", { fontSize: px(Math.round(w * (code.length > 4 ? 0.143 : 0.178))) }, code));
    b.append(el("span", "lm-pname", { fontSize: px(Math.round(w * 0.113 * (p.name.length > 24 ? 0.8 : 1) * 10) / 10) }, p.name));
    return b;
  }

  const crackAt = (x) => { const [c, k] = window.Skin.lines.crack(560, 46 / 1440, 1440); return c - x * k; };

  // the hollow of a new cube, at the front of the row of cubes
  function hollow(slot) {
    const b = el("button", "hollow lm-new", { left: px(62 + slot * 168), top: px(204 - slot * 4), width: "140px", height: "217px" });
    b.setAttribute("aria-label", "New cube");
    b.append(el("span", "lm-new-plus", null, "+"), el("span", "lm-new-word", null, "New cube"));
    b.onclick = () => editCube(null);
    return b;
  }

  function drawStart(stage) {
    const list = visible();
    // on the Cubes tab the hollow of a new cube is the first place of the row, and goes along with it
    const lead = m.tab === "cubes" && !mixing() ? 1 : 0, places = list.length + lead;
    m.pick = Math.max(0, Math.min(m.pick, list.length - 1));
    m.first = Math.max(0, Math.min(m.first, Math.max(0, places - SLOTS)));
    const p = chosen(list);
    slab(stage, crackPts(560, 46), 400);
    const layer = el("div", "layer menus lm");
    stage.append(layer);
    layer.append(el("h2", "engraved lm-heading lm-start", { left: "50px", top: "34px" }, m.hosting ? "With friends" : "Draft and Sealed"));
    const tabs = el("div", "lm-tabs");
    for (const [k, t] of [["sets", "Sets"], ["commander", "Commander"], ["cubes", "Cubes"], ["chaos", "Chaos"], ["mix", "Mix"]]) {
      tabs.append(link(t, 0, 0, 25, { on: k === m.tab, click: () => { m.tab = k; m.first = 0; m.pick = 0; m.status = ""; host.draw(); } }));
    }
    layer.append(tabs);
    // the search
    layer.append(el("div", "dk-qwell lm-find", { left: "1080px", top: "40px", width: "308px", height: "52px" }));
    layer.insertAdjacentHTML("beforeend", window.Skin.glass(26, "dk-glass", "left:1092px;top:51px"));
    const input = el("input", "dk-query lm-input", { left: "1128px", top: "48px", width: "254px", height: "36px" });
    input.setAttribute("aria-label", "Find a set");
    input.placeholder = m.tab === "sets" || m.tab === "commander" || mixing() ? "Find a set" : m.tab === "cubes" ? "Find a cube" : "Find";
    input.spellcheck = false;
    input.value = m.q;
    input.oninput = () => {
      m.q = input.value;
      clearTimeout(typing);
      typing = setTimeout(() => { m.first = 0; m.pick = 0; m.refocus = true; host.draw(); }, 160);
    };
    layer.append(input);
    if (m.refocus) { m.refocus = false; setTimeout(() => { input.focus(); input.setSelectionRange(input.value.length, input.value.length); }, 0); }
    // the packs: only those that show are drawn, and only they ask for their pictures
    const row = el("div", "lm-row");
    for (let slot = 0; slot < SLOTS && m.first + slot < places; slot += 1) {
      const place = m.first + slot, at = place - lead;
      if (at < 0) { row.append(hollow(slot)); continue; }
      const q = list[at], node = pack(q, slot, !mixing() && at === m.pick);
      node.onclick = () => {
        if (mixing()) { lay(q, node); return; }
        m.pick = at;
        if (!can(q) && can(q, m.kind === "draft" ? "sealed" : "draft")) m.kind = m.kind === "draft" ? "sealed" : "draft";
        host.draw();
      };
      row.append(node);
    }
    layer.append(row);
    if (!list.length) layer.append(word(m.home ? "Nothing like that" : m.status || "Looking for packs…", lead ? 232 : 64, 260, "dim big-word"));
    row.addEventListener("wheel", (e) => {
      const d = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
      if (Math.abs(d) < 4) return;
      e.preventDefault();
      scroll(d > 0 ? 1 : -1, places);
    }, { passive: false });
    if (m.first + SLOTS < places) layer.append(link("›", 1396, 270, 72, { goth: true, plain: true, label: "More", click: () => scroll(SLOTS - 1, places) }));
    if (m.first > 0) layer.append(link("‹", 6, 270, 72, { goth: true, plain: true, label: "Back along the row", click: () => scroll(-(SLOTS - 1), places) }));
    // what is chosen can be changed: a cube is edited under its pack
    if (lead && p) {
      const slot = m.pick + lead - m.first;
      if (slot >= 0 && slot < SLOTS) {
        const y = 446 - (slot - 1) * 4, mid = 132 + slot * 168;
        // a cube of yours can be deleted: both words sit centered under its pack
        if (p.own) {
          layer.append(link("Edit", mid - 70, y, 25, { click: () => editCube(p) }));
          layer.append(link("Delete", mid, y, 25, { click: () => window.Menus.ask(`Delete ${p.name}?`, "Delete", "Keep", () => deleteCube(p)) }));
        } else layer.append(link("Edit", 62 + slot * 168 + 40, y, 25, { click: () => editCube(p) }));
      }
    }
    // draft or sealed, along the crack
    const draft = kindNow() === "draft";
    layer.append(link("Draft", 60, crackAt(60) + 18, draft ? 62 : 40, { goth: true, on: draft, tf: `rotate(${-1.8 * window.Skin.lines.lean}deg)`, click: () => { m.kind = "draft"; m.cur = 0; host.draw(); } }));
    if (m.tab !== "commander") layer.append(link("Sealed", draft ? 226 : 180, crackAt(226) + (draft ? 32 : 14), draft ? 40 : 62, { goth: true, on: !draft, tf: `rotate(${-1.8 * window.Skin.lines.lean}deg)`, click: () => { m.kind = "sealed"; m.cur = 0; host.draw(); } }));
    if (p || mixing()) {
      const n = mixing() ? m.mix[m.kind].length : draft ? p.draftPacks : p.sealedPacks;
      layer.append(word(`${NUMBER[n] ?? n} ${n === 1 ? "pack" : "packs"}`, 64, 662, "lm-note"));
    }
    layer.append(word(m.hosting ? "seats" : "players", 250, 662, "lm-note"));
    const maxPod = mixing() ? Math.min(...m.mix[m.kind].map((c) => maxOf(setOf(c)))) : p ? maxOf(p) : 8;
    const pod = Math.max(2, Math.min(m.pod, maxPod));
    const less = link("−", 344, 628, 54, { goth: true, plain: true, label: "One less", click: () => { m.pod = Math.max(2, pod - 1); host.draw(); } });
    const more = link("+", 432, 628, 54, { goth: true, plain: true, label: "One more", click: () => { m.pod = Math.min(maxPod, pod + 1); host.draw(); } });
    less.classList.add("lm-step");
    more.classList.add("lm-step");
    if (pod <= 2) less.disabled = true;
    if (pod >= maxPod) more.disabled = true;
    layer.append(less, el("div", "mword lm-pod", { left: px(pod > 9 ? 380 : 390), top: "640px" }, String(pod)), more);
    // what waits: the newest unfinished event
    const ev = m.hosting ? null : m.home?.events?.[0];
    if (mixing()) mixPlaces(layer);
    else if (ev) {
      const ctx = ctxOf(layer);
      ev.recent.forEach((c, i) => {
        const e = window.Table.card({ name: c.name, cost: c.cost, types: c.types, colors: c.colors, img: c.img }, 92, { x: 600 + i * 42, y: 628 - i * 3, turn: [-6, 3, 10][i], upright: true, bare: true }, ctx);
        e.classList.add("dk-card");
      });
      layer.append(word(full(ev), 790, 648, "lm-event-name"));
      layer.append(word(ev.label, 792, 686, "lm-note lm-label"));
      layer.append(link("Go on", 788, 714, 25, { click: () => host.invoke("limited_open", { id: ev.id }).then(go).catch((e) => { m.status = String(e); host.draw(); }) }));
      if (m.home.events.length > 1) layer.append(link("others", 880, 722, 19, { plain: true, click: () => { m.others = !m.others; host.draw(); } }));
    }
    if (m.status && list.length) layer.append(word(m.status, 260, 846, "ember small"));
    const open = billet(m.hosting ? "Host" : "Open", 1120, 694, 280, 72, openIt);
    if (!(mixing() ? m.home : p && can(p)) || m.opening) { open.disabled = true; open.classList.add("not-yet"); }
    layer.append(open);
    layer.append(button("Back", 22, 838, "corner", leaveStart));
    if (m.others) others(layer);
  }

  function leaveStart() {
    if (m.hosting) { m.hosting = false; window.Menus.room.open(); return; }
    window.Menus.state.screen = "main";
    host.draw();
  }

  // a mix: a hollow in the steel for each pack, and the pack that is opened from it; one is lit, where the next goes
  function mixPlaces(layer) {
    const packs = m.mix[m.kind], many = packs.length > 3;
    const w = many ? 82 : 128, step = many ? 104 : 168, x0 = many ? 494 : 560, y = many ? 626 : 600, h = Math.round(w * 1.55);
    packs.forEach((code, i) => {
      const x = x0 + i * step, on = i === m.cur, p = setOf(code);
      layer.append(el("div", "lm-hole" + (on ? " on" : ""), { left: px(x - 7), top: px(y - 7), width: px(w + 14), height: px(h + 14) }));
      const b = booster(p, x, y, w, 0, false);
      b.classList.add("lm-place");
      b.classList.toggle("lit", on);
      b.setAttribute("aria-label", `Pack ${i + 1}: ${p.name}`);
      b.setAttribute("aria-pressed", on ? "true" : "false");
      b.onclick = () => { m.cur = i; host.draw(); };
      layer.append(b, el("div", "mword lm-placen" + (on ? " on" : ""), { left: px(x - 7), top: px(y + h + 20), width: px(w + 14) }, many ? String(i + 1) : `pack ${i + 1}`));
    });
  }

  // a set is laid in the lit place, and the next place is lit
  function lay(p, node) {
    const packs = m.mix[m.kind], i = m.cur, at = M.on() ? M.rect(node) : null;
    packs[i] = p === RANDOM ? null : p.code;
    m.cur = (i + 1) % packs.length;
    host.draw();
    const to = document.querySelectorAll("#stage .lm-place")[i];
    if (at && to) M.flight(node, at, M.place(to), { time: 200 });
  }

  // the other events that wait, newest first
  function others(layer) {
    const box = el("div", "lm-others more-list", { left: "788px", top: "300px" });
    for (const ev of m.home.events.slice(1)) {
      const row = el("div", "lm-other");
      const b = el("button", "format", null, `${full(ev)} · ${ev.label}`);
      b.onclick = () => host.invoke("limited_open", { id: ev.id }).then(go).catch((e) => { m.status = String(e); host.draw(); });
      const x = el("button", "leave", null, "×");
      x.setAttribute("aria-label", `Forget ${ev.name}`);
      x.onclick = () => host.invoke("limited_delete", { id: ev.id }).then(() => { refresh(); }).catch(() => {});
      row.append(b, x);
      box.append(row);
    }
    layer.append(box);
  }

  function scroll(by, count) {
    const first = Math.max(0, Math.min(m.first + by, Math.max(0, count - SLOTS)));
    if (first === m.first) return;
    m.first = first;
    host.draw();
  }

  // the packs go: the chosen one tears open (a little up, and gone) while the app opens them all
  function openIt() {
    const p = mixing() ? RANDOM : chosen(), packs = mixing() ? m.mix[m.kind] : null;
    if (!m.home || !p || !can(p) || m.opening) return;
    m.opening = true;
    const pod = packs ? Math.max(2, Math.min(m.pod, ...packs.map((c) => maxOf(setOf(c))))) : podOf(p);
    // with friends: a table is opened, not the packs
    if (m.hosting) { m.opening = false; window.Menus.room.hostDraft({ draft: kindNow() === "draft", product: packs ? "mix" : p.id, packs, pod }); return; }
    for (const node of document.querySelectorAll(packs ? "#stage .lm-place" : "#stage .lm-pack.on")) M.go(node, [{ transform: node.dataset.turn }, { transform: `${node.dataset.turn} translateY(-30px) scale(1.18)`, opacity: 0.1 }], 230, { kind: "tear" });
    host.invoke("limited_start", { draft: kindNow() === "draft", product: packs ? "mix" : p.id, packs, pod }).then((view) => { m.opening = false; go(view); }).catch((e) => { m.opening = false; m.status = String(e); host.draw(); });
  }

  // ---- the rounds --------------------------------------------------------------------------------------------------

  const COLUMNS = [60, 500, 940];
  const rec = (s) => `${s.won}\u2013${s.lost}${s.drawn ? `\u2013${s.drawn}` : ""}`;

  function drawRounds(stage) {
    const v = m.rounds;
    if (v?.pods) { drawTables(stage); return; }
    if (v?.online) { drawFriends(stage); return; }
    slab(stage, crackPts(470, 40), v ? (v.over ? 1500 : COLUMNS[Math.min(2, v.round - 1)] + 200) : 0);
    const layer = el("div", "layer menus lm");
    stage.append(layer);
    if (!v) { layer.append(word(m.status || "…", 60, 400, "dim big-word")); layer.append(button("Back", 22, 838, "corner", back)); return; }
    layer.append(el("h2", "engraved lm-heading lm-start", { left: "50px", top: "34px" }, full(v)));
    const at = (x) => { const [c, k] = window.Skin.lines.crack(470, 40 / 1440, 1440); return c - x * k; };
    // the rounds along the crack: molten up to the one that is played
    COLUMNS.forEach((x, i) => {
      const r = i + 1, now = !v.over && r === v.round, past = r < v.round || (v.over && r <= v.round);
      layer.append(el("div", "mword lm-round" + (now ? " now" : past ? " past" : ""), { left: px(x), top: px(at(x) + (now ? 20 : 26)), fontSize: px(now ? 54 : 34), transform: `rotate(${-1.6 * window.Skin.lines.lean}deg)` }, `Round ${r}`));
    });
    // everybody's matches, over their round
    v.rounds.forEach((r, i) => {
      const x = COLUMNS[i];
      r.matches.forEach((mt, k) => {
        const y = 168 + k * 62;
        const a = v.seats[mt.a], b = mt.b == null ? null : v.seats[mt.b];
        const aWon = mt.done && mt.wins[0] > mt.wins[1], bWon = mt.done && mt.wins[1] > mt.wins[0];
        layer.append(el("div", "mword lm-seatname" + (mt.a === 0 ? " me" : "") + (aWon || mt.a === 0 ? " won" : ""), { left: px(x), top: px(y) }, a));
        if (b == null) { layer.append(el("div", "mword lm-seatname bye", { left: px(x + 112), top: px(y + 4) }, "bye")); return; }
        layer.append(el("div", "mword lm-seatname" + (mt.b === 0 ? " me" : "") + (bWon || mt.b === 0 ? " won" : ""), { left: px(x + 252), top: px(y) }, b));
        for (let g = 0; g < 2; g += 1) {
          for (const [side, off] of [[0, 112], [1, 196]]) {
            const d = el("div", "lm-stud small" + (g < mt.wins[side] ? " hot" : ""), { left: px(x + off + g * 24), top: px(y + 7), width: "17px", height: "17px" });
            d.setAttribute("role", "img");
            d.setAttribute("aria-label", g < mt.wins[side] ? "a game won" : "no game");
            layer.append(d);
          }
        }
      });
    });
    if (v.over) finish(layer, v); else yourMatch(layer, v);
    standings(layer, v);
    layer.append(button("Back", 22, 838, "corner", back));
    if (m.status) layer.append(word(m.status, 260, 846, "ember small"));
  }

  // ---- the rounds with friends --------------------------------------------------------------------------------------

  // a long name in the big gothic letters: smaller, so that it stays in its place
  const sized = (text, room, most) => Math.min(most, Math.floor(room / (0.5 * Math.max(1, [...text].length))));

  // the same three rounds; a match is two lines, so that two names of any length fit over each other
  function drawFriends(stage) {
    const v = m.rounds, you = v.you ?? 0;
    slab(stage, crackPts(470, 40), v.over ? 1500 : COLUMNS[Math.max(0, Math.min(2, v.round - 1))] + 200);
    const layer = el("div", "layer menus lm");
    stage.append(layer);
    layer.append(el("h2", "engraved lm-heading lm-start", { left: "50px", top: "34px" }, full(v)));
    const at = (x) => { const [c, k] = window.Skin.lines.crack(470, 40 / 1440, 1440); return c - x * k; };
    COLUMNS.forEach((x, i) => {
      const r = i + 1, now = !v.over && r === v.round, past = r < v.round || (v.over && r <= v.round);
      layer.append(el("div", "mword lm-round" + (now ? " now" : past ? " past" : ""), { left: px(x), top: px(at(x) + (now ? 20 : 26)), fontSize: px(now ? 54 : 34), transform: `rotate(${-1.6 * window.Skin.lines.lean}deg)` }, `Round ${r}`));
    });
    const nameOf = (seat) => (seat === you ? "You" : v.seats[seat]);
    const has = (list, seat) => (list ?? []).includes(seat);
    v.rounds.forEach((r, i) => {
      const x = COLUMNS[i];
      r.matches.forEach((mt, k) => {
        const y = 118 + k * 72, seats = mt.b == null ? [mt.a] : [mt.a, mt.b];
        seats.forEach((seat, side) => {
          const won = mt.done && mt.wins[side] > mt.wins[1 - side];
          if (mt.b != null) for (let g = 0; g < 2; g += 1) {
            // the studs of a match won, as under a name in the room: every skin lights them
            const d = el("div", "stud wins" + (g < mt.wins[side] ? " on" : ""), { left: px(x + g * 22), top: px(y + side * 30 + 4), width: "16px", height: "16px" });
            d.setAttribute("role", "img");
            d.setAttribute("aria-label", g < mt.wins[side] ? "a game won" : "no game");
            layer.append(d);
          }
          layer.append(el("div", "mword lm-seatname fr-match" + (seat === you ? " me" : "") + (won || seat === you ? " won" : ""), { left: px(x + 52), top: px(y + side * 30) }, nameOf(seat)));
        });
        if (mt.b == null) layer.append(el("div", "mword lm-seatname bye", { left: px(x + 52), top: px(y + 34) }, "bye"));
        if (mt.watch) {
          const b = link("Watch", x + 342, y + 12, 22, { click: () => watch(mt) });
          b.setAttribute("aria-label", `Watch ${v.seats[mt.a]} against ${v.seats[mt.b]}`);
          layer.append(b);
        }
      });
    });
    if (v.over) finish(layer, v); else friendMatch(layer, v);
    const x = v.over ? 850 : 770;
    layer.append(word("standings", x - 2, 588, "lm-note"));
    v.standings.forEach((s, i) => {
      const me = s.seat === you ? " me" : "", y = px(618 + i * 27);
      layer.append(el("div", "mword lm-stand fr-stand" + me, { left: px(x), top: y }, nameOf(s.seat)));
      layer.append(el("div", "mword lm-stand rec" + me, { left: px(x + 208), top: y }, rec(s)));
      standing(layer, v, s.seat, x, 618 + i * 27);
    });
    layer.append(button("Leave", 22, 838, "corner", back));
    if (m.status) layer.append(word(m.status, 260, 846, "ember small"));
  }

  // your own match of the round: to be played, or how it went; who you wait for
  function friendMatch(layer, v) {
    const mine = v.mine, top = v.deck.top;
    if (top?.name) {
      const e = window.Table.card({ name: top.name, cost: top.cost, types: top.types, colors: top.colors, img: top.img }, 130, { x: 58, y: 604, turn: -4, upright: true, bare: true }, ctxOf(layer));
      e.classList.add("dk-card");
    }
    layer.append(el("div", "engraved lm-me", { left: "216px", top: "600px" }, "You"));
    [...(v.deck.colors ?? "")].forEach((k, i) => {
      const p = window.Table.pip(k, 30, "mpip");
      Object.assign(p.style, { position: "absolute", left: px(220 + i * 40), top: "676px" });
      layer.append(p);
    });
    // the deck can be changed as soon as your match is over. Whoever opens it is no longer ready
    const between = !mine || mine.done || mine.bye;
    if (between && !last(v)) layer.append(link("Change deck", 214, 730, 24, { click: () => build(v.id, true) }));
    if (mine?.bye) layer.append(word("a bye this round", 440, 660, "lm-note big"));
    else if (mine) {
      const name = v.seats[mine.foe];
      layer.append(word("against", 442, 612, "lm-note"));
      layer.append(el("div", "engraved lm-me fr-foe", { left: "440px", top: "648px", fontSize: px(sized(name, 300, 60)) }, name));
      const [a, b] = mine.wins;
      if (mine.done) layer.append(word(`${a > b ? "won" : a < b ? "lost" : "drawn"} ${a}\u2013${b}`, 442, 724, "lm-note big"));
    }
    if (between) readiness(layer, v, "match", "matches");
    else layer.append(billet("Play", 1140, 660, 260, 78, play));
  }

  // whether a seat of an event with friends still has its match or table of this round
  function atPlay(v, seat) {
    const round = v.rounds[v.round - 1];
    if (!round) return false;
    return v.pods ? round.tables.some((t) => !t.done && t.seats.includes(seat))
      : round.matches.some((mt) => !mt.done && mt.b != null && (mt.a === seat || mt.b === seat));
  }

  // in the standings, after a name: who is ready for the next round, and why somebody is not
  function standing(layer, v, seat, x, top) {
    const has = (list) => (list ?? []).includes(seat);
    const state = has(v.left) ? "left" : has(v.away) ? "away" : v.over ? "" : atPlay(v, seat) ? "playing" : has(v.readySeats) && !last(v) ? "ready" : "";
    if (state) layer.append(el("div", `fr-gone ${state === "ready" ? "status gold" : state === "playing" ? "mword small lm-note" : "mword ember small"}`, { left: px(x + 264), top: px(top) }, state));
    if (state === "away" && v.host) {
      const b = link("Remove", x + 318, top + 3, 17, { click: () => host.invoke("limited_remove", { id: v.id, seat }).catch(() => {}) });
      b.setAttribute("aria-label", `Remove ${v.seats[seat]} from the game`);
      layer.append(b);
    }
  }

  // whether no round comes after this one
  const last = (v) => v.round >= COLUMNS.length;

  // your own game of the round is over: who is waited for, and saying that you are ready for the next
  function readiness(layer, v, one, many) {
    const text = v.waiting > 0 ? `waiting for ${v.waiting} ${v.waiting === 1 ? one : many}` : v.ready ? `waiting for ${v.waitingName}` : "";
    if (text) layer.append(el("div", "mword lm-note wait fr-right", { right: "40px", top: "772px" }, text));
    if (last(v)) return;
    if (!v.ready) layer.append(billet("Ready", 1180, 660, 220, 66, nextRound));
    else {
      const b = link("Not ready", 0, 690, 24, { click: notReady });
      b.classList.add("fr-right");
      b.style.right = "40px";
      layer.append(b);
    }
  }

  // a match (`a` against `b`) or a table of the others
  function watch(mt) {
    host.invoke("limited_watch", { id: m.rounds.id, a: mt.a, b: mt.b }).catch((e) => { m.status = String(e); host.draw(); });
  }

  // ---- the tables of a Commander draft -------------------------------------------------------------------------------

  // the three rounds along the crack, the tables of each over it, your table under it, and the points
  function drawTables(stage) {
    const v = m.rounds, you = v.you ?? 0;
    const nameOf = (seat) => (v.online && seat === you ? "You" : v.seats[seat]);
    slab(stage, crackPts(470, 40), v.over ? 1500 : COLUMNS[Math.max(0, Math.min(2, v.round - 1))] + 200);
    const layer = el("div", "layer menus lm");
    stage.append(layer);
    layer.append(el("h2", "engraved lm-heading lm-start", { left: "50px", top: "34px" }, full(v)));
    const at = (x) => { const [c, k] = window.Skin.lines.crack(470, 40 / 1440, 1440); return c - x * k; };
    COLUMNS.forEach((x, i) => {
      const r = i + 1, now = !v.over && r === v.round, past = r < v.round || (v.over && r <= v.round);
      layer.append(el("div", "mword lm-round" + (now ? " now" : past ? " past" : ""), { left: px(x), top: px(at(x) + (now ? 20 : 26)), fontSize: px(now ? 54 : 34), transform: `rotate(${-1.6 * window.Skin.lines.lean}deg)` }, `Round ${r}`));
    });
    // each round's tables over it: with the points that were won where the game is played
    v.rounds.forEach((r, i) => {
      let y = 116;
      for (const t of r.tables) {
        t.seats.forEach((seat, k) => {
          layer.append(el("div", "mword lm-seatname" + (seat === you ? " me won" : t.done ? " won" : ""), { left: px(COLUMNS[i]), top: px(y), ...(v.online ? { width: t.done ? "142px" : "200px", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" } : {}) }, nameOf(seat)));
          if (t.done) {
            const hot = window.Lead.lit(t, k);
            const d = el("div", "lm-stud pts" + (hot ? " hot" : ""), { left: px(COLUMNS[i] + 150), top: px(y + 2), width: "26px", height: "26px", lineHeight: "26px" }, String(t.points[k]));
            d.setAttribute("role", "img");
            d.setAttribute("aria-label", window.Lead.points(t.points[k]));
            layer.append(d);
          }
          y += 36;
        });
        if (t.watch) {
          const b = link("Watch", COLUMNS[i] + 210, y - t.seats.length * 36 + 4, 22, { click: () => watch({ a: t.seats[0], b: t.seats[1] }) });
          b.setAttribute("aria-label", `Watch the table of ${t.seats.map((s) => v.seats[s]).join(", ")}`);
          layer.append(b);
        }
        y += 22;
      }
    });
    if (v.over) finish(layer, v); else yourTable(layer, v);
    // where everybody stands
    // with friends the names are longer and who is ready stands beside them: further left, and closer together
    const x = v.online ? (v.over ? 850 : 640) : 932, top = v.online ? 578 : 590, step = v.online ? 27 : 30;
    layer.append(word("points", x - 2, top - 30, "lm-note"));
    v.standings.forEach((s, i) => {
      const me = s.seat === you ? " me" : "", y = px(top + i * step);
      layer.append(el("div", "mword lm-stand" + (v.online ? " fr-stand" : "") + me, { left: px(x), top: y }, v.online ? nameOf(s.seat) : s.name));
      layer.append(el("div", "mword lm-stand rec" + me, { left: px(x + (v.online ? 208 : 98)), top: y }, String(s.points)));
      if (v.online) standing(layer, v, s.seat, x, top + i * step);
    });
    layer.append(button(v.online ? "Leave" : "Back", 22, 838, "corner", back));
    if (m.status) layer.append(word(m.status, 260, 846, "ember small"));
  }

  // the table that you play: everybody at it with the commander or two of their deck, and their points so far
  function yourTable(layer, v) {
    const mine = v.mine, t = mine && v.rounds[v.round - 1]?.tables[mine.table], you = v.you ?? 0;
    if (!t) { if (v.online) readiness(layer, v, "table", "tables"); return; }
    layer.append(word("your table", 64, 548, "lm-note"));
    const step = v.online ? 140 : t.seats.length > 3 ? 214 : 280;
    t.seats.forEach((seat, i) => {
      const x = 70 + i * step, me = seat === you;
      (v.commanders[seat] ?? []).forEach((c, j) => {
        const e = window.Table.card({ name: c.name, cost: c.cost, types: c.types, colors: c.colors, img: c.img }, 112, { x: x + j * 34, y: 576 + j * 14, turn: j ? 5 : -3, upright: true, bare: true }, ctxOf(layer));
        e.classList.add("dk-card");
      });
      layer.append(el("div", me ? "engraved lm-tablename" : "mword lm-tablename", { left: px(x), top: "752px", ...(v.online ? { width: "134px", overflow: "hidden", textOverflow: "ellipsis" } : {}) }, v.online && me ? "You" : v.seats[seat]));
      layer.append(word(window.Lead.points(v.standings.find((s) => s.seat === seat)?.points ?? 0), x + 2, 800, "lm-note"));
    });
    const wait = v.waiting > 0;
    if (v.online) {
      // the deck is fixed while the game is on
      if (mine.done) {
        if (!last(v)) layer.append(link("Change deck", 1186, 612, 24, { click: () => build(v.id, true) }));
        readiness(layer, v, "table", "tables");
      } else layer.append(billet("Play", 1140, 660, 260, 78, play));
    } else if (mine.done) {
      if (wait) layer.append(word(`waiting for ${v.waiting} ${v.waiting === 1 ? "table" : "tables"}`, 1160, 800, "lm-note wait"));
      const b = billet("Next round", 1120, 660, 280, 66, nextRound);
      if (wait) { b.disabled = true; b.classList.add("not-yet"); }
      layer.append(b);
    } else {
      layer.append(billet(v.paused ? "Resume" : "Play", 1120, 660, 280, 78, play));
      layer.append(link("Change deck", 1166, 770, 24, { click: () => build(v.id, true) }));
    }
  }

  // you, and who sits across: the deck's best card, its colors, a way to change the deck
  function yourMatch(layer, v) {
    const mine = v.mine;
    const top = v.deck.top;
    if (top?.name) {
      const e = window.Table.card({ name: top.name, cost: top.cost, types: top.types, colors: top.colors, img: top.img }, 130, { x: 70, y: 604, turn: -4, upright: true, bare: true }, ctxOf(layer));
      e.classList.add("dk-card");
    }
    layer.append(el("div", "engraved lm-me", { left: "232px", top: "600px" }, "You"));
    [...(v.deck.colors ?? "")].forEach((k, i) => {
      const p = window.Table.pip(k, 30, "mpip");
      Object.assign(p.style, { position: "absolute", left: px(236 + i * 40), top: "676px" });
      layer.append(p);
    });
    layer.append(link("Change deck", 230, 730, 24, { click: () => build(v.id, true) }));
    if (mine?.bye) {
      layer.append(word("a bye this round", 480, 660, "lm-note big"));
    } else if (mine) {
      layer.append(word("against", 480, 660, "lm-note big"));
      const foe = mine.foe;
      layer.append(el("div", "engraved lm-me", { left: "620px", top: "600px" }, v.seats[foe]));
      const s = v.standings.find((x) => x.seat === foe);
      layer.append(word(`won ${s?.won ?? 0}`, 624, 678, "lm-note"));
    }
    const wait = v.waiting > 0;
    if (!mine || mine.done || mine.bye) {
      if (wait) layer.append(word(`waiting for ${v.waiting} ${v.waiting === 1 ? "match" : "matches"}`, 1160, 800, "lm-note wait"));
      const b = billet("Next round", 1120, 660, 280, 66, nextRound);
      if (wait) { b.disabled = true; b.classList.add("not-yet"); }
      layer.append(b);
    } else layer.append(billet(v.paused ? "Resume" : "Play", 1120, 660, 280, 78, play));
  }

  // all three are played: where you came, and the deck to keep
  function finish(layer, v) {
    const place = v.standings.findIndex((s) => s.seat === (v.you ?? 0)) + 1;
    layer.append(el("div", "engraved lm-me", { left: "232px", top: "600px" }, ORDINAL[place] ?? `${place}th`));
    layer.append(word(`of ${v.seats.length}`, 236, 676, "lm-note big"));
    layer.append(link("Keep your deck", 230, 730, 24, { click: keep }));
    // (with friends, who has left is said beside the standings)
    layer.append(v.online ? billet("Done", 1160, 660, 240, 78, back) : billet("Done", 1120, 660, 280, 78, back));
    const checked = v.online && host.checkedMark(true);
    if (checked) { checked.classList.add("of-event"); layer.append(checked); }
  }

  function standings(layer, v) {
    layer.append(word("standings", 930, 588, "lm-note"));
    v.standings.forEach((s, i) => {
      layer.append(el("div", "mword lm-stand" + (s.seat === 0 ? " me" : ""), { left: "932px", top: px(616 + i * 30) }, s.name));
      layer.append(el("div", "mword lm-stand rec" + (s.seat === 0 ? " me" : ""), { left: "1030px", top: px(616 + i * 30) }, rec(s)));
    });
  }

  function play() {
    const v = m.rounds;
    // with friends the match is on already: only the way back to its table
    if (v.paused || v.online) { host.back(); return; }
    host.play(v.id).catch((e) => { m.status = String(e); window.Menus.state.screen = "limited"; host.draw(); });
  }

  function nextRound() {
    host.invoke("limited_next", { id: m.rounds.id }).then((view) => { m.rounds = view; host.draw(); }).catch((e) => { m.status = String(e); host.draw(); });
  }

  function notReady() {
    host.invoke("limited_unready", { id: m.rounds.id }).then((view) => { m.rounds = view; host.draw(); }).catch((e) => { m.status = String(e); host.draw(); });
  }

  function keep() {
    host.invoke("limited_keep", { id: m.rounds.id }).then(() => { m.status = "Your deck is among your decks."; host.draw(); }).catch((e) => { m.status = String(e); host.draw(); });
  }

  // ---- the window's ---------------------------------------------------------------------------------------------------

  function draw(stage, h) {
    host = h;
    if (m.screen === "rounds") drawRounds(stage); else drawStart(stage);
  }

  function key(e) {
    const typingIn = e.target?.tagName === "INPUT";
    if (e.key === "Escape") {
      if (typingIn && e.target.value) { e.target.value = ""; m.q = ""; m.first = 0; m.pick = 0; host.draw(); return true; }
      if (m.others) { m.others = false; host.draw(); return true; }
      if (m.screen === "rounds") back(); else leaveStart();
      return true;
    }
    if (e.key === "Enter" && !typingIn) {
      if (m.screen === "start") openIt(); else if (m.rounds && !m.rounds.over) { const b = document.querySelector("#stage .billet:not(:disabled)"); b?.click(); }
      return true;
    }
    return false;
  }

  // the pack that a table with friends opens, lying there; nothing is done with it
  function face(h, p, x, y, w, tilt) {
    host = h;
    const b = booster(p, x, y, w, tilt, false);
    b.disabled = true;
    b.classList.add("fr-pack");
    b.removeAttribute("aria-pressed");
    return b;
  }

  return { open, sideboard, draw, key, updated, toRounds, state: m, back, enter: go, face, pushed, follow, forget };
})();
