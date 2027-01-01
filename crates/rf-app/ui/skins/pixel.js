// What the two pixel-art skins share: drawing on a grid, the bitmaps, and the parts of `window.Skin`. A theme
// (pixel8/skin.js, pixel16/skin.js, loaded before this) sets `window.PIXEL`: its colours, the size of its art pixel
// (`G`, the wished size on the 1440x900 table) and how the table is painted.
//
// The table is laid out at 1440x900 and scaled to the window. Art is not scaled with it: an art pixel is a whole
// number of device pixels, the nearest to G at the window's scale, and everything drawn is drawn in art pixels of that
// size (`unit().a` in table units). So positions round, the pixels never.
"use strict";

window.Skin = (() => {
  const T = window.PIXEL;
  const G = T.G, C = T.colors;

  // the scale of the table in the window, device pixels to a table unit (`r`), device pixels to an art pixel (`A`),
  // and the art pixel in table units (`a`)
  function unit() {
    const k = Math.min((window.innerWidth || 1440) / 1440, (window.innerHeight || 900) / 900) || 1;
    const r = k * (window.devicePixelRatio || 1), A = Math.max(1, Math.round(G * r));
    return { r, A, a: A / r };
  }
  // something nominally `s` table units to its pixel, at a whole number of device pixels
  const dot = (s) => { const { r } = unit(); return Math.max(1, Math.round(s * r)) / r; };
  const num = (v) => +v.toFixed(4);

  // ---- a buffer of art pixels -------------------------------------------------------------------------------
  class Pix {
    // `at`, for a picture of the table: { a, ox, oy }, the art pixel and where the table's corner lies in it
    constructor(w, h, at = {}) { this.w = w; this.h = h; this.d = new Array(w * h).fill(null); this.a = at.a ?? G; this.ox = at.ox ?? 0; this.oy = at.oy ?? 0; }
    // the art pixel of a place on the table
    X(v) { return Math.round(v / this.a) + this.ox; }
    Y(v) { return Math.round(v / this.a) + this.oy; }
    n(v) { return Math.round(v / this.a); }
    // one canvas pixel to an art pixel; the page enlarges it without smoothing
    canvas() {
      const c = document.createElement("canvas");
      c.width = this.w; c.height = this.h;
      const g = c.getContext("2d"), data = g.createImageData(this.w, this.h), seen = new Map();
      this.d.forEach((col, i) => {
        if (!col) return;
        let v = seen.get(col);
        if (!v) seen.set(col, (v = [1, 3, 5].map((k) => parseInt(col.slice(k, k + 2), 16))));
        data.data.set([...v, 255], i * 4);
      });
      g.putImageData(data, 0, 0);
      return c;
    }
    set(x, y, c) { x = Math.floor(x); y = Math.floor(y); if (x >= 0 && y >= 0 && x < this.w && y < this.h) this.d[y * this.w + x] = c; }
    get(x, y) { return x >= 0 && y >= 0 && x < this.w && y < this.h ? this.d[y * this.w + x] : null; }
    rect(x, y, w, h, c) { for (let j = Math.floor(y); j < Math.floor(y + h); j++) for (let i = Math.floor(x); i < Math.floor(x + w); i++) this.set(i, j, c); }
    // every other pixel: how one colour is laid half over another
    dither(x, y, w, h, c, step = 2) { for (let j = Math.floor(y); j < y + h; j++) for (let i = Math.floor(x); i < x + w; i++) if ((i + j) % step === 0) this.set(i, j, c); }
    bmp(rows, x, y, colors, scale = 1) {
      rows.forEach((r, j) => [...r].forEach((ch, i) => { if (colors[ch]) this.rect(x + i * scale, y + j * scale, scale, scale, colors[ch]); }));
    }
    // the runs of one colour, a path for each colour: `size` screen pixels to an art pixel
    paths(size) {
      const by = new Map();
      for (let y = 0; y < this.h; y++) for (let x = 0; x < this.w;) {
        const c = this.d[y * this.w + x];
        let n = 1;
        while (x + n < this.w && this.d[y * this.w + x + n] === c) n++;
        if (c) { if (!by.has(c)) by.set(c, []); by.get(c).push(`M${num(x * size)} ${num(y * size)}h${num(n * size)}v${num(size)}h-${num(n * size)}z`); }
        x += n;
      }
      return [...by].map(([c, p]) => `<path fill="${c}" d="${p.join("")}"/>`).join("");
    }
    svg(size = G, extra = "") {
      return `<svg xmlns="http://www.w3.org/2000/svg" ${extra} width="${num(this.w * size)}" height="${num(this.h * size)}" viewBox="0 0 ${num(this.w * size)} ${num(this.h * size)}" shape-rendering="crispEdges" preserveAspectRatio="none">${this.paths(size)}</svg>`;
    }
    url(size = G) { return `url("data:image/svg+xml,${encodeURIComponent(this.svg(size))}")`; }
  }
  const bitmap = (rows, colors, size) => {
    const p = new Pix(Math.max(...rows.map((r) => r.length)), rows.length);
    p.bmp(rows, 0, 0, colors);
    return p.svg(size);
  };
  function dice(seed) {
    let a = seed >>> 0;
    return () => {
      a = (a + 0x6d2b79f5) >>> 0;
      let t = a;
      t = Math.imul(t ^ (t >>> 15), t | 1);
      t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
  }
  // cells inside a polygon (table coordinates), by rows
  function fillPoly(P, pts, paint) {
    const q = pts.map(([x, y]) => [x / P.a + P.ox, y / P.a + P.oy]);
    for (let j = 0; j < P.h; j++) {
      const cy = j + 0.5, xs = [];
      for (let i = 0; i < q.length; i++) {
        const a = q[i], b = q[(i + 1) % q.length];
        if ((a[1] <= cy) !== (b[1] <= cy)) xs.push(a[0] + ((cy - a[1]) / (b[1] - a[1])) * (b[0] - a[0]));
      }
      xs.sort((m, n) => m - n);
      for (let k = 0; k + 1 < xs.length; k += 2) for (let i = Math.round(xs[k]); i < Math.round(xs[k + 1]); i++) paint(P, i, j);
    }
  }
  // the cells along a line of points (table coordinates), one after the other
  function walk(P, pts) {
    const out = [], seen = new Set();
    for (let k = 1; k < pts.length; k++) {
      const a = pts[k - 1], b = pts[k], n = Math.ceil(Math.hypot(b[0] - a[0], b[1] - a[1]) / P.a) + 1;
      for (let s = 0; s <= n; s++) {
        const x = Math.floor((a[0] + ((b[0] - a[0]) * s) / n) / P.a) + P.ox, y = Math.floor((a[1] + ((b[1] - a[1]) * s) / n) / P.a) + P.oy, key = x + "," + y;
        if (!seen.has(key)) { seen.add(key); out.push([x, y]); }
      }
    }
    return out;
  }

  // ---- the table ----------------------------------------------------------------------------------------------
  // the picture of the table and of how far the window reaches past it (`pad`, at each side and above and below)
  function cells(W, H, pad = [0, 0]) {
    const { a } = unit(), ox = Math.ceil(pad[0] / a), oy = Math.ceil(pad[1] / a);
    return new Pix(ox + Math.ceil((W + pad[0]) / a), oy + Math.ceil((H + pad[1]) / a), { a, ox, oy });
  }
  const floors = new Map();
  function floor(W, H, pad, table) {
    const P = cells(W, H, pad), key = [P.a, P.ox, P.oy, P.w, P.h, table].join();
    if (!floors.has(key)) {
      T.ground(P, dice(77), { table });
      floors.clear();
      floors.set(key, P);
    }
    return floors.get(key);
  }
  // put into the steel's box (steel.js): the art at one canvas pixel to an art pixel, scaled up by the art pixel
  const painted = (base, over) => (box) => {
    for (const P of [base, over]) {
      if (!P) continue;
      const c = P.canvas();
      Object.assign(c.style, { left: "0", top: "0", width: P.w + "px", height: P.h + "px", transformOrigin: "0 0",
        transform: `translate(${num(-P.ox * P.a)}px, ${num(-P.oy * P.a)}px) scale(${num(P.a)})` });
      box.append(c);
    }
  };

  function table(g) {
    const W = g.W, H = g.H, pad = g.fill || [0, 0];
    const base = floor(W, H, pad, true), P = cells(W, H, pad);
    // the plates and forks reach on to the edge of the window
    const out = ([x, y]) => [x <= 0 ? x - pad[0] : x >= W ? x + pad[0] : x, y <= 0 ? y - pad[1] : y];
    for (const p of g.plates) {
      // an opponent's side: the one whose turn it is is edged
      const n = p.pts.length;
      if (p.active) for (let i = 0; i < n; i++) walk(P, [out(p.pts[i]), out(p.pts[(i + 1) % n])]).forEach(([x, y], k) => { if (k % 4 < 2) P.rect(x, y, 2, 2, T.active); });
    }
    for (const f of g.forks) T.fork(P, walk(P, f.pts.map(out)), f.active);
    T.turnLine(P, { y: P.Y(g.crackY(0)), warm: P.X(g.warm), hot: P.X(g.hot), w: P.w });
    return { W, H, pad: [0, 0], base, over: P, paint: painted(base, P) };
  }

  // the slab of the menus: the same ground without its ornaments, with plates, lines and the line of the turn
  function slab(s = {}) {
    const W = 1440, H = s.h ?? 900, only = s.part, has = (k) => !only || only === k;
    const base = has("metal") ? floor(W, H, [0, 0], false) : null;
    if (!s.crack) return { W, H, pad: [0, 0], base, paint: painted(base) };
    const P = cells(W, H);
    if (has("metal")) for (const p of s.plates ?? []) if (p.shade > 0.2) fillPoly(P, p.pts, (Q, i, j) => { if ((i + j) % (p.shade > 0.4 ? 2 : 4) === 0 && i % 2 === 0) Q.set(i, j, T.black); });
    if (has("forks")) for (const f of s.forks ?? []) T.fork(P, walk(P, f), false);
    if (has("crack")) {
      const each = (x) => (!x?.length ? [] : Array.isArray(x[0][0]) ? x : [x]);
      const span = (ls) => { const xs = each(ls).flatMap((l) => l.map((q) => q[0])); return xs.length ? [Math.min(...xs), Math.max(...xs)] : [0, 0]; };
      const warm = span(s.warm)[1], hot = span(s.white ?? s.hot);
      const from = hot[0] || warm;
      // drawn only as far as the line goes: the deck builder's stops at its panel
      const Q = new Pix(P.w, P.h, P), ends = span(s.crack), left = Math.max(0, P.X(ends[0])), right = Math.min(P.w, ends[1] >= W ? P.w : P.X(ends[1]));
      T.turnLine(Q, { y: Q.Y(s.crack[Math.floor(s.crack.length / 2)][1]), warm: Q.X(from), hot: Q.X(Math.max(hot[1], warm)), w: right, menu: true });
      for (let y = 0; y < P.h; y++) for (let x = ends[0] <= 0 ? 0 : left; x < right; x++) { const c = Q.get(x, y); if (c) P.set(x, y, c); }
      for (const [x, sy] of s.sparks ?? []) { const i = P.X(x), j = P.Y(sy); P.rect(i, j - 1, 1, 3, T.spark); P.rect(i - 1, j, 3, 1, T.spark); }
    }
    return { W, H, pad: [0, 0], base, over: P, paint: painted(base, P) };
  }

  // ---- arrows -------------------------------------------------------------------------------------------------
  function arrow(from, bend, to, width, kind) {
    const A = unit().a;
    const at = (t) => [0, 1].map((k) => (1 - t) * (1 - t) * from[k] + 2 * t * (1 - t) * bend[k] + t * t * to[k]);
    const far = Math.hypot(to[0] - from[0], to[1] - from[1]) + 1;
    // thin: two or three art pixels of colour in a black edge; the head no bigger than it must be to point
    const head = Math.min(width * 2.2, far * 0.45), half = Math.max(1.5 * A, width * T.thin), wide = half + Math.max(2.5 * A, width * 0.55);
    const neck = 1 - head / far;
    const spine = Array.from({ length: 60 }, (_, i) => at((neck * i) / 59));
    const end = spine[59], n0 = Math.hypot(to[0] - end[0], to[1] - end[1]) || 1, u = [(to[0] - end[0]) / n0, (to[1] - end[1]) / n0];
    const corner = (s) => [end[0] - u[1] * s * wide, end[1] + u[0] * s * wide];
    const tri = [corner(1), to, corner(-1)];
    const inside = new Map();
    const xs = [...spine, ...tri].map((q) => q[0]), ys = [...spine, ...tri].map((q) => q[1]);
    const x0 = Math.floor((Math.min(...xs) - half) / A) - 2, x1 = Math.ceil((Math.max(...xs) + half) / A) + 2;
    const y0 = Math.floor((Math.min(...ys) - half) / A) - 2, y1 = Math.ceil((Math.max(...ys) + half) / A) + 2;
    const sign = (p, a, b) => (p[0] - b[0]) * (a[1] - b[1]) - (a[0] - b[0]) * (p[1] - b[1]);
    for (let j = y0; j <= y1; j++) for (let i = x0; i <= x1; i++) {
      const p = [(i + 0.5) * A, (j + 0.5) * A];
      const s = [sign(p, tri[0], tri[1]), sign(p, tri[1], tri[2]), sign(p, tri[2], tri[0])];
      if (s.every((v) => v <= 0) || s.every((v) => v >= 0)) { inside.set(i + "," + j, 1); continue; }
      let best = 1e9, k = 0;
      for (let q = 0; q < spine.length; q++) { const d = (spine[q][0] - p[0]) ** 2 + (spine[q][1] - p[1]) ** 2; if (d < best) { best = d; k = q; } }
      if (best <= half * half) inside.set(i + "," + j, 1);
    }
    const P = new Pix(x1 - x0 + 3, y1 - y0 + 3);
    const tone = T.arrows[kind] ?? T.arrows.hot;
    for (const key of inside.keys()) {
      const [i, j] = key.split(",").map(Number);
      P.set(i - x0 + 1, j - y0 + 1, tone);
    }
    for (const [key] of inside) {
      const [i, j] = key.split(",").map(Number);
      for (let a = -1; a <= 1; a++) for (let b = -1; b <= 1; b++) if (!inside.has(i + a + "," + (j + b))) P.set(i - x0 + 1 + a, j - y0 + 1 + b, T.black);
    }
    return `<g transform="translate(${num((x0 - 1) * A)} ${num((y0 - 1) * A)})" shape-rendering="crispEdges">${P.paths(A)}</g>`;
  }

  // ---- buttons, windows, frames -------------------------------------------------------------------------------
  // a box with stepped corners: outline, face, a light edge at the top and left and a dark one at the bottom and right
  function box(cw, ch, face, light, dark, line, deep = 2, down = false) {
    const P = new Pix(cw, ch);
    const cut = (x, y, w, h, c) => { P.rect(x + 1, y, w - 2, h, c); P.rect(x, y + 1, w, h - 2, c); };
    cut(0, 0, cw, ch, line);
    cut(1, 1, cw - 2, ch - 2, face);
    const hi = down ? dark : light, lo = down ? light : dark;
    P.rect(2, 1, cw - 4, deep, hi); P.rect(1, 2, deep, ch - 4, hi);
    P.rect(2, ch - 1 - deep, cw - 4, deep, lo); P.rect(cw - 1 - deep, 2, deep, ch - 4, lo);
    return P;
  }
  function billet(w = 268, h = Math.round((w * 136) / 268)) {
    const { a } = unit(), cw = Math.max(8, Math.round(w / a)), ch = Math.max(8, Math.round(h / a)), [face, light, dark] = T.button, deep = G === 4 ? 2 : 3;
    const part = (cls, down) => `<g class="${cls}">${box(cw, ch, down ? dark : face, light, down ? face : dark, T.black, deep, down).paths(a)}</g>`;
    // (as many whole art pixels as come nearest to the size asked for)
    return `<svg class="px-btn" width="${num(cw * a)}" height="${num(ch * a)}" viewBox="0 0 ${num(cw * a)} ${num(ch * a)}" aria-hidden="true" shape-rendering="crispEdges" style="position:absolute;left:0;top:0;overflow:visible">${part("up", false)}${part("down", true)}</svg>`;
  }
  // The word on a main button: `word` pixels of the face at the usual sizes (52 and more; the style file says the same
  // of the small ones), less for a long word that the layout sets smaller, in whole steps of the face's own pixels
  // where one is near enough
  const usual = () => (G === 4 ? [24, 16] : [64, 48]);
  const face = () => getComputedStyle(document.documentElement).getPropertyValue("--gothic").trim();
  function wordSize(size) {
    const [full, small] = usual();
    const wished = Math.max(small * 0.75, Math.min(full, (full * size) / 52));
    const per = EM[face().split(",")[0].replace(/["']/g, "")];
    if (!per || wished === full) return wished;
    const { r } = unit(), m = Math.floor((wished * r) / per), exact = (m * per) / r;
    return m >= 1 && exact >= wished * 0.8 ? exact : wished;
  }
  const ruler = document.createElement("canvas").getContext("2d");
  function fit(text, size) {
    const { a } = unit(), q = (n) => Math.ceil(n / (2 * a)) * 2 * a;
    const px = wordSize(size), font = `${px}px ${face()}`;
    // the face itself measures the word; before it is there, its width is taken from what it is known to be
    let w = ([...String(text)].length * T.advance(size) * px) / usual()[size >= 52 ? 0 : 1];
    if (ruler && document.fonts?.check(font)) { ruler.font = font; w = ruler.measureText(String(text)).width; }
    return { w: q(w + size * 0.9), h: q(size * 1.3) };
  }

  // ---- small pictures -----------------------------------------------------------------------------------------
  const INK = T.ink, GOLD = T.accent, K = T.black, RED = T.red;
  const eyeRows = ["....kkkkkkk....", "..kkwwwwwwwkk..", ".kwwwwbbbwwwwk.", "kwwwwbbkbbwwwwk", ".kwwwwbbbwwwwk.", "..kkwwwwwwwkk..", "....kkkkkkk...."];
  const eye = () => bitmap(eyeRows, { k: K, w: INK, b: T.blue }, dot(2)).replace("<svg ", '<svg class="eye" ');
  const handle = (pulled) => {
    const P = box(21, 11, T.button[0], T.button[1], T.button[2], K, 1);
    const rows = pulled ? ["....w....", "...www...", "..ww.ww..", ".ww...ww.", "ww.....ww"] : ["ww.....ww", ".ww...ww.", "..ww.ww..", "...www...", "....w...."];
    P.bmp(rows, 6, 3, { w: T.white });
    return P.svg(dot(4), 'class="handle" aria-hidden="true"');
  };
  // the mark in the deck builder that swaps piles for every card by itself (`apart` is what shows now): it draws the
  // other. In the colour of its button's words, so it lights as they do
  const deckView = (apart) => {
    const P = new Pix(19, 17), C = "currentColor";
    const boxes = apart ? [[1, 1, 7, 3], [1, 5, 7, 3], [1, 9, 7, 7], [11, 1, 7, 3], [11, 5, 7, 11]] : [1, 7, 13].flatMap((x) => [[x, 1, 5, 7], [x, 9, 5, 7]]);
    for (const [x, y, w, h] of boxes) { P.rect(x, y, w, 1, C); P.rect(x, y + h - 1, w, 1, C); P.rect(x, y, 1, h, C); P.rect(x + w - 1, y, 1, h, C); }
    return P.svg(dot(2), 'aria-hidden="true"');
  };
  const crown = (on) => bitmap(["...........", "k...kkk...k", "kk..kyk..kk", "kyk.kyk.kyk", "kyykyyykyyk", "kyyyyyyyyyk", "kyryyyyyryk", "kyyyyyyyyyk", "kkkkkkkkkkk"], on ? { k: K, y: GOLD, r: RED } : { k: K, y: T.dim, r: T.shade }, dot(4))
    .replace("<svg ", `<svg class="crown${on ? " on" : ""}" aria-hidden="true" `);
  const hourglass = () => bitmap(["kkkkkkkkk", "kwwwwwwwk", ".kyyyyyk.", "..kyyyk..", "...kyk...", "..kw.wk..", ".kw.y.wk.", "kwyyyyywk", "kkkkkkkkk"], { k: K, w: INK, y: GOLD }, dot(4))
    .replace("<svg ", '<svg style="width:100%;height:100%" ');
  // the seal of an effect in the command zone, in the colour of its frame: a star in a ring
  const seal = () => {
    const P = new Pix(17, 17), C = "currentColor";
    for (let y = 0; y < 17; y++) {
      for (let x = 0; x < 17; x++) {
        const dx = Math.abs(x - 8), dy = Math.abs(y - 8), r = Math.hypot(dx, dy);
        const star = dx + dy <= 2 || (Math.min(dx, dy) === 0 && dx + dy <= 5);
        if (r <= 8.5) P.rect(x, y, 1, 1, star || Math.abs(r - 7) < 0.5 ? C : K);
      }
    }
    return P.svg(dot(4), 'style="width:100%;height:100%" aria-hidden="true"');
  };
  // the spark on a permanent that something is at work on
  const spark = () => bitmap(["....y....", "....y....", "...yyy...", "..yywyy..", "yyywwwyyy", "..yywyy..", "...yyy...", "....y....", "....y...."], { w: INK, y: GOLD }, dot(4))
    .replace("<svg ", '<svg style="width:100%;height:100%" ');
  const sized = (rows, colors, size, cls) => {
    const cols = rows[0].length, s = dot(size / cols);
    return bitmap(rows, colors, s).replace("<svg ", `<svg class="${cls}" `);
  };
  const planeIcon = (size) => sized(["kkkkkkkkkkkk", "kwwwwwwwwwwk", "kw..wwww..wk", "kw.w....w.wk", "kw.w.ww.w.wk", "kw.w.w..w.wk", "kwwwwwwwwwwk", "kkkkkkkkkkkk"], { k: K, w: INK }, size, "plane-icon");
  const tick = (size) => sized([".........", "........w", ".......ww", "w.....ww.", "ww...ww..", ".ww.ww...", "..www....", "...w....."], { w: GOLD }, size, "plane-tick-mark");
  const MAG = ["..kkkk....", ".k....k...", "k......k..", "k......k..", "k......k..", "k......k..", ".k....k...", "..kkkkk...", "......kk..", ".......kk."];
  const glass = (size, cls = "", style = "") => bitmap(MAG, { k: T.soft }, dot(size / 10)).replace("<svg ", `<svg ${cls ? `class="${cls}" ` : ""}${style ? `style="${style}" ` : ""}`);
  const ember = (style) => {
    const P = new Pix(100, 40);
    for (let x = 0; x < 100; x += 6) P.rect(x, x < 30 ? 28 : x < 60 ? 16 : 8, 3, 3, x % 12 ? GOLD : T.spark);
    return P.svg(1, 'class="dk-ember" aria-hidden="true"').replace(/width="\d+" height="\d+"/, `style="${style}"`);
  };
  const next = (style) => bitmap([".......k...", ".......kk..", "kkkkkkkkkk.", "kkkkkkkkkkk", "kkkkkkkkkk.", ".......kk..", ".......k..."], { k: GOLD }, dot(4))
    .replace("<svg ", `<svg class="lm-arrow" style="${style}" `);
  const die = (side) => {
    const P = box(14, 14, T.panel, T.soft, T.shade, K, 1);
    const marks = { Chaos: ["..www..", ".w...w.", "w..ww.w", "w.w..w.", ".w...w.", "..www.."], Planeswalk: ["...w...", "..www..", ".ww.ww.", "..www..", "...w..."], Blank: ["..ww..", "..ww.."] };
    const m = marks[side] ?? marks.Blank;
    P.bmp(m, Math.floor((14 - m[0].length) / 2), Math.floor((14 - m.length) / 2), { w: GOLD });
    return P.svg(dot(4), 'aria-hidden="true"');
  };
  const shape = () => { const P = new Pix(50, 26); T.turnLine(P, { y: 14, warm: 8, hot: 20, w: 50 }); return P.svg(4, 'style="display:block;width:100%;height:102px" aria-hidden="true"'); };
  function foil(code) {
    if (code == null) return T.foils[0];
    let h = 7;
    for (const ch of code) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
    return T.foils[h % T.foils.length];
  }
  function pack(color) {
    const P = new Pix(36, 58);
    P.rect(1, 3, 34, 52, color);
    for (let x = 1; x < 35; x++) { const t = x % 4 < 2 ? 0 : 1; P.rect(x, t, 1, 4 - t, color); P.rect(x, 54, 1, 4 - t, color); P.set(x, t, K); P.set(x, 57 - t, K); }
    P.rect(0, 0, 1, 58, K); P.rect(35, 0, 1, 58, K);
    P.rect(1, 5, 34, 1, K); P.rect(1, 52, 34, 1, K);
    P.dither(3, 6, 4, 46, T.white); P.dither(28, 6, 2, 46, T.white);
    return P.svg(4, 'aria-hidden="true"').replace(/width="\d+" height="\d+"/, 'width="100%" height="100%"');
  }
  const avatar = (size) => {
    const { a } = unit(), n = Math.max(8, Math.round(size / a));
    const P = new Pix(n, n);
    for (const [o, c] of [[0, K], [1, GOLD]]) { P.rect(o, o, n - 2 * o, 1, c); P.rect(o, n - 1 - o, n - 2 * o, 1, c); P.rect(o, o, 1, n - 2 * o, c); P.rect(n - 1 - o, o, 1, n - 2 * o, c); }
    for (const [x, y] of [[0, 0], [n - 1, 0], [0, n - 1], [n - 1, n - 1]]) P.set(x, y, null);
    return P.svg(a, 'aria-hidden="true"');
  };

  const lines = {
    // words on the line stay over arrows, and arrows to one player end beside each other (table.js)
    shape: "straight", lean: 0, tilt: 0, stepsOnTop: true, spread: 34,
    // cards lie on this grid, the art pixel in table units
    get grid() { return unit().a; },
    crack: (c0, slope, span, at = 0.5) => [c0 - slope * span * at, 0],
    jag: () => 0,
    flat: (pts) => { const y = Math.round(pts.reduce((n, q) => n + q[1], 0) / pts.length / G) * G; return pts.map(([x]) => [x, y]); },
  };

  // ---- what CSS cannot say: frames and windows as pictures, mana symbols, stops ------------------------------
  // the ring round a card: `kind` solid, brackets, double, dashed, dots; a picture `w` by `h` art pixels, so that no
  // part of it is tiled or stretched. Its corners are `C6` long.
  const C6 = 6;
  function ring(w, h, color, kind, extra = color, thin = false) {
    const t = thin ? 2 : T.thick, c = C6, mid = 8;
    const P = new Pix(w, h);
    for (let side = 0; side < 4; side++) {
      const n = side % 2 ? h : w, lead = Math.floor(((n - 2 * c) % mid) / 2);
      for (let i = 0; i < n; i++) {
        const corner = i < c || i >= n - c, m = (((i - c - lead) % mid) + mid) % mid;
        for (let d = 0; d < t; d++) {
          let col = d === 0 || d === t - 1 ? K : color;
          if (kind === "dashed") col = corner || m < 5 ? col : null;
          if (kind === "dots") col = corner ? col : m % 4 < 2 ? col : null;
          // (four art pixels leave no room for black outside as well: line, black, line, black)
          if (kind === "double") col = t < 6 ? [color, K, extra, K][d] : d === 0 || d === t - 1 || d === Math.floor(t / 2) ? K : d < t / 2 ? color : extra;
          if (kind === "brackets") col = corner ? col : d === t - 2 ? color : d === t - 1 ? K : null;
          // thin, for a card of which only a strip shows: an edge of black and one of colour
          if (thin) col = col === null ? null : d === 0 ? K : color;
          // the corners are stepped
          const from = Math.min(i, n - 1 - i);
          if (col === null || from + d < 1 || from < d) continue;
          P.set(...(side === 0 ? [i, d] : side === 1 ? [w - 1 - d, i] : side === 2 ? [i, h - 1 - d] : [d, i]), col);
        }
      }
    }
    // a bitmap, not an SVG: the engine draws an SVG at a size of its own first, which moves edges by a pixel
    return `url(${P.canvas().toDataURL()})`;
  }

  // the rings of a card of this size, made when the first card of the size is there
  const ringed = new Set();
  let ringRules = null;
  function rings(card) {
    const cw = +card.style.getPropertyValue("--cw"), ch = +card.style.getPropertyValue("--ch");
    if (!cw || !ch) return;
    const n = Math.max(1, Math.round(12 / unit().a));
    const key = [cw, ch, n].join("x");
    card.dataset.ring = key;
    if (ringed.has(key)) return;
    ringed.add(key);
    for (const [out, rowed] of [[n, false], [2, true]]) for (const [name, [color, kind, extra]] of Object.entries(T.looks)) {
      const at = `.card${rowed ? ".rowed" : ""}[data-ring="${key}"].look-${name}::after`;
      ringRules.append(`${at} { width: ${cw + 2 * out}px; height: ${ch + 2 * out}px; transform: translate(calc(${-out} * var(--u)), calc(${-out} * var(--u))) scale(var(--a)); background: ${ring(cw + 2 * out, ch + 2 * out, color, kind, extra, rowed)} 0 0 / 100% 100% no-repeat; }\n`);
    }
  }

  // the rules that depend on the art pixel: `--u` is one in table units, `--a` the same as a bare number
  function sizes() {
    const { a, r } = unit(), root = document.documentElement.style;
    root.setProperty("--a", num(a));
    root.setProperty("--u", num(a) + "px");
    // one device pixel, for edges that are hairlines
    root.setProperty("--d", num(1 / r) + "px");
  }

  function style() {
    const css = [];
    const all = Object.keys(T.looks).map((name) => `.card.look-${name}::after`).join(", ");
    css.push(`${all} { content: ""; display: block; position: absolute; pointer-events: none; z-index: 4; left: 0; top: 0; transform-origin: 0 0; image-rendering: pixelated; }`);
    const gem = (on) => { const p = new Pix(5, 5); p.bmp(on ? [".kkk.", "kwyyk", "kyyyk", "kyyrk", ".kkk."] : [".kkk.", "kdddk", "kd.dk", "kdddk", ".kkk."], 0, 0, { k: K, w: T.white, y: GOLD, r: T.orange, d: T.shade, ".": null }); return p.url(3); };
    css.push(`.stud { background: ${gem(false)} 0 0 / 100% 100% !important; } .stud.on { background: ${gem(true)} 0 0 / 100% 100% !important; }`);
    const hand = (c) => { const p = new Pix(5, 7); p.bmp(["k....", "kk...", "kwk..", "kwwk.", "kwk..", "kk...", "k...."], 0, 0, { k: c, w: c }); return p.url(2); };
    const back = new Pix(12, 17);
    back.rect(0, 0, 12, 17, K); back.rect(1, 1, 10, 15, T.back[0]); back.rect(2, 2, 8, 13, T.back[1]); back.dither(3, 3, 6, 11, T.back[0]);
    back.bmp(["..a..", ".aaa.", "aa.aa", ".aaa.", "..a.."], 3, 6, { a: GOLD });
    const veil = new Pix(2, 2); veil.set(0, 0, K); veil.set(1, 1, K);
    const root = document.documentElement.style;
    root.setProperty("--back-pic", back.url(4));
    root.setProperty("--cursor", hand(GOLD));
    root.setProperty("--veil-pic", veil.url(1));
    // the library has no jewel: its count stands there
    const lib = new Pix(12, 17);
    lib.rect(0, 0, 12, 17, K); lib.rect(1, 1, 10, 15, T.back[0]); lib.rect(2, 2, 8, 13, T.back[1]);
    css.push(`.library { background: ${lib.url(4)} 0 0 / 100% 100% !important; }`);
    const s = document.createElement("style");
    s.textContent = css.join("\n");
    document.head.append(s);
    ringRules = document.createElement("style");
    document.head.append(ringRules);
    sizes();
    window.addEventListener("resize", () => { sizes(); made.clear(); });
  }

  // ---- the pixel fonts at sizes where their pixels are whole device pixels ------------------------------------
  // font pixels to the em of each
  const EM = { "Jersey 10": 56 / 3, "Jersey 15": 27, "Jersey 25": 41, "Press Start 2P": 8 };
  // sets the size of text in a pixel font to the nearest one that is exact and not much smaller or larger; where
  // there is none (a small word on a small window) it keeps the size it has, and some of its pixels are one device
  // pixel wider than others
  function crisp(e) {
    // a main button's word has its size from the style files: read before the button is on the table, it would be
    // the layout's, and be fixed at that
    if (e.closest(".act, .billet") && !e.matches(".act, .billet")) return;
    if (![...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim())) return;
    const style = getComputedStyle(e);
    const per = EM[style.fontFamily.split(",")[0].replace(/["']/g, "").trim()];
    if (!per) return;
    const wished = parseFloat(style.fontSize), { r } = unit();
    const size = (m) => (m * per) / r;
    let m = Math.floor((wished * 1.06 * r) / per);
    if (m >= 1 && size(m) >= wished * 0.83) e.style.setProperty("font-size", num(size(m)) + "px", "important");
  }

  // ---- the symbols: our own pixel font (symbols.py) on a pip that is a circle of blocks ------------------------
  const N = T.sym, PIP = N + 2;
  const made = new Map();
  function disc(n, colors) {
    const key = n + colors.join();
    if (!made.has(key)) {
      const P = new Pix(n, n), r = n / 2;
      for (let j = 0; j < n; j++) for (let i = 0; i < n; i++)
        if ((i + 0.5 - r) ** 2 + (j + 0.5 - r) ** 2 <= r * r + r * 0.3) P.set(i, j, colors.length > 1 && i + j >= n ? colors[1] : colors[0]);
      made.set(key, P.url(4));
    }
    return made.get(key);
  }
  // table units to a square of a symbol, for a place about `d` wide: a whole number of device pixels
  const step = (d) => { const { r } = unit(); return Math.max(1, Math.floor(((d + PIP / 3) / PIP) * r)) / r; };
  function pipped(e, d, colors) {
    const k = step(d);
    Object.assign(e.style, { width: num(PIP * k) + "px", height: num(PIP * k) + "px", lineHeight: num(PIP * k) + "px", fontSize: num(N * k) + "px", background: `${disc(PIP, colors)} 0 0 / 100% 100% no-repeat`, boxShadow: "none" });
    // 16-bit: a light edge below and right of the sign, the one bit of shading
    if (T.emboss) e.style.textShadow = `${num(k)}px ${num(k)}px 0 var(--emboss)`;
  }
  const varsIn = (s) => [...(s || "").matchAll(/--pip-(\w)/g)].map((m) => T.pips[m[1]]);
  // a symbol in a line of text: the largest exact size not much over what was asked for, else what was asked for
  const snap = (e) => {
    const wished = parseFloat(e.style.fontSize) || parseFloat(getComputedStyle(e).fontSize);
    if (!wished) return;
    const { r } = unit(), m = Math.floor((wished * 1.08 * r) / N), exact = (m * N) / r;
    if (m >= 1 && exact >= wished * 0.8) e.style.fontSize = num(exact) + "px";
  };
  function dress(e) {
    if (e.dataset.px) return;
    const c = e.classList;
    const has = (name) => c.contains(name);
    // the style files tell lives and step names apart by the size the layout gave them: kept, as crisp() changes it
    if (has("life") || has("step")) e.dataset.size ??= e.style.fontSize;
    // a main button: the word as large as fit() measured it (the layout says the size in the button's own style)
    if (has("billet") && e.style.fontSize) {
      e.dataset.px = "1";
      e.style.setProperty("font-size", num(wordSize(parseFloat(e.style.fontSize))) + "px", "important");
      return;
    }
    if (has("pipglyph")) {
      if (has("digit")) return;
      e.dataset.px = "1";
      const found = varsIn(e.style.background);
      pipped(e, parseFloat(e.style.width) || e.offsetWidth || 22, found.length ? found : [T.pips.C]);
    } else if (has("pip") && !has("cold")) {
      e.dataset.px = "1";
      pipped(e, parseFloat(e.style.width) || 36, varsIn(e.style.background));
    } else if (has("dk-mark") && (has("m-pip") || has("m-disc"))) {
      e.dataset.px = "1";
      const own = varsIn(e.style.getPropertyValue("--pip") + e.style.background);
      // lit: a disc of its colour with a dark sign; unlit: a dark disc with the sign in its colour
      const lit = has("on"), own0 = has("m-pip") && own.length ? own[0] : T.white;
      const color = lit ? own0 : T.panel;
      e.style.setProperty("color", lit ? K : own0, "important");
      const w = parseFloat(e.style.width) || 30;
      pipped(e, w, [color]);
      e.style.setProperty("background", `${disc(PIP, [color])} 0 0 / 100% 100% no-repeat`, "important");
    } else if (has("mark") || has("dk-mark") || has("dk-gem") || has("dk-dent-glyph") || has("dk-st-disc") || e.style.fontFamily.startsWith("Mana")) {
      if (!e.isConnected) return;
      e.dataset.px = "1";
      snap(e);
    }
  }
  new MutationObserver((list) => {
    for (const m of list) for (const n of m.addedNodes) {
      if (n.nodeType !== 1) continue;
      if (n.closest("svg, #raised")) continue;
      for (const e of [n, ...n.querySelectorAll("*")]) {
        if (e.closest("svg")) continue;
        dress(e);
        if (e.classList.contains("card")) rings(e);
        if (e.isConnected) crisp(e);
      }
    }
  }).observe(document.documentElement, { childList: true, subtree: true });

  style();
  return { name: T.name, lines, table, slab, arrow, billet, fit, get eye() { return eye(); }, handle, deckView, crown, get hourglass() { return hourglass(); }, get seal() { return seal(); }, get spark() { return spark(); }, planeIcon, tick, die, glass, ember, next, shape, foil, pack, avatar, Pix };
})();
