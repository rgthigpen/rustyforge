// The table: where everything lies, drawn from the board as one player sees it (src/view.rs). How it looks is the
// skin's (skins/<name>/skin.css and skin.js); this file only places things and says what they are.
"use strict";

window.Table = (() => {
  const W = 1440, H = 900;
  const px = (n) => Math.round(n) + "px";

  // the Mana font's glyphs: colours, colourless, snow, X, Phyrexian, energy, tap, the commander, adventure, flashback
  const GLYPH = { W: "\ue600", U: "\ue601", B: "\ue602", R: "\ue603", G: "\ue604", C: "\ue904", S: "\ue619", X: "\ue615",
    Y: "\ue616", Z: "\ue617", P: "\ue618", E: "\ue907", T: "\ue61a", Q: "\ue61b", CMD: "\ue9c6", ADV: "\ue948", FB: "\ue629" };
  const NUMBER = (n) => n >= 0 && n <= 15 ? String.fromCharCode(0xe605 + n) : n >= 16 && n <= 20 ? String.fromCharCode(0xe62a + n - 16) : null;
  // the twelve steps of a turn: the short name on the turn line, whether it is one of the big ones, and the full name
  // (src/stops.rs NAMES in the same order)
  const STEPS = [
    ["Upkeep", 1, "Upkeep"], ["Draw", 1, "Draw"], ["Main 1", 1, "First main phase"], ["Combat", 0, "Beginning of combat"],
    ["Attack", 1, "Declare attackers"], ["Block", 1, "Declare blockers"], ["First strike", 0, "First-strike damage"],
    ["Damage", 1, "Combat damage"], ["End combat", 0, "End of combat"], ["Main 2", 1, "Second main phase"],
    ["End", 1, "End step"], ["Cleanup", 0, "Cleanup"],
  ];
  // the twelve steps spelled out, for where there is room
  const SPELLED = ["Upkeep", "Draw", "Main 1", "Beginning of combat", "Attack", "Block", "First strike", "Damage", "End of combat", "Main 2", "End", "Cleanup"];
  // Forge's default stops (ForgePreferences PHASE_HUMAN_*, PHASE_AI_*)
  const STOPS_YOURS = [2, 5, 9], STOPS_THEIRS = [3, 4, 5, 10];
  const defaultStops = (mine) => STEPS.map((_, i) => (mine ? STOPS_YOURS : STOPS_THEIRS).includes(i));
  // how big a step's word is written: the one the turn is in, the big steps, the small ones
  const stepSize = (i, now) => (i === now ? 44 : STEPS[i][1] ? 25 : 17);
  const stepWidth = (i, now) => 22 + STEPS[i][0].length * stepSize(i, now) * 0.43 + 6;

  function el(tag, cls, style, text) {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (style) Object.assign(e.style, style);
    if (text != null) e.textContent = text;
    return e;
  }

  // ---- mana symbols -------------------------------------------------------------------------------------------

  // "{2}{W/U}{G}" as its symbols
  const symbols = (cost) => (cost || "").match(/\{[^}]+\}/g)?.map((s) => s.slice(1, -1)) ?? [];

  // one symbol as a round pip; hybrid ones are split between their colours
  function pip(sym, d, cls = "") {
    const parts = sym.split("/");
    const color = (s) => `var(--pip-${"WUBRG".includes(s) ? s : "C"})`;
    const e = el("span", "pipglyph " + cls, { width: px(d), height: px(d), fontSize: px(d * 0.64) });
    const colours = parts.filter((p) => "WUBRG".includes(p));
    e.style.background = colours.length > 1 ? `linear-gradient(135deg, ${color(colours[0])} 50%, ${color(colours[1])} 50%)` : color(colours[0] ?? "C");
    const n = Number(parts[0]);
    if (parts.includes("P")) e.textContent = GLYPH.P;
    else if (!Number.isNaN(n) && NUMBER(n)) e.textContent = NUMBER(n);
    else if (GLYPH[parts[0]]) e.textContent = GLYPH[parts[0]];
    else { e.classList.add("digit"); e.textContent = parts[0]; }
    return e;
  }

  // text with {…} symbols drawn as pips
  function rich(text, d = 18) {
    const span = el("span");
    for (const bit of String(text).split(/(\{[^}]+\})/)) {
      if (/^\{[^}]+\}$/.test(bit)) {
        const p = pip(bit.slice(1, -1), d);
        p.style.margin = "0 1px";
        p.style.verticalAlign = "-2px";
        span.append(p);
      } else if (bit) span.append(document.createTextNode(bit));
    }
    return span;
  }

  // the Oracle text of a card, with a line between its faces, in a box of this class and place. `fitRules` has to be
  // called once it is on the page
  function rules(cls, style, text) {
    const box = el("div", "oracle " + cls, style);
    for (const line of text.split("\n")) {
      if (line === "//") box.append(el("div", "oracle-face"));
      else if (line.trim()) { const p = el("div", "oracle-line"); p.append(rich(line, 18)); box.append(p); }
    }
    return box;
  }

  // a long text is set smaller until it fits its box, and one that does not fit at the smallest size scrolls
  function fitRules(box, most, least = 16) {
    if (!box) return;
    const room = parseFloat(getComputedStyle(box).maxHeight);
    for (let size = most; size >= least; size -= 1) {
      box.style.fontSize = px(size);
      if (box.scrollHeight <= room) return;
    }
    box.classList.add("long");
  }

  // ---- cards ------------------------------------------------------------------------------------------------

  // pictures that did not come, and when: asked for again after a while (Scryfall may only have been busy)
  const failed = new Map();
  const RETRY = 30000;

  function frameColor(c) {
    const colors = c.colors || "";
    if (colors.length > 1) return "var(--frame-M)";
    if (colors.length === 1) return `var(--frame-${colors})`;
    if ((c.types || "").includes("Land")) return "var(--frame-L)";
    return "var(--frame-A)";
  }

  // a card drawn without its picture, the way the boards draw one
  function frame(c, size) {
    const f = el("div", "frame", { borderWidth: px(Math.max(3, size * 0.035)), padding: px(Math.max(1, size * 0.02)), gap: px(Math.max(1, size * 0.02)) });
    f.style.setProperty("--frame", frameColor(c));
    const big = size >= 120;
    const title = el("div", "title", { fontSize: px(Math.max(8, size * (big ? 0.075 : 0.105))), lineHeight: big ? "1.45" : "1.15" });
    title.append(el("span", null, null, c.name ?? ""));
    if (big && c.cost) {
      const cost = el("span", "cost");
      for (const s of symbols(c.cost)) cost.append(pip(s, size * 0.085));
      title.append(cost);
    }
    f.append(title, el("div", "art"));
    if (big) f.append(el("div", "type", { fontSize: px(size * 0.068) }, c.types ?? ""));
    else f.append(el("div", null, { height: px(size * 0.12) }));
    return f;
  }

  // the picture at this address over what lies in `box`; if it does not come, that is what is seen
  function laid(box, url, cls, alt) {
    if (!url || (failed.has(url) && Date.now() - failed.get(url) < RETRY)) return null;
    const img = el("img", cls);
    img.alt = alt;
    img.draggable = false;
    img.onerror = () => { failed.set(url, Date.now()); img.remove(); };
    img.src = url;
    box.append(img);
    return img;
  }

  // an effect in the command zone, which is no card: the art of what made it, its seal, its name, and what it does
  // where there is room to read that
  function effectFrame(c, size, picture) {
    const f = el("div", "effect", { borderWidth: px(Math.max(2, size * 0.022)) });
    const colors = [...(c.colors || "")];
    f.style.setProperty("--frame", frameColor(c));
    f.style.setProperty("--frame-2", colors.length === 2 ? `var(--frame-${colors[1]})` : frameColor(c));
    f.style.setProperty("--frame-1", colors.length === 2 ? `var(--frame-${colors[0]})` : frameColor(c));
    const big = size >= 200, says = c.says ?? [];
    if (big && says.length) f.classList.add("told");
    const art = el("div", "effect-art");
    if (!laid(art, c.art && picture ? picture(c.art) : null, "picture", "")) f.classList.add("artless");
    f.append(art);
    const seal = el("div", "effect-seal");
    seal.insertAdjacentHTML("beforeend", window.Skin.seal);
    f.append(seal, el("div", "effect-name", { fontSize: px(Math.max(9, size * (big ? 0.068 : 0.115))) }, c.name ?? ""));
    if (big && says.length) {
      const long = says.join("").length;
      const fs = size * (long < 130 ? 0.062 : long < 230 ? 0.053 : long < 380 ? 0.044 : 0.037);
      const text = el("div", "effect-text", { fontSize: px(fs) });
      for (const line of says) { const p = el("div", "effect-line"); p.append(rich(line, fs)); text.append(p); }
      f.append(text);
    }
    return f;
  }

  // the picture of a card, or its frame while there is none
  function face(c, size, picture) {
    const box = el("div", "face");
    if (c.hidden && !c.name) {
      box.classList.add("back");
      return box;
    }
    // the frame is drawn under the picture, so it shows while the picture comes and if it never does
    box.append(c.effect ? effectFrame(c, size, picture) : frame(c, size));
    laid(box, c.img && picture ? picture(c.img) : null, "picture", c.name ?? "");
    return box;
  }

  const SHORT = { P1P1: null, M1M1: null, LOYALTY: null, DEFENSE: null };

  // what is notable about a permanent, on the card itself
  function marks(e, c, size, o = {}) {
    const now = c.now ?? c.pt;
    const loyalty = (c.counters ?? []).find((k) => k.kind === "LOYALTY")?.n;
    const defense = (c.counters ?? []).find((k) => k.kind === "DEFENSE")?.n;
    const badge = now ? now.join("/") : loyalty != null ? String(loyalty) : defense != null ? String(defense) : null;
    // `apart` (the close-up): nothing of its state is drawn on the card, app.js lists it beside it
    if (badge && !o.apart) {
      const pt = el("span", "pt", { fontSize: px(Math.max(11, size * 0.15)), minWidth: px(size * 0.36), padding: "0 3px", lineHeight: px(Math.max(14, size * 0.2)) }, badge);
      const base = c.base ?? c.pt;
      if (now && base) {
        if (now[0] > base[0] || now[1] > base[1]) pt.classList.add("up");
        else if (now[0] < base[0] || now[1] < base[1]) pt.classList.add("down");
      }
      e.append(pt);
    }
    const chips = (c.counters ?? []).filter((k) => !(k.kind in SHORT) || k.kind === "P1P1" || k.kind === "M1M1");
    // `apart`: the counters are listed beside the card instead, where they hide none of its text (app.js)
    if (chips.length && !o.apart) {
      const list = el("div", "counters", { fontSize: px(Math.max(10, size * 0.12)) });
      for (const k of chips) {
        const text = k.kind === "P1P1" ? `+${k.n}` : k.kind === "M1M1" ? `−${k.n}` : `${k.kind.slice(0, 1)}${k.kind.slice(1, 4).toLowerCase()} ${k.n}`;
        list.append(el("span", "counter", null, text));
      }
      e.append(list);
    }
    // came this turn: with the "marked" look, an hourglass struck in a steel stud (the other looks colour the card)
    if (c.sick && c.id != null) {
      const d = Math.max(18, Math.round(size * 0.29));
      const mark = el("span", "sickmark", { width: px(d), height: px(d) });
      mark.title = "Summoning sick";
      mark.insertAdjacentHTML("beforeend", window.Skin.hourglass);
      e.append(mark);
    }
    // something is at work on this one alone, such as an effect that makes it attack: a spark on its corner
    if (c.work?.length && !o.apart) {
      const d = Math.max(18, Math.round(size * 0.29));
      const mark = el("span", "workmark", { width: px(d), height: px(d) });
      mark.title = c.work.join("\n");
      mark.insertAdjacentHTML("beforeend", window.Skin.spark);
      e.append(mark);
    }
    if (c.damage && !o.apart) e.append(el("span", "damage", { fontSize: px(Math.max(14, size * 0.24)) }, String(c.damage)));
  }

  // how far a thing lies turned: not at all in a skin whose cards lie straight
  const turned = (deg) => deg * window.Skin.lines.tilt;

  // a card at a place: `o` has x, y (top left before turning), turn (degrees), look, and more
  function card(c, size, o, ctx) {
    // a plane lies on its side: `size` is its short side
    const wide = !!c.wide;
    const h = wide ? size : Math.round(size * 1.4), w = wide ? Math.round(size * 1.4) : size;
    // a skin that is drawn on a grid (pixel art) lays the cards on it
    const grid = window.Skin.lines.grid ?? 1, on = (n) => Math.round(n / grid) * grid;
    // The engine rounds left and top to a pixel of the unscaled table, which is a fraction of one in the window; what
    // that would take from a place on the grid goes into `translate`, which is not rounded.
    const dpr = window.Skin.lines.grid ? window.devicePixelRatio || 1 : 0;
    const whole = (v) => (dpr ? Math.floor(v * dpr) / dpr : v);
    const at = { x: on(o.x), y: on(o.y) };
    const e = el("div", "card" + (wide ? " wide" : ""), { left: px(o.x), top: px(o.y), width: px(w), height: px(h), zIndex: o.z ?? "" });
    // (px() rounds to whole table units, which on a grid would be off it)
    if (dpr) Object.assign(e.style, { left: whole(at.x) + "px", top: whole(at.y) + "px", width: on(w) + "px", height: on(h) + "px", translate: `${at.x - whole(at.x)}px ${at.y - whole(at.y)}px` });
    // its size in art pixels, for what is drawn round it at that size
    if (dpr) {
      e.style.setProperty("--cw", Math.round(w / grid));
      e.style.setProperty("--ch", Math.round(h / grid));
    }
    e.style.transform = `rotate(${(c.tapped && !o.upright ? 90 : 0) + turned(o.turn ?? 0)}deg)`;
    if (c.id != null) e.dataset.id = c.id;
    // what it is, for a right click that looks at it closely, and for dragging it (app.js)
    e.card = c;
    // a face-down card that this player may look at is drawn dark, with the eye on it
    const look = o.look ?? ctx.lit.get(c.id) ?? (c.attacking ? "attack" : c.blocking ? "block" : c.face_down && c.seen ? "dim" : undefined);
    if (look) e.classList.add("look-" + look);
    if (c.sick) e.classList.add("sick");
    e.append(face(c, size, ctx.picture));
    if (!o.bare) marks(e, c, size, o);
    if (o.eye || c.seen) e.insertAdjacentHTML("beforeend", window.Skin.eye);
    // what is about to be done to it, such as tapping it to pay
    const mark = c.id != null && !o.bare && !o.still ? ctx.marks?.get(c.id) : null;
    if (mark) e.append(el("span", "mark middle" + (GLYPH[mark] ? "" : " used"), { fontSize: px(Math.max(26, size * 0.5)) }, GLYPH[mark] ?? mark));
    if (c.hidden && !c.name) e.setAttribute("aria-label", "a hidden card");
    else e.setAttribute("aria-label", c.name ?? "");
    e.title = [c.name, ...(c.says ?? []), ...(c.work ?? []), ...(ctx.tips?.get(c.id) ?? [])].filter(Boolean).join("\n");
    // drawn again in another size, for what has to be read (raise.js)
    if (c.effect) e.drawn = (wide) => face(c, wide, ctx.picture);
    // (the top of a pile stands for the pile: a click opens it, and the card is chosen there)
    const act = c.id != null && !o.still && !o.pile ? ctx.onCard?.(c.id) : null;
    if (act) {
      e.classList.add("can");
      e.onclick = (ev) => { ev.stopPropagation(); act(c.id, ev, c); };
    } else if (o.onclick) e.onclick = o.onclick;
    ctx.layer.append(e);
    if (c.id != null && !ctx.at.has(c.id)) ctx.at.set(c.id, [o.x + w / 2, o.y + h / 2]);
    return e;
  }

  // ---- the shape of the table -------------------------------------------------------------------------------

  const JAG = [-5, 9, -7, 6, -10, 8, -4, 10, -8, 5];
  const DRIFT = [0, 14, -10, 2, -24, -12, -38, -30];

  function geometry(board) {
    const n = board.players.length;
    const order = board.players.map((_, i) => board.players[(board.me + i) % n]);
    const me = order[0], foes = order.slice(1);
    const multi = foes.length > 1;
    const [c0, slope] = window.Skin.lines.crack(multi ? 418 : 412, multi ? 0.07 : 0.101, W);
    const jag = window.Skin.lines.jag;
    const crackY = (x) => c0 - x * slope;
    const crack = [];
    for (let x = -20; x <= W + 20; x += 90) {
      const k = Math.round(x / 90);
      crack.push([x, crackY(x) + (x % 90 === 0 ? jag(JAG[((k % 10) + 10) % 10]) : 0)]);
    }
    crack.push([W + 20, crackY(W + 20)]);
    // the plates of the opponents, parted by forks of the crack
    const bounds = [0];
    for (let k = 1; k < foes.length; k++) bounds.push(Math.round((W * k) / foes.length) + (k % 2 ? -42 : 22));
    bounds.push(W);
    const forks = bounds.slice(1, -1).map((x0, k) => {
      const y0 = crackY(x0);
      const pts = DRIFT.map((dx, i) => [x0 + jag(dx) * (k % 2 ? -1 : 1), i === DRIFT.length - 1 ? -24 : y0 - ((y0 + 24) * i) / (DRIFT.length - 1)]);
      const active = foes[k]?.active || foes[k + 1]?.active;
      return { x: x0, pts, active };
    });
    const along = (a, b) => [[a, crackY(a)], ...crack.filter((q) => q[0] > a && q[0] < b), [b, crackY(b)]];
    const plates = foes.map((p, k) => {
      // up the left side, down the right one, back along the crack
      const left = k === 0 ? [[-20, crackY(-20)], [-20, -24]] : forks[k - 1].pts;
      const right = k === foes.length - 1 ? [[W + 20, -24], [W + 20, crackY(W + 20)]] : forks[k].pts.slice().reverse();
      const x0 = k === 0 ? -20 : forks[k - 1].x, x1 = k === foes.length - 1 ? W + 20 : forks[k].x;
      return { pts: [...left, ...right, ...along(x0, x1).reverse()], active: multi && p.active };
    });
    const now = board.step ?? 0;
    // each step name as wide as it is written, the one the turn is in big
    const starts = [];
    let sx = 34;
    STEPS.forEach((_, i) => {
      starts.push(sx);
      sx += stepWidth(i, now) + (multi ? 12 : 17);
    });
    const hot = now < STEPS.length - 1 ? starts[now + 1] - 26 : starts[STEPS.length - 1] + 120, warm = starts[now] - 14;
    return { W, H, me, foes, multi, crackY, crack, forks, plates: multi ? plates : [], bounds, starts, now, hot, warm, slope, fill: false };
  }

  // ---- what lies on the battlefield ---------------------------------------------------------------------------

  const isCreature = (c) => (c.types ?? "").includes("Creature");
  const isLand = (c) => (c.types ?? "").includes("Land") && !isCreature(c);
  const isFront = (c) => isCreature(c) || /Planeswalker|Battle/.test(c.types ?? "");

  // what a permanent is and is doing, without what it fights: identical ones share it
  // lands pile whatever their art; other cards only if their pictures are the same. `img` without its printing
  const anyArt = (c) => (isLand(c) ? c.img?.split("|", 3).join("|") : c.img);
  // what one has that the other has not parts them: a Goblin that has to attack is not lost among the others
  const baseKey = (c) => JSON.stringify([c.name, anyArt(c), c.hidden, c.tapped, c.now, c.counters, c.damage, c.sick, c.attacking, c.face_down, c.token, c.types, c.colors, [...(c.kws ?? [])].sort(), c.work, c.gained]);

  // the same, with what kind of creature it blocks or is blocked by: twenty Soldiers that each block one of twenty
  // Goblins are one pile, and so are the Goblins. `byId` finds the cards of every player.
  function pileKey(c, byId) {
    const kinds = (ids) => (ids ?? []).map((id) => { const o = byId.get(id); return o ? baseKey(o) : String(id); }).sort();
    return JSON.stringify([baseKey(c), kinds(c.blocking), kinds(c.blocked_by)]);
  }

  // what lies under each permanent, wherever on the table either is and whoever controls them: the Auras, Equipment
  // and Fortifications attached to it, and the other cards of a mutated or melded permanent; and which permanents are
  // drawn under another rather than in a row of their own
  function underneath(board) {
    const all = (board?.players ?? []).flatMap((p) => p.battlefield ?? []);
    const there = new Set(all.map((c) => c.id));
    const on = new Map(), hosted = new Set();
    const put = (host, c) => { if (!on.has(host)) on.set(host, []); on.get(host).push(c); };
    for (const c of all) {
      for (const m of c.merged ?? []) put(c.id, { ...m, tapped: false });
      if (c.attached_to != null && there.has(c.attached_to) && c.attached_to !== c.id) {
        put(c.attached_to, c);
        hosted.add(c.id);
      }
    }
    // something attached to what is itself attached lies under the same permanent
    const top = (id, seen = new Set()) => {
      const c = all.find((x) => x.id === id);
      return c && hosted.has(id) && !seen.has(id) ? top(c.attached_to, seen.add(id)) : id;
    };
    for (const id of hosted) {
      const host = all.find((x) => x.id === id).attached_to;
      const root = top(host);
      if (root !== host && on.has(host)) {
        for (const c of on.get(host)) put(root, c);
        on.delete(host);
      }
    }
    return { on, hosted };
  }

  // identical permanents are one pile, split only by what they are doing
  function piles(list, ctx) {
    const out = [], byKey = new Map();
    for (const c of list) {
      if (ctx.hosted?.has(c.id)) continue;
      const on = ctx.under?.get(c.id) ?? [];
      const key = on.length ? "#" + c.id : JSON.stringify([pileKey(c, ctx.byId), ctx.lit.get(c.id)]);
      if (byKey.has(key)) byKey.get(key).cards.push(c);
      else { const p = { cards: [c], on }; byKey.set(key, p); out.push(p); }
    }
    return out;
  }

  // a row of piles from x0 to x1, each as wide as it needs; if they do not fit they overlap, the leftmost on top, so
  // every power and toughness stays in view
  function row(list, x0, x1, top, size, ctx) {
    if (!list.length) return;
    size = Math.round(size * (ctx.scale ?? 1));
    const h = size * 1.4;
    const ps = piles(list, ctx);
    const deepOf = (n) => Math.min(n, 2 + Math.floor(Math.log2(n)));
    const width = (p) => (p.cards[0].tapped ? h : size) + (deepOf(p.cards.length) - 1) * 4 + p.on.length * 12;
    const widths = ps.map(width);
    const gap = 14;
    const total = widths.reduce((a, b) => a + b, 0) + gap * (ps.length - 1);
    const squeeze = ps.length > 1 && total > x1 - x0 ? (total - (x1 - x0)) / (ps.length - 1) : 0;
    let x = x0, covered = -Infinity;
    ps.forEach((p, i) => {
      const w = widths[i];
      const c = p.cards[0];
      const slot = x + p.on.length * 12;
      const cx = slot + ((c.tapped ? h : size) / 2);
      const y = top(cx);
      const z = 100 + (ps.length - i) * 10;
      // what is attached peeks out from under it
      p.on.forEach((a, j) => card(a, size, { x: cx - size / 2 - (j + 1) * 12, y: y - (j + 1) * 16, turn: lean(ctx), z: z - 5 - j }, ctx));
      const n = p.cards.length, deep = deepOf(n);
      // the whole pile is in one place, whichever of its cards is drawn on top
      for (const other of p.cards) ctx.at.set(other.id, [cx, y + h / 2]);
      for (let k = 0; k < deep; k++) {
        let one = k === deep - 1 ? c : p.cards[deep - 1 - k] ?? c;
        // a pile of lands shows the art of its first
        if (one.img !== c.img) one = { ...one, img: c.img };
        card(one, size, { x: cx - size / 2 + (deep - 1 - k) * 4, y: y - (deep - 1 - k) * 3, turn: lean(ctx), z: z + k, bare: k < deep - 1 }, ctx);
      }
      const half = (c.tapped ? h : size) / 2;
      for (const other of p.cards) {
        // arrows leave a pile from its edge, so that its count stays in view
        ctx.boxes.set(other.id, c.tapped ? [h / 2, size / 2] : [size / 2, h / 2]);
        // where a row is tight, the card before lies over its left side: from where it can be seen
        if (covered > cx - half) ctx.covered.set(other.id, covered + Math.min(12, (cx + half - covered) / 2));
      }
      covered = cx + half;
      if (n > 1) {
        if (isFront(c)) {
          const fig = size * (n > 99 ? 0.52 : 0.7);
          const e = el("div", "count", { left: px(cx - size / 2 - 30), top: px(y + h / 2 - fig / 2), width: px(size + 60), fontSize: px(fig), zIndex: z + 9 }, String(n));
          ctx.layer.append(e);
        } else {
          const e = el("div", "word times", { left: px(cx + (c.tapped ? h : size) / 2 - 4), top: px(y + (c.tapped ? (h - size) / 2 : 0) - 10), fontFamily: "var(--gothic)", fontSize: px(Math.max(22, size * 0.42)), fontWeight: 600, color: "var(--ink)", zIndex: z + 9 }, "×" + n);
          ctx.layer.append(e);
        }
      }
      x += w + gap - squeeze;
    });
  }

  // how wide a row of these permanents is when nothing overlaps
  function need(list, size, ctx) {
    if (!list.length) return 0;
    size = Math.round(size * (ctx.scale ?? 1));
    const h = size * 1.4;
    const ps = piles(list, ctx);
    const deepOf = (n) => Math.min(n, 2 + Math.floor(Math.log2(n)));
    return ps.reduce((a, p) => a + (p.cards[0].tapped ? h : size) + (deepOf(p.cards.length) - 1) * 4 + p.on.length * 12, 0) + 14 * (ps.length - 1);
  }

  // two groups side by side in one band: the lands from the left, the others to the right end. If both do not fit
  // each gets the room in proportion to what it needs (and a third of the band at least)
  function band(lands, rest, x0, x1, top, size, ctx) {
    const gap = 36;
    const nl = need(lands, size, ctx), nr = need(rest, size, ctx);
    if (!lands.length || !rest.length || nl + nr + gap <= x1 - x0) {
      row(lands, x0, x1, top, size, ctx);
      row(rest, rest.length && lands.length ? x1 - nr : x0, x1, top, size, ctx);
      return;
    }
    const room = x1 - x0 - gap;
    const wl = Math.round(Math.min(room * 0.67, Math.max(room * 0.33, (room * nl) / (nl + nr))));
    row(lands, x0, x0 + wl, top, size, ctx);
    row(rest, x0 + wl + gap, x1, top, size, ctx);
  }

  // nobody lays cards down perfectly straight
  const LEAN = [-1.4, 0.8, 1.9, -0.6, 1.2, -2, 0.4];
  const lean = (ctx) => LEAN[ctx.laid++ % LEAN.length];

  function sortField(list) {
    const lands = list.filter(isLand).sort((a, b) => (a.name ?? "").localeCompare(b.name ?? "") || (a.tapped - b.tapped));
    // creatures in one group; artifacts, enchantments, planeswalkers and battles in the other
    const creatures = list.filter(isCreature);
    const rest = list.filter((c) => !isLand(c) && !isCreature(c));
    return { lands, creatures, rest };
  }

  // ---- players ----------------------------------------------------------------------------------------------

  function word(ctx, text, x, y, o = {}) {
    const e = el(o.button ? "button" : "div", "word" + (o.cls ? " " + o.cls : ""), {
      left: px(x), top: px(y), fontSize: px(o.size ?? 19), fontWeight: o.weight ?? 500, color: o.fg ?? "var(--ink-soft)",
      fontFamily: o.big ? "var(--gothic)" : "var(--face)", zIndex: o.z ?? 400,
    }, text);
    if (o.onclick) e.onclick = o.onclick;
    if (o.label) e.setAttribute("aria-label", o.label);
    ctx.layer.append(e);
    return e;
  }

  function glyph(ctx, key, x, y, size, fg) {
    const e = word(ctx, GLYPH[key], x, y, { size, fg, z: 400 });
    e.style.fontFamily = "Mana";
    return e;
  }

  // a life total, which a question can let be picked: a player to target, say
  function lifeTotal(ctx, e, pid) {
    e.dataset.player = pid;
    const look = ctx.litPlayers?.get(pid);
    if (look) e.classList.add("look-" + look);
    const tip = ctx.playerTips?.get(pid);
    if (tip) e.title = tip;
    const act = ctx.onPlayer?.(pid);
    if (act) {
      e.classList.add("can");
      e.onclick = (ev) => { ev.stopPropagation(); act(pid, ev); };
    }
    return e;
  }

  // the damage that each of your commanders has dealt to an opponent, small beside their life: "(7)", and one more for a
  // partner, as 21 has to come from one of them. They stand above each other where there is little room
  function dealt(ctx, p, size, narrow) {
    const by = p.commander_damage.filter((d) => d.by === ctx.me && d.n > 0);
    if (!by.length) return null;
    const lines = narrow && by.length > 1;
    const e = el("span", "word dealt", { position: "static", fontSize: px(lines ? 20 : size), fontWeight: 600, lineHeight: 1.1, color: "var(--ink-other)", whiteSpace: "pre" }, lines ? by.map((d) => `(${d.n})`).join("\n") : `(${by.map((d) => d.n).join(", ")})`);
    e.title = by.map((d) => `${d.name} ${d.n} of 21`).join("\n");
    return e;
  }

  const COUNTER = { ENERGY: ["E", "var(--energy)"], POISON: ["P", "var(--poison)"] };

  // counters on a player, one under the other
  function playerCounters(ctx, p, x, y, size) {
    p.counters.forEach((k, i) => {
      const at = y + i * size * 1.5;
      const [g, fg] = COUNTER[k.kind] ?? [];
      if (g) glyph(ctx, g, x, at + 4, size, fg);
      else word(ctx, k.kind.slice(0, 1) + k.kind.slice(1, 3).toLowerCase(), x - 4, at + 6, { size: size * 0.72, weight: 600, fg: "var(--later-step)" });
      word(ctx, String(k.n), x + size * 1.2, at, { size: size * 1.13, weight: 700, big: true, fg: "var(--ink)" });
    });
  }

  function library(ctx, p, x, y, w, turn) {
    // with public decklists a click looks through the deck; it reacts to the mouse as the piles of the menus do
    const open = ctx.openDeck;
    const e = el(open ? "button" : "div", "library" + (open ? " deck-spot" : ""), { left: px(x), top: px(y), width: px(w), height: px(w * 1.4), fontSize: px(w * 0.52), textAlign: "center", transform: `rotate(${turned(turn)}deg)`, zIndex: 50 }, String(p.library));
    if (open) e.onclick = () => open(p.id);
    else e.setAttribute("role", "img");
    e.setAttribute("aria-label", `${p.me ? "Your" : p.name + "'s"} library, ${p.library} cards` + (open ? ", look at the deck" : ""));
    // where a card that is drawn from it, or put on the table from it, comes from (motion.js)
    e.dataset.library = p.id;
    ctx.layer.append(e);
  }

  // the top of a library, when this player may look at it: lifted off the pile if only they see it, flat if all do
  function top(ctx, p, x, y, size) {
    if (!p.top) return;
    const mine = p.top.to === "you";
    card(p.top, size, { x: x - (mine ? 10 : 0), y: y - (mine ? 38 : 4), turn: mine ? -9 : 1.5, z: 60, eye: mine, onclick: ctx.openDeck && (() => ctx.openDeck(p.id)) }, ctx);
  }

  // a pile in a zone: its top card, if any, and how many there are
  function zonePile(ctx, cards, x, y, size, label, open, pid, small) {
    // what is being used from there lies on top, else what may be, else the newest: a pile with something to do is lit
    const first = (look) => cards.find((c) => ctx.lit.get(c.id) === look);
    const last = first("target") ?? first("usable") ?? cards[cards.length - 1];
    if (last) {
      const e = card(last, size, { x, y, turn: (cards.length * 7) % 9 - 4, z: 55, pile: true, onclick: open }, ctx);
      e.classList.add("zone-top", "can");
      e.pile = cards.map((c) => c.id);
    }
    if (small) {
      // small: the name under the pile and the count on its corner
      const w = word(ctx, label, x - 12, y + size * 1.4 + 3, { size: 13, button: true, onclick: open, label: `${label}, ${cards.length}` });
      Object.assign(w.style, { width: px(size + 24), textAlign: "center" });
      if (pid != null && label === "Graveyard") w.dataset.yard = pid;
      if (cards.length) {
        const d = 22;
        const n = el("div", "pip cold", { left: px(x + size - d / 2 - 2), top: px(y - d / 2 + 2), width: px(d), height: px(d), background: "var(--pip-C)", zIndex: 80, fontWeight: 700, fontFamily: "var(--face)", fontSize: px(d * 0.62) }, String(cards.length));
        ctx.layer.append(n);
      }
      return;
    }
    if (cards.length || label.startsWith("Graveyard")) {
      const w = word(ctx, `${label} ${cards.length}`, x - 14, y + size * 1.4 + 8, { size: 19, button: true, onclick: open, label: label });
      if (pid != null && label === "Graveyard") w.dataset.yard = pid;
    }
  }

  function commandZone(ctx, p, x, y, size, o = {}) {
    let at = x;
    if (o.label && p.command.length) {
      const w = word(ctx, "Command", x - 12, y + size * 1.4 + 3, { size: 13 });
      Object.assign(w.style, { width: px(size + 24), textAlign: "center" });
    }
    // commanders first; what else lies there overlaps
    const list = [...p.command].sort((a, b) => !!b.commander - !!a.commander);
    const step = list.length > 1 ? Math.min(size * 0.5, Math.max(72, o.room ?? 0) / (list.length - 1)) : 0;
    for (const [i, c] of list.entries()) {
      card(c, size, { x: at, y, turn: -1, z: 70 - i }, ctx);
      if (c.commander) {
        // the commander's tax: two more for each time it was cast from the command zone
        const d = Math.max(22, size * 0.42);
        const pipEl = el("div", "pip cold", { left: px(at + size - d / 2), top: px(y - d / 2), width: px(d), height: px(d), background: "var(--pip-C)", zIndex: 80, fontWeight: 700, fontFamily: "var(--face)", fontSize: px(d * 0.66) }, String(c.tax ?? 0));
        pipEl.title = `${c.casts ?? 0} times cast from the command zone`;
        ctx.layer.append(pipEl);
      }
      at += step;
    }
  }

  function backs(ctx, n, x, y, w, spread, tilt, pid) {
    const shown = Math.min(n, 9);
    const mid = (shown - 1) / 2;
    for (let i = 0; i < shown; i++) {
      const e = el("div", "back", { left: px(x + i * spread), top: px(y + turned(Math.abs(i - mid) * 3)), width: px(w), height: px(w * 1.4), transform: `rotate(${turned((mid - i) * tilt)}deg)`, zIndex: 40 + i });
      // where what this player plays comes from (motion.js): the middle of the hand, whichever card it was
      if (i === Math.floor(mid)) e.dataset.hand = pid;
      ctx.layer.append(e);
    }
    return x + shown * spread;
  }

  // next to a player whose connection is cut: how long, and for the host the way to remove them from the game
  function awayMark(ctx, p, x, y, right) {
    const text = ctx.awayText?.(p.id);
    if (!text) return;
    const a = word(ctx, text, x, y, { size: 24, weight: 700, fg: "var(--ember)", cls: "away-text" });
    a.dataset.away = p.id;
    const r = ctx.onRemove && (ctx.canRemove?.(p.id) ?? true) ? word(ctx, "Remove from game", x, y + 32, { button: true, size: 21, weight: 600, cls: "away-remove", label: `Remove ${p.name} from the game`, onclick: () => ctx.onRemove(p.id, p.name) }) : null;
    if (right) for (const e of [a, r]) if (e) Object.assign(e.style, { width: "190px", textAlign: "right", left: px(x) });
  }

  // the picture of a player, if the table knows a card for them
  function avatar(ctx, p, size, x, y) {
    const a = window.Avatar.node(window.Avatar.of(p.name), size, x, y);
    if (a) { a.style.zIndex = 300; ctx.layer.append(a); }
  }

  function opponent(ctx, g, p, k) {
    const x0 = g.bounds[k], x1 = g.bounds[k + 1];
    const open = () => ctx.openZone(p.id);
    const field = sortField(p.battlefield);
    const fg = p.lost ? "var(--lost)" : p.active ? "var(--gold)" : "var(--ink-other)";
    if (!g.multi) {
      // the piles are small, in a row at the top left beside their hand
      library(ctx, p, 24, 22, 46, 2);
      top(ctx, p, 24, 22, 46);
      zonePile(ctx, p.graveyard, 100, 22, 46, "Graveyard", open, p.id, true);
      if (p.exile.length) zonePile(ctx, p.exile, 176, 22, 46, "Exile", open, null, true);
      commandZone(ctx, p, 252, 22, 46, { label: true });
      const after = backs(ctx, p.hand - (p.seen?.length ?? 0), 560, -52, 62, 34, 7, p.id);
      [...(p.seen ?? []), ...p.shown].forEach((c, i) => card(c, 72, { x: after + 10 + i * 64, y: -20, turn: -3 + i * 2.5, z: 48, eye: true }, ctx));
      const life = el("div", "life", { right: px(W - 1126), top: px(-14), textAlign: "right", fontSize: "150px", fontWeight: 700, color: p.lost ? "var(--lost)" : "var(--ink-dim)", zIndex: 30 }, String(p.life));
      ctx.layer.append(lifeTotal(ctx, life, p.id));
      ctx.lives.set(p.id, [1080, 80]);
      const name = word(ctx, p.name, 936, 148, { size: 25, weight: 600, fg });
      Object.assign(name.style, { width: "190px", textAlign: "right" });
      // just left of the name, however wide that is written
      if (ctx.thinking === p.id) name.prepend(dots("before"));
      avatar(ctx, p, 46, 1136, 136);
      awayMark(ctx, p, ctx.stacked ? 840 : 936, 178, true);
      const hit = dealt(ctx, p, 30);
      if (hit) {
        Object.assign(hit.style, { position: "absolute", left: px(1134), top: px(76), zIndex: 30 });
        ctx.layer.append(hit);
      }
      playerCounters(ctx, p, 1140, hit && p.counters.length > 1 ? 40 - 39 * (p.counters.length - 1) : 40, 26);
      // under a stack its words reach in from the right, so the stops (and what is said of who is away, which stands in
      // their place) stop short of them
      if (!ctx.awayText?.(p.id)) stopLine(ctx, p, 796, 190, ctx.stacked ? 234 : 330);
      // the lands from the left and the other permanents to the right, in the band under the hand
      band(field.lands, field.rest, p.command.length ? 330 + (p.command.length > 1 ? 36 : 0) : 270, 925, () => 36, 72, ctx);
      // the creatures, as far as the life and the stops, which stand at the right
      // from x 200 on: the words "Your turn" stand under its left end
      row(field.creatures, 200, 780, (x) => g.crackY(x + 48) - 160, 92, ctx);
      return;
    }
    // a plate of its own: the library and who it is on the left, their cards to the right
    library(ctx, p, x0 + 30, 26, 54, 1.5 - k);
    top(ctx, p, x0 + 30, 26, 54);
    word(ctx, `Graveyard ${p.graveyard.length}`, x0 + 26, 112, { button: true, onclick: open, label: `${p.name}'s graveyard` }).dataset.yard = p.id;
    if (p.exile.length) word(ctx, `Exile ${p.exile.length}`, x0 + 26, 136, { button: true, onclick: open, label: `${p.name}'s exile` });
    const after = backs(ctx, p.hand - (p.seen?.length ?? 0), x0 + 150, -34, 44, 20, 4, p.id);
    [...(p.seen ?? []), ...p.shown].forEach((c, i) => card(c, 58, { x: after + 8 + i * 52, y: -10, turn: -3 + i * 2.5, z: 48, eye: true }, ctx));
    // the name and life stand as high as the library and graveyard allow, to leave room under them for the stops
    const ny0 = g.crackY(x0 + 30) - 196;
    // and not over the words "Exile" under the graveyard
    const ny = Math.max(ny0 - Math.max(0, Math.min(48, ny0 - 172)), p.exile.length ? 162 : 0);
    // a button only while this player can be chosen
    const faceAt = x0 + 26 + Math.min(120, 14 * [...p.name].length + 12);
    avatar(ctx, p, 32, faceAt, ny - 4);
    // beside the picture; without one it follows the name
    const pictured = !!window.Avatar.of(p.name);
    const who = el(ctx.onPlayer?.(p.id) ? "button" : "div", null, { position: "absolute", left: px(x0 + 26), top: px(ny), color: fg, zIndex: 300 });
    const named = el("span", "word", { position: "static", display: "block", width: "max-content", font: "600 25px/1 var(--face)" }, p.name);
    if (ctx.thinking === p.id && !pictured) named.append(dots("after"));
    who.append(named);
    const line = el("span", null, { display: "flex", alignItems: "baseline", gap: "5px" });
    line.append(el("span", "life", { position: "static", display: "block", marginTop: "-10px", fontSize: "96px", fontWeight: 700, letterSpacing: "-2px" }, String(p.life)));
    const hit = dealt(ctx, p, 24, true);
    // (an old browser that does not know the second lines them up by the first number)
    line.style.alignItems = "last baseline";
    if (hit) line.append(hit);
    who.append(line);
    who.setAttribute("aria-label", `${p.name}, ${p.life} life` + (hit ? `, ${hit.title.replaceAll("\n", ", ")}` : ""));
    ctx.layer.append(lifeTotal(ctx, who, p.id));
    // beside the picture, and clear of a name that is written past it
    if (ctx.thinking === p.id && pictured) {
      const d = dots();
      Object.assign(d.style, { position: "absolute", left: px(Math.max(faceAt + 40, x0 + 34 + named.offsetWidth)), top: px(ny + 8), zIndex: 310 });
      ctx.layer.append(d);
    }
    ctx.lives.set(p.id, [x0 + 62, ny + 56]);
    // (clear of the life, however wide a skin writes it)
    awayMark(ctx, p, x0 + 136, ny + 2);
    // (clear of the commander damage beside the life, if that is more than one line, or if there are more of them)
    playerCounters(ctx, p, x0 + 118 + (hit && p.counters.length + hit.textContent.split("\n").length > 2 ? 62 : 0), ny + 34, 22);
    stopLine(ctx, p, x0 + 26, ny + 112, 114, { size: 14, align: "left", lines: 3 });
    if (p.monarch) word(ctx, "Monarch", x0 + 26, ny - 20, { size: 17, fg: "var(--gold)" });
    commandZone(ctx, p, x0 + 92, 30, 40);
    const left = x0 + (p.command.length > 1 ? 190 : 160);
    row(field.lands, left, x1 - 16, () => 40, 52, ctx);
    row(field.rest, left, x1 - 16, () => 124, 48, ctx);
    row(field.creatures, x0 + 160, x1 - 16, (x) => g.crackY(x + 40) - 130, 72, ctx);
  }

  function mine(ctx, g, p, board) {
    const open = () => ctx.openZone(p.id);
    const multi = g.multi;
    const life = el("div", "life mine", { left: px(22), top: px(multi ? 474 : 452), fontSize: px(multi ? 200 : 232), fontWeight: 800, letterSpacing: "-5px", color: p.lost ? "var(--lost)" : "var(--ink-life)", zIndex: 30 }, String(p.life));
    ctx.layer.append(lifeTotal(ctx, life, p.id));
    ctx.lives.set(p.id, [110, multi ? 570 : 560]);
    const face = window.Avatar.of(p.name);
    playerCounters(ctx, p, face ? 276 : 206, multi ? 498 : 476, 30);
    avatar(ctx, p, 56, 210, multi ? 492 : 470);
    // commander damage dealt to you, by commander
    p.commander_damage.forEach((d, i) => word(ctx, `${d.name} ${d.n} of 21`, 28, 664 + i * 24, { size: 21 }));
    if (p.monarch) word(ctx, "Monarch", 28, 640, { size: 19, fg: "var(--gold)" });
    // mana in the pool, by colour
    p.pool.forEach((m, i) => {
      const d = 36;
      const e = el("div", "pip", { left: px(30 + i * 74), top: px(704), width: px(d), height: px(d), background: `var(--pip-${m.c})`, fontFamily: "Mana", fontSize: px(d * 0.62), zIndex: 420 }, GLYPH[m.c]);
      ctx.layer.append(e);
      word(ctx, "×" + m.n, 70 + i * 74, 704, { size: 30, weight: 600, big: true, fg: "var(--gold)", z: 420 });
    });
    const field = sortField(p.battlefield);
    // the whole width of your side, up to the stack; while a question puts its words there, only up to them. The
    // creatures lie clear under the names of the steps, the lands under them, the hand under those.
    const a = ctx.ask;
    const wordless = !a || a.priority || a.asks === "Attack" || (a.asks === "Block" && a.blocks);
    const wide = wordless ? 1210 : 870;
    // the creatures under the steps, then the band of the lands and the other permanents, then the hand
    row(field.creatures, 300, wide, (x) => g.crackY(x + 48) + 68, 96, ctx);
    band(field.lands, field.rest, 270, 1236, () => 604, 70, ctx);
    // the piles are small, in a row at the bottom left beside the hand
    library(ctx, p, 24, 756, 46, -2);
    top(ctx, p, 24, 756, 46);
    zonePile(ctx, p.graveyard, 100, 756, 46, "Graveyard", open, p.id, true);
    if (p.exile.length) zonePile(ctx, p.exile, 176, 756, 46, "Exile", open, null, true);
    // as far apart as the hand leaves room for
    const held = handPlaces(p.hand_cards?.length ?? 0);
    commandZone(ctx, p, 252, 756, 46, { label: true, room: W / 2 + (held.at[0]?.x ?? 0) - held.size / 2 - 252 - 46 - 16 });
    hand(ctx, p, board);
  }

  // where the cards of a hand lie, by how many there are: up to ten in one fan, which never turns or sinks more than a
  // fan of seven does; more than that in two or three straight rows over each other, so that the name of every card
  // shows. `size` is their width; for each card its middle from the middle of the hand, its top and its turn
  const HAND = { most: 640, turn: 11, sink: 36, top: 712 };
  function handPlaces(n) {
    const rows = n <= 10 ? 1 : n <= 24 ? 2 : 3;
    const size = [152, 124, 116][rows - 1] - (rows === 1 && n > 8 ? 20 : 0);
    const strip = [0, 40, 32][rows - 1];
    const long = Math.ceil(n / rows);
    const step = Math.min(rows === 1 ? 140 : size - 8, long > 1 ? HAND.most / (long - 1) : 0);
    const at = [];
    for (let i = 0; i < n; i++) {
      if (rows > 1) {
        const r = Math.floor(i / long);
        at.push({ x: ((i % long) - (long - 1) / 2) * step, y: HAND.top + r * strip, turn: 0 });
        continue;
      }
      const mid = (n - 1) / 2, off = i - mid;
      const sink = Math.min(n > 6 ? 3 : 6, HAND.sink / (mid * mid || 1)), turn = Math.min(n > 6 ? 2.5 : 4.5, HAND.turn / (mid || 1));
      at.push({ x: off * step, y: HAND.top + off * off * sink, turn: off * turn });
    }
    return { rows, size, step, at };
  }

  // the hand, along the bottom edge
  function hand(ctx, p, board) {
    const cards = p.hand_cards;
    if (!cards.length) return;
    const { rows, size: wide, at } = handPlaces(cards.length);
    const size = Math.round(wide * (ctx.scale ?? 1));
    const choosing = ctx.ask?.priority;
    cards.forEach((c, i) => {
      const lit = ctx.lit.get(c.id);
      const look = lit ?? (choosing ? "dim" : undefined);
      // a fan sinks towards its ends, unless the skin's cards lie straight (`card` sees to the turn); the rows are
      // straight already
      const y = rows === 1 ? HAND.top + turned(at[i].y - HAND.top) : at[i].y;
      // what can be used or is picked stands out of the hand: less far in rows, where it would cover the row above
      const up = lit === "target" ? (rows > 1 ? 14 : 52) : lit === "usable" ? (rows > 1 ? 0 : 22) : 0;
      const e = card(c, size, { x: W / 2 - size / 2 + at[i].x, y: y - up, turn: at[i].turn, look, z: lit === "target" && rows === 1 ? 690 : 600 + i }, ctx);
      // in rows only a strip of each card shows: a skin may draw its ring thinner there
      if (rows > 1) e.classList.add("rowed");
    });
    void board;
  }

  // ---- the planes ---------------------------------------------------------------------------------------------

  // the result of the last roll of the planar die that this window has already shown
  let rolled = null;

  // the plane that is face up, where everybody sees it, and the planar die beside it
  function planes(ctx, board) {
    const pl = board.planes;
    if (!pl) return;
    const x = 1030, y = 600, size = 112;
    pl.up.forEach((c, i) => card({ ...c, wide: true }, size, { x: x + i * 26, y: y + i * 20, turn: 0, upright: true, z: 60 + i }, ctx));
    const box = el("div", "plane-die", { left: px(x), top: px(y + size + 40 + (pl.up.length - 1) * 20), zIndex: 70 });
    const can = pl.die != null ? ctx.onCard?.(pl.die) : null;
    box.insertAdjacentHTML("beforeend", window.Skin.die(pl.last?.result ?? "Blank"));
    if (can) {
      box.classList.add("can");
      box.onclick = (ev) => { ev.stopPropagation(); can(pl.die, ev); };
    }
    // what the next roll costs: nothing the first time, and one more each time after
    if (pl.rolls) box.append(el("span", "plane-cost", null, String(pl.rolls)));
    box.title = pl.rolls ? `Planar die: ${pl.rolls}` : "Planar die";
    box.setAttribute("aria-label", "Roll the planar die");
    ctx.layer.append(box);
    // a new result shows for a moment, and does not hold anything up
    if (pl.last && rolled !== pl.last.n) {
      const first = rolled === null;
      rolled = pl.last.n;
      if (!first) {
        const who = pl.last.who === board.me && !board.watching ? "You" : board.players[pl.last.who]?.name ?? "";
        const word = pl.last.result === "Planeswalk" ? "Planeswalk" : pl.last.result === "Chaos" ? "Chaos" : "Blank";
        const badge = el("div", "plane-result " + word.toLowerCase(), { left: px(x - 10), top: px(y - 70), zIndex: 980 });
        badge.append(document.createTextNode(`${who} `), el("b", null, null, word));
        ctx.layer.append(badge);
        setTimeout(() => badge.remove(), 2600);
      }
    }
  }

  // ---- the stack and the turn ---------------------------------------------------------------------------------

  // what a spell or ability aims at, where it is on the table
  function aimAt(ctx, t) {
    return t.player != null ? ctx.lives.get(t.player) : t.card != null ? ctx.at.get(t.card) : t.item != null ? ctx.stackAt[t.item] : null;
  }

  // the stack, oldest first; what is being tried lies on top of it, as it would once done
  function stack(ctx, g, board) {
    const items = board.stack;
    const ghost = ctx.ghost;
    // what is being resolved has left the stack: it lies on top of it, marked, while a question about it is asked
    const res = board.resolving;
    if (!items.length && !ghost && !res) return;
    const name = (pid) => (pid === board.me && !board.watching ? "You" : board.players[pid]?.name ?? "");
    const aimName = (t) => (t.player != null ? name(t.player) : t.item != null ? (board.stack[t.item]?.card?.name ?? "a spell") : t.name ?? "a hidden card");
    const first = g.multi ? 348 : 196;
    const n = items.length + (res ? 1 : 0) + (ghost ? 1 : 0);
    // the card that what resolves is about lies below it, above the buttons, and so does the menu of what it asks: a
    // high stack moves together for them
    const lowest = 598;
    const room = Math.min(res?.about ? lowest - 110 - first : 300, ctx.menuLines ? 670 - ctx.menuLines * 38 - first : 300);
    // "Resolve stack" stands between several things and the molten button: they move together for it, as far as their
    // names can still be read
    const several = items.length > 1 && !res && !ghost && ctx.ask?.priority;
    const most = Math.min(35, n > 1 ? Math.max(0, room) / (n - 1) : 35);
    const step = several ? Math.min(most, Math.max(22, (440 - first) / (n - 1))) : most;
    // the modes that were chosen for a spell or ability stand under its name: those of one that lies under others move
    // what is above it down, as far as there is room, and otherwise they are in the line with its name
    const modesOf = (it) => {
      const times = new Map();
      for (const m of it.modes ?? []) times.set(m, (times.get(m) ?? 0) + 1);
      return [...times].map(([m, k]) => (k > 1 ? `${m} (\u00d7${k})` : m));
    };
    const under = items.filter((it, i) => i < n - 1 && it.modes?.length);
    const free = (several ? Math.max(440 - first, step * (n - 1)) : room) - step * (n - 1);
    const lines = under.length ? Math.max(0, Math.min(3, Math.floor(free / (20 * under.length)))) : 0;
    // how many lines each takes, with about as many letters as fit in one
    const tall = (modes) => modes.reduce((k, m) => k + Math.ceil(m.length / 22), 0);
    const below = (it) => (under.includes(it) ? Math.min(lines, tall(modesOf(it))) : 0);
    const says = (y, text, most, dim) => {
      const e = el("div", "word stack-word stack-says" + (dim ? " resolving-text" : ""), { right: px(208), left: "auto", top: px(y), zIndex: 760 });
      for (const t of text) {
        const line = el("div", null, { WebkitLineClamp: String(most) });
        line.append(rich(t, 16));
        e.append(line);
      }
      e.title = text.join("\n");
      ctx.layer.append(e);
    };
    const whole = (y, modes) => says(y + 32, modes, tall(modes) <= 9 ? 9 : Math.max(2, Math.floor(9 / modes.length)));
    const label = (y, who, what) => {
      // at most as wide as the room that the opponent's stops leave it; a long aim is cut with dots
      const e = el("div", "word stack-word", { right: px(208), left: "auto", top: px(y + 3), height: "30px", maxWidth: "190px", display: "flex", gap: "9px", fontSize: "21px", fontWeight: 600, zIndex: 760 });
      e.append(el("span", null, { color: "var(--ink-dim)", flex: "none" }, who), el("span", null, { color: "var(--gold)", minWidth: "0", overflow: "hidden", textOverflow: "ellipsis" }, what));
      if (what.length > 16) e.title = what;
      ctx.layer.append(e);
    };
    let down = 0;
    items.forEach((it, i) => {
      const y = first + i * step + down;
      const isTop = i === items.length - 1;
      ctx.stackAt[i] = [1320, y + 60];
      // an ability on the stack that a question offers is picked here: one of several of a card is told by where it is
      const lit = ctx.litItems?.get(i);
      const look = lit ?? (isTop && !ghost && !res ? "target" : it.trigger ? "trigger" : undefined);
      const e = card(it.card, 150, { x: 1246, y, turn: [1.2, -0.8, 0.6, -1.2, 0.8][i % 5], look, z: 700 + i, upright: true }, ctx);
      const act = ctx.onItem?.(i);
      if (act) {
        e.classList.add("can");
        e.onclick = (ev) => { ev.stopPropagation(); act(i, ev); };
      }
      const aims = it.targets.map(aimName);
      const what = aims.length ? "at " + aims.join(", ") : it.spell ? "" : it.trigger ? "trigger" : "ability";
      const modes = modesOf(it), its = below(it);
      const beside = modes.length && i < n - 1 && !its;
      label(y, name(it.who), beside ? [aims.length ? what : "", modes.join("; ")].filter(Boolean).join(": ") : what);
      if (its) says(y + Math.max(24, step - 5), its < modes.length ? [modes.join("; ")] : modes, Math.max(1, Math.floor(its / modes.length)));
      else if (modes.length && !beside) whole(y, modes);
      down += its * 20;
      if (isTop && !ghost && !res) {
        for (const t of it.targets) {
          const to = aimAt(ctx, t);
          if (to) ctx.arrows.push([[1250, y + 60], to, 11, "hot"]);
        }
      }
    });
    if (res) {
      const y = first + items.length * step + down;
      ctx.stackAt[items.length] = [1320, y + 60];
      const e = card(res.card, 150, { x: 1246, y, turn: 0, look: "target", z: 750, upright: true, still: true }, ctx);
      e.classList.add("resolving");
      ctx.resolving = { id: res.card?.id, x: 1321, y: y + 105 };
      const aims = res.targets.map(aimName);
      label(y, name(res.who), aims.length ? "resolving, at " + aims.join(", ") : "resolving");
      // what it does, beside it: small, a few lines, unless the question says it already
      const modes = modesOf(res);
      if (modes.length) whole(y, modes);
      else if (res.text && !ctx.ask?.question?.includes(res.text)) says(y + 32, [res.text], 3, true);
      // the card it is about, such as the one that was sacrificed
      if (res.about) ctx.resolving.about = { left: 1262, top: Math.min(y + 222, lowest), w: 117, h: 147 };
      if (res.about) card(res.about, 105, { x: 1268, y: Math.min(y + 222, lowest), turn: -1.5, look: "pay", z: 755, upright: true, still: true }, ctx);
      for (const t of res.targets) {
        const to = aimAt(ctx, t);
        if (to) ctx.arrows.push([[1250, y + 60], to, 11, "hot"]);
      }
    }
    if (ghost) {
      const y = first + (items.length + (res ? 1 : 0)) * step + down;
      if (ghost.card) card(ghost.card, 150, { x: 1246, y, turn: 0, look: "target", z: 760, upright: true, still: true }, ctx);
      ctx.ghostAt = [1250, y + 60];
      const aims = (ghost.targets ?? []).map(aimName);
      label(y, board.watching ? board.players[board.me]?.name ?? "" : "You", aims.length ? "at " + aims.join(", ") : "");
      for (const t of ghost.targets ?? []) {
        const to = aimAt(ctx, t);
        if (to) ctx.arrows.push([ctx.ghostAt, to, 11, "hot"]);
      }
    }
  }

  // three dots that pulse one after the other, while Claude thinks for a seat. They keep their time over drawings
  function dots(beside) {
    const e = el("span", "thinking" + (window.Skin.lines.grid ? " square" : "") + (window.Motion?.on() === false ? " still" : "") + (beside ? " " + beside : ""));
    e.style.setProperty("--at", `-${Date.now() % 1200}ms`);
    e.setAttribute("aria-hidden", "true");
    e.append(el("i"), el("i"), el("i"));
    return e;
  }

  // "Ada is thinking…" on one line in `room`: set smaller, and a name that is still too long is cut short
  function fitThinking(w, room) {
    const name = w.firstChild;
    const run = () => {
      if (!w.isConnected) return;
      name.style.maxWidth = "";
      w.classList.remove("narrow");
      const shrink = () => {
        w.style.removeProperty("font-size");
        let size = parseFloat(getComputedStyle(w).fontSize) || 30;
        const set = () => w.style.setProperty("font-size", px(size), "important");
        set();
        while (size > 16 && w.offsetWidth > room) { size -= 1; set(); }
      };
      shrink();
      // a skin whose words for this are very wide has a narrower face for a long name (8-bit)
      if (w.offsetWidth > room) { w.classList.add("narrow"); shrink(); }
      if (w.offsetWidth > room) name.style.maxWidth = px(Math.max(24, room - (w.offsetWidth - name.offsetWidth)));
    };
    run();
    // again once the skin's font is there
    const s = getComputedStyle(w);
    document.fonts?.load(`${s.fontWeight} 30px ${s.fontFamily}`, w.textContent).then(run, () => {});
  }

  // a stud: a hole in the steel, or a drop of molten metal in it where play stops
  function stud(on, d) {
    return el("span", "stud" + (on ? " on" : ""), { width: px(d), height: px(d) });
  }

  // an opponent's stops in words, small, under their life, and the way to change them
  function stopLine(ctx, p, x, y, w, o = {}) {
    // somebody who only watches stops nowhere
    if (ctx.watching) return;
    const set = ctx.stopsOf?.(p.id) ?? defaultStops(false);
    const named = STEPS.filter((_, i) => set[i]).map((st) => st[0]);
    const box = el("div", "stopline", { left: px(x), top: px(y), width: px(w), fontSize: px(o.size ?? 16), textAlign: o.align ?? "right", zIndex: 700 });
    const text = el("div", "stops-text", o.lines ? { WebkitLineClamp: String(o.lines) } : null, named.length ? "stops: " + named.join(" \u00b7 ") : "no stops");
    text.title = named.length ? STEPS.filter((_, i) => set[i]).map((st) => st[2]).join(", ") : "";
    const why = ctx.steppedIn?.get(p.id);
    if (why != null) {
      text.textContent = "Built-in AI";
      text.title = why;
      text.classList.add("stepped");
    }
    const edit = el("button", "stops-edit", null, "stop on\u2026");
    edit.setAttribute("aria-label", `Choose where to stop on ${p.name ?? "their"}'s turns`);
    edit.onclick = (e) => { e.stopPropagation(); ctx.onStopWindow?.(p.id); };
    box.append(text, edit);
    ctx.layer.append(box);
  }

  // the window of one player's stops: every step by name, each toggled by a click
  function stopWindow(ctx, board, pid, close) {
    const p = board.players[pid];
    const veil = el("div", null, { position: "absolute", left: "0px", top: "0px", width: "1440px", height: "900px", zIndex: 2100 });
    const scrim = el("div", "dk-scrim", { position: "absolute", left: "0px", top: "0px", width: "1440px", height: "900px" });
    const X = 370, Y = 150, PW = 700, PH = 600;
    const plate = el("div", "dk-plate", { position: "absolute", left: px(X), top: px(Y), width: px(PW), height: px(PH), overflow: "hidden", borderRadius: "6px" });
    plate.append(window.Steel(window.Skin.slab()));
    plate.firstChild.style.cssText = `position:absolute;left:${-X}px;top:${-Y}px`;
    veil.append(scrim, plate);
    const inner = el("div", null, { position: "absolute", left: px(X), top: px(Y), width: px(PW), height: px(PH) });
    veil.append(inner);
    const who = p.id === board.me ? "your turns" : `${p.name}'s turns`;
    inner.append(el("h2", "dk-adv-title", { position: "absolute", left: "40px", top: "24px", margin: "0", fontSize: "44px" }, `Stops on ${who}`));
    inner.append(el("div", "dk-adv-label", { position: "absolute", left: "42px", top: "84px", fontSize: "20px" }, "play stops here when this step comes"));
    const set = ctx.stopsOf?.(p.id) ?? defaultStops(p.id === board.me);
    SPELLED.forEach((name, i) => {
      const on = !!set[i];
      const col = i < 6 ? 0 : 1, rowAt = i % 6;
      const b = el("button", "stopopt" + (on ? " on" : ""), { position: "absolute", left: px(40 + col * 320), top: px(132 + rowAt * 60), width: "300px", height: "52px" });
      b.append(stud(on, 18), el("span", null, null, name));
      b.setAttribute("aria-label", `${on ? "Stop" : "No stop"} at ${STEPS[i][2].toLowerCase()} on ${who}`);
      b.setAttribute("aria-pressed", on);
      b.onclick = (e) => { e.stopPropagation(); ctx.onStop?.(p.id, i, !on); };
      inner.append(b);
    });
    const f = window.Skin.fit("Done", 54);
    const done = el("button", "billet", { position: "absolute", left: px(PW - 40 - f.w), top: px(PH - 40 - f.h), width: px(f.w), height: px(f.h), fontSize: "54px", lineHeight: px(f.h) });
    done.insertAdjacentHTML("beforeend", window.Skin.billet(f.w, f.h));
    done.append(el("span", null, null, "Done"));
    done.onclick = close;
    inner.append(done);
    scrim.onclick = close;
    return veil;
  }

  function turn(ctx, g, board) {
    const rot = (Math.atan(-g.slope) * 180) / Math.PI;
    const active = board.players[board.active];
    const mineTurn = active.id === board.me && !board.watching;
    const whose = board.waiting ?? (mineTurn ? "Your turn" : `${active.name}'s turn`);
    // a puzzle says what it asks in place of "Your turn"; a click shows the rest
    const goal = mineTurn && ctx.goal;
    const w = el(goal ? "button" : "div", "whose" + (goal ? " pz-ask" : ""), { left: "24px", top: px(g.crackY(24) + (g.multi ? 52 : -68)), fontSize: "30px", fontWeight: 700, transform: `rotate(${rot}deg)`, zIndex: 20 }, goal ? goal.text : whose);
    ctx.layer.append(w);
    if (goal) w.onclick = goal.show;
    const thinker = ctx.thinking == null ? null : board.players[ctx.thinking];
    // left of the first card, whoever it names: under the steps with several opponents, whose cards reach the crack
    if (thinker) {
      w.replaceChildren(el("span", "thinking-name", null, thinker.name), el("span", null, null, " is thinking\u2026"));
      // the pixel skins snap text to their font's sizes: these two keep the size of the whole
      for (const part of w.children) part.dataset.px = "1";
      w.title = `${thinker.name} is thinking`;
      w.classList.add("thinks");
      fitThinking(w, g.multi ? 264 : 172);
    } else window.Puzzles.fit(w, g.multi ? 264 : 164, g.multi);
    const set = board.watching ? [] : ctx.stopsOf?.(active.id) ?? defaultStops(active.id === board.me);
    const who = mineTurn ? "your turns" : `${active.name}'s turns`;
    STEPS.forEach(([name, big, long], i) => {
      const x = g.starts[i];
      const now = i === g.now;
      const on = !!set[i];
      const fg = i < g.now ? "var(--done-step)" : now ? "var(--now-step)" : big ? "var(--later-step)" : "var(--later-minor)";
      const e = el("button", "step", { left: px(x), top: px(g.crackY(x) + (now ? 4 : big ? 8 : 12)), color: fg, fontSize: px(stepSize(i, g.now)), fontWeight: now ? 700 : big ? 500 : 600, transform: `rotate(${rot}deg)`, zIndex: now ? 460 : 40 });
      // over the arrows (900) where no card of the stack lies, at the right
      if (window.Skin.lines.stepsOnTop && !(ctx.stacked && g.starts[i] + stepWidth(i, g.now) > 1236)) e.style.zIndex = 905;
      e.append(stud(on, big || now ? 15 : 10), el("span", null, null, name));
      e.setAttribute("aria-label", `${on ? "Stop" : "No stop"} at ${long.toLowerCase()} on ${who}`);
      e.setAttribute("aria-pressed", on);
      e.title = long;
      e.onclick = () => ctx.onStop?.(active.id, i, !on);
      if (board.watching) e.disabled = true;
      ctx.layer.append(e);
    });
  }

  // how thick an arrow is for this many creatures
  const thick = (base, n) => Math.min(base + 8, base + Math.log2(n) * 1.8);

  // where each of many arrows ends: side by side across the way they come, in the order they start, so that none cross
  function fan(list, to) {
    const mid = [0, 1].map((k) => list.reduce((s, f) => s + f.at[k], 0) / list.length);
    // arrows are bent (`arrows`), so they come in turned a little from the straight line
    const dx = to[0] - mid[0], dy = to[1] - mid[1];
    const way = [dx / 2 + dy * 0.18, dy / 2 - dx * 0.18], d = Math.hypot(...way) || 1;
    const across = [-way[1] / d, way[0] / d];
    // from which side of the straight line it comes, as an angle
    const side = (f) => { const v = [f.at[0] - to[0], f.at[1] - to[1]]; return (v[1] * dx - v[0] * dy) / (Math.hypot(...v) || 1); };
    const apart = Math.min(14, 72 / (list.length - 1));
    return [...list].sort((a, b) => side(a) - side(b)).map((f, i) => {
      const off = (i - (list.length - 1) / 2) * apart;
      return [f, [to[0] + across[0] * off, to[1] + across[1] * off]];
    });
  }

  // attacks with hot arrows, blocks with steel ones: one for each pile, not for each creature. A defender that more
  // than three piles attack gets one thick thread from the middle of them, unless the settings want one for each.
  function combat(ctx, board) {
    const attacks = new Map(), blocks = new Map();
    for (const p of board.players) for (const c of p.battlefield) {
      const mid = ctx.at.get(c.id);
      if (!mid) continue;
      // the edge of the pile that faces `to`
      const edge = (to) => {
        const [hw, hh] = ctx.boxes.get(c.id) ?? [0, 0];
        const dx = to[0] - mid[0], dy = to[1] - mid[1], d = Math.hypot(dx, dy) || 1;
        const r = Math.max(0, Math.min(hw / (Math.abs(dx) / d || 1e-9), hh / (Math.abs(dy) / d || 1e-9)) - 10);
        // never from under the card before it, which would seem to be the one that attacks
        return [Math.max(mid[0] + (dx / d) * r, ctx.covered.get(c.id) ?? -Infinity), mid[1] + (dy / d) * r];
      };
      if (c.attacking) {
        const t = c.attacking;
        const to = t.player != null ? ctx.lives.get(t.player) : ctx.at.get(t.card);
        if (!to) continue;
        const from = edge(to);
        const k = to.join();
        if (!attacks.has(k)) attacks.set(k, { to, from: new Map() });
        const fk = from.join();
        const f = attacks.get(k).from;
        f.set(fk, { at: from, n: (f.get(fk)?.n ?? 0) + 1 });
      }
      for (const a of c.blocking ?? []) {
        const to = ctx.at.get(a);
        if (!to) continue;
        const from = edge(to);
        const k = from.join() + ">" + to.join();
        blocks.set(k, { from, to, n: (blocks.get(k)?.n ?? 0) + 1 });
      }
    }
    for (const { to, from } of attacks.values()) {
      const list = [...from.values()];
      if (list.length <= 3) {
        // a skin may have their heads end side by side rather than on one spot
        const apart = window.Skin.lines.spread ?? 0;
        if (apart) list.sort((a, b) => a.at[0] - b.at[0]);
        for (const [i, f] of list.entries()) ctx.arrows.push([f.at, [to[0] + (i - (list.length - 1) / 2) * apart, to[1]], thick(15, f.n), "hot"]);
        continue;
      }
      if (ctx.eachAttack) {
        for (const [f, end] of fan(list, to)) ctx.arrows.push([f.at, end, thick(Math.max(8, 17 - list.length), f.n), "hot"]);
        continue;
      }
      const n = list.reduce((s, f) => s + f.n, 0);
      const mid = [0, 1].map((k) => list.reduce((s, f) => s + f.at[k] * f.n, 0) / n);
      ctx.arrows.push([mid, to, thick(17, n), "hot"]);
    }
    // a steel arrow stops at the edge of the attacker, short of its count
    const short = (from, to, by) => { const d = Math.hypot(from[0] - to[0], from[1] - to[1]) || 1; return [to[0] + ((from[0] - to[0]) * by) / d, to[1] + ((from[1] - to[1]) * by) / d]; };
    for (const b of blocks.values()) ctx.arrows.push([b.from, short(b.from, b.to, 44), thick(13, b.n), "steel"]);
    // what else the question is about, such as damage that an attacker deals to a blocker
    for (const [a, b, metal] of ctx.extraArrows ?? []) {
      const from = ctx.at.get(a), to = ctx.at.get(b);
      if (from && to) ctx.arrows.push([from, to, 13, metal]);
    }
  }

  function arrows(ctx) {
    ctx.arrowKeys = new Set();
    if (!ctx.arrows.length) return;
    const drawn = [], fresh = [];
    for (const [from, to, w, metal] of ctx.arrows) {
      const mx = (from[0] + to[0]) / 2, my = (from[1] + to[1]) / 2;
      const dx = to[0] - from[0], dy = to[1] - from[1];
      const bend = [mx - dy * 0.18, my + dx * 0.18];
      const key = JSON.stringify([from, to]);
      ctx.arrowKeys.add(key);
      // an arrow that was not there at the last drawing is a picture of its own, so that it can grow from its source
      (ctx.arrowsSeen && !ctx.arrowsSeen.has(key) ? fresh : drawn).push([window.Skin.arrow(from, bend, to, w, metal), from]);
    }
    const svg = (parts, extra = "") => `<svg ${extra} width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" aria-hidden="true" style="position:absolute;left:0;top:0;pointer-events:none;z-index:900">${parts}</svg>`;
    if (drawn.length) ctx.layer.insertAdjacentHTML("beforeend", svg(drawn.map((a) => a[0]).join("")));
    for (const [part, from] of fresh) ctx.layer.insertAdjacentHTML("beforeend", svg(part, `class="fresh" data-from="${Math.round(from[0])} ${Math.round(from[1])}"`));
  }

  // which cards the question is about, to light them
  function lights(ask) {
    const lit = new Map();
    if (!ask) return lit;
    for (const c of ask.choices) {
      if (c.card == null) continue;
      if (ask.priority) {
        if (["play", "cast", "activate", "special"].includes(c.kind)) lit.set(c.card, "usable");
      } else lit.set(c.card, "pay");
    }
    return lit;
  }

  // a few words on what a card or a player is about to go through: how often it triggers, life to come; and why
  // something can't be done, next to the card, for a moment
  function tags(ctx, play) {
    for (const [id, text] of play.notes ?? []) {
      const at = ctx.at.get(id);
      if (at) ctx.layer.append(el("div", "note", { left: px(Math.min(W - 330, Math.max(10, at[0] - 160))), top: px(at[1] - 96), zIndex: 960 }, text));
    }
    for (const [id, text, cls] of play.tags ?? []) {
      const at = ctx.at.get(id);
      // damage coming at a planeswalker or battle is written over it, clear of the arrows
      const dy = cls === "loss" ? -86 : -22;
      if (at) ctx.layer.append(el("div", "tag" + (cls ? " " + cls : ""), { left: px(at[0] - 75), top: px(at[1] + dy), zIndex: 950 }, text));
    }
    for (const [pid, by] of play.lifeTags ?? []) {
      const at = ctx.lives.get(pid);
      if (at) ctx.layer.append(el("div", "tag life-tag " + (by < 0 ? "loss" : "gain") + (pid === ctx.me ? " mine" : " theirs") + (ctx.lives.size > 2 ? " multi" : ""), { left: px(at[0] - 10), top: px(at[1] - 74), zIndex: 950 }, (by < 0 ? "−" : "+") + Math.abs(by)));
    }
  }

  // ---- looking through a zone -----------------------------------------------------------------------------------

  function zoneViewer(ctx, board, pid, close) {
    const p = board.players[pid];
    const veil = el("div", "overlay veil", { zIndex: 2000 });
    const inner = el("div", "inner");
    veil.append(inner);
    const sub = { ...ctx, layer: inner, at: new Map() };
    const whose = p.id === board.me && !board.watching ? "Your" : `${p.name}'s`;
    const size = 116, step = 146, per = 9;
    let y = 96;
    const section = (title, cards) => {
      const head = el("div", "panel-title", { position: "absolute", left: "64px", top: px(y), fontSize: "40px", fontWeight: 600 });
      head.append(document.createTextNode(title + " "), el("span", null, { color: "var(--gold)" }, String(cards.length)));
      inner.append(head);
      y += 58;
      cards.forEach((c, i) => {
        const at = { x: 64 + (i % per) * step, y: y + Math.floor(i / per) * (size * 1.4 + 26) };
        card({ ...c, tapped: false }, size, { x: at.x, y: at.y, turn: 0, z: 10 + i }, sub);
      });
      y += Math.max(1, Math.ceil(cards.length / per)) * (size * 1.4 + 26) + 30;
    };
    section(`${whose} graveyard`, p.graveyard);
    section(`${whose} exile`, p.exile);
    const lit = [...p.graveyard, ...p.exile].some((c) => ctx.lit.get(c.id) === "usable");
    if (lit) {
      const note = el("div", "word", { position: "absolute", left: "64px", top: px(y), fontSize: "22px", color: "var(--lit-note)" }, "lit: yours to cast or use from here");
      inner.append(note);
    }
    const shut = el("button", "close second", { position: "absolute", right: "40px", top: "24px", left: "auto", bottom: "auto", width: "auto" }, "Close");
    shut.onclick = close;
    inner.append(shut);
    veil.onclick = (e) => { if (e.target === veil || e.target === inner) close(); };
    return veil;
  }

  // ---- looking through a deck, when decklists are public ---------------------------------------------------------

  // the deck of player `p` (`{ commander, main }`, each card with its `count`) in piles by mana value; `mine` if it is
  // the deck of whoever looks
  function deckViewer(list, mine, p, picture, close) {
    const veil = el("div", "overlay veil deck-veil", { zIndex: 2000 });
    const inner = el("div", "inner");
    veil.append(inner);
    const ctx = { layer: inner, at: new Map(), lit: new Map(), picture };
    const head = el("div", "panel-title deck-title", { position: "absolute", left: "64px", top: "40px", fontSize: "40px", fontWeight: 600, whiteSpace: "nowrap" });
    head.append(el("span", "deck-whose", null, mine ? "Your" : `${p.name}'s`), " deck ", el("span", null, { color: "var(--gold)" }, String(window.Lists.total(list))));
    inner.append(head);
    const cols = window.Lists.columns(list), size = 116;
    const { step, dy } = window.Lists.spacing(cols, size);
    cols.forEach((col, i) => {
      const x = 64 + i * step;
      if (col.title) {
        const h = el("div", "word", { position: "absolute", left: px(x), top: "108px", fontSize: "22px", color: "var(--ink-other)", whiteSpace: "nowrap" }, col.title + " ");
        if (col.count != null) h.append(el("span", null, { color: "var(--gold)" }, String(col.count)));
        inner.append(h);
      }
      col.cards.forEach((c, k) => {
        const y = 146 + k * dy;
        card({ name: c.name, img: c.img, colors: c.colors, types: c.types, cost: c.cost }, size, { x, y, turn: 0, z: 10 + k, bare: true }, ctx);
        if (c.count > 1) inner.append(el("div", "pip cold deck-copies", { position: "absolute", left: px(x - 14), top: px(y - 2), width: "30px", height: "26px", background: "var(--pip-C)", zIndex: 60 + k, fontWeight: 700, fontSize: "17px" }, String(c.count)));
      });
    });
    const shut = el("button", "close second", { position: "absolute", right: "40px", top: "24px", left: "auto", bottom: "auto", width: "auto" }, "Close");
    shut.onclick = close;
    inner.append(shut);
    veil.onclick = (e) => { if (e.target === veil || e.target === inner) close(); };
    return veil;
  }

  // ---- all of it ------------------------------------------------------------------------------------------------

  // every permanent by its id
  function cardsOf(board) {
    const byId = new Map();
    for (const p of board?.players ?? []) for (const c of p.battlefield ?? []) byId.set(c.id, c);
    return byId;
  }

  // a window over the table: motion.js lets it fade in when it opens
  const win = (e, name) => { e.dataset.win = name; return e; };

  // draws `board` into `stage`; `ui` has the question, what is open, and what to do when something is clicked
  function draw(stage, ui) {
    stage.replaceChildren();
    // the board as the question shows it: with the attacks or blocks that are being declared
    const board = ui.play?.board ?? ui.board;
    const blank = { players: [{ id: 0, name: "You", me: true, active: true, battlefield: [] }, { id: 1, battlefield: [] }], me: 0, step: 2, active: 0 };
    const g = geometry(board ?? blank);
    if (ui.fill) {
      // how far the window reaches past the table, at the sides or above and below
      const k = Math.min(window.innerWidth / 1440, window.innerHeight / 900) || 1;
      g.fill = [window.innerWidth / k - 1440, window.innerHeight / k - 900].map((over) => Math.ceil(Math.max(0, over) / 2));
    }
    stage.append(window.Steel(window.Skin.table(g), "table"));
    stage.lastChild.classList.add("svg-layer");
    const layer = el("div", "layer");
    stage.append(layer);
    // what the question lets be clicked, and how it is lit: app.js
    const play = ui.play ?? {};
    const ctx = {
      layer, at: new Map(), boxes: new Map(), covered: new Map(), lives: new Map(), stackAt: [], arrows: [], laid: 0, ask: ui.ask, picture: ui.picture, openZone: ui.openZone,
      lit: play.lit ?? lights(ui.ask), marks: play.marks, litPlayers: play.litPlayers, playerTips: play.playerTips, onCard: play.onCard, onPlayer: play.onPlayer, ghost: play.ghost, tips: play.tips,
      extraArrows: play.arrows, eachAttack: ui.eachAttack, menuLines: ui.menuLines, arrowsSeen: ui.arrowsSeen, byId: cardsOf(board), onItem: play.onItem, litItems: play.litItems,
      openDeck: board && !board.watching && ui.lists ? ui.openDeck : null, ...window.Lists.said(board?.watching ? null : ui.claude),
      me: board?.me, watching: board?.watching, awayText: ui.awayText, onRemove: ui.onRemove, canRemove: ui.canRemove, goal: ui.goal, stopsOf: ui.stopsOf, onStop: ui.onStop, onStopWindow: ui.openStops, scale: ui.scale ?? 1,
    };
    if (board) {
      ({ on: ctx.under, hosted: ctx.hosted } = underneath(board));
      ctx.stacked = board.stack.length > 0 || !!ctx.ghost || !!board.resolving;
      g.foes.forEach((p, k) => opponent(ctx, g, p, k));
      mine(ctx, g, g.me, board);
      turn(ctx, g, board);
      stack(ctx, g, board);
      planes(ctx, board);
      combat(ctx, board);
      tags(ctx, play);
      arrows(ctx);
      if (ui.zone != null && board.players[ui.zone]) stage.append(win(zoneViewer(ctx, board, ui.zone, ui.closeZone), "zone"));
      if (ui.stopWin != null && board.players[ui.stopWin]) stage.append(win(stopWindow(ctx, board, ui.stopWin, ui.closeStops), "stops"));
    }
    return ctx;
  }

  return { draw, deckViewer, rich, rules, fitRules, pip, card, turned, symbols, GLYPH, el, px, pileKey, cardsOf, handPlaces, STEPS, SPELLED, defaultStops };
})();
