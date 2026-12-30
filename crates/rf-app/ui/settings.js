// The settings: one slab with every group (no Save: each choice applies at once and is stored), and its two boards,
// Playing (the default stops on two turn lines, how priority passes, the keys) and Table (what a creature that is
// summoning sick looks like, the shape of the table, card size). Where things lie is here and in menus.css; how they
// look is the skin's.
"use strict";

window.Settings = (() => {
  const { el, px } = window.Table;
  const STEPS = window.Table.STEPS;

  let api = null;
  // the key that is being chosen, by what it does
  let binding = null;
  // how much room the pictures take: { bytes, dir }
  let cache = null;
  let cacheAsked = false;
  let note = "";
  // how far the main screen is scrolled
  let paneAt = 0;

  // what the keys do, in the order they are listed; the same defaults as app.js
  const KEYS = [
    ["molten", "molten button", "Space"], ["back", "take back", "Esc"], ["undo", "undo", "Ctrl+Z"], ["passturn", "pass the turn", "Ctrl+E"],
    ["attackall", "attack with all", "Ctrl+A"], ["log", "log", "L"], ["peek", "look closer", "Z"], ["concede", "concede", "Ctrl+Q"],
  ];
  // the languages that Forge has card names for, and its own name for each
  const LANGS = [["en-US", "English"], ["de-DE", "Deutsch"], ["fr-FR", "Français"], ["it-IT", "Italiano"], ["es-ES", "Español"],
    ["pt-BR", "Português"], ["ja-JP", "日本語"], ["ko-KR", "한국어"], ["zh-CN", "简体中文"]];

  // ---- a change is stored at once ---------------------------------------------------------------------------

  function change(patch) {
    const s = api.state.settings;
    Object.assign(s, patch);
    const saved = api.host.invoke("save_settings", { settings: s }).catch((e) => { note = String(e); api.host.draw(); });
    // another skin is another page: loaded again, once it is saved
    if ("skin" in patch) saved.then(() => window.Skins.want(patch.skin));
    api.host.look?.();
    if ("forge_decks" in patch || "illegal_play" in patch) api.refreshDecks();
    api.host.draw();
  }

  // ---- the steel: jagged lines like the table's crack ---------------------------------------------------------

  const JAGS = [-5, 9, -7, 6, -10, 8, -4, 10, -8, 5, -6, 7, -9, 4, 8, -5, 6];
  function crackOf(y0, rise, seed = 0, at) {
    const pts = [], [c, k] = window.Skin.lines.crack(y0, rise / 1460, 1460, at);
    for (let x = -20, i = 0; x <= 1480; x += 90, i += 1) pts.push([x, c - (x + 20) * k + (i ? window.Skin.lines.jag(JAGS[(i + seed) % JAGS.length] * 0.8) : 0)]);
    return pts;
  }
  // how steeply a line of `rise` runs, in degrees, for the words along it
  const lean = (rise) => -(Math.atan(window.Skin.lines.crack(0, rise / 1460, 1460)[1]) * 180) / Math.PI;
  function yAt(pts, x) {
    for (let i = 1; i < pts.length; i += 1) if (x <= pts[i][0]) { const [a, b] = [pts[i - 1], pts[i]]; return a[1] + ((b[1] - a[1]) * (x - a[0])) / (b[0] - a[0]); }
    return pts[pts.length - 1][1];
  }
  const between = (pts, a, b) => [[a, yAt(pts, a)], ...pts.filter((q) => q[0] > a && q[0] < b), [b, yAt(pts, b)]];
  const fork = (C, x0, pts) => pts.map(([dx, y], i) => [x0 + window.Skin.lines.jag(dx), i === 0 ? yAt(C, x0) + 2 : y]);

  function slab(stage, layer, o) {
    stage.append(window.Steel(window.Skin.slab(o)));
    stage.lastChild.classList.add("svg-layer");
    stage.append(layer);
  }

  // the main screen is taller than the window: its steel and its layer lie in one pane that scrolls, while the corner
  // words stay on a layer of their own over it
  const TALL = 980;

  // ---- pieces ------------------------------------------------------------------------------------------------

  const title = (layer, text, x, y, o = {}) => {
    const h = el("h2", "engraved sheading", { left: px(x), top: px(y) }, text);
    layer.append(h);
    return h;
  };

  // a group's name, which opens the group, and a few words about what comes under it
  function head(layer, text, x, y, go, about) {
    const h = el("div", "shead", { left: px(x), top: px(y) });
    const b = el("button", "engraved sheading open");
    b.append(el("span", null, null, text), el("span", "chev", null, "›"));
    b.setAttribute("aria-label", `${text}: open it`);
    b.onclick = go;
    h.append(b);
    if (about) h.append(small(about));
    layer.append(h);
  }

  // a setting: its label, then its choices, the chosen one molten
  function row(layer, label, x, y, lw, opts, after) {
    const r = el("div", "srow", { left: px(x), top: px(y) });
    r.setAttribute("role", "group");
    r.setAttribute("aria-label", label);
    // a label that is wider than its column pushes its choices along
    r.append(el("span", "slabel", { minWidth: px(lw) }, label));
    for (const [text, on, click, dis] of opts) {
      const b = el("button", "sopt" + (on ? " on" : "") + (dis ? " off" : ""), null, text);
      b.setAttribute("aria-pressed", !!on);
      if (dis || !click) b.disabled = true;
      else b.onclick = click;
      r.append(b);
    }
    if (after) r.append(...[after].flat());
    layer.append(r);
    return r;
  }

  const pick = (list, now, key) => list.map((v) => {
    const [val, text] = Array.isArray(v) ? v : [v, v];
    return [text, val === now, () => change({ [key]: val })];
  });
  const small = (text) => el("span", "snote", null, text);

  // the avatar: a round hollow, or the art of the card chosen; click it to choose a card by name, type and pick
  let av = null, avAsked = 0;
  function avatarPicker(layer, x, y, d) {
    const s = api.state.settings;
    const b = el("button", "sbox avatar-btn", { left: px(x), top: px(y), width: px(d), height: px(d), borderRadius: "50%" });
    b.setAttribute("aria-label", s.avatar ? `Avatar: ${s.avatar}. Change it` : "Choose an avatar");
    if (s.avatar) b.title = s.avatar;
    b.append(window.Avatar.node(s.avatar, d, 0, 0, true));
    b.onclick = () => { av = av ? null : { q: "", found: [] }; api.host.draw(); };
    layer.append(b);
    if (!av) return;
    const find = el("input", "find", { left: px(x + d + 14), top: px(y - 4), width: "220px", height: "44px", fontSize: "28px" });
    find.setAttribute("aria-label", "Card name");
    find.setAttribute("autocomplete", "off");
    find.spellcheck = false;
    find.value = av.q;
    find.oninput = () => {
      av.q = find.value;
      const n = ++avAsked;
      if (!av.q.trim()) { av.found = []; api.host.draw(); return; }
      api.host.invoke("search_cards", { query: av.q, page: 0, per: 6 }).then((r) => {
        if (n !== avAsked || !av) return;
        av.found = r.cards.map((c) => c.name);
        av.focus = true;
        api.host.draw();
      }).catch(() => {});
    };
    layer.append(find);
    const list = el("div", "avatar-list", { left: px(x + d + 14), top: px(y + 44) });
    av.found.forEach((name) => {
      const o = el("button", "sopt", null, name);
      o.onclick = () => { av = null; change({ avatar: name }); };
      list.append(o);
    });
    if (s.avatar) {
      const none = el("button", "sopt", null, "×");
      none.setAttribute("aria-label", "No avatar");
      none.onclick = () => { av = null; change({ avatar: "" }); };
      list.append(none);
    }
    layer.append(list);
    setTimeout(() => { find.focus(); find.setSelectionRange(av?.q.length ?? 0, av?.q.length ?? 0); }, 0);
  }

  // a box in the steel: a hollow for what comes later, or a choice drawn small
  function box(layer, x, y, w, h, o = {}) {
    const b = el("button", "sbox" + (o.on ? " on" : "") + (o.later ? " later" : ""), { left: px(x), top: px(y), width: px(w), height: px(h), borderRadius: o.round ? "50%" : "4px" });
    if (o.text) b.textContent = o.text;
    b.setAttribute("aria-label", o.label);
    if (o.later) b.disabled = true;
    else b.onclick = o.click;
    if (o.on != null) b.setAttribute("aria-pressed", !!o.on);
    if (o.size) b.style.fontSize = px(o.size);
    layer.append(b);
    return b;
  }

  // the skins there are, three to a row, each in the colours it says it has; the one in use is lit
  function skins(layer, x, y, w, h, font) {
    window.Skins.list.forEach((k, i) => {
      const b = box(layer, x + (i % 3) * (w + 8), y + Math.floor(i / 3) * (h + 8), w, h, { on: k.id === window.Skins.id, label: `${k.name} skin`, text: k.name, size: font, click: () => change({ skin: k.id }) });
      Object.assign(b.style, k.look);
    });
  }

  // a key: a small steel cap with its letter struck in it
  function keycaps(layer, x, y, key, what, label) {
    const now = binding === key;
    const caps = (api.state.settings.keys?.[key] ?? KEYS.find((k) => k[0] === key)[2]).split("+");
    const g = el("div", "keyrow", { left: px(x), top: px(y) });
    const b = el("button", "caps" + (now ? " binding" : ""));
    b.setAttribute("aria-label", `${what}: ${caps.join(" ")}. Change it`);
    for (const c of now ? ["…"] : caps) b.append(el("span", "cap", null, c));
    b.onclick = () => { binding = now ? null : key; api.host.draw(); };
    g.append(b, el("span", "keyword" + (now ? " binding" : ""), null, now ? "press a key" : what));
    layer.append(g);
  }

  // a stud: a hole in the steel, or a drop of molten metal in it where play stops
  const stud = (on, d) => el("span", "stud" + (on ? " on" : ""), { width: px(d), height: px(d) });

  const STOPS = "play stops at the steps you choose, so that you can act";

  // the twelve steps of a turn by name, as two lines of choices, each molten when it is a stop: click to toggle
  function stopNames(layer, x, y, key, label, who, lw) {
    const set = api.state.settings[key];
    const names = window.Table.SPELLED;
    [[0, 6], [6, 12]].forEach(([from, to], k) => {
      const r = el("div", "srow", { left: px(x + lw), top: px(y + k * 44) });
      r.setAttribute("role", "group");
      r.setAttribute("aria-label", `Stops on ${who}, line ${k + 1}`);
      for (let i = from; i < to; i++) {
        const on = !!set[i];
        const b = el("button", "sopt" + (on ? " on" : ""), null, names[i]);
        b.setAttribute("aria-pressed", on);
        b.setAttribute("aria-label", `${on ? "Stop" : "No stop"} at ${STEPS[i][2].toLowerCase()} on ${who}`);
        b.title = STEPS[i][2];
        b.onclick = () => change({ [key]: set.map((v, j) => (j === i ? !v : v)) });
        r.append(b);
      }
      layer.append(r);
    });
    // one label for both lines, half way between them
    const l = el("span", "slabel two", { left: px(x), top: px(y + 20) });
    l.append(el("span", null, null, "stops on"), el("span", null, null, label));
    layer.append(l);
  }

  // the path of a folder as a few words: the home folder is ~, and the middle is left out
  function shorten(path) {
    if (!path) return "";
    const home = path.replace(/^(\/Users|\/home)\/[^/]+/, "~").replace(/^[A-Za-z]:\\Users\\[^\\]+/, "~");
    const parts = home.split(/[\\/]/);
    return parts.length > 3 ? `${parts[0]}/…/${parts.slice(-2).join("/")}` : home;
  }

  function size(bytes) {
    if (bytes >= 1e9) return `${(bytes / 1e9).toFixed(1)} GB`;
    if (bytes >= 1e6) return `${Math.round(bytes / 1e6)} MB`;
    if (bytes >= 1e3) return `${Math.round(bytes / 1e3)} kB`;
    return bytes ? `${bytes} B` : "none";
  }

  function askCache() {
    cacheAsked = true;
    api.host.invoke("cache_info").then((c) => { cache = c; api.host.draw(); }).catch(() => {});
  }

  // ---- the main screen -------------------------------------------------------------------------------------

  function main(pinned, stage) {
    const s = api.state.settings;
    const pane = el("div", "spane", { left: "0px", top: "0px", width: "1440px", height: "900px" });
    const inner = el("div", null, { position: "relative", width: "1440px", height: px(TALL), overflow: "hidden" });
    pane.append(inner);
    stage.append(pane);
    const layer = el("div", "layer menus", { height: px(TALL) });
    const cat = api.state.catalog;
    if (!cacheAsked) askCache();
    const C = crackOf(452, 60, 0, 0.1);
    const LEFT = fork(C, 470, [[0, 0], [12, 380], [-8, 320], [6, 250], [-16, 180], [-4, 110], [-22, 40], [-14, -24]]);
    const RIGHT = fork(C, 962, [[0, 0], [-14, 360], [10, 300], [0, 230], [24, 160], [16, 90], [34, 30], [28, -24]]);
    const hot = between(C, -20, 250);
    slab(inner, layer, {
      h: TALL, crack: C, forks: [LEFT, RIGHT], cut: 18,
      plates: [
        { pts: [[-20, -24], ...LEFT.slice().reverse(), ...between(C, -20, LEFT[0][0]).reverse()], shade: 0.24 },
        { pts: [...RIGHT, [1480, -24], ...between(C, RIGHT[0][0], 1480).reverse()], shade: 0.16 },
      ],
      glows: [{ pts: hot, w: 40, o: 0.5 }], warm: hot, hot: between(C, -20, 244), white: between(C, 120, 238),
    });
    layer.append(el("h1", "engraved screen-title", { left: "40px", top: "26px" }, "Settings"));

    // you: the name, the avatar, the skin
    layer.append(el("span", "slabel", { left: "44px", top: "118px" }, "your name"));
    const name = el("input", "find name-input", { left: "40px", top: "146px", width: "380px", height: "66px", fontSize: "56px" });
    name.setAttribute("aria-label", "Your name");
    name.spellcheck = false;
    name.value = s.name;
    name.onchange = () => change({ name: name.value.trim() || "You" });
    layer.append(name);
    layer.append(el("span", "slabel", { left: "44px", top: "230px" }, "avatar"));
    avatarPicker(layer, 130, 226, 52);
    layer.append(el("span", "slabel", { left: "44px", top: "278px" }, "skin"));
    skins(layer, 44, 320, 120, 40, 18);

    // opponents and decks
    title(layer, "Opponents", 510, 26);
    row(layer, "pace", 510, 88, 110, pick(["at once", "quick", "slow"], s.pace, "pace"));
    row(layer, "planning", 510, 134, 110, [["on", s.planning !== false, () => change({ planning: true })], ["off", s.planning === false, () => change({ planning: false })]], small("plans its turn meanwhile"));
    title(layer, "Decks", 510, 206);
    const own = el("span", "spath", null, shorten(cat?.own));
    own.title = cat?.own ?? "";
    row(layer, "yours", 510, 268, 110, [], [own, moveButton()]);
    row(layer, "Forge's", 510, 314, 110, [["listed", s.forge_decks, () => change({ forge_decks: true })], ["hidden", !s.forge_decks, () => change({ forge_decks: false })]], small("only read"));
    row(layer, "illegal", 510, 360, 110, [["can't play", !s.illegal_play, () => change({ illegal_play: false })], ["may play", s.illegal_play, () => change({ illegal_play: true })]]);

    // cards
    title(layer, "Cards", 1012, 26);
    row(layer, "pictures", 1012, 88, 120, [["from Scryfall", s.pictures, () => change({ pictures: true })], ["none", !s.pictures, () => change({ pictures: false })]]);
    row(layer, "printing", 1012, 134, 120, pick(["newest", "original"], s.printing, "printing"));
    row(layer, "from", 1012, 180, 120, pick([["main", "main sets"], ["any", "any set"]], s.from, "from"));
    const at = Math.max(0, LANGS.findIndex(([k]) => k === s.language));
    row(layer, "language", 1012, 226, 120, [[LANGS[at][1], true, () => change({ language: LANGS[(at + 1) % LANGS.length][0] })]]);
    row(layer, "kept", 1012, 272, 120, [], [el("span", "spath", null, cache ? size(cache.bytes) : "…"), clearButton()]);
    layer.append(el("span", "snote", { left: "1144px", top: "318px" }, shorten(cache?.dir)));
    row(layer, "updates", 1012, 338, 120, [["by itself", s.auto_update !== false, () => change({ auto_update: true })], ["never", s.auto_update === false, () => change({ auto_update: false })]]);

    // playing: the default stops by name, then how priority passes
    head(layer, "Playing", 40, 482, () => { api.state.screen = "settings-playing"; api.host.draw(); }, STOPS);
    stopNames(layer, 40, 540, "stops_yours", "your turns", "your turns", 130);
    stopNames(layer, 40, 640, "stops_theirs", "their turns", "your opponents' turns", 130);
    priority(layer, 40, 744, 520, 744, 180, 140);
    row(layer, "keys", 520, 886, 140, [], keyPreview());

    // the table
    head(layer, "Table", 1012, 482, () => { api.state.screen = "settings-table"; api.host.draw(); });
    tableRows(layer, 1012, 540, 150, 46, false);
    stage.append(pinned);
    pinned.append(el("span", "snote", { left: "1250px", top: "851px" }, cat?.version ?? ""));
    pinned.append(api.button("Credits", 1310, 838, "corner", () => { api.state.screen = "credits"; api.host.draw(); }));
    pinned.append(api.button("Back", 24, 838, "corner", () => { api.state.screen = "main"; api.host.draw(); }));
    if (note) pinned.append(el("span", "snote", { left: "260px", top: "851px" }, note));
    // where it was scrolled to is kept across the redraws a click makes
    pane.scrollTop = paneAt;
    pane.onscroll = () => { paneAt = pane.scrollTop; };
  }

  function moveButton() {
    const b = el("button", "sopt", null, "move");
    b.onclick = () => {
      b.disabled = true;
      api.host.invoke("move_decks").then((to) => {
        if (to) { api.state.settings.decks_folder = to; api.refreshDecks(); }
        note = to ? "" : note;
        api.host.draw();
      }).catch((e) => { note = String(e); api.host.draw(); });
    };
    return b;
  }

  function clearButton() {
    const b = el("button", "sopt", null, "clear");
    b.onclick = () => {
      api.state.ask = {
        text: "Delete the card pictures RustyForge has kept? They come again from Scryfall when they are needed.",
        yes: "Delete them", no: "Keep them",
        go: () => api.host.invoke("clear_cache").then((r) => { cache = { ...cache, bytes: r.bytes }; api.host.draw(); }).catch((e) => { note = String(e); api.host.draw(); }),
      };
      api.host.draw();
    };
    return b;
  }

  // the three keys shown on the main screen, and a way to the rest
  function keyPreview() {
    const keys = api.state.settings.keys ?? {};
    const caps = el("button", "caps");
    caps.setAttribute("aria-label", "Keys: open Playing to change them");
    for (const [k, , d] of KEYS.slice(0, 3)) caps.append(el("span", "cap", null, (keys[k] ?? d).split("+").join(" ")));
    caps.append(el("span", "keyword", null, "…"));
    caps.onclick = () => { api.state.screen = "settings-playing"; api.host.draw(); };
    return caps;
  }

  // how priority passes
  function priority(layer, x, y, x2, y2, lw, lw2, full) {
    const s = api.state.settings;
    row(layer, "only mana abilities", x, y, lw, [["pass", !s.mana_stop, () => change({ mana_stop: false })], ["stop", s.mana_stop, () => change({ mana_stop: true })]]);
    row(layer, "wait before passing", x, y + 46, lw, [[0, "no"], [500, "½ s"], [1000, "1 s"], [2000, "2 s"]].map(([ms, text]) => [text, s.wait_ms === ms, () => change({ wait_ms: ms })]));
    row(layer, "passing a spell", x2, y2, lw2, [["ask first", s.ask_pass, () => change({ ask_pass: true })], ["just pass", !s.ask_pass, () => change({ ask_pass: false })]]);
    // only on the Playing page, where there is room beside the first column
    const stackStop = s.stack_stop !== false;
    if (full) row(layer, "their spells", x + 405, y, 140, [["stop", stackStop, () => change({ stack_stop: true })], ["pass", !stackStop, () => change({ stack_stop: false })]]);
    const byHand = s.pay_by_hand !== false;
    if (full) row(layer, "paying mana", x + 405, y + 46, 140, [["tap", byHand, () => change({ pay_by_hand: true })], ["auto", !byHand, () => change({ pay_by_hand: false })]]);
    row(layer, "try first", x2, y2 + 46, lw2, [["yes", s.try_first, () => change({ try_first: true })], ["no", !s.try_first, () => change({ try_first: false })]]);
    const rule = ["london", "vancouver", "paris", "original", "houston"].includes(s.mulligan) ? s.mulligan : "london";
    row(layer, "mulligan", x2, y2 + 92, lw2, pick(["london", "vancouver", "paris", "original", "houston"].map((m) => [m, m[0].toUpperCase() + m.slice(1)]), rule, "mulligan"));
  }

  // many attackers of one player: one arrow, or one for each
  const attacks = (s) => pick([["together", "together"], ["each", "one each"]], s.attacks ?? "together", "attacks");

  // the rows of the table's settings
  function tableRows(layer, x, y, lw, step) {
    const s = api.state.settings;
    row(layer, "moves", x, y, lw, pick(["at once", "quick", "slow"], s.moves, "moves"));
    row(layer, "summoning sick", x, y + step, lw, pick([["faded", "faded"], ["grey", "grey"], ["marked", "marked"]], s.sick, "sick"));
    row(layer, "table shape", x, y + step * 2, lw, pick([["keep", "keep"], ["fill", "fill window"]], s.shape, "shape"));
    row(layer, "card size", x, y + step * 3, lw, pick(["small", "usual", "large"], s.card_size, "card_size"));
    row(layer, "attack arrows", x, y + step * 4, lw, attacks(s));
    row(layer, "log", x, y + step * 5, lw, pick(["hidden", "beside"], s.log, "log"));
  }

  // ---- Playing ---------------------------------------------------------------------------------------------

  // the twelve steps written under a turn line, each with its stud: a button that sets or clears the stop
  function steps(layer, pts, rise, key, who) {
    const set = api.state.settings[key];
    const rot = lean(rise);
    let x = 40;
    const hot = [];
    STEPS.forEach(([name, big, long], i) => {
      const fs = big ? 25 : 17;
      const w = 22 + name.length * fs * 0.43 + 6;
      const on = !!set[i];
      const b = el("button", "step", { left: px(x), top: px(yAt(pts, x) + (big ? 8 : 12)), height: "40px", fontSize: px(fs), fontWeight: big ? 500 : 600, color: big ? "var(--later-step)" : "var(--later-minor)", transform: `rotate(${rot.toFixed(2)}deg)` });
      b.append(stud(on, big ? 15 : 10), el("span", null, null, name));
      b.setAttribute("aria-label", `${on ? "Stop" : "No stop"} at ${long.toLowerCase()} on ${who}`);
      b.setAttribute("aria-pressed", on);
      b.onclick = () => change({ [key]: set.map((v, j) => (j === i ? !v : v)) });
      layer.append(b);
      if (on) hot.push(between(pts, x - 12, x + w + 6));
      x += w + 22;
    });
    return hot;
  }

  function playing(layer, stage) {
    const A = crackOf(262, 56, 0), B = crackOf(478, 56, 5);
    // the steps are made first, off the table, to know which stretches of the cracks are molten
    const made = el("div");
    const hotA = steps(made, A, 56, "stops_yours", "your turns");
    const hotB = steps(made, B, 56, "stops_theirs", "your opponents' turns");
    const hot = [...hotA, ...hotB];
    slab(stage, layer, {
      crack: A, forks: [B], cut: 18,
      glows: hot.map((pts) => ({ pts, w: 34, o: 0.55 })),
      warm: hot,
      hot: hot.map((p) => between(p, p[0][0] + 6, p[p.length - 1][0] - 6)),
      white: hot.map((p) => between(p, p[0][0] + 14, p[p.length - 1][0] - 14)),
    });
    layer.append(el("h1", "engraved screen-title", { left: "40px", top: "26px" }, "Playing"));
    layer.append(el("span", "snote", { left: "44px", top: "96px" }, STOPS));
    layer.append(...made.children);
    const rot = lean(56);
    layer.append(el("div", "turnword mine", { left: "30px", top: px(yAt(A, 30) - 58), transform: `rotate(${rot}deg)` }, "Your turns"));
    layer.append(el("div", "turnword", { left: "30px", top: px(yAt(B, 30) - 58), transform: `rotate(${rot}deg)` }, "Opponents' turns"));
    priority(layer, 40, 590, 40, 682, 190, 190, true);
    // the keys: a cap for each; click one, then press the new key
    layer.append(el("span", "slabel", { left: "784px", top: "562px" }, "keys"));
    KEYS.forEach(([key, what], i) => keycaps(layer, i < 4 ? 784 : 1130, 596 + (i % 4) * 54, key, what));
    layer.append(api.button("Back", 24, 838, "corner", () => { binding = null; api.state.screen = "settings"; api.host.draw(); }));
  }

  // ---- Table -----------------------------------------------------------------------------------------------

  const SAMPLE = {
    guide: { name: "Goblin Guide", types: "Creature, Goblin Scout", colors: "R", cost: "{R}", pt: [2, 2] },
    monk: { name: "Monastery Swiftspear", types: "Creature, Human Monk", colors: "R", cost: "{R}", pt: [1, 2] },
    elf: { name: "Llanowar Elves", types: "Creature, Elf Druid", colors: "G", cost: "{G}", pt: [1, 1] },
    cat: { name: "Savannah Lions", types: "Creature, Cat", colors: "W", cost: "{W}", pt: [2, 1] },
    goyf: { name: "Tarmogoyf", types: "Creature, Lhurgoyf", colors: "G", cost: "{1}{G}", pt: [4, 5] },
    spirit: { name: "Eidolon of the Great Revel", types: "Enchantment Creature, Spirit", colors: "R", cost: "{R}{R}", pt: [2, 2] },
  };

  function sample(layer, c, x, y, size, turn, extra) {
    const ctx = { layer, lit: new Map(), at: new Map(), picture: api.host.picture };
    const e = window.Table.card({ ...c, id: 1, ...(extra?.card ?? {}) }, size, { x, y, turn, upright: true, still: true }, ctx);
    if (extra?.cls) e.classList.add(extra.cls);
    e.style.pointerEvents = "none";
    return e;
  }

  function table(layer, stage) {
    const s = api.state.settings;
    const C = crackOf(424, 40, 3);
    const hot = between(C, -20, 190);
    slab(stage, layer, { crack: C, cut: 18, glows: [{ pts: between(C, -20, 200), w: 40, o: 0.45 }], warm: hot, hot: between(C, -20, 184), white: between(C, 60, 180) });
    layer.append(el("h1", "engraved screen-title", { left: "40px", top: "26px" }, "Table"));

    // summoning sickness: a creature that is ready beside one that came this turn, three ways
    layer.append(el("span", "slabel", { left: "40px", top: "128px" }, "summoning sick"));
    [["faded", "demo-faded", false], ["grey", "demo-grey", false], ["marked", "demo-marked", true]].forEach(([k, cls, sick], i) => {
      const x = 40 + i * 230;
      sample(layer, SAMPLE.guide, x, 166, 104, -1);
      sample(layer, SAMPLE.monk, x + 82, 172, 104, 2, { cls, card: { sick } });
      row(layer, "", x + 50, 330, 0, [[k, s.sick === k, () => change({ sick: k })]]);
    });

    // the table's shape in a wide window
    layer.append(el("span", "slabel", { left: "790px", top: "128px" }, "table shape"));
    [["keep", "keep", "Keep the shape"], ["fill", "fill window", "Fill the window"]].forEach(([k, text, aria], i) => {
      const on = s.shape === k;
      const b = el("button", "shape" + (on ? " on" : ""), { left: px(790 + i * 270), top: "166px" });
      b.setAttribute("aria-label", aria);
      b.setAttribute("aria-pressed", on);
      const inner = el("span", "shape-in", { left: k === "keep" ? "33px" : "8px", width: k === "keep" ? "164px" : "214px" });
      inner.innerHTML = window.Skin.shape();
      b.append(inner);
      b.onclick = () => change({ shape: k });
      layer.append(b);
      row(layer, "", 790 + i * 270 + 60, 300, 0, [[text, on, () => change({ shape: k })]]);
    });

    // card size: the battlefield at that size
    layer.append(el("span", "slabel", { left: "40px", top: "452px" }, "card size"));
    row(layer, "", 160, 440, 0, pick(["small", "usual", "large"], s.card_size, "card_size"));
    const sz = { small: 92, usual: 112, large: 136 }[s.card_size] ?? 112;
    [SAMPLE.guide, SAMPLE.elf, SAMPLE.cat, SAMPLE.goyf, SAMPLE.spirit].forEach((c, i) => sample(layer, c, 40 + i * (sz + 16), 506, sz, [0, 1, -1, 0.5, -0.5][i]));

    // the rest
    row(layer, "moves", 790, 470, 120, pick(["at once", "quick", "slow"], s.moves, "moves"));
    row(layer, "attack arrows", 790, 516, 120, attacks(s));
    row(layer, "log", 790, 562, 120, pick(["hidden", "beside"], s.log, "log"));
    layer.append(el("span", "slabel", { left: "790px", top: "696px" }, "skin"));
    skins(layer, 910, 657, 150, 62, 22);
    layer.append(api.button("Back", 24, 838, "corner", () => { api.state.screen = "settings"; api.host.draw(); }));
  }

  // ---- keys ------------------------------------------------------------------------------------------------

  // a key is pressed while one is being chosen
  function key(e) {
    if (e.key === "Escape") { binding = null; api.host.draw(); return true; }
    const name = window.keyName?.(e);
    if (!name) return true;
    const s = api.state.settings;
    const mine = binding;
    const was = s.keys?.[mine] ?? KEYS.find((k) => k[0] === mine)[2];
    const keys = { ...(s.keys ?? {}) };
    // a key does one thing: whoever had it gets the one that was let go
    for (const [k, , d] of KEYS) if (k !== mine && (keys[k] ?? d) === name) keys[k] = was;
    keys[mine] = name;
    binding = null;
    change({ keys });
    return true;
  }

  function draw(layer, stage, a) {
    api = a;
    const screen = api.state.screen;
    if (screen === "settings-playing") playing(layer, stage);
    else if (screen === "settings-table") table(layer, stage);
    else main(layer, stage);
  }

  return { draw, key, rebinding: () => binding != null, KEYS };
})();
